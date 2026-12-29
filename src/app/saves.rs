//! Backups of saves and the library, as the player sees them: a section of Settings, and a line for each game.
use super::{edit::later, launch::after, settings::{Line, button, choice, info, paste, switch}, *};
use crate::{backup, library::Backup, play, progress::Job, tools::{self, LUDUSAVI, RCLONE}};
use std::sync::{Arc, atomic::{AtomicBool, Ordering::Relaxed}};

#[derive(Default)]
pub struct Saves { /** one runs now */ busy: bool, /** Google is asking in the browser, and the switch that ends the waiting */ asking: Option<Arc<AtomicBool>>,
    /// Google ID and secret as they stand in their boxes, Google is asked about them, and why it did not work the last time.
    typed: (String, String), checking: bool, why: String,
    /// How the last backup went, and what is known about each game. The one running now: of one game, or of all.
    last: backup::Last, now: Option<Option<u32>>,
    /// The backups of the game that is edited: None while they are looked for.
    of: u32, list: Option<Result<Vec<backup::Copy>, String>>,
    /// The name typed for a save to keep.
    slot: String }

/// Set when the launcher ends for something else than the player closing it: a new version, or a game that starts.
pub static NO_BACKUP: AtomicBool = AtomicBool::new(false);

/// "today at 14:03", "28 December at 14:03"
fn moment(t: i64) -> String {
    let (d, clock) = (data::day(t), data::clock(t));
    match data::day(data::now()) - d { 0 => format!("today at {clock}"), 1 => format!("yesterday at {clock}"), _ => format!("{} at {clock}", crate::stats::long_date(d)) }
}

impl App {
    pub fn backup_lines(&self) -> Vec<Line> {
        let what = "Games write your progress into save files, spread all over your PC. The launcher copies them into one folder on this PC. Single games can also go to your Google Drive, once you turn that on for them. Only saves are copied, not the games themselves. Your library, with hours and settings, is copied along.";
        if !LUDUSAVI.here() {
            return vec![info("What a backup is", what), button("Turn on backups", &format!("Needs Ludusavi, a free program that knows where most games keep their saves. It is downloaded from github.com/mtkennerly ({} MB).", LUDUSAVI.mb), if self.saves.busy { "Downloading" } else { "Download and turn on" }, |a| a.with_tool(&LUDUSAVI, |a| { a.s.backup = true; a.save(); a.back_up_saves(None, true) }))];
        }
        let l = &self.saves.last;
        let how = if self.saves.now.is_some() { "Working on it".into() } else if l.at == 0 { "There is none yet.".into() } else if !l.problem.is_empty() { format!("The last one, {}, did not work: {}", moment(l.at), l.problem) }
            else { format!("Last one {}{}.", moment(l.at), if l.cloud { ", also copied to Google Drive" } else { ", on this PC" }) };
        let mut v = vec![
            info("What a backup is", what),
            switch("Back up by itself", if self.s.backup { "On: when you close a game, its saves are copied right away. All games are checked once more when you close the launcher." } else { "Off: nothing is copied unless you press a backup button. Turn it on to copy a game's saves each time you close it." }, self.s.backup, |a, on| a.s.backup = on),
            button("Back up all games now", &format!("{how} Games whose saves did not change are skipped."), if self.saves.busy { "Working" } else { "Back up" }, |a| a.back_up_saves(None, true)),
        ];
        v.push(choice("Folder on this PC", &format!("{}\nPick a folder on another drive to be safe if this one breaks.", backup::folder(&self.s).display()), if self.s.backup_to.is_some() { vec!["Open", "Another folder", "The usual folder"] } else { vec!["Open", "Another folder"] }, -1, |a, k| match k {
            0 => { let d = backup::folder(&a.s); let _ = std::fs::create_dir_all(&d); shell::open(&d) }
            1 => a.choose_path(true, |a, p| { a.s.backup_to = Some(p.join("Gameluncher backups")); a.save(); a.dress_settings() }),
            _ => a.s.backup_to = None,
        }).wide());
        self.google_lines(&mut v);
        self.backup_list(&mut v);
        v
    }
    /// Two boxes and one button. Once Google knows the two, the boxes make room for a line that says so, and the browser asks for the rest.
    fn google_lines(&self, v: &mut Vec<Line>) {
        let s = &self.saves;
        let more = if RCLONE.here() { String::new() } else { format!(" Uses rclone, a free program from github.com/rclone ({} MB).", RCLONE.mb) };
        let built = backup::built_in().is_some();
        if backup::own().is_none() {
            v.push(paste("Google client ID", "Ends in .apps.googleusercontent.com", &s.typed.0, false, |a, t| a.saves.typed.0 = t));
            v.push(paste("Google client secret", "Starts with GOCSPX-", &s.typed.1, true, |a, t| a.saves.typed.1 = t));
            let note = if s.checking { "Asking Google about these two" } else if !s.why.is_empty() { &s.why } else { &format!("Paste both, then press Connect. Then you can turn on the online copy game by game.{more}") };
            v.push(button("Google Drive", note, if s.checking { "Checking" } else { "Connect" }, |a| a.connect()));
            v.push(button("How to get these two", "Free, about 10 minutes, step by step with pictures. Opens in your browser.", "Show me how", |_| shell::open(&root().join("docs/google-id.html"))));
            return;
        }
        if !built { v.push(choice("Google ID and secret", "\u{2713} They work. Kept by Windows.", ["Show me how", "Use others"], -1, |a, k| {
            if k == 0 { return shell::open(&root().join("docs/google-id.html")) }
            if let Some(s) = a.saves.asking.take() { s.store(true, Relaxed) }
            a.saves.why.clear();
            if let Err(e) = backup::forget_own().and_then(|_| if backup::signed_in() { backup::sign_out() } else { Ok(()) }) { a.say(&e) }
        })); }
        if s.asking.is_some() { v.push(button("Google Drive", "Last step: choose your account in the browser and allow it. If Google shows an error there, press Stop waiting.", "Stop waiting", |a| if let Some(s) = &a.saves.asking { s.store(true, Relaxed) })) }
        else if backup::signed_in() {
            v.push(choice("Google Drive", "\u{2713} Connected. For each game you turned on, its newest save is in the folder Gameluncher there; each new one replaces the old, which stays in Google Drive's trash for 30 days. Your library goes there too. On a new PC, sign in here and copy them back.", ["Copy them to this PC", "Sign out"], -1, |a, k| if k == 0 { a.fetch_backups() } else { match backup::sign_out() { Ok(()) => { a.dress_kept(); a.say("Signed out. Your files stay in Google Drive") } Err(e) => a.say(&e) } }));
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
        if only.and_then(|id| self.at(id)).is_some_and(|i| self.lib.games[i].backup == Backup::Never) { return self.dress_kept() }
        self.save();
        self.saves.busy = true;
        self.saves.now = Some(only);
        let goes_up = backup::signed_in() && only.is_none_or(|id| self.at(id).is_some_and(|i| self.lib.games[i].backup == Backup::Online));
        self.dress_kept();
        if goes_up { self.cloud_is(1) }
        std::thread::spawn(move || {
            let r = backup::run(only, &Job::new("Backup"));
            later(move |a| {
                (a.saves.busy, a.saves.now) = (false, None);
                a.dress_kept();
                if goes_up { a.cloud_is(if r.as_ref().is_ok_and(|l| l.cloud) { 2 } else { 3 }) }
                match r { Ok(_) => match only.and_then(|id| a.at(id)) {
                    // after a game: say what became of its saves
                    Some(i) => { let g = &a.lib.games[i]; let t = format!("{}: {}", g.name, match a.kept(g).1 { "In Google Drive" => "saves backed up on this PC and in Google Drive", "Only on this PC" | "Not in Google Drive yet" => "saves backed up on this PC", "Saves not found" => "nobody knows where it keeps its saves, so they are not backed up", _ => "no saves found to back up" }); a.say(&t) }
                    None => if loud { a.say(if goes_up { "Backed up, also in Google Drive" } else { "Backed up on this PC" }) }
                }, Err(e) => { data::log(&format!("backup: {e}")); a.say(&format!("The backup did not work: {e}")) } }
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
            a.say(&match r { Ok(()) => "The backups are here. Edit > Saves on a game goes back to one. Settings > App restores the library".into(), Err(e) => e });
            a.dress_settings();
        }) });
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
            Some(k) if !k.known => (3, "Saves not found"),
            Some(k) if g.played > k.checked => (4, "New saves not backed up"),
            Some(k) if k.cloud > 0 && k.cloud >= k.at => (2, "In Google Drive"),
            Some(k) if k.at == 0 => (3, "No saves found"),
            Some(_) if g.backup == Backup::Online && backup::signed_in() => (4, "Not in Google Drive yet"),
            Some(_) => (3, "Only on this PC"),
        }
    }
    /// The same in whole sentences.
    fn kept_story(&self, g: &library::Game) -> String {
        let k = self.saves.last.each.get(&g.id).cloned().unwrap_or_default();
        let have = match (k.at, k.cloud) {
            (0, 0) => String::new(),
            (0, c) => format!("The backup of {} is in Google Drive, none is on this PC.", moment(c)),
            (a, 0) => format!("The newest backup is on this PC only, from {}.", moment(a)),
            (a, c) if c >= a => format!("The newest backup is on this PC and in Google Drive, from {}.", moment(a)),
            (a, c) => format!("The newest backup is on this PC, from {}. The one in Google Drive is older, from {}.", moment(a), moment(c)),
        };
        let more = match self.kept(g).1 {
            "Backup is off" => "Nothing new is backed up, because you chose Never.",
            "Backing up" => "Copying its saves now.",
            "Not backed up yet" => "It was not backed up yet.",
            "Saves not found" => "Ludusavi, the program that finds saves, does not know where this game keeps them. So they cannot be backed up.",
            "New saves not backed up" if self.s.backup => "You played since then, and that is not backed up yet.",
            "New saves not backed up" => "You played since then. That is not backed up, because \"Back up by itself\" is off in Settings > Backup.",
            "No saves found" => "Looked for its saves, but there are none on this PC. Some games keep them only on their own servers.",
            // no new backup is made when nothing changed, so an old one can be the newest state
            _ => return format!("{have} Checked {}: nothing newer to back up.", moment(k.checked)),
        };
        if have.is_empty() { more.into() } else { format!("{more} {have}") }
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
    /// The answers to "where is this game backed up", and what each means.
    fn where_line(&self, label: &str, note: &str, g: &library::Game) -> Line {
        let (id, online) = (g.id, backup::signed_in());
        let (words, each): (Vec<&str>, Vec<Backup>) = if online { (vec!["Only this PC", "PC and Google Drive", "Never"], vec![Backup::Here, Backup::Online, Backup::Never]) } else { (vec!["On this PC", "Never"], vec![Backup::Here, Backup::Never]) };
        let now = each.iter().position(|b| *b == g.backup).unwrap_or(0);
        choice(label, note, words, now as i32, move |a, k| if let Some(i) = a.at(id) { a.lib.games[i].backup = each[k]; a.save(); a.dress_kept() })
    }
    pub fn forget_saves(&mut self) { self.saves.of = 0 }
    pub fn look_for_saves(&mut self) {
        let id = self.edit.id;
        if !self.keep || !LUDUSAVI.here() || self.popup != "edit" || self.edit.tab != edit::SAVES || self.saves.of == id { return }
        (self.saves.of, self.saves.list) = (id, None);
        std::thread::spawn(move || { let r = backup::list(id); later(move |a| if a.saves.of == id { a.saves.list = Some(r); if a.popup == "edit" && a.edit.tab == edit::SAVES { a.dress_settings() } }) });
    }
    /// The Saves tab of Edit.
    pub fn save_lines(&self) -> Vec<Line> {
        let Some(g) = self.at(self.edit.id).map(|i| &self.lib.games[i]) else { return vec![] };
        let what = "A save is the file a game writes to remember your progress. A backup is a copy of it, for when the save breaks, gets lost, or you change PC.";
        if !LUDUSAVI.here() { return vec![info("What this is", what), button("Backups are not turned on", "Turn them on once in Settings, for all games. After that you can leave out single games here.", "Open Settings", |a| a.to_backups())] }
        let (id, name) = (g.id, g.name.clone());
        let mut v = vec![
            info("What this is", what),
            button("Right now", &self.kept_story(g), if self.saves.busy { "Working" } else { "Back up now" }, move |a| if a.at(id).is_some_and(|i| a.lib.games[i].backup == Backup::Never) { a.say("Choose where to back it up first") } else { a.back_up_saves(Some(id), true) }),
            self.where_line("Back up this game", if backup::signed_in() { "\"PC and Google Drive\": each time you close the game, the copy online is replaced by the newest one. \"Only this PC\" sends nothing new. \"Never\" makes no backups at all. What is there now stays until you delete it below." } else { "\"Never\" makes no backups of this game. The ones there are now stay until you delete them below. Google Drive can be connected in Settings > Backup." }, g).wide(),
        ];
        // kept by name, by hand: no automatic backup takes their place
        v.push(paste("Name for this save", "For example: before the last boss", &self.saves.slot, false, |a, t| a.saves.slot = t));
        v.push(button("Save current state", "Keeps the game exactly as it is now, under that name, on this PC. Keep as many as you like: they stay until you delete them.", if self.saves.busy { "Working" } else { "Save" }, move |a| a.keep_save(id)));
        let mine = |l: &[backup::Copy], kept: bool| l.iter().filter(|c| c.kept.is_some() == kept).cloned().collect::<Vec<_>>();
        if let Some(Ok(l)) = &self.saves.list {
            for c in mine(l, true) {
                let label = c.kept.as_ref().map_or(String::new(), |k| k.0.clone());
                let m = moment(c.at);
                v.push(choice(&label, &format!("Saved by you {m}"), ["Go back to it", "Delete"], -1, move |a, k| if k == 0 { a.restore_saves(id, c.clone()) } else { a.drop_slot(c.clone()) }).wide().always_risky());
            }
        }
        match &self.saves.list {
            None => v.push(info("Go back to an older save", "Looking for backups.")),
            Some(Ok(l)) if !mine(l, false).is_empty() => {
                let l = mine(l, false);
                let words: Vec<String> = l.iter().map(|b| { let m = moment(b.at); if b.undo { format!("Undo: what you had {m}") } else { m[..1].to_uppercase() + &m[1..] } }).collect();
                v.push(choice("Go back to an older save", &format!("For a broken save, or to play from an earlier point. Choose a time: {name} then continues from how it was at that time. What you have now is replaced, but it is copied first, and an Undo button appears here. Up to five automatic ones are kept."), words, -1, move |a, k| a.restore_saves(id, l[k].clone())).wide().always_risky());
            }
            _ => v.push(info("Go back to an older save", "Every backup of this game will be listed here by its time. There is none on this PC now.")),
        }
        let k = self.saves.last.each.get(&id).cloned().unwrap_or_default();
        let here = k.at > 0 || matches!(&self.saves.list, Some(Ok(l)) if !mine(l, false).is_empty());
        let online = k.cloud > 0 && backup::signed_in();
        if here || online {
            let all: Vec<(&str, bool, bool)> = [("From this PC", true, false), ("From Google Drive", false, true), ("From both", true, true)].into_iter().filter(|x| (!x.1 || here) && (!x.2 || online)).collect();
            v.push(choice("Delete its backups", &format!("Deletes the automatic copies for good. {name} itself, the save you play with and the saves you named stay.{}", if online { " Deleting from Google Drive also switches this game to \"Only this PC\", or the next backup would send it there again." } else { "" }), all.iter().map(|x| x.0).collect::<Vec<_>>(), -1, move |a, n| a.drop_backups(id, all[n].1, all[n].2)).wide().always_risky());
        }
        v
    }
    /// Settings > Backup, all the games: which are backed up, and where.
    fn backup_list(&self, v: &mut Vec<Line>) {
        let mut games: Vec<&library::Game> = self.lib.games.iter().collect();
        games.sort_by_key(|g| g.name.to_lowercase());
        let count = |f: fn(&backup::Kept) -> bool| games.iter().filter(|g| self.saves.last.each.get(&g.id).is_some_and(f)).count();
        let (online, here, none) = (count(|k| k.cloud > 0), count(|k| k.cloud == 0 && k.at > 0), count(|k| k.cloud == 0 && k.at == 0));
        let never = games.iter().filter(|g| g.backup == Backup::Never).count();
        v.push(info("Your games", &format!("{online} are in Google Drive, {here} only on this PC, {none} have no backup because no saves were found{}. The same cloud is on each game's page: a tick means it is in Google Drive, an X that it is not.", if never > 0 { format!(", and you turned {never} off") } else { String::new() })));
        for g in games { v.push(self.where_line(&g.name, &self.kept_story(g), g).wide()) }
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
                a.say(&match r { Ok(()) => format!("Done. The game continues from {}", moment(which.at)), Err(e) => { data::log(&format!("restore: {e}")); format!("Nothing was changed: {e}") } });
                a.saves.of = 0;
                a.look_for_saves();
                a.dress_kept();
            });
        });
    }
}
