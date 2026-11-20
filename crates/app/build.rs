//! Gives the Windows program its icon and name in Explorer and the taskbar.

fn main() {
    println!("cargo:rerun-if-changed=assets/logo.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/logo.ico");
    res.set("FileDescription", "Video Editor");
    res.set("ProductName", "Video Editor");
    if let Err(e) = res.compile() {
        // Without a resource compiler the program only lacks its icon.
        println!("cargo:warning=could not add the Windows icon: {e}");
    }
}
