//! Backups of saves and the library, as the player sees them: a section of Settings, and a tab of Edit for each game.
use super::{edit::later, launch::after, settings::{Got, Line, button, choice, field, head, info, paste, switch}, *};
use crate::{backup, library::Backup, play, progress::Job, tools::{self, LUDUSAVI, RCLONE}};
use std::{collections::HashSet, sync::{Arc, atomic::{AtomicBool, Ordering::{Relaxed, SeqCst}}}};

#[derive(Default)]
pub struct Saves { /** one runs now */ busy: bool, /** Google is asking in the browser, and the switch that ends the waiting */ asking: Option<Arc<AtomicBool>>,
    /// Google ID and secret as they stand in their boxes, Google is asked about them, and why it did not work the last time.
    typed: (String, String), checking: bool, why: String,
    /// Google Drive is asked for newer saves right now, when it last answered, and the conflicts the player was told about.
    syncing: bool, synced: i64, told: HashSet<(u32, i64)>, /** Play was pressed meanwhile, and since when it waits */ waits: Option<Instant>,
    /// How the last backup went, and what is known about each game. The one running now: of one game, or of all.
    last: backup::Last, now: Option<Option<u32>>,
    /// The backups of the game that is edited: None while they are looked for.
    of: u32, list: Option<Result<Vec<backup::Copy>, String>>,
    /// Copies of the library that other PCs sent were fetched in this run.
    libraries: bool,
    /// The name typed for a save to keep.
    slot: String,
    /// A save folder as it was pasted, and the game a folder is being picked for.
    folder_typed: String, folder_for: u32 }

/// Set when the launcher ends for something else than the player closing it: a new version, or a game that starts.
pub static NO_BACKUP: AtomicBool = AtomicBool::new(false);
/// How often Google Drive is asked whether another PC has played.
const EVERY: u64 = 300_000;

/// "today at 14:03", "28 December at 14:03"
fn moment(t: i64) -> String {
    let (d, clock) = (data::day(t), data::clock(t));
    match data::day(data::now()) - d { 0 => format!("today at {clock}"), 1 => format!("yesterday at {clock}"), _ => format!("{} at {clock}", crate::stats::long_date(d)) }
}
/// The same at the start of a line.
fn moment_first(t: i64) -> String { let m = moment(t); m[..1].to_uppercase() + &m[1..] }

impl App {
    pub fn backup_lines(&self) -> Vec<Line> {
        let mut v = vec![head("Saves")];
        if LUDUSAVI.here() {
            let l = &self.saves.last;
            let how = if l.at == 0 { String::new() } else if !l.problem.is_empty() { format!("Did not work {}: {}", moment(l.at), l.problem) } else { format!("Last {}", moment(l.at)) };
            v.push(switch("Back up when a game closes", "", self.s.backup, |a, on| a.s.backup = on));
            v.push(button("All games", &how, if self.saves.busy { "Working" } else { "Back up now" }, |a| a.back_up_saves(None, true)));
            let mut at = vec!["Open", "Change"];
            if self.s.backup_to.is_some() { at.push("Usual folder") }
            v.push(choice("Folder", &backup::folder(&self.s).display().to_string(), at, -1, |a, k| match k {
                0 => { let d = backup::folder(&a.s); let _ = std::fs::create_dir_all(&d); shell::open(&d) }
                1 => a.choose_path(true, |a, p| { a.s.backup_to = Some(p.join("Gameluncher backups")); a.save(); a.dress_settings() }),
                _ => a.s.backup_to = None,
            }));
            v.push(head("Google Drive"));
            self.google_lines(&mut v);
            self.backup_list(&mut v);
        } else {
            v.push(button("Backups are off", &format!("Downloads Ludusavi, {} MB", LUDUSAVI.mb), if self.saves.busy { "Downloading" } else { "Turn on" }, |a| a.with_tool(&LUDUSAVI, |a| { a.s.backup = true; a.save(); a.back_up_saves(None, true) })));
        }
        v.push(head("Library and settings"));
        let copies = backup::libraries(&backup::folder(&self.s));
        if !copies.is_empty() {
            // "Gameluncher 2026-12-29 LAPTOP.zip"
            let me = std::env::var("COMPUTERNAME").unwrap_or_default();
            let words: Vec<String> = copies.iter().map(|p| {
                let t = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let (day, pc) = t.trim_start_matches("Gameluncher ").split_once(' ').map_or((t.trim_start_matches("Gameluncher ").to_string(), String::new()), |x| (x.0.into(), x.1.into()));
                let day = data::time(&format!("{day}T12:00:00Z")).map_or(day, |t| crate::stats::long_date(data::day(t)));
                if pc.is_empty() || pc == me { day } else { format!("{day}, {pc}") }
            }).collect();
            v.push(choice("Go back to", "", words, -1, move |a, k| a.restore(copies[k].clone())).wide().always_risky());
        }
        v.push(choice("In one file, with pictures and music", "", ["Save", "Restore"], -1, |a, k| if k == 0 { a.choose_path(true, |a, p| a.back_up(p)) } else { a.choose_path(false, |a, p| a.restore(p)) }));
        v
    }
    /// A new PC finds the library of the old one in Google Drive.
    pub fn look_for_libraries(&mut self) {
        if !self.keep || self.saves.libraries || !RCLONE.here() || !backup::signed_in() { return }
        self.saves.libraries = true;
        std::thread::spawn(|| { let r = backup::fetch_libraries(); later(move |a| match r { Ok(()) => a.dress_settings(), Err(e) => { a.saves.libraries = false; data::log(&format!("libraries in Google Drive: {e}")) } }) });
    }
    /// Two boxes and one button. Once Google knows the two, the boxes make room for a line that says so, and the browser asks for the rest.
    fn google_lines(&self, v: &mut Vec<Line>) {
        let s = &self.saves;
        if backup::own().is_none() {
            v.push(paste("Google client ID", "", &s.typed.0, false, |a, t| a.saves.typed.0 = t));
            v.push(paste("Google client secret", "", &s.typed.1, true, |a, t| a.saves.typed.1 = t));
            v.push(choice("Google Drive", &s.why, [if s.checking { "Checking" } else { "Connect" }, "Show me how"], -1, |a, k| if k == 0 { a.connect() } else { shell::open(&root().join("docs/google-id.html")) }));
            return;
        }
        if s.asking.is_some() { v.push(button("Account", "Waiting for your browser", "Stop", |a| if let Some(s) = &a.saves.asking { s.store(true, Relaxed) })) }
        else if backup::signed_in() {
            let note = if !s.why.is_empty() { s.why.clone() } else if s.synced > 0 { format!("Connected, checked {}", moment(s.synced)) } else { "Connected".into() };
            v.push(choice("Account", &note, [if s.syncing { "Checking" } else { "Check now" }, "Sign out"], -1, |a, k| if k == 0 { a.sync_saves(true) } else { match backup::sign_out() { Ok(()) => { a.saves.why.clear(); a.dress_kept(); a.say("Signed out. Your files stay in Google Drive") } Err(e) => a.say(&e) } }));
        } else {
            v.push(button("Account", &s.why, "Sign in", |a| a.with_tool(&RCLONE, |a| a.sign_in())));
        }
        if backup::built_in().is_none() { v.push(choice("Google ID and secret", "", ["Show me how", "Use others"], -1, |a, k| {
            if k == 0 { return shell::open(&root().join("docs/google-id.html")) }
            if let Some(s) = a.saves.asking.take() { s.store(true, Relaxed) }
            a.saves.why.clear();
            if let Err(e) = backup::forget_own().and_then(|_| if backup::signed_in() { backup::sign_out() } else { Ok(()) }) { a.say(&e) }
        })) }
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
        if only.and_then(|id| self.at(id)).is_some_and(|i| self.lib.games[i].backup == Backup::Never) { return }
        self.save();
        self.saves.busy = true;
        self.saves.now = Some(only);
        let goes_up = backup::signed_in() && only.is_none_or(|id| self.at(id).is_some_and(|i| self.lib.games[i].backup == Backup::Online));
        self.dress_kept();
        if goes_up { self.cloud_is(1) }
        std::thread::spawn(move || {
            let r = backup::run(only.as_ref().map(std::slice::from_ref), &Job::new("Backup"));
            later(move |a| {
                (a.saves.busy, a.saves.now) = (false, None);
                a.dress_kept();
                if goes_up { a.cloud_is(if r.as_ref().is_ok_and(|l| l.cloud) { 2 } else { 3 }) }
                match r {
                    Ok(l) => { if loud && !goes_up { a.say("Backed up") } a.met(&l) }
                    Err(e) => { data::log(&format!("backup: {e}")); a.say(&format!("The backup did not work: {e}")) }
                }
                a.saves.of = 0;
                a.look_for_saves();
                a.dress_settings();
            });
        });
    }

    // ---- the same saves on every PC
    /// Asks Google Drive whether another PC has played: at the start, every few minutes, and when the player wants it. Never while a game runs.
    pub fn sync_saves(&mut self, loud: bool) {
        if !self.keep || self.saves.syncing || !LUDUSAVI.here() || !RCLONE.here() || !backup::signed_in() || !loud && !self.s.backup { return }
        self.save();
        self.saves.syncing = true;
        std::thread::spawn(move || {
            let r = backup::sync();
            later(move |a| {
                a.saves.syncing = false;
                match r {
                    Ok(l) => {
                        a.saves.why.clear();
                        a.saves.synced = data::now();
                        if let Some(l) = l { a.dress_kept(); a.met(&l); a.saves.of = 0; a.look_for_saves() } else if loud { a.say("Every save is up to date") }
                    }
                    Err(e) => {
                        data::log(&format!("looking in Google Drive: {e}"));
                        // without internet there is nothing to say, but a sign-in that ended does not come back by itself
                        if loud || e.contains("sign in again") && a.saves.why != e { a.say(&e) }
                        a.saves.why = e;
                    }
                }
                a.dress_settings();
            });
        });
    }
    pub fn sync_on(&mut self) { self.sync_saves(false); after(EVERY, |a| a.sync_on()) }
    /// What came from Google Drive, and what the player has to decide.
    fn met(&mut self, l: &backup::Last) {
        for id in &l.adopted { if let Some(i) = self.at(*id) { self.lib.games[i].backup = Backup::Online } }
        if !l.adopted.is_empty() { self.save(); self.dress_kept() }
        let name = |id: &u32| self.at(*id).map(|i| self.lib.games[i].name.clone());
        let asked = l.each.iter().filter(|(id, k)| !k.asked.is_empty() && !self.saves.told.contains(&(**id, k.asked_at()))).find_map(|(id, k)| Some((*id, k.asked_at(), name(id)?)));
        let took: Vec<String> = l.took.iter().filter_map(name).collect();
        if let Some((id, at, name)) = asked { self.saves.told.insert((id, at)); self.tell(&format!("{name} has two different saves. Choose one"), &format!("saves-{id}")) }
        else if !took.is_empty() { self.say(&format!("Newest save from Google Drive: {}", took.join(", "))) }
    }
    /// Play was pressed while a newer save may be on its way. True: it starts by itself in a moment.
    pub fn wait_for_save(&mut self, id: u32) -> bool {
        let online = self.at(id).is_some_and(|i| self.lib.games[i].backup == Backup::Online);
        let from = *self.saves.waits.get_or_insert_with(Instant::now);
        // no internet is no reason to wait long, a save that is being put in place is
        if !backup::PUTTING.load(SeqCst) && !(online && self.saves.syncing && from.elapsed().as_secs() < 15) { self.saves.waits = None; return false }
        if from.elapsed().as_millis() < 100 { self.say("Getting the newest save") }
        after(200, move |a| if a.lib.games.get(a.sel).is_some_and(|g| g.id == id) { a.play() } else { a.saves.waits = None });
        true
    }
    /// Two different saves of a game: which one goes on.
    fn two_line(&self, g: &library::Game, label: &str) -> Option<Line> {
        let k = self.saves.last.each.get(&g.id).filter(|k| !k.asked.is_empty())?;
        let id = g.id;
        Some(choice(label, "", [format!("This PC, {}", moment(k.at)), format!("Google Drive, {}", moment(k.asked_at()))], -1, move |a, n| a.pick_save(id, n == 0)).wide().always_risky())
    }
    fn pick_save(&mut self, id: u32, mine: bool) {
        if self.saves.busy { return self.say("Wait until the backup is done") }
        self.save();
        self.saves.busy = true;
        std::thread::spawn(move || {
            let r = backup::choose(id, mine, &Job::new("Google Drive"));
            later(move |a| {
                a.saves.busy = false;
                match r { Ok(()) => a.say("Done"), Err(e) => { data::log(&format!("choosing a save: {e}")); a.say(&format!("Nothing was changed: {e}")) } }
                a.saves.of = 0;
                a.look_for_saves();
                a.dress_kept();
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
            // "Connected" is only said once Google Drive itself has answered
            let r = backup::sign_in(&stop).and_then(|_| backup::reach().inspect_err(|_| { let _ = backup::sign_out(); }));
            later(move |a| {
                // other values are being put in by now
                if !a.saves.asking.as_ref().is_some_and(|s| Arc::ptr_eq(s, &stop)) { return }
                a.saves.asking = None;
                match r { Ok(()) => { a.say("Google Drive is connected"); a.back_up_saves(None, true) } Err(e) => { data::log(&format!("Google Drive: {e}")); a.saves.why = e } }
                a.dress_settings();
            });
        });
    }
    // ---- one game
    /// What the small cloud on a game's page says: how it looks (1 an arrow, 2 a tick, 3 an X, 4 an X that wants to be seen), and the words.
    fn kept(&self, g: &library::Game) -> (i32, &'static str) {
        if !self.keep { return (0, "") }
        if !LUDUSAVI.here() { return (3, "No backups yet") }
        if g.backup == Backup::Never { return (3, "Backup is off") }
        if self.saves.now.is_some_and(|only| only.is_none_or(|id| id == g.id)) { return (1, "Backing up") }
        match self.saves.last.each.get(&g.id) {
            None => (3, "Not backed up yet"),
            Some(k) if !k.known => (3, "No saves found"),
            Some(k) if !k.asked.is_empty() => (4, "Two different saves"),
            Some(k) if g.played > k.checked => (4, "New saves not backed up"),
            // set to this PC, or signed out: an old copy that is still in Google Drive does not count
            Some(k) if k.at > 0 && (g.backup == Backup::Here || !backup::signed_in()) => (3, "On this PC"),
            Some(k) if k.in_drive() || k.cloud > 0 && k.cloud >= k.at => (2, "In Google Drive"),
            Some(k) if k.at == 0 => (3, "No saves found"),
            Some(_) if g.backup == Backup::Online && backup::signed_in() => (4, "Not in Google Drive yet"),
            Some(_) => (3, "On this PC"),
        }
    }
    /// The same with the time of the newest backup.
    fn kept_when(&self, g: &library::Game) -> String {
        let (word, k) = (self.kept(g).1, self.saves.last.each.get(&g.id).cloned().unwrap_or_default());
        match if word == "On this PC" { k.at } else { k.at.max(k.cloud) } { 0 => word.into(), _ if word == "Backing up" => word.into(), t => format!("{word}, {}", moment(t)) }
    }
    /// Every game's page and the lines on the screen follow what is known now.
    pub fn dress_kept(&mut self) {
        self.saves.last = backup::last();
        for (i, g) in self.lib.games.iter().enumerate() {
            let (look, word) = self.kept(g);
            if let Some(Value::Struct(mut s)) = self.rows.row_data(i) && (App::field(&s, "kept") != look as f32 || s.get_field("kept-word") != Some(&Value::String(word.into()))) {
                s.set_field("kept".into(), num(look as f32));
                s.set_field("kept-word".into(), Value::String(word.into()));
                self.rows.set_row_data(i, Value::Struct(s));
            }
        }
        self.dress_settings();
    }
    /// Backups made before the launcher wrote down which game has one: looked up once.
    pub fn first_look(&mut self) {
        self.dress_kept();
        if !self.keep || !LUDUSAVI.here() || !self.saves.last.each.is_empty() || self.lib.games.is_empty() { return }
        self.save();
        std::thread::spawn(|| { let r = backup::survey(); later(move |a| match r { Ok(()) => a.dress_kept(), Err(e) => data::log(&format!("looking for backups: {e}")) }) });
    }
    /// Where a game is backed up.
    fn where_line(&self, label: &str, note: &str, g: &library::Game, lost: bool) -> Line {
        let (id, online) = (g.id, backup::signed_in());
        let (words, each): (Vec<&str>, Vec<Backup>) = if online { (vec!["This PC", "This PC and Google Drive", "Off"], vec![Backup::Here, Backup::Online, Backup::Never]) } else { (vec!["This PC", "Off"], vec![Backup::Here, Backup::Never]) };
        let now = each.iter().position(|b| *b == g.backup).unwrap_or(0);
        let mut words = words;
        if lost { words.push("Choose its save folder") }
        choice(label, note, words, now as i32, move |a, k| if k == each.len() { a.browse_saves(id) } else if let Some(i) = a.at(id) {
            (a.lib.games[i].backup, a.lib.games[i].chosen) = (each[k], true);
            a.save();
            a.dress_kept();
            if each[k] == Backup::Online { a.back_up_saves(Some(id), false) }
        }).drop()
    }
    pub fn forget_saves(&mut self) { self.saves.of = 0; self.saves.folder_typed.clear() }
    fn browse_saves(&mut self, id: u32) {
        self.saves.folder_for = id;
        self.choose_path(true, |a, p| a.set_save_folder(a.saves.folder_for, &p.display().to_string()));
    }
    fn set_save_folder(&mut self, id: u32, typed: &str) {
        if self.saves.busy { return self.say("Wait until the backup is done") }
        let Some(i) = self.at(id) else { return };
        match backup::save_folder(&self.lib.games[i], &self.lib, typed) {
            Err(e) => self.say(&e),
            Ok(p) => {
                self.lib.games[i].save_dir = Some(p);
                self.saves.folder_typed.clear();
                self.save();
                self.say("Save folder added");
                self.back_up_saves(Some(id), false);
                self.fresh_lines();
            }
        }
    }
    pub fn look_for_saves(&mut self) {
        let id = self.edit.id;
        if !self.keep || !LUDUSAVI.here() || self.popup != "edit" || self.edit.tab != edit::SAVES || self.saves.of == id { return }
        (self.saves.of, self.saves.list) = (id, None);
        std::thread::spawn(move || { let r = backup::list(id); later(move |a| if a.saves.of == id { a.saves.list = Some(r); if a.popup == "edit" && a.edit.tab == edit::SAVES { a.dress_settings() } }) });
    }
    /// The Saves tab of Edit.
    pub fn save_lines(&self) -> Vec<Line> {
        let Some(g) = self.at(self.edit.id).map(|i| &self.lib.games[i]) else { return vec![] };
        if !LUDUSAVI.here() { return vec![button("Backups are off", "", "Open Settings", |a| a.to_backups())] }
        let id = g.id;
        let mut v = vec![head("Backup")];
        v.extend(self.two_line(g, "Two different saves"));
        v.push(self.where_line("Keep on", "", g, false));
        if g.backup != Backup::Never {
            v.push(match &g.save_dir {
                Some(p) => choice("Save folder", &p.display().to_string(), ["Change", "Remove"], -1, move |a, k| if k == 0 { a.browse_saves(id) } else if let Some(i) = a.at(id) {
                    a.lib.games[i].save_dir = None;
                    a.save();
                    a.back_up_saves(Some(id), false);
                    a.fresh_lines();
                }),
                None => {
                    let mut l = field("Save folder", "Paste a folder", &self.saves.folder_typed, "Add", move |a, got| match got { Got::Text(t) => a.saves.folder_typed = t, Got::Pick(0) => { let t = a.saves.folder_typed.clone(); a.set_save_folder(id, &t) } Got::Pick(_) => a.browse_saves(id) });
                    l.add_beside("Browse");
                    l
                }
            });
        }
        if g.backup != Backup::Never { v.push(button("Newest backup", &self.kept_when(g), if self.saves.busy { "Working" } else { "Back up now" }, move |a| a.back_up_saves(Some(id), true))) }
        // every save in one list, whoever made it
        v.push(head("Saves"));
        v.push(field("Save as it is now", "Name", &self.saves.slot, if self.saves.busy { "Working" } else { "Save" }, move |a, got| match got { Got::Text(t) => a.saves.slot = t, Got::Pick(_) => a.keep_save(id) }));
        let mut all = match &self.saves.list { Some(Ok(l)) => l.clone(), None => { v.push(info("Looking for saves", "")); vec![] } _ => vec![] };
        all.sort_by_key(|c| (!c.undo, -c.at));
        let copies = all.iter().any(|c| !c.undo && c.kept.is_none());
        for c in all {
            let name = c.kept.as_ref().map(|k| k.0.clone());
            v.push(match name {
                Some(name) => choice(&name, &moment_first(c.at), ["Go back to it", "Delete"], -1, move |a, k| if k == 0 { a.restore_saves(id, c.clone()) } else { a.drop_slot(c.clone()) }),
                None if c.undo => button("Before you went back", &moment_first(c.at), "Undo", move |a| a.restore_saves(id, c.clone())),
                None => button(&moment_first(c.at), "Automatic", "Go back to it", move |a| a.restore_saves(id, c.clone())),
            }.always_risky());
        }
        let k = self.saves.last.each.get(&id).cloned().unwrap_or_default();
        let (here, online) = (k.at > 0 || copies, k.cloud > 0 && backup::signed_in());
        if here || online {
            let all: Vec<(&str, bool, bool)> = [("On this PC", true, false), ("In Google Drive", false, true), ("Both", true, true)].into_iter().filter(|x| (!x.1 || here) && (!x.2 || online)).collect();
            v.push(choice("Delete automatic backups", "", all.iter().map(|x| x.0).collect::<Vec<_>>(), -1, move |a, n| a.drop_backups(id, all[n].1, all[n].2)).always_risky());
        }
        v
    }
    /// Settings > Backup, all the games, those in the same place together.
    fn backup_list(&self, v: &mut Vec<Line>) {
        let mut games: Vec<&library::Game> = self.lib.games.iter().collect();
        games.sort_by_key(|g| g.name.to_lowercase());
        let signed = backup::signed_in();
        let part = |g: &library::Game| match self.saves.last.each.get(&g.id) {
            _ if g.backup == Backup::Never => 4,
            Some(k) if !k.asked.is_empty() => 0,
            _ if g.backup == Backup::Online && signed => 1,
            Some(k) if k.at > 0 || k.cloud > 0 => 2,
            _ => 3,
        };
        for (n, title) in ["Two different saves", "Games in Google Drive", "Games on this PC", "Games without saves", "Games not backed up"].iter().enumerate() {
            let mine: Vec<_> = games.iter().filter(|g| part(g) == n).collect();
            if mine.is_empty() { continue }
            v.push(head(&format!("{title} ({})", mine.len())));
            for g in mine { v.push(match self.two_line(g, &g.name) { Some(l) if n == 0 => l, _ => self.where_line(&g.name, &if n < 3 { self.kept_when(g) } else { String::new() }, g, self.kept(g).1 == "No saves found") }) }
        }
    }
    /// Opens the backups of the selected game: the small cloud was pressed.
    pub fn open_saves(&mut self, at: [f32; 2]) { if LUDUSAVI.here() { self.edit(at); self.edit_tab(edit::SAVES) } else { self.to_backups() } }
    fn to_backups(&mut self) { let (w, h) = self.size(); self.close_popup(); self.open_popup("settings", [w / 2., h / 2.]); self.settings_named("Backup") }
    fn drop_backups(&mut self, id: u32, here: bool, online: bool) {
        if self.saves.busy { return self.say("Wait until the backup is done") }
        let Some(i) = self.at(id) else { return };
        // or the next backup would bring it back there
        if online && self.lib.games[i].backup == Backup::Online { self.lib.games[i].backup = Backup::Here }
        self.save();
        self.saves.busy = true;
        std::thread::spawn(move || {
            let r = { let _job = Job::new("Deleting backups"); backup::drop_backups(id, here, online) };
            later(move |a| {
                a.saves.busy = false;
                a.say(&match r { Ok(()) => format!("Its backups are deleted {}", match (here, online) { (true, true) => "on this PC and in Google Drive", (true, _) => "on this PC", _ => "in Google Drive" }), Err(e) => { data::log(&format!("deleting backups: {e}")); format!("Not everything was deleted: {e}") } });
                a.saves.of = 0;
                a.look_for_saves();
                a.dress_kept();
            });
        });
    }
    fn keep_save(&mut self, id: u32) {
        if self.saves.busy { return self.say("Wait until the backup is done") }
        let typed = self.saves.slot.trim();
        let label = if typed.is_empty() { format!("Save of {}", moment(data::now())) } else { typed.to_string() };
        self.saves.busy = true;
        std::thread::spawn(move || {
            let r = { let _job = Job::new("Keeping this save"); backup::keep_named(id, &label) };
            later(move |a| {
                a.saves.busy = false;
                if r.is_ok() { a.saves.slot.clear() }
                a.say(&match r { Ok(()) => format!("Kept as \"{label}\""), Err(e) => { data::log(&format!("keeping a save: {e}")); format!("It was not kept: {e}") } });
                a.saves.of = 0;
                a.look_for_saves();
                // the box is empty again
                a.fresh_lines();
            });
        });
    }
    fn drop_slot(&mut self, which: backup::Copy) {
        if self.saves.busy { return }
        if let Err(e) = backup::drop_named(&which) { data::log(&format!("deleting a kept save: {e}")); self.say(&format!("It was not deleted: {e}")) }
        self.saves.of = 0;
        self.look_for_saves();
    }
    fn restore_saves(&mut self, id: u32, which: backup::Copy) {
        if self.saves.busy { return }
        if play::sessions().1.contains(&id) { return self.say("Close the game first") }
        self.saves.busy = true;
        std::thread::spawn(move || {
            let r = { let _job = Job::new("Going back to an older save"); backup::restore(id, &which) };
            later(move |a| {
                a.saves.busy = false;
                a.say(&match r { Ok(()) => format!("The game continues from {}", moment(which.at)), Err(e) => { data::log(&format!("restore: {e}")); format!("Nothing was changed: {e}") } });
                a.saves.of = 0;
                a.look_for_saves();
                a.dress_kept();
            });
        });
    }
}
