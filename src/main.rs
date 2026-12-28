#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod gfx;
mod motion;
mod proof;
mod video;

fn main() {
    if std::env::args().any(|a| a == "--watch") {
        // stand-in for the watcher that stays while a game runs: no window, no graphics
        std::thread::sleep(std::time::Duration::from_secs(8));
        println!("{:.1} MB", proof::memory());
        return;
    }
    if let Err(e) = proof::run() { eprintln!("{e}"); std::process::exit(1) }
}
