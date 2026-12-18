//! `compacth5pw` — always starts the GUI. On Windows it is a GUI-subsystem executable, so
//! double-clicking it (or a `.h5p` file associated with it) opens no console window.
//!
//! Arguments: an optional file to pre-select. `--gui` is accepted and ignored, so file
//! associations can use the same command line for both executables.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;

fn main() {
    let file = std::env::args_os()
        .skip(1)
        .find(|arg| arg != "--gui")
        .map(PathBuf::from);
    std::process::exit(compacth5p::gui::run(file));
}
