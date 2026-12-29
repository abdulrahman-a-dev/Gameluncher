//! Backups of saves and the library, as the player sees them: a section of Settings, and a line for each game.
use super::{edit::later, launch::after, settings::{Line, button, choice, paste, switch}, *};
use crate::{backup, play, progress::Job, tools::{self, LUDUSAVI, RCLONE}};
use std::sync::{Arc, atomic::{AtomicBool, Ordering::Relaxed}};

#[derive(Default)]
pub struct Saves { /** one runs now */ busy: bool, /** Google is asking in the browser, and the switch that ends the waiting */ asking: Option<Arc<AtomicBool>>,
    /// Google ID and secret as they stand in their boxes, Google is asked about them, and why it did not work the last time.
    typed: (String, String), checking: bool, why: String,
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
        self.google_lines(&mut v);
        v
    }
    /// Two boxes and one button. Once Google knows the two, the boxes make room for a line that says so, and the browser asks for the rest.
    fn google_lines(&self, v: &mut Vec<Line>) {
        let s = &self.saves;
        let more = if RCLONE.here() { String::new() } else { format!(" Uses rclone, a free program from github.com/rclone ({} MB).", RCLONE.mb) };
        if backup::own().is_none() {
            v.push(paste("Google client ID", "Ends in .apps.googleusercontent.com", &s.typed.0, false, |a, t| a.saves.typed.0 = t));
            v.push(paste("Google client secret", "Starts with GOCSPX-", &s.typed.1, true, |a, t| a.saves.typed.1 = t));
            let note = if s.checking { "Asking Google about these two" } else if !s.why.is_empty() { &s.why } else { &format!("Paste both, then press Connect. Every backup is then copied to your Google Drive too.{more}") };
            v.push(button("Google Drive", note, if s.checking { "Checking" } else { "Connect" }, |a| a.connect()));
            v.push(button("How to get these two", "Free, about 10 minutes, step by step with pictures. Opens in your browser.", "Show me how", |_| shell::open(&root().join("docs/google-id.html"))));
            return;
        }
        v.push(choice("Google ID and secret", "\u{2713} They work. Kept by Windows.", ["Show me how", "Use others"], -1, |a, k| {
            if k == 0 { return shell::open(&root().join("docs/google-id.html")) }
            if let Some(s) = a.saves.asking.take() { s.store(true, Relaxed) }
            a.saves.why.clear();
            if let Err(e) = backup::forget_own().and_then(|_| if backup::signed_in() { backup::sign_out() } else { Ok(()) }) { a.say(&e) }
        }));
        if s.asking.is_some() { v.push(button("Google Drive", "Last step: choose your account in the browser and allow it. If Google shows an error there, press Stop waiting.", "Stop waiting", |a| if let Some(s) = &a.saves.asking { s.store(true, Relaxed) })) }
        else if backup::signed_in() {
            v.push(choice("Google Drive", "\u{2713} Connected. Every backup is copied there too, into the folder Gameluncher. Nothing there is ever deleted by the launcher.", ["Get backups from there", "Sign out"], -1, |a, k| if k == 0 { a.fetch_backups() } else { match backup::sign_out() { Ok(()) => a.say("Signed out. Your files stay in Google Drive"), Err(e) => a.say(&e) } }));
        } else {
            let note = if s.why.is_empty() { format!("Sign in on Google's own page, in your browser. The launcher can only see files it put there itself.{more}") } else { s.why.clone() };
            v.push(button("Google Drive", &note, "Sign in", |a| a.with_tool(&RCLONE, |a| a.sign_in())));
        }
    }
    /// Asks Google whether the two belong together, keeps them, and goes on in the browser.
    fn connect(&mut self) {
        if self.saves.checking { return }
        let (id, secret) = (self.saves.typed.0.trim().to_string(), self.saves.typed.1.trim().to_string());
        if id.is_empty() || secret.is_empty() { self.saves.why = format!("Paste the client {} too", if id.is_empty() { "ID" } else { "secret" }); return }
        self.saves.checking = true;
        std::thread::spawn(move || {
            let r = backup::check_own(&id, &secret).and_then(|_| backup::keep_own(&id, &secret));
            later(move |a| {
                a.saves.checking = false;
                match r {
                    Ok(()) => { (a.saves.typed, a.saves.why) = Default::default(); a.say("The Google ID and secret work"); a.with_tool(&RCLONE, |a| a.sign_in()) }
                    Err(e) => { data::log(&format!("Google ID: {e}")); a.saves.why = e }
                }
                a.dress_settings();
            });
        });
    }
    /// The small cloud at the top right: 1 going up, 2 it is in Google Drive, 3 it did not get there.
    pub fn cloud_is(&mut self, state: i32) {
        self.cloud = state;
        self.cloud_round += 1;
        self.set("cloud", num(state as f32));
        if state > 1 { let round = self.cloud_round; after(if state == 2 { 6000 } else { 12000 }, move |a| if a.cloud_round == round { a.cloud_is(0) }) }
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
        let goes_up = backup::signed_in();
        if goes_up { self.cloud_is(1) }
        std::thread::spawn(move || {
            let r = backup::run(only, &Job::new("Backup"));
            later(move |a| {
                a.saves.busy = false;
                if goes_up { a.cloud_is(if r.as_ref().is_ok_and(|l| l.cloud) { 2 } else { 3 }) }
                match r { Ok(l) => if loud { a.say(if l.cloud { "Backed up, also in Google Drive" } else { "Backed up" }) }, Err(e) => { data::log(&format!("backup: {e}")); a.say(&format!("The backup did not work: {e}")) } }
                a.saves.of = 0;
                a.look_for_saves();
                a.dress_settings();
            });
        });
    }
    fn sign_in(&mut self) {
        if self.saves.asking.is_some() { return }
        self.saves.why.clear();
        let stop = Arc::new(AtomicBool::new(false));
        self.saves.asking = Some(stop.clone());
        self.dress_settings();
        std::thread::spawn(move || {
            // what is there already comes first, or a new PC would hide the backups of the old one
            // "Connected" is only said once Google Drive itself has answered
            let r = backup::sign_in(&stop).and_then(|_| backup::fetch(&Job::new("Google Drive")).inspect_err(|_| { let _ = backup::sign_out(); }));
            later(move |a| {
                // other values are being put in by now
                if !a.saves.asking.as_ref().is_some_and(|s| Arc::ptr_eq(s, &stop)) { return }
                a.saves.asking = None;
                match r { Ok(()) => { a.say("Google Drive is connected"); a.back_up_saves(None, true) } Err(e) => { data::log(&format!("Google Drive: {e}")); a.saves.why = e } }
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
