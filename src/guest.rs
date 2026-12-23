//! Seeing and using the windows inside a Hyper-V virtual machine.
//!
//! On this PC a VM is only a picture: the accessibility tree of its window (Virtual Machine
//! Connection, `vmconnect.exe`) has the toolbar, not the apps inside. So a small agent,
//! `wayfinder-guest.exe`, runs inside the VM in the user's session and reads the VM's windows
//! for Wayfinder, and uses them, over a Hyper-V socket:
//!
//! - **The guest calls the host.** It connects to its parent partition, so nothing inside the VM
//!   listens, and the host needs no VM id. A Hyper-V socket goes over the VM bus, not a network:
//!   nothing else on the network can reach either end.
//! - **The host listens only when asked to**: `[vm] enabled = true`. It takes connections from
//!   its own VMs (`HV_GUID_CHILDREN`), and only answers them: a guest cannot ask the host for
//!   anything.
//! - **The guest only answers**: read the front window, read a window's controls, take a picture
//!   of a window, use a control, press a key, type keys, scroll, drag one control onto another,
//!   click a spot, open an app by its Start-menu name, say where a window is, say what is under
//!   a point.
//!   It never types into a password field (see `act`); the safety gate stays on the host, which
//!   sees the user's physical input on the VM's window.
//! - **Coordinates.** The guest speaks in its own screen pixels; the host maps them onto the part
//!   of the VM's window that shows the VM's screen, so the ring lands on the control.
//!
//! Messages are JSON, each preceded by its length (4 bytes, little-endian).
//!
//! For testing on one PC, `WAYFINDER_VM_LOOPBACK=1` makes Wayfinder listen on this PC's own
//! partition and `wayfinder-guest.exe --loopback` connect to it: every window is then seen
//! through the guest agent, with the same coordinates.

use std::collections::HashSet;
use std::fmt;
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use base64::Engine;
use log::{info, warn};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::Networking::WinSock::{
    ADDRESS_FAMILY, AF_HYPERV, INVALID_SOCKET, SEND_RECV_FLAGS, SO_RCVTIMEO, SO_SNDTIMEO,
    SOCK_STREAM, SOCKADDR, SOCKET, SOL_SOCKET, WSADATA, WSAGetLastError, WSAStartup, accept, bind,
    closesocket, connect, listen, recv, send, setsockopt, socket,
};
use windows::Win32::System::Hypervisor::{
    HV_GUID_CHILDREN, HV_GUID_LOOPBACK, HV_GUID_PARENT, HV_PROTOCOL_RAW, SOCKADDR_HV,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, GetClassNameW, GetClientRect, GetSystemMetrics, GetWindowRect,
    IsWindowVisible, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};
use windows::core::{BOOL, GUID};

use crate::uia::{self, ForegroundWindow, Rect, UiElement, UiSnapshot};
use crate::{act, capture, logged};

/// Wayfinder's Hyper-V socket service.
pub const SERVICE: GUID = GUID::from_u128(0x137aa761_b6fc_45a7_94dc_631c8d7c486e);
/// Its name in the host's list of guest services.
pub const SERVICE_NAME: &str = "Wayfinder guest agent";
/// Where the host lists the services its VMs may connect to (one subkey per service).
pub const SERVICES_KEY: &str =
    r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\Virtualization\GuestCommunicationServices";
/// Bumped when a message changes in a way the other side would misread. 2: open, keys, scroll,
/// drag and click.
pub const PROTOCOL: u32 = 2;
/// Pictures are the largest messages; this is far above any of them.
const MAX_MESSAGE: usize = 32 << 20;
/// A guest that takes longer than this to answer is gone (paused, saved, shut down).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);
/// The same for opening an app: the first time, the agent asks Windows for the Start menu's list,
/// which can take many seconds in a VM that has just started.
const OPEN_TIMEOUT: Duration = Duration::from_secs(40);
/// How long the guest looks for the window of an app it opened, to bring it forward, after its
/// answer; the host waits for it in front meanwhile.
const OPEN_WAIT: Duration = Duration::from_secs(6);
/// How long the guest lets a window it brought to the front settle before the mouse acts on it.
const SETTLE_FRONT: Duration = Duration::from_millis(150);
/// The process of the VM's window on the host.
pub const VM_WINDOW_PROCESS: &str = "vmconnect.exe";

/// Whether Wayfinder and the guest talk inside this PC (for testing).
pub fn loopback() -> bool {
    std::env::var_os("WAYFINDER_VM_LOOPBACK").is_some_and(|v| v != "0")
}

// ---------------------------------------------------------------------------------------------
// Messages

/// A window as the guest sees it, in the guest's screen pixels.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuestWindow {
    pub hwnd: i64,
    pub title: String,
    pub process: String,
    pub app: String,
    pub rect: Rect,
}

/// A control in the guest's screen pixels.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuestElement {
    pub id: usize,
    pub name: String,
    /// The whole name, when `name` is not it (see `UiElement`). Not sent by older agents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_name: Option<String>,
    pub kind: String,
    pub rect: Rect,
}

/// What the host asks.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Request {
    /// The front window, and the guest's whole screen.
    Front,
    /// A window's controls, as the accessibility list for the model.
    Snapshot { window: i64, max: usize },
    /// A picture of a window, as PNG, no side longer than `max_side`.
    Picture { window: i64, max_side: u32 },
    /// Use a control the way a click would, or type `text` into it.
    Use {
        window: i64,
        kind: String,
        name: String,
        rect: Rect,
        text: Option<String>,
    },
    /// Press a key in a window, which must be the guest's front window.
    Press { window: i64, key: String },
    /// Where a window is now; `None` when it is gone.
    Where { window: i64 },
    /// The control under a point of the guest's screen.
    At { x: i32, y: i32 },
    /// Start the app called `app` in the Start menu (`apps::find`).
    /// `new`: another window of it, even when it is open. Left out when false, and unknown to an
    /// agent from before it, which always starts the app.
    Open {
        app: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        new: bool,
    },
    /// Type `text` on the keyboard into a window, which must be the guest's front window.
    Keys { window: i64, text: String },
    /// Scroll a page down or up in a control (`kind`, `name`, `rect`) or the window's main area.
    Scroll {
        window: i64,
        control: Option<(String, String, Rect)>,
        down: bool,
    },
    /// Drag from the center of one rectangle onto the center of another, in a window.
    Drag { window: i64, from: Rect, to: Rect },
    /// A real left click at a point of a window.
    Click { window: i64, x: i32, y: i32 },
}

impl Request {
    /// How long the guest may take to answer before it is taken for gone.
    fn time_to_answer(&self) -> Duration {
        match self {
            Request::Open { .. } => OPEN_TIMEOUT,
            _ => ANSWER_TIMEOUT,
        }
    }

    /// What is asked, for the log: the action, the kind of control and lengths, never what is
    /// typed nor a name (see `logged`).
    fn for_log(&self) -> String {
        match self {
            Request::Front => "the front window".into(),
            Request::Snapshot { .. } => "reading a window".into(),
            Request::Picture { .. } => "a picture of a window".into(),
            Request::Use {
                kind, text: None, ..
            } => format!("using a {kind}"),
            Request::Use {
                kind,
                text: Some(text),
                ..
            } => format!("putting {} into {kind}", logged::length(text)),
            Request::Press { key, .. } if act::shortcut(key).is_some() => {
                format!("pressing {}", key.trim())
            }
            Request::Press { key, .. } => format!("pressing a key ({})", logged::length(key)),
            Request::Where { .. } => "where a window is".into(),
            Request::At { .. } => "the control under a point".into(),
            Request::Open { app, .. } => format!("opening an app ({})", logged::length(app)),
            Request::Keys { text, .. } => format!("typing {}", logged::length(text)),
            Request::Scroll { down, .. } => {
                format!("scrolling {}", if *down { "down" } else { "up" })
            }
            Request::Drag { .. } => "a drag".into(),
            Request::Click { .. } => "a click at a point".into(),
        }
    }
}

/// What the guest answers.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Reply {
    /// The first message of a connection, from the guest.
    Hello {
        protocol: u32,
        computer: String,
    },
    Front {
        window: GuestWindow,
        screen: Rect,
    },
    Snapshot {
        window: GuestWindow,
        elements: Vec<GuestElement>,
        total: usize,
        took_ms: u64,
    },
    Picture {
        png: String,
    },
    Done {
        used: String,
    },
    Where {
        rect: Option<Rect>,
    },
    At {
        name: String,
        kind: String,
        control: bool,
        root: i64,
    },
    Failed {
        why: String,
    },
}

// ---------------------------------------------------------------------------------------------
// Hyper-V sockets

fn startup() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let mut data = WSADATA::default();
        let _ = WSAStartup(0x202, &mut data);
    });
}

/// A Hyper-V stream socket, closed when dropped unless it was before. Windows gives a closed
/// handle's number to the next thing opened, so closing it again would close that instead.
pub struct Socket(AtomicUsize);

impl Socket {
    fn from_handle(s: SOCKET) -> Self {
        Self(AtomicUsize::new(s.0))
    }

    /// Its handle; `INVALID_SOCKET` once closed, which Windows refuses.
    fn handle(&self) -> SOCKET {
        SOCKET(self.0.load(Ordering::SeqCst))
    }

    fn new() -> Result<Self> {
        startup();
        let s = unsafe { socket(AF_HYPERV as i32, SOCK_STREAM, HV_PROTOCOL_RAW as i32) }
            .context("this PC has no Hyper-V sockets (is Hyper-V on?)")?;
        if s == INVALID_SOCKET {
            bail!("this PC has no Hyper-V sockets (is Hyper-V on?)");
        }
        Ok(Self::from_handle(s))
    }

    fn address(vm: GUID) -> SOCKADDR_HV {
        SOCKADDR_HV {
            Family: ADDRESS_FAMILY(AF_HYPERV),
            Reserved: 0,
            VmId: vm,
            ServiceId: SERVICE,
        }
    }

    /// Listens for Wayfinder's service from the partitions `vm` names.
    pub fn listen(vm: GUID) -> Result<Self> {
        let s = Self::new()?;
        let address = Self::address(vm);
        unsafe {
            if bind(
                s.handle(),
                &address as *const _ as *const SOCKADDR,
                size_of::<SOCKADDR_HV>() as i32,
            ) != 0
            {
                bail!(
                    "cannot listen for VMs (error {}): is another Wayfinder running?",
                    WSAGetLastError().0
                );
            }
            if listen(s.handle(), 4) != 0 {
                bail!("cannot listen for VMs (error {})", WSAGetLastError().0);
            }
        }
        Ok(s)
    }

    /// Waits for a partition to connect; returns the connection and the partition's id.
    pub fn accept(&self) -> Result<(Socket, GUID)> {
        let mut peer = Self::address(GUID::zeroed());
        let mut len = size_of::<SOCKADDR_HV>() as i32;
        let s = unsafe {
            accept(
                self.handle(),
                Some(&mut peer as *mut _ as *mut SOCKADDR),
                Some(&mut len),
            )
        }
        .context("waiting for a VM")?;
        Ok((Socket::from_handle(s), peer.VmId))
    }

    /// Connects to Wayfinder's service in partition `vm`.
    pub fn connect(vm: GUID) -> Result<Self> {
        let s = Self::new()?;
        let address = Self::address(vm);
        let r = unsafe {
            connect(
                s.handle(),
                &address as *const _ as *const SOCKADDR,
                size_of::<SOCKADDR_HV>() as i32,
            )
        };
        if r != 0 {
            bail!("no Wayfinder to connect to (error {})", unsafe {
                WSAGetLastError().0
            });
        }
        Ok(s)
    }

    /// How long a read or a write may wait; zero waits for ever.
    pub fn set_timeout(&self, timeout: Duration) {
        let ms = (timeout.as_millis() as u32).to_le_bytes();
        unsafe {
            let _ = setsockopt(self.handle(), SOL_SOCKET, SO_RCVTIMEO, Some(&ms));
            let _ = setsockopt(self.handle(), SOL_SOCKET, SO_SNDTIMEO, Some(&ms));
        }
    }

    /// Closes the socket, once, from any thread: one waiting in `accept` or a read wakes up.
    pub fn close(&self) {
        let s = SOCKET(self.0.swap(INVALID_SOCKET.0, Ordering::SeqCst));
        if s != INVALID_SOCKET {
            unsafe {
                let _ = closesocket(s);
            }
        }
    }

    pub fn send<T: Serialize>(&mut self, message: &T) -> Result<()> {
        let body = serde_json::to_vec(message)?;
        let mut frame = Vec::with_capacity(body.len() + 4);
        frame.extend_from_slice(&(body.len() as u32).to_le_bytes());
        frame.extend_from_slice(&body);
        self.write_all(&frame).context("the connection broke")
    }

    pub fn receive<T: DeserializeOwned>(&mut self) -> Result<T> {
        let mut len = [0u8; 4];
        self.read_exact(&mut len).context("the connection broke")?;
        let len = u32::from_le_bytes(len) as usize;
        if len > MAX_MESSAGE {
            bail!("a message of {len} bytes is too long");
        }
        let mut body = vec![0u8; len];
        self.read_exact(&mut body).context("the connection broke")?;
        serde_json::from_slice(&body).context("a message Wayfinder does not understand")
    }
}

impl Read for Socket {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = unsafe { recv(self.handle(), buf, SEND_RECV_FLAGS(0)) };
        if n < 0 {
            return Err(std::io::Error::from_raw_os_error(unsafe {
                WSAGetLastError().0
            }));
        }
        Ok(n as usize)
    }
}

impl Write for Socket {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let chunk = &buf[..buf.len().min(1 << 20)];
        let n = unsafe { send(self.handle(), chunk, SEND_RECV_FLAGS(0)) };
        if n < 0 {
            return Err(std::io::Error::from_raw_os_error(unsafe {
                WSAGetLastError().0
            }));
        }
        Ok(n as usize)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        self.close();
    }
}

// ---------------------------------------------------------------------------------------------
// The host's side

/// A connected guest agent.
pub struct Link {
    /// The guest's computer name.
    pub computer: String,
    /// The VM's id (all zeros over loopback).
    pub vm: GUID,
    socket: Mutex<Socket>,
    alive: AtomicBool,
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Link({})", self.computer)
    }
}

impl Link {
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    /// Asks the guest and waits for its answer. A guest that failed says why, as an error.
    pub fn ask(&self, request: &Request) -> Result<Reply> {
        if !self.is_alive() {
            bail!("the VM's agent disconnected");
        }
        let mut socket = self.socket.lock().unwrap_or_else(|e| e.into_inner());
        socket.set_timeout(request.time_to_answer());
        let answer = socket.send(request).and_then(|_| socket.receive::<Reply>());
        match answer {
            Ok(Reply::Failed { why }) => bail!("{why}"),
            Ok(reply) => Ok(reply),
            Err(e) => {
                // Out of step or gone: the guest connects again on its own.
                self.alive.store(false, Ordering::Relaxed);
                socket.close();
                Err(e.context(format!("the agent in {} did not answer", self.computer)))
            }
        }
    }
}

/// Wayfinder's end: takes connections from the guest agents in this PC's VMs.
pub struct Hub {
    listener: Arc<Socket>,
    links: Arc<Mutex<Vec<Arc<Link>>>>,
    stopping: Arc<AtomicBool>,
}

impl Hub {
    /// Starts listening (on this PC's own partition with `loopback`, for testing).
    pub fn start(loopback: bool) -> Result<Self> {
        let listener = Arc::new(Socket::listen(if loopback {
            HV_GUID_LOOPBACK
        } else {
            HV_GUID_CHILDREN
        })?);
        if !loopback && !is_registered() {
            warn!(
                "VMs may not be able to reach Wayfinder: its service is not registered on this PC \
                 (run `wayfinder-cli vm register` once, as administrator)"
            );
        }
        let links: Arc<Mutex<Vec<Arc<Link>>>> = Arc::default();
        let stopping = Arc::new(AtomicBool::new(false));
        let (l, k, s) = (listener.clone(), links.clone(), stopping.clone());
        std::thread::Builder::new()
            .name("vm".into())
            .spawn(move || accept_guests(&l, &k, &s))?;
        info!(
            "listening for the Wayfinder agent in {}",
            if loopback {
                "this PC (loopback)"
            } else {
                "VMs"
            }
        );
        Ok(Self {
            listener,
            links,
            stopping,
        })
    }

    /// The guests connected now.
    pub fn links(&self) -> Vec<Arc<Link>> {
        let mut links = self.links.lock().unwrap_or_else(|e| e.into_inner());
        links.retain(|l| l.is_alive());
        links.clone()
    }

    /// The agent inside the VM that `window` shows (see `which_agent`).
    pub fn agent_in(&self, window: &ForegroundWindow) -> AgentIn {
        let links = self.links();
        if loopback() {
            // Every window is "the VM's", and there is one agent.
            return links
                .first()
                .map_or(AgentIn::Missing, |l| AgentIn::Connected(l.clone()));
        }
        let id = uia::command_line(uia::process_id(window.hwnd)).and_then(|line| vm_id(&line));
        let agents: Vec<(GUID, &str)> = links.iter().map(|l| (l.vm, l.computer.as_str())).collect();
        let found = which_agent(id, &window.title, &agents, other_vms(window.hwnd));
        info!(
            "the VM's window {}, {} agent(s) connected: {found:?}",
            if id.is_some() {
                "gives the VM's id"
            } else {
                "does not give the VM's id"
            },
            links.len()
        );
        match found {
            Which::This(i) => AgentIn::Connected(links[i].clone()),
            Which::Missing => AgentIn::Missing,
            Which::Unclear => AgentIn::Unclear,
        }
    }

    /// Waits up to `timeout` for a first guest (a guest tries again every second).
    pub fn wait(&self, timeout: Duration) -> Vec<Arc<Link>> {
        let since = Instant::now();
        loop {
            let links = self.links();
            if !links.is_empty() || since.elapsed() >= timeout {
                return links;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        self.listener.close();
    }
}

impl Drop for Hub {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The agent inside the VM that a window shows.
pub enum AgentIn {
    Connected(Arc<Link>),
    /// That VM has none.
    Missing,
    /// There are agents, and nothing says whether one of them is in that VM.
    Unclear,
}

/// Which of the connected agents, by its place in the list.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Which {
    This(usize),
    Missing,
    Unclear,
}

/// Which of the connected `agents` (the VM's id and the computer's name) is inside the VM of a
/// window. The VM's id is on the command line of the window Hyper-V Manager opens, and settles
/// it. Without it, the agent whose computer the title names, as a whole word ("WORK" is not in
/// "WORK2"); a VM may be called otherwise than its computer, so with one agent and no other VM's
/// window (`other_vms`) that agent is it. Acting in another VM than the one in front is worse
/// than not acting: anything else is unclear.
fn which_agent(id: Option<GUID>, title: &str, agents: &[(GUID, &str)], other_vms: usize) -> Which {
    if agents.is_empty() {
        return Which::Missing;
    }
    if let Some(id) = id {
        return agents
            .iter()
            .position(|(vm, _)| *vm == id)
            .map_or(Which::Missing, Which::This);
    }
    let named: Vec<usize> = (0..agents.len())
        .filter(|&i| names_computer(title, agents[i].1))
        .collect();
    match named[..] {
        [one] => Which::This(one),
        [] if agents.len() == 1 && other_vms == 0 => Which::This(0),
        _ => Which::Unclear,
    }
}

/// Whether a title has a computer's name as a whole word, ignoring case. A name may have hyphens
/// and underscores, so they are part of the word: "WORK" is not in "WORK-2" either.
fn names_computer(title: &str, computer: &str) -> bool {
    let computer = computer.to_lowercase();
    !computer.is_empty()
        && title
            .to_lowercase()
            .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
            .any(|word| word == computer)
}

/// The VM's id in Virtual Machine Connection's command line, as Hyper-V Manager starts it:
/// `vmconnect.exe <host> <vm> -G <id> -C 0`.
fn vm_id(command_line: &str) -> Option<GUID> {
    let mut words = Vec::new();
    let (mut word, mut quoted) = (String::new(), false);
    for c in command_line.chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => words.push(std::mem::take(&mut word)),
            c => word.push(c),
        }
    }
    words.push(word);
    words.retain(|w| !w.is_empty());
    let at = words
        .iter()
        .position(|w| w.eq_ignore_ascii_case("-g") || w.eq_ignore_ascii_case("/g"))?;
    let id = words.get(at + 1)?.trim_matches(['{', '}']);
    let digits: String = id.split('-').collect();
    if id.len() != 36 || digits.len() != 32 {
        return None;
    }
    u128::from_str_radix(&digits, 16).ok().map(GUID::from_u128)
}

/// How many other VMs have a window open: Virtual Machine Connection is one process for each.
fn other_vms(window: isize) -> usize {
    let mine = uia::process_id(window);
    let others: HashSet<u32> = uia::open_windows(usize::MAX)
        .iter()
        .filter(|w| is_vm_window(w))
        .map(|w| uia::process_id(w.hwnd))
        .filter(|pid| *pid != mine)
        .collect();
    others.len()
}

/// The name of the computer an agent that has just connected is on, or why it cannot be used.
fn greeting(hello: Result<Reply>) -> Result<String, String> {
    match hello {
        Ok(Reply::Hello { protocol, computer }) if protocol == PROTOCOL => Ok(computer),
        Ok(Reply::Hello { protocol, computer }) => Err(format!(
            "the agent in {computer} speaks version {protocol}, this Wayfinder {PROTOCOL}: \
             install the same version in the VM"
        )),
        Ok(_) => Err("a VM said something else instead of hello".into()),
        Err(e) => Err(format!("a VM connected and said nothing: {e:#}")),
    }
}

/// Why the agent of each VM was refused. A refused agent connects again a second later, for as long
/// as it runs, and the log says it once for each reason.
#[derive(Default)]
struct Refused(HashSet<(GUID, String)>);

impl Refused {
    /// Whether the log does not have this yet.
    fn is_news(&mut self, vm: GUID, why: &str) -> bool {
        self.0.insert((vm, why.to_string()))
    }

    /// The VM has an agent that can be used: another one refused there later is news again.
    fn forget(&mut self, vm: GUID) {
        self.0.retain(|(refused, _)| *refused != vm);
    }
}

fn accept_guests(listener: &Socket, links: &Mutex<Vec<Arc<Link>>>, stopping: &AtomicBool) {
    let mut refused = Refused::default();
    while !stopping.load(Ordering::Relaxed) {
        let (mut socket, vm) = match listener.accept() {
            Ok(c) => c,
            Err(e) => {
                if !stopping.load(Ordering::Relaxed) {
                    warn!("{e:#}");
                    std::thread::sleep(Duration::from_secs(1));
                }
                continue;
            }
        };
        socket.set_timeout(ANSWER_TIMEOUT);
        match greeting(socket.receive()) {
            Ok(computer) => {
                info!("the agent in {computer} connected");
                refused.forget(vm);
                let link = Arc::new(Link {
                    computer,
                    vm,
                    socket: Mutex::new(socket),
                    alive: AtomicBool::new(true),
                });
                let mut links = links.lock().unwrap_or_else(|e| e.into_inner());
                // The same VM connecting again replaces its old connection.
                for old in links.iter().filter(|l| l.vm == vm && vm != GUID::zeroed()) {
                    old.alive.store(false, Ordering::Relaxed);
                }
                links.retain(|l| l.is_alive());
                links.push(link);
            }
            Err(why) if refused.is_news(vm, &why) => warn!("{why}"),
            Err(_) => {}
        }
    }
}

/// Whether the host lists Wayfinder's service (VMs may need it to connect).
pub fn is_registered() -> bool {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };
    let path = windows::core::HSTRING::from(format!("{SERVICES_KEY}\\{}", guid_text(&SERVICE)));
    let mut key = HKEY::default();
    unsafe {
        let ok = RegOpenKeyExW(HKEY_LOCAL_MACHINE, &path, Some(0), KEY_READ, &mut key).is_ok();
        if ok {
            let _ = RegCloseKey(key);
        }
        ok
    }
}

/// Lists Wayfinder's service on the host, once; needs an administrator.
pub fn register() -> Result<()> {
    use windows::Win32::System::Registry::{
        HKEY, HKEY_LOCAL_MACHINE, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    let path = windows::core::HSTRING::from(format!("{SERVICES_KEY}\\{}", guid_text(&SERVICE)));
    let mut key = HKEY::default();
    unsafe {
        RegCreateKeyExW(
            HKEY_LOCAL_MACHINE,
            &path,
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
        .ok()
        .context("writing the host's list of guest services needs an administrator terminal")?;
        let name: Vec<u16> = SERVICE_NAME.encode_utf16().chain([0]).collect();
        let bytes = std::slice::from_raw_parts(name.as_ptr() as *const u8, name.len() * 2);
        let set = RegSetValueExW(
            key,
            windows::core::w!("ElementName"),
            None,
            REG_SZ,
            Some(bytes),
        );
        let _ = RegCloseKey(key);
        set.ok().context("writing the service's name")?;
    }
    Ok(())
}

/// `137aa761-b6fc-…` in the registry's form.
pub fn guid_text(guid: &GUID) -> String {
    format!("{guid:?}").to_lowercase()
}

// ---------------------------------------------------------------------------------------------
// Coordinates

/// Where the guest's screen shows on this PC's screen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mapping {
    /// The guest's whole screen, in its pixels.
    pub guest: Rect,
    /// Where it is drawn on this PC (keeping its shape, centred).
    pub host: Rect,
}

impl Mapping {
    /// Fits `guest` into `area`, keeping its shape.
    pub fn fit(guest: Rect, area: Rect) -> Self {
        if guest.is_empty() || area.is_empty() {
            return Self { guest, host: area };
        }
        let scale = (area.width() as f64 / guest.width() as f64)
            .min(area.height() as f64 / guest.height() as f64);
        let (w, h) = (
            (guest.width() as f64 * scale).round() as i32,
            (guest.height() as f64 * scale).round() as i32,
        );
        let left = area.left + (area.width() - w) / 2;
        let top = area.top + (area.height() - h) / 2;
        Self {
            guest,
            host: Rect {
                left,
                top,
                right: left + w,
                bottom: top + h,
            },
        }
    }

    fn scale(&self) -> (f64, f64) {
        if self.guest.is_empty() {
            return (1.0, 1.0);
        }
        (
            self.host.width() as f64 / self.guest.width() as f64,
            self.host.height() as f64 / self.guest.height() as f64,
        )
    }

    pub fn point_to_host(&self, x: i32, y: i32) -> (i32, i32) {
        let (sx, sy) = self.scale();
        (
            self.host.left + ((x - self.guest.left) as f64 * sx).round() as i32,
            self.host.top + ((y - self.guest.top) as f64 * sy).round() as i32,
        )
    }

    pub fn point_to_guest(&self, x: i32, y: i32) -> (i32, i32) {
        let (sx, sy) = self.scale();
        (
            self.guest.left + ((x - self.host.left) as f64 / sx).round() as i32,
            self.guest.top + ((y - self.host.top) as f64 / sy).round() as i32,
        )
    }

    pub fn to_host(&self, r: Rect) -> Rect {
        let (left, top) = self.point_to_host(r.left, r.top);
        let (right, bottom) = self.point_to_host(r.right, r.bottom);
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn to_guest(&self, r: Rect) -> Rect {
        let (left, top) = self.point_to_guest(r.left, r.top);
        let (right, bottom) = self.point_to_guest(r.right, r.bottom);
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }
}

/// The part of a VM window that shows the VM's screen. The remote desktop control inside
/// Virtual Machine Connection takes its input in a window of class `IHWindowClass` that covers
/// exactly the VM's screen; without one, the child window shaped most like the VM's screen, and
/// last the whole client area.
fn display_area(host: isize, guest: Rect) -> Rect {
    if loopback() {
        return guest; // the "guest" is this PC
    }
    struct Children(Vec<(String, Rect)>);
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        unsafe {
            let children = &mut *(data.0 as *mut Children);
            if IsWindowVisible(hwnd).as_bool() {
                let mut class = [0u16; 128];
                let len = GetClassNameW(hwnd, &mut class);
                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect).is_ok() {
                    children.0.push((
                        String::from_utf16_lossy(&class[..len.max(0) as usize]),
                        rect.into(),
                    ));
                }
            }
            BOOL(1)
        }
    }
    let mut children = Children(Vec::new());
    let hwnd = HWND(host as *mut _);
    let client = unsafe {
        let _ = EnumChildWindows(
            Some(hwnd),
            Some(visit),
            LPARAM(&mut children as *mut Children as isize),
        );
        let mut rect = RECT::default();
        let _ = GetClientRect(hwnd, &mut rect);
        let mut corner = POINT::default();
        let _ = ClientToScreen(hwnd, &mut corner);
        Rect {
            left: corner.x,
            top: corner.y,
            right: corner.x + rect.right,
            bottom: corner.y + rect.bottom,
        }
    };
    let area = |r: &Rect| i64::from(r.width()) * i64::from(r.height());
    if let Some((_, r)) = children
        .0
        .iter()
        .filter(|(class, r)| class == "IHWindowClass" && !r.is_empty())
        .max_by_key(|(_, r)| area(r))
    {
        return *r;
    }
    let shape = |r: &Rect| r.width() as f64 / r.height().max(1) as f64;
    let wanted = shape(&guest);
    children
        .0
        .iter()
        .filter(|(_, r)| !r.is_empty() && area(r) * 4 >= area(&client))
        .map(|(_, r)| *r)
        .min_by(|a, b| {
            let (da, db) = ((shape(a) - wanted).abs(), (shape(b) - wanted).abs());
            da.total_cmp(&db).then(area(b).cmp(&area(a)))
        })
        .filter(|r| (shape(r) - wanted).abs() < 0.02)
        .unwrap_or(client)
}

// ---------------------------------------------------------------------------------------------
// A VM's window, seen through its guest

/// What a window inside a VM needs, on top of what a window of this PC has.
#[derive(Clone, Debug)]
pub struct Vm {
    pub link: Arc<Link>,
    /// The VM's window on this PC.
    pub host: isize,
    pub host_title: String,
    pub host_process: String,
    pub map: Mapping,
}

/// Whether requests about `window` go to a guest agent: a VM's window (or, testing over
/// loopback, any window).
pub fn is_vm_window(window: &ForegroundWindow) -> bool {
    window.vm.is_none() && (loopback() || window.process.eq_ignore_ascii_case(VM_WINDOW_PROCESS))
}

/// The front window inside the VM that `host` shows.
pub fn front(link: &Arc<Link>, host: &ForegroundWindow) -> Result<ForegroundWindow> {
    let Reply::Front { window, screen } = link.ask(&Request::Front)? else {
        bail!("the VM's agent answered something else");
    };
    // Over loopback the "VM" is this PC: the window chosen is the one to read, in front or not.
    let window = if loopback() {
        guest_window(host)
    } else {
        window
    };
    let map = Mapping::fit(screen, display_area(host.hwnd, screen));
    log::debug!(
        "in {}: \"{}\" ({}); its screen {:?} shows at {:?}",
        link.computer,
        window.title,
        window.app,
        screen,
        map.host
    );
    Ok(seen(
        window,
        Vm {
            link: link.clone(),
            host: host.hwnd,
            host_title: host.title.clone(),
            host_process: host.process.clone(),
            map,
        },
    ))
}

fn seen(window: GuestWindow, vm: Vm) -> ForegroundWindow {
    ForegroundWindow {
        hwnd: window.hwnd as isize,
        title: window.title,
        process: window.process,
        app: window.app,
        rect: vm.map.to_host(window.rect),
        vm: Some(Box::new(vm)),
    }
}

/// The window in front inside the VM now, whichever it is (over loopback too, unlike `front`):
/// what an app opened there brought up.
pub fn front_now(vm: &Vm) -> Result<ForegroundWindow> {
    let Reply::Front { window, screen } = vm.link.ask(&Request::Front)? else {
        bail!("the VM's agent answered something else");
    };
    let mut vm = vm.clone();
    vm.map = Mapping::fit(screen, display_area(vm.host, screen));
    Ok(seen(window, vm))
}

/// The guest's front window now, through the same VM window (the map is measured again).
pub fn front_again(vm: &Vm) -> Result<ForegroundWindow> {
    let host = uia::window(vm.host)?;
    front(&vm.link, &host)
}

/// A window's controls, mapped onto this PC's screen.
pub fn snapshot(window: &ForegroundWindow, vm: &Vm, max: usize) -> Result<UiSnapshot> {
    let Reply::Snapshot {
        window: w,
        elements,
        total,
        took_ms,
    } = vm.link.ask(&Request::Snapshot {
        window: window.hwnd as i64,
        max,
    })?
    else {
        bail!("the VM's agent answered something else");
    };
    let mut seen_window = window.clone();
    seen_window.title = w.title;
    seen_window.rect = vm.map.to_host(w.rect);
    let elements: Vec<UiElement> = elements
        .into_iter()
        .map(|e| UiElement {
            id: e.id,
            name: e.name,
            full_name: e.full_name,
            kind: uia::kind_name(uia::control_type_id(&e.kind)),
            rect: vm.map.to_host(e.rect),
        })
        .collect();
    Ok(UiSnapshot {
        values: Vec::new(),
        // The agent does not say what its text fields hold.
        unread: elements
            .iter()
            .filter(|e| matches!(e.kind, "edit" | "document"))
            .map(|e| e.id)
            .collect(),
        window: seen_window,
        elements,
        total,
        took_ms: u128::from(took_ms),
    })
}

/// A picture of a window, as PNG.
pub fn picture(window: &ForegroundWindow, vm: &Vm, max_side: u32) -> Result<Vec<u8>> {
    let Reply::Picture { png } = vm.link.ask(&Request::Picture {
        window: window.hwnd as i64,
        max_side,
    })?
    else {
        bail!("the VM's agent answered something else");
    };
    base64::engine::general_purpose::STANDARD
        .decode(png)
        .context("the VM's picture")
}

/// Uses a control (or types into it); says how.
pub fn use_element(
    window: &ForegroundWindow,
    vm: &Vm,
    element: &UiElement,
    text: Option<&str>,
) -> Result<String> {
    // An agent of an older version types a new line as Enter, which could send.
    if element.kind != "document" && text.is_some_and(act::has_line_break) {
        return Err(act::one_line(element.kind, &element.name));
    }
    let Reply::Done { used } = vm.link.ask(&Request::Use {
        window: window.hwnd as i64,
        kind: element.kind.to_string(),
        name: element.whole_name().to_string(),
        rect: vm.map.to_guest(element.rect),
        text: text.map(str::to_string),
    })?
    else {
        bail!("the VM's agent answered something else");
    };
    Ok(used)
}

/// Writes `text` at the end of what a field of the VM's window holds, the way a person would: a
/// click in it, Ctrl+End, and the text typed. A line break goes as Shift+Enter, and only into a
/// document: in another field Enter may send or submit what is there.
pub fn add_text(
    window: &ForegroundWindow,
    vm: &Vm,
    element: &UiElement,
    text: &str,
) -> Result<String> {
    if act::names_a_password(element.kind, &element.name) {
        bail!(act::NO_PASSWORDS);
    }
    let line_break = (element.kind == "document").then_some(act::SOFT_BREAK);
    if line_break.is_none() && act::has_line_break(text) {
        return Err(act::one_line(element.kind, &element.name));
    }
    let (x, y) = element.rect.center();
    click_at(window, vm, x, y)?;
    std::thread::sleep(act::FOCUS_SETTLE);
    press(window, vm, act::TEXT_END)?;
    for (i, line) in act::lines(text).enumerate() {
        if let Some(key) = line_break
            && i > 0
        {
            press(window, vm, key)?;
        }
        if !line.is_empty() {
            keys(window, vm, line)?;
        }
    }
    Ok("Typed at the end, in the VM".into())
}

pub fn press(window: &ForegroundWindow, vm: &Vm, key: &str) -> Result<()> {
    vm.link.ask(&Request::Press {
        window: window.hwnd as i64,
        key: key.to_string(),
    })?;
    Ok(())
}

/// Opens an app inside the VM by its Start-menu name, or brings forward the window it has there
/// unless a `new` one is asked for; says which.
pub fn open(vm: &Vm, app: &str, new: bool) -> Result<String> {
    let Reply::Done { used } = vm.link.ask(&Request::Open {
        app: app.to_string(),
        new,
    })?
    else {
        bail!("the VM's agent answered something else");
    };
    Ok(used)
}

/// Types `text` on the keyboard into a window of the VM, which must be in front there.
pub fn keys(window: &ForegroundWindow, vm: &Vm, text: &str) -> Result<()> {
    vm.link.ask(&Request::Keys {
        window: window.hwnd as i64,
        text: text.to_string(),
    })?;
    Ok(())
}

/// Scrolls a page in a control of the VM's window, or its main area; says how.
pub fn scroll(
    window: &ForegroundWindow,
    vm: &Vm,
    element: Option<&UiElement>,
    down: bool,
) -> Result<String> {
    let Reply::Done { used } = vm.link.ask(&Request::Scroll {
        window: window.hwnd as i64,
        control: element.map(|e| {
            let name = e.whole_name().to_string();
            (e.kind.to_string(), name, vm.map.to_guest(e.rect))
        }),
        down,
    })?
    else {
        bail!("the VM's agent answered something else");
    };
    Ok(used)
}

/// Drags one control of the VM's window onto another, with the VM's own mouse.
pub fn drag(window: &ForegroundWindow, vm: &Vm, from: &UiElement, to: &UiElement) -> Result<()> {
    vm.link.ask(&Request::Drag {
        window: window.hwnd as i64,
        from: vm.map.to_guest(from.rect),
        to: vm.map.to_guest(to.rect),
    })?;
    Ok(())
}

/// Clicks a point of this PC's screen that shows the VM's window, with the VM's own mouse.
pub fn click_at(window: &ForegroundWindow, vm: &Vm, x: i32, y: i32) -> Result<()> {
    let (x, y) = vm.map.point_to_guest(x, y);
    vm.link.ask(&Request::Click {
        window: window.hwnd as i64,
        x,
        y,
    })?;
    Ok(())
}

/// Where the window is now on this PC's screen, with the map measured again, and its title;
/// `None` when the window or the VM's window is gone.
pub fn current(window: &ForegroundWindow, vm: &Vm) -> Option<ForegroundWindow> {
    let host = uia::window(vm.host).ok()?;
    let mut now = window.clone();
    // Only the window in front says its title. One behind it says where it is, and its title
    // comes with its controls.
    let rect = match vm.link.ask(&Request::Front) {
        Ok(Reply::Front { window: front, .. }) if front.hwnd == window.hwnd as i64 => {
            now.title = front.title;
            front.rect
        }
        _ => match vm.link.ask(&Request::Where {
            window: window.hwnd as i64,
        }) {
            Ok(Reply::Where { rect: Some(rect) }) => rect,
            _ => return None,
        },
    };
    let mut vm = vm.clone();
    vm.host_title = host.title;
    vm.map = Mapping::fit(vm.map.guest, display_area(vm.host, vm.map.guest));
    now.rect = vm.map.to_host(rect);
    now.vm = Some(Box::new(vm));
    Some(now)
}

/// The control under a point of this PC's screen, inside the VM: (name, kind, is a control, its
/// top-level window).
pub fn element_at(vm: &Vm, x: i32, y: i32) -> Result<(String, String, bool, isize)> {
    let (gx, gy) = vm.map.point_to_guest(x, y);
    let Reply::At {
        name,
        kind,
        control,
        root,
    } = vm.link.ask(&Request::At { x: gx, y: gy })?
    else {
        bail!("the VM's agent answered something else");
    };
    Ok((name, kind, control, root as isize))
}

// ---------------------------------------------------------------------------------------------
// The guest's side

/// The guest agent's loop: connects to Wayfinder on the host (or on this PC with `loopback`) and
/// answers it, connecting again whenever the connection ends, until `stop` says so.
pub fn serve(loopback: bool, stop: &dyn Fn(Duration) -> bool) {
    let parent = if loopback {
        HV_GUID_LOOPBACK
    } else {
        HV_GUID_PARENT
    };
    let computer = std::env::var("COMPUTERNAME").unwrap_or_default();
    // The Start menu's list takes seconds the first time: it is read before an app is asked for.
    let _ = std::thread::Builder::new()
        .name("start menu".into())
        .spawn(crate::apps::read_start_menu);
    let mut said_waiting = false;
    loop {
        match Socket::connect(parent) {
            Ok(mut socket) => {
                said_waiting = false;
                info!("connected to Wayfinder");
                let hello = Reply::Hello {
                    protocol: PROTOCOL,
                    computer: computer.clone(),
                };
                if let Err(e) = socket.send(&hello).and_then(|_| answer(&mut socket)) {
                    info!("disconnected: {e:#}");
                }
            }
            Err(e) => {
                if !said_waiting {
                    info!("waiting for Wayfinder on the host: {e:#}");
                    said_waiting = true;
                }
            }
        }
        if stop(Duration::from_secs(1)) {
            return;
        }
    }
}

/// Answers requests until the connection ends.
fn answer(socket: &mut Socket) -> Result<()> {
    loop {
        let request: Request = socket.receive()?;
        let started = Instant::now();
        let label = request.for_log();
        let reply = handle(request).unwrap_or_else(|e| Reply::Failed {
            why: format!("{e:#}"),
        });
        if let Reply::Failed { why } = &reply {
            warn!("{label} failed: {}", logged::unquoted(why));
        } else {
            log::debug!("{label} in {} ms", started.elapsed().as_millis());
        }
        socket.send(&reply)?;
    }
}

/// Counts the apps opened: the window of one is not brought forward once another was asked for.
static OPENED: AtomicU64 = AtomicU64::new(0);

/// Waits for the window of an app just opened and brings it forward: a new one, or the one it had
/// (`had`) when none comes, at once with `only_had`. `mine`: its number in `OPENED`.
fn bring_opened(name: &str, before: &[isize], had: Option<isize>, only_had: bool, mine: u64) {
    let since = Instant::now();
    let shown = loop {
        if OPENED.load(Ordering::SeqCst) != mine {
            return;
        }
        if let Some(new) = crate::agent::new_window_of(name, before) {
            break Some(new.hwnd);
        }
        if since.elapsed() >= OPEN_WAIT || only_had {
            break had;
        }
        std::thread::sleep(Duration::from_millis(150));
    };
    if let Some(window) = shown {
        let in_front = act::bring_to_front(window);
        info!("opened \"{name}\"; brought to the front: {in_front}");
    }
}

fn guest_window(w: &ForegroundWindow) -> GuestWindow {
    GuestWindow {
        hwnd: w.hwnd as i64,
        title: w.title.clone(),
        process: w.process.clone(),
        app: w.app.clone(),
        rect: w.rect,
    }
}

/// The whole screen of this computer, every monitor.
fn screen() -> Rect {
    unsafe {
        let (x, y) = (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
        );
        Rect {
            left: x,
            top: y,
            right: x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            bottom: y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        }
    }
}

/// Carries out one request inside the guest.
pub fn handle(request: Request) -> Result<Reply> {
    Ok(match request {
        Request::Front => Reply::Front {
            window: guest_window(&uia::foreground_window()?),
            screen: screen(),
        },
        Request::Snapshot { window, max } => {
            let snapshot = uia::snapshot(uia::window(window as isize)?, max)?;
            Reply::Snapshot {
                window: guest_window(&snapshot.window),
                elements: snapshot
                    .elements
                    .into_iter()
                    .map(|e| GuestElement {
                        id: e.id,
                        name: e.name,
                        full_name: e.full_name,
                        kind: e.kind.to_string(),
                        rect: e.rect,
                    })
                    .collect(),
                total: snapshot.total,
                took_ms: snapshot.took_ms as u64,
            }
        }
        Request::Picture { window, max_side } => {
            let shot = capture::capture_window(&uia::window(window as isize)?)?.fit(max_side);
            Reply::Picture {
                png: base64::engine::general_purpose::STANDARD.encode(shot.to_png()?),
            }
        }
        Request::Use {
            window,
            kind,
            name,
            rect,
            text,
        } => {
            let element = UiElement {
                id: 0,
                name,
                full_name: None,
                kind: uia::kind_name(uia::control_type_id(&kind)),
                rect,
            };
            let hwnd = window as isize;
            let control = act::find(hwnd, &element)?;
            let used = match text {
                Some(text) => act::set_text(hwnd, &control, &element, &text)?,
                None => act::activate(hwnd, &control)?,
            };
            Reply::Done {
                used: format!("{used:?}"),
            }
        }
        Request::Press { window, key } => {
            if uia::foreground_window().map(|w| w.hwnd).ok() != Some(window as isize) {
                bail!("bring the window to the front so I can press {key} in it");
            }
            let shortcut = act::shortcut(&key)
                .with_context(|| format!("\"{key}\" is not a key Wayfinder presses"))?;
            act::press_shortcut(&shortcut)?;
            Reply::Done { used: "Key".into() }
        }
        Request::Where { window } => Reply::Where {
            rect: uia::is_window(window as isize)
                .then(|| uia::window_rect(window as isize))
                .flatten(),
        },
        Request::At { x, y } => {
            let (element, root) = uia::element_at(x, y)?;
            Reply::At {
                kind: uia::kind_name(element.control_type).to_string(),
                control: uia::is_control(element.control_type),
                name: element.name,
                root: root as i64,
            }
        }
        Request::Open { app, new } => {
            let settings = crate::apps::is_settings(&app);
            let page = settings.then(|| crate::apps::settings_page(&app)).flatten();
            let found = if settings {
                crate::apps::App::settings(page)
            } else {
                crate::apps::find(&app)?
                    .with_context(|| format!("there is no app called \"{app}\" in the VM"))?
            };
            let open = uia::open_windows(64);
            let had = crate::agent::open_window_of(&found.name, &open);
            // Already open: that window is brought forward, as on the host.
            if let Some(had) = had
                && !new
                && page.is_none()
            {
                let in_front = act::bring_to_front(had.hwnd);
                info!(
                    "\"{}\" is already open; brought to the front: {in_front}",
                    found.name
                );
                return Ok(Reply::Done { used: found.name });
            }
            let before: Vec<isize> = open.iter().map(|w| w.hwnd).collect();
            found.start()?;
            // The agent runs in the background, and Windows keeps an app it starts behind the
            // window in front: its new window is brought forward, as on the host.
            // An app with a single window shows what was asked for in the one it had: Settings
            // does with a page, others are given the time to open another first.
            let had = had.map(|w| w.hwnd);
            let only_had = page.is_some() && had.is_some();
            // After the answer: a request that was dropped keeps nobody waiting for this window.
            let (name, mine) = (
                found.name.clone(),
                OPENED.fetch_add(1, Ordering::SeqCst) + 1,
            );
            std::thread::Builder::new()
                .name("opened".into())
                .spawn(move || bring_opened(&name, &before, had, only_had, mine))
                .context("starting a thread for the app's window")?;
            Reply::Done { used: found.name }
        }
        Request::Keys { window, text } => {
            if uia::foreground_window().map(|w| w.hwnd).ok() != Some(window as isize) {
                bail!("bring the window to the front so I can type in it");
            }
            act::type_keys(&text)?;
            Reply::Done {
                used: "Keys".into(),
            }
        }
        Request::Scroll {
            window,
            control,
            down,
        } => {
            let hwnd = window as isize;
            let control = match control {
                Some((kind, name, rect)) => Some(act::find(
                    hwnd,
                    &UiElement {
                        id: 0,
                        name,
                        full_name: None,
                        kind: uia::kind_name(uia::control_type_id(&kind)),
                        rect,
                    },
                )?),
                None => None,
            };
            Reply::Done {
                used: act::scroll(hwnd, control.as_ref(), down)?.to_string(),
            }
        }
        Request::Drag { window, from, to } => {
            let hwnd = window as isize;
            if !act::bring_to_front(hwnd) {
                bail!("the window did not come to the front to drag in it");
            }
            // A window that just came up (an app being opened) may still be drawing over it.
            std::thread::sleep(SETTLE_FRONT);
            act::drag(hwnd, from.center(), to.center())?;
            Reply::Done {
                used: "Drag".into(),
            }
        }
        Request::Click { window, x, y } => {
            let hwnd = window as isize;
            if !act::bring_to_front(hwnd) {
                bail!("the window did not come to the front to click in it");
            }
            // A window that just came up (an app being opened) may still be drawing over it.
            std::thread::sleep(SETTLE_FRONT);
            act::click_at(hwnd, x, y)?;
            Reply::Done {
                used: "Click".into(),
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> Rect {
        Rect {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn a_vm_screen_is_fitted_and_centred_in_its_window() {
        // A 1920×1080 VM shown in a 1000×700 area: 1000×563, 68 px down from the area's top.
        let map = Mapping::fit(rect(0, 0, 1920, 1080), rect(100, 200, 1100, 900));
        assert_eq!(map.host, rect(100, 268, 1100, 831));
        assert_eq!(map.point_to_host(0, 0), (100, 268));
        assert_eq!(map.point_to_host(1920, 1080), (1100, 831));
        assert_eq!(map.to_host(rect(960, 540, 1056, 594)).left, 600);
        // And back, within a pixel.
        let (x, y) = map.point_to_guest(600, 550);
        let (hx, hy) = map.point_to_host(x, y);
        assert!((hx - 600).abs() <= 1 && (hy - 550).abs() <= 1);
    }

    #[test]
    fn the_same_size_maps_one_to_one() {
        let map = Mapping::fit(rect(0, 0, 1280, 800), rect(50, 80, 1330, 880));
        assert_eq!(map.to_host(rect(10, 20, 30, 40)), rect(60, 100, 80, 120));
        assert_eq!(map.point_to_guest(60, 100), (10, 20));
    }

    #[test]
    fn messages_keep_their_shape() {
        let request = Request::Use {
            window: 42,
            kind: "button".into(),
            name: "Seven".into(),
            rect: rect(1, 2, 3, 4),
            text: None,
        };
        let json = serde_json::to_string(&request).unwrap();
        assert!(json.starts_with(r#"{"ask":"use","window":42"#), "{json}");
        let back: Request = serde_json::from_str(&json).unwrap();
        assert!(matches!(back, Request::Use { window: 42, .. }));
        let reply: Reply = serde_json::from_str(r#"{"reply":"failed","why":"no"}"#).unwrap();
        assert!(matches!(reply, Reply::Failed { .. }));
    }

    #[test]
    fn an_element_of_an_older_agent_is_read() {
        let old = r#"{"id":1,"name":"Seven","kind":"button","rect":{"left":0,"top":0,"right":1,"bottom":1}}"#;
        let element: GuestElement = serde_json::from_str(old).unwrap();
        assert_eq!(element.full_name, None);
        // And what an older Wayfinder reads has nothing new in it, unless a name was cut.
        assert_eq!(serde_json::to_string(&element).unwrap(), old);
    }

    #[test]
    fn the_new_steps_keep_their_shape() {
        let shapes = [
            (
                Request::Open {
                    app: "Notepad".into(),
                    new: false,
                },
                r#"{"ask":"open","app":"Notepad"}"#,
            ),
            (
                Request::Open {
                    app: "Notepad".into(),
                    new: true,
                },
                r#"{"ask":"open","app":"Notepad","new":true}"#,
            ),
            (
                Request::Keys {
                    window: 7,
                    text: "12*8=".into(),
                },
                r#"{"ask":"keys","window":7,"text":"12*8="}"#,
            ),
            (
                Request::Scroll {
                    window: 7,
                    control: Some(("list".into(), "Files".into(), rect(0, 0, 10, 10))),
                    down: true,
                },
                r#"{"ask":"scroll","window":7,"control":["list","Files",{"left":0,"top":0,"right":10,"bottom":10}],"down":true}"#,
            ),
            (
                Request::Drag {
                    window: 7,
                    from: rect(0, 0, 10, 10),
                    to: rect(20, 20, 30, 30),
                },
                r#"{"ask":"drag","window":7,"from":{"left":0,"top":0,"right":10,"bottom":10},"to":{"left":20,"top":20,"right":30,"bottom":30}}"#,
            ),
            (
                Request::Click {
                    window: 7,
                    x: 5,
                    y: 6,
                },
                r#"{"ask":"click","window":7,"x":5,"y":6}"#,
            ),
        ];
        for (request, json) in shapes {
            assert_eq!(serde_json::to_string(&request).unwrap(), json);
            let back: Request = serde_json::from_str(json).unwrap();
            assert_eq!(serde_json::to_string(&back).unwrap(), json);
        }
    }

    /// By hand, with a window titled "Spot test" open (boxes that log the clicks they get), and
    /// Calculator closed: what the guest does for the new steps, on this PC.
    #[test]
    #[ignore = "opens Calculator and clicks: run by hand"]
    fn the_guest_opens_types_clicks_and_drags_live() {
        let Reply::Done { used } = handle(Request::Open {
            app: "Calculator".into(),
            new: false,
        })
        .unwrap() else {
            panic!("no done")
        };
        println!("opened {used}");
        let since = Instant::now();
        let calculator = loop {
            if let Ok(w) = uia::foreground_window()
                && w.title.contains("Calculator")
            {
                break w;
            }
            assert!(
                since.elapsed() < Duration::from_secs(15),
                "Calculator did not come up"
            );
            std::thread::sleep(Duration::from_millis(200));
        };
        std::thread::sleep(Duration::from_millis(800));
        handle(Request::Keys {
            window: calculator.hwnd as i64,
            text: "12*8=".into(),
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let shown = uia::snapshot(uia::window(calculator.hwnd).unwrap(), 80).unwrap();
        let display: Vec<&str> = shown
            .elements
            .iter()
            .map(|e| e.name.as_str())
            .filter(|n| n.contains("96"))
            .collect();
        println!("Calculator shows: {display:?}");
        assert!(!display.is_empty());
        let spot = uia::find_window("Spot test").unwrap();
        let r = spot.rect;
        // The boxes: Blue at (40..220, 80..180), Green at (270..450, 80..180), in the window.
        handle(Request::Click {
            window: spot.hwnd as i64,
            x: r.left + 130,
            y: r.top + 130,
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        handle(Request::Drag {
            window: spot.hwnd as i64,
            from: rect(r.left + 100, r.top + 100, r.left + 160, r.top + 160),
            to: rect(r.left + 330, r.top + 100, r.left + 390, r.top + 160),
        })
        .unwrap();
        handle(Request::Scroll {
            window: spot.hwnd as i64,
            control: None,
            down: true,
        })
        .unwrap();
    }

    #[test]
    fn the_guest_refuses_what_it_cannot_do() {
        let why = |request| format!("{:#}", handle(request).unwrap_err());
        assert!(
            why(Request::Open {
                app: "no app has this name zqx".into(),
                new: false,
            })
            .contains("no app called")
        );
        // Keys only go to the window in front, and no window has handle 1.
        assert!(
            why(Request::Keys {
                window: 1,
                text: "x".into()
            })
            .contains("front")
        );
    }

    #[test]
    fn opening_an_app_may_take_longer_than_a_question() {
        let open = Request::Open {
            app: "Notepad".into(),
            new: false,
        };
        // The Start menu's list, slow the first time, and then the wait for the window.
        assert!(open.time_to_answer() > ANSWER_TIMEOUT);
        assert!(crate::agent::NEW_WINDOW_WAIT > OPEN_WAIT);
        assert_eq!(Request::Front.time_to_answer(), ANSWER_TIMEOUT);
        // A message from a host that does not know `new`.
        let old: Request = serde_json::from_str(r#"{"ask":"open","app":"Notepad"}"#).unwrap();
        assert!(matches!(old, Request::Open { new: false, .. }));
    }

    #[test]
    fn a_socket_is_closed_only_once() {
        use windows::Win32::Networking::WinSock::{AF_INET, SO_TYPE, getsockopt};
        startup();
        let open = || {
            let s = unsafe { socket(i32::from(AF_INET.0), SOCK_STREAM, 0) }.unwrap();
            Socket::from_handle(s)
        };
        let works = |s: &Socket| {
            let (mut kind, mut len) = ([0u8; 4], 4);
            let kind = windows::core::PSTR(kind.as_mut_ptr());
            unsafe { getsockopt(s.handle(), SOL_SOCKET, SO_TYPE, kind, &mut len) == 0 }
        };
        let old = open();
        assert!(works(&old));
        old.close();
        assert!(!works(&old));
        // Windows gives the old one's number to one of these.
        let new: Vec<Socket> = (0..64).map(|_| open()).collect();
        old.close();
        drop(old);
        assert!(new.iter().all(works));
    }

    #[test]
    fn a_request_goes_to_the_agent_of_the_vm_in_front() {
        let id = |n: u128| GUID::from_u128(n);
        let title = "WORK2 on HOST - Virtual Machine Connection";
        let one = [(id(1), "WORK")];
        let two = [(id(1), "WORK"), (id(2), "WORK2")];
        // The VM's id settles it, whatever the titles say.
        assert_eq!(which_agent(Some(id(1)), title, &two, 1), Which::This(0));
        assert_eq!(which_agent(Some(id(1)), "Office", &one, 1), Which::This(0));
        // The VM in front has no agent: the other VM's does not answer for it.
        assert_eq!(which_agent(Some(id(2)), title, &one, 0), Which::Missing);
        assert_eq!(which_agent(None, title, &[], 0), Which::Missing);
        // Without the id, the computer's whole name in the title.
        assert_eq!(which_agent(None, title, &two, 1), Which::This(1));
        // One VM and one agent need no name in the title.
        assert_eq!(which_agent(None, "Office", &one, 0), Which::This(0));
        // Nothing tells which.
        assert_eq!(which_agent(None, title, &one, 1), Which::Unclear);
        assert_eq!(which_agent(None, "Office", &two, 0), Which::Unclear);
        let twins = [(id(1), "WORK2"), (id(2), "WORK2")];
        assert_eq!(which_agent(None, title, &twins, 1), Which::Unclear);
    }

    #[test]
    fn a_computers_name_counts_only_as_a_whole_word() {
        assert!(names_computer("work on HOST - Virtual Machine", "WORK"));
        assert!(!names_computer("WORK2 on HOST", "WORK"));
        assert!(!names_computer("WORK-2 on HOST", "WORK"));
        assert!(names_computer("The WORK-2 (test) on HOST", "WORK-2"));
        assert!(!names_computer("anything", ""));
    }

    #[test]
    fn the_vms_id_is_read_from_its_windows_command_line() {
        let id = GUID::from_u128(0x01234567_89ab_cdef_0123_456789abcdef);
        for line in [
            r#""C:\Windows\System32\vmconnect.exe" "HOST" "My -G VM" -G "01234567-89ab-cdef-0123-456789abcdef" -C "0""#,
            "vmconnect.exe HOST vm -g {01234567-89AB-CDEF-0123-456789ABCDEF}",
        ] {
            assert_eq!(vm_id(line), Some(id), "{line}");
        }
        for line in [
            "vmconnect.exe HOST WORK",
            "vmconnect.exe",
            "vmconnect.exe HOST WORK -G",
            "vmconnect.exe HOST WORK -G WORK",
        ] {
            assert_eq!(vm_id(line), None, "{line}");
        }
    }

    #[test]
    fn the_guests_log_never_holds_what_is_typed_or_a_name() {
        let secret = "see you at 8";
        let place = rect(0, 0, 10, 10);
        for (request, logged) in [
            (
                Request::Use {
                    window: 7,
                    kind: "edit".into(),
                    name: secret.into(),
                    rect: place,
                    text: Some(secret.into()),
                },
                "putting 12 characters into edit",
            ),
            (
                Request::Use {
                    window: 7,
                    kind: "listitem".into(),
                    name: secret.into(),
                    rect: place,
                    text: None,
                },
                "using a listitem",
            ),
            (
                Request::Keys {
                    window: 7,
                    text: secret.into(),
                },
                "typing 12 characters",
            ),
            (
                Request::Press {
                    window: 7,
                    key: "ctrl+s".into(),
                },
                "pressing ctrl+s",
            ),
            (
                Request::Press {
                    window: 7,
                    key: secret.into(),
                },
                "pressing a key (12 characters)",
            ),
            (
                Request::Open {
                    app: secret.into(),
                    new: false,
                },
                "opening an app (12 characters)",
            ),
        ] {
            assert_eq!(request.for_log(), logged);
        }
    }

    #[test]
    fn the_service_id_is_written_as_the_registry_wants_it() {
        assert_eq!(guid_text(&SERVICE), "137aa761-b6fc-45a7-94dc-631c8d7c486e");
    }

    #[test]
    fn a_refused_agent_is_in_the_log_once() {
        let hello = |protocol| {
            Ok(Reply::Hello {
                protocol,
                computer: "TEST".into(),
            })
        };
        assert_eq!(greeting(hello(PROTOCOL)), Ok("TEST".into()));
        let older = greeting(hello(PROTOCOL - 1)).unwrap_err();
        let newer = greeting(hello(PROTOCOL + 1)).unwrap_err();
        assert!(older.contains("install the same version"), "{older}");
        assert!(greeting(Ok(Reply::Where { rect: None })).is_err());
        assert!(greeting(Err(anyhow::anyhow!("the VM hung up"))).is_err());

        let (one, other) = (GUID::from_u128(1), GUID::from_u128(2));
        let mut refused = Refused::default();
        assert!(refused.is_news(one, &older));
        // It connects again every second.
        assert!((0..100).all(|_| !refused.is_news(one, &older)));
        assert!(refused.is_news(other, &older), "another VM");
        assert!(refused.is_news(one, &newer), "another version");
        assert!(!refused.is_news(one, &older));
        // The right one was installed there, and then the old one again.
        refused.forget(one);
        assert!(refused.is_news(one, &older));
        assert!(!refused.is_news(other, &older));
    }

    /// A guest and a host on this PC's own partition. Skipped where Hyper-V is off (CI runners).
    #[test]
    fn a_guest_answers_over_a_hyper_v_socket() {
        let Ok(listener) = Socket::listen(HV_GUID_LOOPBACK) else {
            eprintln!("no Hyper-V sockets here: skipped");
            return;
        };
        let guest = std::thread::spawn(|| {
            let mut socket = Socket::connect(HV_GUID_LOOPBACK).unwrap();
            socket
                .send(&Reply::Hello {
                    protocol: PROTOCOL,
                    computer: "TEST".into(),
                })
                .unwrap();
            let request: Request = socket.receive().unwrap();
            assert!(matches!(request, Request::Where { window: 7 }));
            socket
                .send(&Reply::Where {
                    rect: Some(rect(0, 0, 10, 10)),
                })
                .unwrap();
            // The browser in front there went to another page; then another window is in front.
            for hwnd in [7, 8] {
                let request: Request = socket.receive().unwrap();
                assert!(matches!(request, Request::Front));
                socket
                    .send(&Reply::Front {
                        window: GuestWindow {
                            hwnd,
                            title: "My Bank - Browser".into(),
                            process: "browser.exe".into(),
                            app: "browser.exe".into(),
                            rect: rect(0, 0, 20, 20),
                        },
                        screen: rect(0, 0, 100, 100),
                    })
                    .unwrap();
            }
            let request: Request = socket.receive().unwrap();
            assert!(matches!(request, Request::Where { window: 7 }));
            socket.send(&Reply::Where { rect: None }).unwrap();
        });
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_timeout(Duration::from_secs(5));
        assert!(matches!(
            socket.receive::<Reply>().unwrap(),
            Reply::Hello {
                protocol: PROTOCOL,
                ..
            }
        ));
        socket.send(&Request::Where { window: 7 }).unwrap();
        assert!(matches!(
            socket.receive::<Reply>().unwrap(),
            Reply::Where { rect: Some(_) }
        ));
        let vm = Vm {
            link: Arc::new(Link {
                computer: "TEST".into(),
                vm: GUID::zeroed(),
                socket: Mutex::new(socket),
                alive: AtomicBool::new(true),
            }),
            // Any window of this PC does: only its title and its place are read.
            host: unsafe { windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow() }.0 as isize,
            host_title: String::new(),
            host_process: String::new(),
            map: Mapping::fit(rect(0, 0, 100, 100), rect(0, 0, 100, 100)),
        };
        let before = seen(
            GuestWindow {
                hwnd: 7,
                title: "Weather - Browser".into(),
                process: "browser.exe".into(),
                app: "browser.exe".into(),
                rect: rect(0, 0, 10, 10),
            },
            vm.clone(),
        );
        let now = current(&before, &vm).unwrap();
        assert_eq!(now.title, "My Bank - Browser");
        assert!(current(&before, &vm).is_none(), "closed");
        guest.join().unwrap();
    }
}
