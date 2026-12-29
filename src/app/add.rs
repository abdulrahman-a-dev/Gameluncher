//! Adding games: scanning the player's folders, the pop-up that asks, and files dropped on the window.
use super::*;
use crate::scan::{self, Dropped, Found};
use std::path::Path;

/// Answers that are not one of the files.
const OPEN: i32 = -1;
const OUT: i32 = -2;

#[derive(Default)]
pub struct Adding { busy: u32, found: Vec<(Found, i32)>, rows: Rc<VecModel<Value>>, likely: Vec<PathBuf> }

pub fn texts(v: impl IntoIterator<Item = String>) -> Value { Value::Model(ModelRc::new(VecModel::from(v.into_iter().map(|s| Value::String(s.into())).collect::<Vec<_>>()))) }
fn count(n: usize) -> String { ["no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"].get(n).map_or(n.to_string(), |w| w.to_string()) }

/// How to ask about a game: the question, and a short name for every answer.
fn question(f: &Found, roots: &[PathBuf]) -> (String, Vec<String>) {
    let show = |p: &Path| p.display().to_string();
    // the folder of the copy an exe belongs to: the one right below a game folder
    let copy = |e: &Path| roots.iter().find_map(|r| Some(r.join(e.strip_prefix(r).ok()?.components().next()?)));
    let copies: Vec<Option<PathBuf>> = f.exes.iter().map(|e| copy(e)).collect();
    let differ = copies.iter().enumerate().all(|(i, c)| c.is_some() && !copies[..i].contains(c));
    if f.exes.len() > 1 && differ {
        return (format!("I found {} copies. Which one should Play open?", count(f.exes.len())), copies.into_iter().flatten().map(|p| show(&p)).collect());
    }
    let names = f.exes.iter().map(|e| e.strip_prefix(&f.dir).map_or(show(e), show)).collect();
    (if f.exes.len() == 1 { "Is this the file that starts the game?".into() } else { format!("I found {} files that start this game. Which one?", count(f.exes.len())) }, names)
}

impl App {
    pub fn open_popup(&mut self, what: &'static str, from: [f32; 2]) {
        self.held.clear();
        if self.keys_on { self.keyboard(false) }
        if !self.popup_on { self.before.push(self.focus.clone()); self.focus(""); }
        if !self.open { self.stop_trailer() }
        self.want = 3;
        (self.popup, self.popup_on) = (what, true);
        self.feel(1);
        self.set("popup", Value::String(what.into()));
        self.set("popup-x", num(from[0]));
        self.set("popup-y", num(from[1]));
        self.set("popup-on", Value::Bool(true));
    }
    pub fn close_popup(&mut self) {
        self.menu_shut();
        if !std::mem::take(&mut self.popup_on) { return }
        let f = self.before.pop().unwrap_or_default();
        self.focus(&f);
        self.set("popup-on", Value::Bool(false));
        self.closed();
        if !self.open && self.full { self.rest() }
        self.inst.window().request_redraw();
    }
    fn closed(&mut self) { (self.sure, self.catching) = (None, None); if self.popup == "edit" { self.hush(); edit::next_round(); self.edit = Default::default(); } }
    /// A short message above the bar, gone by itself.
    pub fn say(&mut self, text: &str) { self.tell(text, "") }
    /// The same; a click on it does something.
    pub fn tell(&mut self, text: &str, does: &str) {
        self.set("notice-does", Value::String(does.into()));
        self.set("notice", Value::String(text.into()));
        self.set("notice-on", Value::Bool(true));
        self.said += 1;
        let n = self.said;
        slint::Timer::single_shot(std::time::Duration::from_secs(if does.is_empty() { 5 } else { 15 }), move || { app(|a| if a.said == n { a.set("notice-on", Value::Bool(false)) }); });
    }

    pub fn action(&mut self, what: &str, at: [f32; 2]) {
        match what {
            "favorites" => self.show(Show::Favorites),
            "hidden" => self.show(Show::Hidden),
            "full" => self.mode(!self.full),
            "add" => { self.look_for_games(); self.open_popup("add", at) }
            "close" => self.close_popup(),
            "add-all" => self.add_all(),
            "folder" => self.choose_path(true, |a, p| a.folder(p, true)),
            "edit" => self.edit(at),
            "own-picture" => self.choose_path(false, |a, p| a.own_picture(p)),
            "settings" => { self.open_popup("settings", at); self.fresh_lines() }
            "playnite" => { let (w, h) = self.size(); self.open_popup("settings", [w / 2., h / 2.]); self.settings_named("Library") }
            "crash-log" => shell::open(&data::dir().join("log.old.txt")),
            "update" => self.update(),
            "enter" => self.enter(),
            "back" => self.go_back(),
            "favorite" => self.favorite(),
            "saves" => self.open_saves(at),
            w if w.starts_with("saves-") => if let Some(i) = w[6..].parse().ok().and_then(|id| self.at(id)) { let (w, h) = self.size(); self.select(i); self.open_saves([w / 2., h / 2.]) },
            "hide" => self.hide(),
            "trailer" => self.trailer_on_off(),
            "about" => self.to_about(),
            "list" => self.peek(true),
            "play" => self.play(),
            "reset-part" => self.reset_part(),
            "sharpen" => self.sharpen_one(),
            "forget-song" => self.forget_song(),
            "pause-song" => self.pause_song(),
            "song-back" => self.skip_song(-10.),
            "song-on" => self.skip_song(10.),
            "get-tool" => self.get_tool(),
            "search" => { self.typing_search(true); let q = self.query.clone(); self.set_typed(q); self.keyboard(true) }
            _ => {}
        }
        self.inst.window().request_redraw();
    }

    /// Looks through all folders in the background.
    pub fn look_for_games(&mut self) {
        if self.add.busy > 0 { return }
        self.add.busy = 1;
        self.dress_add();
        let roots = self.lib.folders.clone();
        std::thread::spawn(move || {
            let found = scan::everything(&roots);
            let likely = scan::likely_folders();
            let _ = slint::invoke_from_event_loop(move || { app(|a| {
                a.add.busy = 0;
                a.add.likely = likely;
                a.offer(found);
                // the folders changed while looking: look again
                if a.lib.folders != roots { a.look_for_games() }
                // first start: begin with the question where the games are
                if a.lib.games.is_empty() && !a.popup_on { let (w, h) = a.size(); a.open_popup("add", [w / 2., h / 2.]) }
            }); });
        });
    }
    /// Shows what was found, keeping the answers already given.
    fn offer(&mut self, found: Vec<Found>) {
        let old = std::mem::take(&mut self.add.found);
        self.add.found = self.lib.new_ones(found).into_iter().map(|f| {
            let a = old.iter().find(|o| o.0 == f).map_or(if f.ready { 0 } else { OPEN }, |o| o.1);
            (f, a)
        }).collect();
        let rows: Vec<Value> = (0..self.add.found.len()).map(|i| self.find_row(i)).collect();
        self.add.rows.set_vec(rows);
        self.dress_add();
        self.inst.window().request_redraw();
    }
    fn find_row(&self, i: usize) -> Value {
        let (f, a) = &self.add.found[i];
        let (ask, names) = question(f, &self.lib.folders);
        let place = if f.exes.is_empty() { "Installed by Steam".into() } else { f.dir.display().to_string() };
        Value::Struct(Struct::from_iter([
            ("name".into(), Value::String(f.name.as_str().into())), ("ready".into(), Value::Bool(f.ready)),
            ("note".into(), Value::String(if f.ready { place } else { ask }.into())),
            ("answers".into(), texts(if f.ready { vec![] } else { names })), ("answer".into(), num(*a as f32)),
        ]))
    }
    /// Answer `k` for the game in row `i`; the same answer twice takes it back.
    pub fn pick(&mut self, i: usize, k: i32) {
        let Some((f, a)) = self.add.found.get_mut(i) else { return };
        *a = if *a != k { k } else if f.ready { 0 } else { OPEN };
        let row = self.find_row(i);
        self.add.rows.set_row_data(i, row);
        self.dress_add();
    }
    fn add_all(&mut self) {
        if self.add.found.iter().any(|x| x.1 == OPEN) { return }
        self.close_popup();
        for (f, a) in std::mem::take(&mut self.add.found) { if a == OUT { self.lib.ignored.push(f.dir) } else { self.put(&f, f.exes.get(a as usize).cloned()) } }
        self.add.rows.set_vec(vec![]);
        self.after_adding();
    }
    fn put(&mut self, f: &Found, exe: Option<PathBuf>) {
        self.lib.add(f, exe, data::now());
        self.tile(self.lib.games.len() - 1, true);
    }
    fn after_adding(&mut self) {
        // the first games: their hours may be in Playnite
        if self.lib.games.iter().all(|g| g.played == 0 && g.seconds == 0) && crate::playnite::file().is_some() { self.tell("Hours from Playnite can be copied. Click here.", "playnite") }
        self.search("");
        if let Some(i) = (0..self.games.len()).filter(|&i| self.games[i].shown).min_by_key(|&i| self.games[i].slot) { self.select(i) }
        self.follow(true);
        self.dress_add();
        self.save();
        self.dress_kept();
        self.fetch_missing();
    }

    /// Windows' own window to choose a file or folder. It runs beside ours, so ours keeps moving.
    pub fn choose_path(&self, folder: bool, then: fn(&mut App, PathBuf)) {
        let owner = self.hwnd();
        std::thread::spawn(move || {
            use windows::Win32::{Foundation::HWND, System::Com::*, UI::Shell::*};
            let chosen = unsafe { (|| {
                let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
                d.SetOptions(d.GetOptions()? | FOS_FORCEFILESYSTEM | if folder { FOS_PICKFOLDERS } else { FOS_FILEMUSTEXIST })?;
                d.Show(Some(HWND(owner as _)))?;
                let name = d.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let p = PathBuf::from(name.to_string()?);
                CoTaskMemFree(Some(name.0.cast()));
                windows::core::Result::Ok(p)
            })() };
            // an error here is the Cancel button
            if let Ok(p) = chosen { edit::later(move |a| then(a, p)) }
        });
    }
    /// Adds a game folder, or takes it off the list. Games already in the library stay.
    pub fn folder(&mut self, p: PathBuf, on: bool) {
        self.lib.folders.retain(|f| *f != p);
        if on { self.lib.folders.push(p) }
        else { self.add.found.retain(|(f, _)| !f.dir.starts_with(&p)) }
        self.save();
        self.look_for_games();
    }
    pub fn folder_row(&mut self, i: usize) {
        let n = self.lib.folders.len();
        if i < n { let p = self.lib.folders[i].clone(); self.folder(p, false) }
        else if let Some(p) = self.suggestions().get(i - n).cloned() { self.folder(p, true) }
    }
    fn suggestions(&self) -> Vec<PathBuf> { self.add.likely.iter().filter(|p| !self.lib.folders.contains(p)).cloned().collect() }

    pub fn dropped(&mut self, p: PathBuf) {
        if p.extension().is_some_and(|e| ["jpg", "jpeg", "png", "webp"].iter().any(|x| e.eq_ignore_ascii_case(x))) {
            return if self.popup_on && self.popup == "edit" { self.own_picture(p) } else { self.say("Open Edit on a game first, then drop the picture there") };
        }
        self.say("Looking at it…");
        std::thread::spawn(move || {
            let got = scan::dropped(&p);
            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let _ = slint::invoke_from_event_loop(move || { app(|a| a.take_drop(got, &name)); });
        });
    }
    fn take_drop(&mut self, got: Dropped, name: &str) {
        self.inst.window().request_redraw();
        let games = match got {
            Dropped::Folder(p) => {
                self.say(&format!("{} is now one of your game folders", p.display()));
                self.folder(p, true);
                let (w, h) = self.size();
                return self.open_popup("add", [w / 2., h / 2.]);
            }
            Dropped::Games(g) if !g.is_empty() => g,
            _ => return self.say(&format!("There is no game in {name}")),
        };
        // the player asked for this one, so an old "Leave out" no longer counts
        self.lib.ignored.retain(|d| !games.iter().any(|g| g.dir == *d));
        let first = games[0].clone();
        let new = self.lib.new_ones(games);
        if new.is_empty() {
            self.say(&format!("{} is already in your library", first.name));
            let same = self.lib.games.iter().position(|g| g.exe.is_none() && g.steam == first.steam || g.exe.as_ref().is_some_and(|x| first.exes.contains(x)));
            if let Some(i) = same { self.search(""); self.select(i); self.follow(true) }
            return;
        }
        let (sure, ask): (Vec<Found>, Vec<Found>) = new.into_iter().partition(|f| f.ready);
        if !sure.is_empty() {
            for f in &sure { self.put(f, f.exes.first().cloned()) }
            self.add.found.retain(|(x, _)| !sure.iter().any(|f| f.exes.iter().any(|e| x.exes.contains(e))));
            self.say(&if sure.len() == 1 { format!("Added {}", sure[0].name) } else { format!("Added {} games", sure.len()) });
            self.after_adding();
        }
        if !ask.is_empty() {
            let rest = self.add.found.iter().map(|x| x.0.clone()).filter(|x| !ask.contains(x)).collect::<Vec<_>>();
            self.offer(ask.into_iter().chain(rest).collect());
            let (w, h) = self.size();
            self.open_popup("add", [w / 2., h / 2.]);
        }
    }

    pub fn dress_add(&self) {
        let (n, open, out) = (self.add.found.len(), self.add.found.iter().filter(|x| x.1 == OPEN).count(), self.add.found.iter().filter(|x| x.1 == OUT).count());
        let title = match n {
            _ if self.add.busy > 0 && n == 0 => "Scanning your folders".into(),
            0 if self.lib.folders.is_empty() && self.lib.games.is_empty() => "Where are your games?".into(),
            0 => "No new games".into(), 1 => "Found 1 new game".into(), _ => format!("Found {n} new games"),
        };
        let button = if open > 0 { format!("Choose for {open} more") } else if out == n { "Leave them out".into() } else if out > 0 || n == 1 { format!("Add {}", n - out) } else { format!("Add all {n}") };
        self.set("finds", Value::Model(ModelRc::from(self.add.rows.clone())));
        self.set("add-title", Value::String(title.into()));
        self.set("add-button", Value::String(button.into()));
        self.set("add-ready", Value::Bool(open == 0 && n > 0));
        self.set("new-games", num(n as f32));
        self.set("folders", texts(self.lib.folders.iter().map(|p| p.display().to_string())));
        self.set("likely", texts(self.suggestions().iter().map(|p| p.display().to_string())));
        self.set("library-empty", Value::Bool(self.lib.games.is_empty()));
        self.set("popup", Value::String(self.popup.into()));
        self.set("popup-on", Value::Bool(self.popup_on));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn questions_match_the_mockup() {
        let f = |dir: &str, exes: &[&str]| Found { name: "x".into(), dir: dir.into(), exes: exes.iter().map(PathBuf::from).collect(), ready: false, steam: None, args: String::new() };
        let roots = [PathBuf::from("D:\\Games"), "F:\\Games".into()];
        let (q, a) = question(&f("D:\\Games\\Stardew Valley v1.6.15 (2)", &["D:\\Games\\Stardew Valley v1.6.15 (2)\\Stardew Valley\\s.exe", "F:\\Games\\Stardew Valley\\s.exe"]), &roots);
        assert_eq!(q, "I found two copies. Which one should Play open?");
        assert_eq!(a, ["D:\\Games\\Stardew Valley v1.6.15 (2)", "F:\\Games\\Stardew Valley"]);
        let (q, a) = question(&f("D:\\Games\\Baldur's Gate 3", &["D:\\Games\\Baldur's Gate 3\\bin\\bg3.exe", "D:\\Games\\Baldur's Gate 3\\bin\\bg3_dx11.exe"]), &roots);
        assert_eq!(q, "I found two files that start this game. Which one?");
        assert_eq!(a, ["bin\\bg3.exe", "bin\\bg3_dx11.exe"]);
    }
}
