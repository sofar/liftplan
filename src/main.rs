// SPDX-License-Identifier: GPL-3.0-or-later
// On Windows, build release copies as a GUI program. Then starting Liftplan
// doesn't open a console window next to it. Debug builds keep the console, so
// log output stays easy to see.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod app;
mod loom;
mod model;
mod ui;
mod wif_io;

/// Window icon. Run `assets/make-icons.py` to make it again.
const ICON_PNG: &[u8] = include_bytes!("../assets/icon-256.png");

const USAGE: &str = "\
Usage: liftplan [FILE]

Open FILE, a WIF weaving draft. Without FILE, Liftplan opens the file you
used last.

Options:
  -h, --help     Show this help and exit.
  -V, --version  Show the version and exit.";

/// Read the command line. Returns the file to open, if one was named.
/// Prints help or the version and exits when asked.
fn parse_args() -> Option<std::path::PathBuf> {
    let mut file = None;
    let mut only_files = false;
    for arg in std::env::args_os().skip(1) {
        match arg.to_str() {
            Some("-h" | "--help") if !only_files => {
                println!("{USAGE}");
                std::process::exit(0);
            }
            Some("-V" | "--version") if !only_files => {
                println!("liftplan {}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            // Everything after "--" is a file name, even if it starts with "-".
            Some("--") if !only_files => only_files = true,
            Some(s) if s.starts_with('-') && !only_files => {
                eprintln!("liftplan: unknown option {s}\n\n{USAGE}");
                std::process::exit(2);
            }
            // Make the path absolute, so "last file" still works when the next
            // run starts in another folder. A missing file keeps its name, and
            // opening it shows the error.
            _ if file.is_none() => file = Some(std::fs::canonicalize(&arg).unwrap_or(arg.into())),
            _ => {
                eprintln!("liftplan: give at most one file\n\n{USAGE}");
                std::process::exit(2);
            }
        }
    }
    file
}

/// A Windows GUI program has no console of its own. When Liftplan is started
/// from a Command Prompt or PowerShell, use that window, so `--help`,
/// `--version` and log output still show up there. When started from the
/// Start menu or a file, there is no such window and this does nothing.
#[cfg(windows)]
fn attach_parent_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    // ATTACH_PARENT_PROCESS in the Windows API.
    const PARENT_PROCESS: u32 = u32::MAX;
    // SAFETY: AttachConsole takes a plain number and changes no Rust state.
    // It fails harmlessly when there is no parent console.
    unsafe {
        AttachConsole(PARENT_PROCESS);
    }
}

fn main() -> eframe::Result<()> {
    #[cfg(windows)]
    attach_parent_console();
    env_logger::init();
    let file = parse_args();

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1200.0, 800.0])
        .with_title("Liftplan")
        // This matches dist/liftplan.desktop. Wayland compositors need it to find
        // the icon.
        .with_app_id("liftplan");
    match eframe::icon_data::from_png_bytes(ICON_PNG) {
        Ok(icon) => viewport = viewport.with_icon(icon),
        Err(e) => log::warn!("window icon: {e}"),
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "Liftplan",
        options,
        Box::new(|cc| Ok(Box::new(app::LiftplanApp::new(cc, file)))),
    )
}
