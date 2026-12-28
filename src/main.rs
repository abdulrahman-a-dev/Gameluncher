#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod about;
mod app;
mod art;
mod data;
mod gfx;
mod library;
mod motion;
mod music;
mod net;
mod play;
mod playnite;
mod programs;
mod scan;
mod trailer;
mod video;

fn main() {
    let arg = |s: &str| std::env::args().any(|a| a == s);
    if let Some(id) = std::env::args().skip_while(|a| a != "--watch").nth(1).and_then(|i| i.parse().ok()) { return play::watch(id, !arg("--alone")) }
    let sample = arg("--proof") || arg("--sample"); // made-up games, nothing is saved
    if !sample && !data::only_copy(app::come_forward) { return }
    data::start_log();
    let settings = (!sample).then(|| data::load(&data::dir().join("settings.json")));
    if let Err(e) = app::run(settings) { data::log(&format!("could not start: {e}")); std::process::exit(1) }
}
