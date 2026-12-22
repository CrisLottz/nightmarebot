//! Puts the icon and the version details into the programs, so Explorer, the desktop, the
//! taskbar and Task Manager show Wayfinder's logo and name.
//!
//! `assets/wayfinder.ico` is the mark of `docs/brand/` on a dark tile with rounded corners: the
//! solid mark up to 32 px, where stripes turn grey, and the striped one from 40 to 256 px.

fn main() {
    println!("cargo:rerun-if-changed=assets/wayfinder.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    // Icon id 1: the program's icon, which `settings_window` loads for its own window too.
    resource.set_icon("assets/wayfinder.ico");
    // Task Manager shows the description, which the crate leaves empty.
    resource.set("FileDescription", "Wayfinder");
    resource.set("ProductName", "Wayfinder");
    if let Err(e) = resource.compile() {
        panic!(
            "could not put the icon into the programs (is the Windows SDK's rc.exe installed?): {e}"
        );
    }
}
