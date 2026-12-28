//! Backups of saves and the library, as the player sees them: a section of Settings, and a line for each game.
use super::{edit::later, settings::{Line, button, choice, switch, text}, *};
use crate::{backup, play, progress::Job, tools::{self, LUDUSAVI, RCLONE}};
use std::sync::{Arc, atomic::{AtomicBool, Ordering::Relaxed}};

#[derive(Default)]
pub struct Saves { /** one runs now */ busy: bool, /** Google is asking in the browser, and the switch that ends the waiting */ asking: Option<Arc<AtomicBool>>,
    /// The backups of the game that is edited: None while they are looked for.
    of: u32, list: Option<Result<Vec<(String, i64)>, String>> }

/// Set when the launcher ends for something else than the player closing it: a new version, or a game that starts.
pub static NO_BACKUP: AtomicBool = AtomicBool::new(false);

/// "today at 14:03", "28 December at 14:03"
fn moment(t: i64) -> String {
    let (d, clock) = (data::day(t), data::clock(t));
    match data::day(data::now()) - d { 0 => format!("today at {clock}"), 1 => format!("yesterday at {clock}"), _ => format!("{} at {clock}", crate::stats::long_date(d)) }
}

impl App {
    pub fn backup_lines(&self) -> Vec<Line> {
        let mut v = vec![];
        if !LUDUSAVI.here() {
            return vec![button("Backups of your saves", &format!("Ludusavi finds the saves of most games. It is a free program from github.com/mtkennerly ({} MB). The launcher then backs up after every game and when it closes.", LUDUSAVI.mb), if self.saves.busy { "Downloading" } else { "Download and turn on" }, |a| a.with_tool(&LUDUSAVI, |a| { a.s.backup = true; a.save(); a.back_up_saves(None, true) }))];
        }
        let l = backup::last();
        let how = if self.saves.busy { "Working on it".into() } else if l.at == 0 { "There is none yet".into() } else if !l.problem.is_empty() { format!("The last one, {}, did not work: {}", moment(l.at), l.problem) }
            else { format!("Last one {}{}{}", moment(l.at), if l.games > 0 { format!(", saves of {} games", l.games) } else { String::new() }, if l.cloud { ", also in Google Drive" } else { "" }) };
        v.push(switch("Back up by itself", "Saves and library, after every game and when the launcher closes", self.s.backup, |a, on| a.s.backup = on));
        v.push(button("Back up now", &how, if self.saves.busy { "Working" } else { "Back up" }, |a| a.back_up_saves(None, true)));
        v.push(choice("Kept in", &backup::folder(&self.s).display().to_string(), if self.s.backup_to.is_some() { vec!["Open", "Another folder", "The usual folder"] } else { vec!["Open", "Another folder"] }, -1, |a, k| match k {
            0 => { let d = backup::folder(&a.s); let _ = std::fs::create_dir_all(&d); shell::open(&d) }
            1 => a.choose_path(true, |a, p| { a.s.backup_to = Some(p.join("Gameluncher backups")); a.save(); a.dress_settings() }),
            _ => a.s.backup_to = None,
        }).wide());
        if self.saves.asking.is_some() { v.push(button("Google Drive", "Your browser is open. Choose your account there and allow it.", "Stop waiting", |a| if let Some(s) = a.saves.asking.take() { s.store(true, Relaxed) })) }
        else if backup::signed_in() {
            v.push(choice("Google Drive", "Every backup is copied there too, into the folder Gameluncher. Nothing there is ever deleted by the launcher.", ["Get backups from there", "Sign out"], -1, |a, k| if k == 0 { a.fetch_backups() } else { match backup::sign_out() { Ok(()) => a.say("Signed out. Your files stay in Google Drive"), Err(e) => a.say(&e) } }));
        } else {
            let more = if RCLONE.here() { String::new() } else { format!(" Uses rclone, a free program from github.com/rclone ({} MB).", RCLONE.mb) };
            v.push(button("Google Drive", &format!("Sign in on Google's own page, in your browser. The launcher can only see files it put there itself.{more}"), "Sign in", |a| a.with_tool(&RCLONE, |a| a.sign_in())));
        }
        if data::secret(backup::OWN).is_some() { v.push(button("Your own Google ID", "Used for signing in", "Remove", |a| { let _ = data::set_secret(backup::OWN, ""); let _ = backup::sign_out(); a.say("Removed. Sign in again") })) }
        else { v.push(text("Your own Google ID", "Not needed. Only if Google Drive becomes slow, which rclone expects from April 2027: client ID and secret with a space between them.", "", |a, t| {
            if t.trim().is_empty() { return }
            if t.trim().split_whitespace().count() != 2 { return a.say("Client ID, a space, then the secret") }
            match data::set_secret(backup::OWN, t.trim()) { Ok(()) => { let _ = backup::sign_out(); a.say("Kept by Windows. Now sign in again") } Err(e) => a.say(&e) }
        })) }
        v
    }
    /// Downloads a tool if it is not here yet, after the click that asked for it, and goes on.
    pub fn with_tool(&mut self, t: &'static tools::Tool, then: fn(&mut App)) {
        if t.here() { return then(self) }
        if self.saves.busy { return }
        self.saves.busy = true;
        std::thread::spawn(move || { let r = t.get(); later(move |a| { a.saves.busy = false; match r { Ok(()) => then(a), Err(e) => a.say(&e) } a.dress_settings(); a.dress_edit() }) });
    }
    /// `loud`: the player asked for it.
    pub fn back_up_saves(&mut self, only: Option<u32>, loud: bool) {
        if !self.keep || !LUDUSAVI.here() || self.saves.busy { return }
        self.save();
        self.saves.busy = true;
        std::thread::spawn(move || {
            let r = backup::run(only, &Job::new("Backup"));
            later(move |a| {
                a.saves.busy = false;
                match r { Ok(l) => if loud { a.say(if l.cloud { "Backed up, also in Google Drive" } else { "Backed up" }) }, Err(e) => { data::log(&format!("backup: {e}")); a.say(&format!("The backup did not work: {e}")) } }
                a.saves.of = 0;
                a.look_for_saves();
                a.dress_settings();
            });
        });
    }
    fn sign_in(&mut self) {
        let stop = Arc::new(AtomicBool::new(false));
        self.saves.asking = Some(stop.clone());
        self.dress_settings();
        std::thread::spawn(move || {
            // what is there already comes first, or a new PC would hide the backups of the old one
            let r = backup::sign_in(&stop).and_then(|_| backup::fetch(&Job::new("Google Drive")));
            later(move |a| {
                a.saves.asking = None;
                match r { Ok(()) => { a.say("Signed in to Google Drive"); a.back_up_saves(None, true) } Err(e) => { data::log(&format!("Google Drive: {e}")); a.say(&e) } }
                a.dress_settings();
            });
        });
    }
    fn fetch_backups(&mut self) {
        if self.saves.busy { return }
        self.saves.busy = true;
        std::thread::spawn(|| { let r = backup::fetch(&Job::new("Google Drive")); later(move |a| {
            a.saves.busy = false;
            a.say(&match r { Ok(()) => "The backups are here. Edit on a game puts its saves back, App > Restore the library".into(), Err(e) => e });
            a.dress_settings();
        }) });
    }

    // ---- one game
    pub fn forget_saves(&mut self) { self.saves.of = 0 }
    pub fn look_for_saves(&mut self) {
        let id = self.edit.id;
        if !self.keep || !LUDUSAVI.here() || self.popup != "edit" || self.edit.tab != edit::GAME || self.saves.of == id { return }
        (self.saves.of, self.saves.list) = (id, None);
        std::thread::spawn(move || { let r = backup::list(id); later(move |a| if a.saves.of == id { a.saves.list = Some(r); if a.popup == "edit" && a.edit.tab == edit::GAME { a.dress_settings() } }) });
    }
    pub fn save_lines(&self) -> Vec<Line> {
        if !LUDUSAVI.here() { return vec![button("Saves", "Turn on backups in Settings, and they can be put back here", "Open Settings", |a| { let (w, h) = a.size(); a.open_popup("settings", [w / 2., h / 2.]); a.settings_named("Backup") })] }
        let id = self.edit.id;
        let now = button("Saves", match &self.saves.list { None => "Looking for backups", Some(Err(e)) => e, Some(Ok(l)) if l.is_empty() => "No backup yet", _ => "Kept with your backups" }, if self.saves.busy { "Working" } else { "Back up now" }, move |a| a.back_up_saves(Some(id), true));
        let mut v = vec![now];
        if let Some(Ok(l)) = &self.saves.list && !l.is_empty() {
            let l = l.clone();
            v.push(choice("Put saves back", "Takes the place of the saves there are now. Those are kept in the folder before-restore.", l.iter().map(|b| { let m = moment(b.1); m[..1].to_uppercase() + &m[1..] }).collect::<Vec<_>>(), -1, move |a, k| a.restore_saves(id, l[k].0.clone())).wide().always_risky());
        }
        v
    }
    fn restore_saves(&mut self, id: u32, which: String) {
        if self.saves.busy { return }
        if play::sessions().1.contains(&id) { return self.say("Close the game first") }
        self.saves.busy = true;
        std::thread::spawn(move || {
            let r = { let _job = Job::new("Putting saves back"); backup::restore(id, &which) };
            later(move |a| { a.saves.busy = false; a.say(&match r { Ok(()) => "The saves are back".into(), Err(e) => { data::log(&format!("restore: {e}")); format!("Nothing was put back: {e}") } }); a.dress_settings() });
        });
    }
}
