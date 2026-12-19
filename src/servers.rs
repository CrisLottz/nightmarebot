//! The two model servers, `llama-server` and `whisper-server`, as child processes.
//!
//! They stay loaded between requests so answers are fast, and stop after `idle_unload_minutes`
//! without use to give the VRAM and RAM back. Both run inside a Windows job object that is
//! closed when NightmareBot exits, so they can never outlive it, even after a crash.

use std::fs::File;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use log::{info, warn};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};
use windows::core::PCWSTR;

use crate::config::{Config, data_dir};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const READY_TIMEOUT: Duration = Duration::from_secs(180);

/// One server: how to start it and, while it runs, its process.
pub struct Server {
    pub name: &'static str,
    exe: PathBuf,
    args: Vec<String>,
    pub port: u16,
    health_path: &'static str,
    child: Option<Child>,
}

impl Server {
    pub fn llama(config: &Config) -> Self {
        let c = &config.llama;
        let mut args = vec![
            "-m".into(),
            c.model.display().to_string(),
            "--mmproj".into(),
            c.mmproj.display().to_string(),
            "-ngl".into(),
            "999".into(),
            "-c".into(),
            c.context.to_string(),
            "-np".into(),
            "1".into(),
            // Qwen-VL models (Holo's base) point badly with fewer image tokens than this, which a
            // small window would otherwise give.
            "--image-min-tokens".into(),
            "1024".into(),
            // Read the model straight into VRAM. The default (memory-mapping the file) leaves the
            // whole file in RAM as well: measured with a 4 GB model, 2.4 GB of working set with
            // mmap against 0.76 GB this way, and a load in 14 s instead of 25 s.
            "--load-mode".into(),
            "dio".into(),
            "--host".into(),
            "127.0.0.1".into(),
            "--port".into(),
            c.port.to_string(),
        ];
        args.extend(c.extra_args.iter().cloned());
        Self {
            name: "llama-server",
            exe: c.server.clone(),
            args,
            port: c.port,
            health_path: "/health",
            child: None,
        }
    }

    pub fn whisper(config: &Config) -> Self {
        let c = &config.whisper;
        let mut args = vec![
            "-m".into(),
            c.model.display().to_string(),
            "-l".into(),
            "auto".into(),
            "--host".into(),
            "127.0.0.1".into(),
            "--port".into(),
            c.port.to_string(),
        ];
        args.extend(c.extra_args.iter().cloned());
        Self {
            name: "whisper-server",
            exe: c.server.clone(),
            args,
            port: c.port,
            health_path: "/health",
            child: None,
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn is_running(&mut self) -> bool {
        match &mut self.child {
            Some(child) => matches!(child.try_wait(), Ok(None)),
            None => false,
        }
    }

    /// Starts the server if it is not running and waits until it answers its health check.
    pub fn ensure_running(&mut self) -> Result<()> {
        if self.is_running() {
            return Ok(());
        }
        if healthy(&self.base_url(), self.health_path) {
            bail!(
                "something else is already listening on port {}: change `port` for {} in the config",
                self.port,
                self.name
            );
        }
        let started = Instant::now();
        let log_dir = data_dir()?.join("logs");
        std::fs::create_dir_all(&log_dir)?;
        let log = File::create(log_dir.join(format!("{}.log", self.name)))?;
        let child = Command::new(&self.exe)
            .args(&self.args)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .with_context(|| format!("starting {}", self.exe.display()))?;
        if let Err(e) = job().and_then(|job| assign(job, &child)) {
            warn!(
                "{} is not tied to NightmareBot's lifetime: {e:#}",
                self.name
            );
        }
        self.child = Some(child);

        while started.elapsed() < READY_TIMEOUT {
            if !self.is_running() {
                bail!(
                    "{} exited while loading; see {}",
                    self.name,
                    log_dir.join(format!("{}.log", self.name)).display()
                );
            }
            if healthy(&self.base_url(), self.health_path) {
                info!(
                    "{} ready in {:.1} s",
                    self.name,
                    started.elapsed().as_secs_f32()
                );
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        self.stop();
        bail!(
            "{} did not become ready in {} s",
            self.name,
            READY_TIMEOUT.as_secs()
        )
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
            info!("{} stopped", self.name);
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop();
    }
}

fn healthy(base: &str, path: &str) -> bool {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_millis(800)))
        .http_status_as_error(false)
        .build()
        .into();
    matches!(agent.get(format!("{base}{path}")).call(), Ok(r) if r.status() == 200)
}

/// Both servers plus the idle clock that unloads them.
// The idle clock is driven by the resident app, which comes with the overlay.
#[allow(dead_code)]
pub struct Servers {
    pub llama: Server,
    pub whisper: Server,
    last_used: Instant,
    idle_limit: Option<Duration>,
}

impl Servers {
    pub fn new(config: &Config) -> Self {
        Self {
            llama: Server::llama(config),
            whisper: Server::whisper(config),
            last_used: Instant::now(),
            idle_limit: match config.idle_unload_minutes {
                0 => None,
                m => Some(Duration::from_secs(m * 60)),
            },
        }
    }

    /// Marks a request: the idle clock starts again.
    #[allow(dead_code)]
    pub fn touch(&mut self) {
        self.last_used = Instant::now();
    }

    /// Stops both servers when nothing has used them for `idle_unload_minutes`. Returns whether
    /// it stopped anything.
    #[allow(dead_code)]
    pub fn unload_if_idle(&mut self) -> bool {
        let Some(limit) = self.idle_limit else {
            return false;
        };
        if self.last_used.elapsed() < limit {
            return false;
        }
        let was_running = self.llama.is_running() || self.whisper.is_running();
        if was_running {
            info!(
                "unloading the models after {} min without use",
                limit.as_secs() / 60
            );
            self.llama.stop();
            self.whisper.stop();
        }
        was_running
    }
}

/// One job object for the whole process: closing its last handle (when NightmareBot exits, for
/// any reason) kills every process assigned to it.
fn job() -> Result<HANDLE> {
    static JOB: OnceLock<Mutex<Option<isize>>> = OnceLock::new();
    let cell = JOB.get_or_init(|| Mutex::new(None));
    let mut guard = cell.lock().unwrap();
    if let Some(raw) = *guard {
        return Ok(HANDLE(raw as *mut _));
    }
    let job = unsafe { CreateJobObjectW(None, PCWSTR::null())? };
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        )?;
    }
    *guard = Some(job.0 as isize);
    Ok(job)
}

fn assign(job: HANDLE, child: &Child) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    let process = HANDLE(child.as_raw_handle());
    unsafe { AssignProcessToJobObject(job, process)? };
    Ok(())
}
