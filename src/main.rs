#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
mod audio;
mod logic;
#[cfg(windows)]
mod record;
#[cfg(windows)]
mod replay;
#[cfg(windows)]
mod screenshot;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod video;
#[cfg(windows)]
fn main() {
    unsafe { ui::run() }
}
#[cfg(not(windows))]
fn main() {
    println!("Windows 11 required")
}
