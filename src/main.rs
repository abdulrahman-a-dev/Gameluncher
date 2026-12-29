#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod about;
mod app;
mod art;
mod backup;
mod data;
mod gfx;
mod library;
mod manage;
mod motion;
mod music;
mod net;
mod play;
mod playnite;
mod programs;
mod progress;
mod scan;
mod setup;
mod shell;
mod stats;
mod tools;
mod trailer;
mod update;
mod video;

fn main() {
    let arg = |s: &str| std::env::args().any(|a| a == s);
    let after = |s: &str| std::env::args().skip_while(|a| a != s).nth(1).and_then(|i| i.parse().ok());
    if let Some(id) = after("--after") { shell::wait_for(id) }
    if arg("--uninstall") { return setup::remove(arg("--quiet")) }
    if arg("--install") || setup::needed(app::files_here()) { return setup::install(arg("--quiet")) }
    // from the launcher itself, or from the taskbar's list of games
    if let Some(id) = after("--watch").or_else(|| after("--play")) { return play::watch(id, !arg("--alone")) }
    if arg("--backup") { return backup::quiet(None) }
    let sample = arg("--proof") || arg("--sample"); // made-up games, nothing is saved
    // and never the player's own folder or sign-ins. No other thread runs yet
    if sample && std::env::var_os("GAMELUNCHER_DATA").is_none() { unsafe { std::env::set_var("GAMELUNCHER_DATA", std::env::temp_dir().join("gameluncher-sample")) } }
    if !sample && !data::only_copy(app::come_forward, || app::leave()) { return }
    data::start_log();
    let settings = (!sample).then(|| data::load(&data::dir().join("settings.json")));
    if let Err(e) = app::run(settings) { data::log(&format!("could not start: {e}")); setup::tell(&format!("Gameluncher could not start: {e}")); std::process::exit(1) }
}
