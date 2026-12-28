#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod about;
mod app;
mod art;
mod data;
mod gfx;
mod library;
mod motion;
mod net;
mod programs;
mod scan;
mod video;

fn main() {
    let arg = |s: &str| std::env::args().any(|a| a == s);
    if arg("--watch") {
        // stand-in for the watcher that stays while a game runs: no window, no graphics
        std::thread::sleep(std::time::Duration::from_secs(8));
        println!("{:.1} MB", app::memory());
        return;
    }
    let sample = arg("--proof") || arg("--sample"); // made-up games, nothing is saved
    if !sample && !data::only_copy(app::come_forward) { return }
    data::start_log();
    let settings = (!sample).then(|| data::load(&data::dir().join("settings.json")));
    if let Err(e) = app::run(settings) { data::log(&format!("could not start: {e}")); std::process::exit(1) }
}
