// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    // Put the icon and version info into Windows executables. Check the
    // *target* OS here. A `#[cfg(target_os)]` in a build script tests the host.
    // That breaks cross-compiling and leaves `winresource` unused on other hosts.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        const ICON: &str = "assets/icon.ico";
        println!("cargo:rerun-if-changed=build.rs");

        let mut res = winresource::WindowsResource::new();
        // The icon is optional. Without it, the executable gets the default icon.
        if std::path::Path::new(ICON).exists() {
            println!("cargo:rerun-if-changed={ICON}");
            res.set_icon(ICON);
        }
        res.set("ProductName", "Liftplan");
        res.set("FileDescription", "Weaving Draft Editor and Dobby Loom Controller");
        if let Err(e) = res.compile() {
            println!("cargo:warning=winresource error: {e}");
        }
    }
}
