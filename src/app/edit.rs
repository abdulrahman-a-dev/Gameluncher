//! The pictures of a game: fetched by themselves for new games, and chosen by hand in the Edit pop-up.
use super::*;
use crate::{art::{self, Choice, Kind}, net, progress::Job, tools::SHARPENER};
use std::sync::Arc;

struct Pic { choice: Choice, bytes: Option<Vec<u8>>, size: String }
#[derive(Default)]
pub struct Editing { /** a picture of this game is being made sharper */ sharpening: Option<u32>, pub id: u32, pub tab: usize, pics: Vec<Pic>, rows: Rc<VecModel<Value>>, round: u32, matches: Vec<(u32, String)> }
const TABS: [Kind; 3] = [Kind::Back, Kind::Cover, Kind::Logo];
pub const MUSIC: usize = 3;
pub const GAME: usize = 4;
pub const SAVES: usize = 5;

/// Which look at the pop-up this is. Downloads for an earlier one stop, so they do not hold up the next.
static ROUND: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
use std::sync::atomic::Ordering::Relaxed;
pub fn next_round() -> u32 { ROUND.fetch_add(1, Relaxed) + 1 }

/// Runs on the window's own thread, after something finished elsewhere.
pub fn later(f: impl FnOnce(&mut App) + Send + 'static) { let _ = slint::invoke_from_event_loop(move || { app(|a| { f(a); a.inst.window().request_redraw() }); }); }

impl App {
    pub fn at(&self, id: u32) -> Option<usize> { self.lib.games.iter().position(|g| g.id == id) }

    /// Finds pictures for every game that was never looked up, a few at a time.
    pub fn fetch_missing(&mut self) { self.fetch(false) }
    /// `all`: also the pictures there are, except the player's own.
    pub fn fetch_again(&mut self, all: bool) {
        for g in &mut self.lib.games { g.looked_up = false }
        self.fetch(all)
    }
    fn fetch(&mut self, all: bool) {
        if !self.keep { return }
        let first = self.s.grid_first;
        let list: Vec<_> = self.lib.games.iter().filter(|g| !g.looked_up && !self.fetching.contains(&g.id)).cloned().collect();
        if list.is_empty() { return }
        let job = Arc::new(Job::steps("Pictures", list.len(), "games"));
        for g in list {
            self.fetching.insert(g.id);
            let job = job.clone();
            let _ = self.net.send(Box::new(move || {
                let key = art::grid_key();
                let f = art::fetch(&g, key.as_deref(), first, all);
                job.step();
                later(move |a| a.fetched(g.id, g.steam, f));
            }));
        }
    }
    fn fetched(&mut self, id: u32, asked: Option<u32>, f: art::Fetched) {
        self.fetching.remove(&id);
        let Some(i) = self.at(id) else { return };
        let g = &mut self.lib.games[i];
        // the player may have chosen a Steam page in the meantime
        if g.steam == asked { g.steam = f.steam }
        g.looked_up = !f.again;
        let any = !f.got.is_empty();
        for (k, url) in f.got { g.from.insert(k.into(), url); }
        if any { self.new_pictures(i) }
        if self.fetching.is_empty() {
            self.save();
            if self.s.sharpen { self.sharpen_all(false) }
            let (none, wait) = (self.lib.games.iter().filter(|g| g.looked_up && !g.from.contains_key("cover")).count(), self.lib.games.iter().any(|g| !g.looked_up));
            if wait { self.say("Some pictures could not be reached. I will try again next time.") }
            else if none > 0 { self.say(&format!("No sure match on Steam for {none} game{}. Open Edit on {} to choose.", if none == 1 { "" } else { "s" }, if none == 1 { "it" } else { "them" })) }
        }
    }
    /// The files of game `i` changed: load them again.
    fn new_pictures(&mut self, i: usize) {
        self.backs.retain(|k, _| k.0 != i);
        self.back_order.retain(|k| k.0 != i);
        self.asked.retain(|k| k.0 != i);
        self.load_art(i);
        if i == self.sel { self.back_shown = None; self.back(); if self.open { self.page_shown = None; self.page_picture(true) } }
    }

    // ---- the pop-up
    pub fn edit(&mut self, at: [f32; 2]) {
        let Some(g) = self.lib.games.get(self.sel) else { return };
        (self.edit.id, self.edit.matches) = (g.id, vec![]);
        self.set("edit-title", Value::String(format!("Edit {}", g.name).into()));
        let (name, lost) = (g.name.clone(), g.steam.is_none());
        self.open_popup("edit", at);
        self.edit_tab(0);
        if lost { self.find_on_steam(&name) }
    }
    pub fn edit_tab(&mut self, tab: usize) {
        let Some(i) = self.at(self.edit.id) else { return };
        self.hush();
        self.edit.tab = tab;
        self.edit.round = next_round();
        self.edit.pics.clear();
        self.edit.rows.set_vec(vec![]);
        let Some(&k) = TABS.get(tab) else { self.dress_edit(); return if tab >= GAME { self.saves_anew(); self.fresh_lines() } else { self.songs_tab() } };
        let (g, round) = (self.lib.games[i].clone(), self.edit.round);
        // the one in use is there at once, also without internet
        if let Some(bytes) = self.files(i).path(k).and_then(|p| std::fs::read(p).ok()) {
            let from = g.from.get(k.name()).cloned().unwrap_or_default();
            self.edit.pics.push(Pic { choice: Choice { label: if from.is_empty() { "Your picture".into() } else { "In use".into() }, url: from }, bytes: Some(bytes.clone()), size: String::new() });
            self.edit.rows.push(self.pic_row(0, true));
            self.show_pic(round, 0, k, bytes);
        }
        self.dress_edit();
        if !self.keep { return }
        let _ = self.net.send(Box::new(move || {
            let mut list = match g.steam { Some(id) => art::store(id).map(|v| art::on_steam(id, &v, k)), None => Ok(vec![]) };
            if let Some(key) = art::grid_key() {
                match (art::on_grid(&key, g.steam, &g.name, k), &mut list) { (Ok(more), Ok(l)) => l.extend(more), (Ok(more), l) => *l = Ok(more), (Err(e), _) => data::log(&format!("SteamGridDB: {e}")) }
            }
            later(move |a| a.edit_list(round, k, list));
        }));
    }
    fn edit_list(&mut self, round: u32, k: Kind, list: Result<Vec<Choice>, net::Error>) {
        if round != self.edit.round { return }
        let list = match list { Ok(l) => l, Err(e) => { data::log(&format!("pictures: {e}")); self.set("edit-note", Value::String("Steam cannot be reached right now.".into())); return } };
        let job = Arc::new(Job::steps("Pictures to choose from", list.iter().filter(|c| !self.edit.pics.iter().any(|p| p.choice.url == c.url)).count(), "pictures"));
        for c in list {
            let job = job.clone();
            if let Some(p) = self.edit.pics.iter_mut().find(|p| p.choice.url == c.url) { p.choice.label = c.label; continue }
            let n = self.edit.pics.len();
            let url = c.url.clone();
            self.edit.pics.push(Pic { choice: c, bytes: None, size: "Loading".into() });
            self.edit.rows.push(self.pic_row(n, false));
            let _ = self.net.send(Box::new(move || {
                if ROUND.load(Relaxed) != round { return }
                let r = net::get(&url, "");
                job.step();
                later(move |a| {
                    if round != a.edit.round { return }
                    match r { Ok(b) => a.show_pic(round, n, k, b), Err(e) => a.pic_failed(n, &e) }
                });
            }));
        }
        if !self.edit.pics.is_empty() { let row = self.pic_row(0, false); if let Some(Value::Struct(old)) = self.edit.rows.row_data(0) { self.edit.rows.set_row_data(0, keep_image(row, &old)) } }
        self.dress_edit();
    }
    fn pic_failed(&mut self, n: usize, e: &net::Error) {
        // Steam has no such picture: nothing to show. Out of reach: say so, a click tries again
        self.edit.pics[n].size = if *e == net::Error::Missing { String::new() } else { "Click to try again".into() };
        let row = self.pic_row(n, false);
        self.edit.rows.set_row_data(n, row);
        self.dress_edit();
    }
    /// Makes a small copy for the pop-up in the background.
    fn show_pic(&mut self, round: u32, n: usize, k: Kind, bytes: Vec<u8>) {
        let (d, q) = (self.g.device.clone(), self.g.queue.clone());
        let _ = self.work.send(Box::new(move || {
            let small = art::size(&bytes).zip(image::load_from_memory(&bytes).ok()).map(|(z, p)| {
                let p = p.into_rgba8();
                (z, gfx::upload(&d, &q, if k == Kind::Back { gfx::fill(&p, 584, 316) } else { gfx::inside(&p, 584, 316) }))
            });
            later(move |a| {
                if round != a.edit.round { return }
                match small {
                    Some(((w, h), t)) => {
                        (a.edit.pics[n].size, a.edit.pics[n].bytes) = (format!("{w} × {h}"), Some(bytes));
                        let mut row = a.pic_row(n, false);
                        if let Value::Struct(s) = &mut row { s.set_field("picture".into(), img(&t)) }
                        a.edit.rows.set_row_data(n, row);
                    }
                    None => a.pic_failed(n, &net::Error::Missing),
                }
                a.dress_edit();
            });
        }));
    }
    fn pic_row(&self, n: usize, chosen: bool) -> Value {
        let p = &self.edit.pics[n];
        let used = self.at(self.edit.id).and_then(|i| self.lib.games[i].from.get(TABS[self.edit.tab].name()));
        Value::Struct(Struct::from_iter([
            ("picture".into(), Value::Image(Default::default())), ("label".into(), Value::String(p.choice.label.as_str().into())), ("size".into(), Value::String(match self.sharp_from(n) { Some((w, h)) if !p.size.is_empty() => format!("{}, sharpened from {w} × {h}", p.size), _ => p.size.clone() }.into())),
            ("chosen".into(), Value::Bool(chosen || used.map_or(n == 0 && p.choice.url.is_empty(), |u| *u == p.choice.url))),
            ("gone".into(), Value::Bool(p.bytes.is_none() && p.size.is_empty())),
        ]))
    }
    /// The size it had, if picture `n` is the one in use and was sharpened.
    fn sharp_from(&self, n: usize) -> Option<(u32, u32)> {
        let (i, k) = (self.at(self.edit.id)?, *TABS.get(self.edit.tab)?);
        let f = self.files(i);
        // only the file in use was redrawn; it is always the first, until another one is chosen
        (n == 0 && self.edit.pics[0].bytes.as_ref()?.len() as u64 == f.path(k)?.metadata().ok()?.len()).then(|| f.before(k)).flatten().and_then(|p| art::Files::size_of(&p))
    }
    pub fn choose_pic(&mut self, n: usize) {
        let Some(p) = self.edit.pics.get(n) else { return };
        let (url, k) = (p.choice.url.clone(), TABS[self.edit.tab]);
        let Some(bytes) = p.bytes.clone() else {
            if !p.size.is_empty() && p.size != "Loading" { self.edit_tab(self.edit.tab) }
            return
        };
        self.use_picture(k, &bytes, url);
        for m in 0..self.edit.rows.row_count() { if let Some(Value::Struct(old)) = self.edit.rows.row_data(m) { let row = self.pic_row(m, false); self.edit.rows.set_row_data(m, keep_image(row, &old)) } }
    }
    fn use_picture(&mut self, k: Kind, bytes: &[u8], url: String) {
        let Some(i) = self.at(self.edit.id) else { return };
        if let Err(e) = self.files(i).put(k, bytes) { return self.say(&format!("That did not work: {e}")) }
        self.lib.games[i].from.insert(k.name().into(), url);
        self.new_pictures(i);
        self.save();
    }
    // ---- blurry pictures
    /// Settings > Pictures: for all games at once.
    pub fn sharpen_lines(&self) -> Vec<super::settings::Line> {
        use super::settings::{button, choice, switch};
        let what = "Real-ESRGAN draws the missing detail on your own graphics card. Small covers and backgrounds then look sharp instead of blurry.";
        if !SHARPENER.here() { return vec![button("Sharpen blurry pictures", &format!("{what} A free program from github.com/xinntao ({} MB). Turning it on sharpens the small pictures of all games. For one picture only, use Edit on that game.", SHARPENER.mb), "Download and turn on", |a| a.with_tool(&SHARPENER, |a| { a.s.sharpen = true; a.save(); a.sharpen_all(true) }))] }
        let n = |k: Kind| { let f = (0..self.lib.games.len()).map(|i| self.files(i)).filter(|f| f.path(k).is_some()).collect::<Vec<_>>(); (f.iter().filter(|f| f.before(k).is_some()).count(), f.len()) };
        let ((c, of_c), (b, of_b)) = (n(Kind::Cover), n(Kind::Back));
        vec![
            switch("Sharpen blurry pictures by itself", &format!("{what} {}", if self.s.sharpen { "On: this covers all games, also ones you add later. Pictures that are already large enough are left alone." } else { "Off: pictures stay as they were downloaded. You can still sharpen a single one in Edit on its game." }), self.s.sharpen, |a, on| { a.s.sharpen = on; if on { a.sharpen_all(true) } }),
            choice("Sharpened now", &format!("{c} of {of_c} covers and {b} of {of_b} backgrounds. Edit on a game shows which of its pictures are. \"Undo all\" brings back every original and turns the switch above off."), ["Sharpen all small ones once", "Undo all"], -1, |a, k| if k == 0 { a.sharpen_all(true) } else { a.s.sharpen = false; a.sharpen_none() }).wide(),
        ]
    }
    /// Every original comes back.
    fn sharpen_none(&mut self) {
        if !self.keep { return }
        let list: Vec<_> = (0..self.lib.games.len()).map(|i| (self.lib.games[i].id, self.files(i))).collect();
        std::thread::spawn(move || {
            let mut n = 0;
            for (id, f) in list {
                let mut any = false;
                for k in TABS { if let Some(b) = f.before(k).and_then(|p| std::fs::read(p).ok()) { match f.put(k, &b) { Ok(()) => { n += 1; any = true } Err(e) => data::log(&format!("original {}: {e}", k.name())) } } }
                if any { later(move |a| if let Some(i) = a.at(id) { a.new_pictures(i) }) }
            }
            later(move |a| { a.say(&if n == 0 { "No picture was sharpened".into() } else { format!("{n} original picture{} back", if n == 1 { " is" } else { "s are" }) }); a.dress_settings() });
        });
    }
    /// What the picture in use is: as it came, or redrawn.
    fn pic_story(&self) -> String {
        let (Some(i), Some(&k)) = (self.at(self.edit.id), TABS.get(self.edit.tab)) else { return String::new() };
        let (f, what) = (self.files(i), k.name_to_read());
        let size = |p: Option<PathBuf>| p.and_then(|p| art::Files::size_of(&p)).map(|(w, h)| format!("{w} × {h}"));
        let Some(now) = size(f.path(k)) else { return format!("This game has no {what} yet. Choose one below.") };
        if let Some(old) = size(f.before(k)) { return format!("The {what} in use is sharpened: it was {old} and was redrawn as {now}. \"Undo sharpening\" brings the original back.") }
        if self.edit.sharpening == Some(self.edit.id) { return format!("Redrawing this {what}. This takes a few seconds.") }
        format!("The {what} in use is the original, {now}, not sharpened.{}", match k {
            Kind::Logo => "",
            _ if f.small(k, self.screen.1) => " It is small for your screen and may look blurry. The button below sharpens only this one picture.",
            _ => " It is large enough for your screen.",
        })
    }
    /// Every cover and background that is too small for this screen.
    fn sharpen_all(&mut self, loud: bool) {
        if !self.keep || !SHARPENER.here() { return }
        let (list, screen): (Vec<_>, _) = ((0..self.lib.games.len()).map(|i| (self.lib.games[i].id, self.files(i))).collect(), self.screen.1);
        std::thread::spawn(move || {
            let todo: Vec<_> = list.iter().flat_map(|(id, f)| [Kind::Cover, Kind::Back].map(|k| (*id, f, k))).filter(|(_, f, k)| f.small(*k, screen)).collect();
            if todo.is_empty() { if loud { later(|a| a.say("No picture is too small for your screen")) } return }
            let (job, mut bad) = (Job::steps("Making pictures sharper", todo.len(), "pictures"), 0);
            for (id, f, k) in &todo {
                if let Err(e) = f.sharpen(*k) { bad += 1; data::log(&format!("sharper {}: {e}", k.name())) }
                job.step();
                let id = *id;
                later(move |a| if let Some(i) = a.at(id) { a.new_pictures(i) });
            }
            let n = todo.len() - bad;
            later(move |a| { a.dress_settings(); a.say(&if bad == 0 { format!("{n} picture{} made sharper", if n == 1 { "" } else { "s" }) } else { format!("{bad} pictures could not be made sharper") }) });
        });
    }
    /// The button under the pictures: sharper, or back to how it was.
    pub fn sharpen_one(&mut self) {
        if !SHARPENER.here() { self.say("Downloading Real-ESRGAN"); return self.with_tool(&SHARPENER, |a| a.sharpen_one()) }
        let (Some(i), Some(&k), None) = (self.at(self.edit.id), TABS.get(self.edit.tab), self.edit.sharpening) else { return };
        let (id, f) = (self.edit.id, self.files(i));
        self.edit.sharpening = Some(id);
        self.dress_edit();
        std::thread::spawn(move || {
            let r = match f.before(k) { Some(p) => std::fs::read(p).map_err(|e| e.to_string()).and_then(|b| f.put(k, &b)), None => { let _job = Job::new("Making the picture sharper"); f.sharpen(k) } };
            later(move |a| {
                a.edit.sharpening = None;
                if let Err(e) = r { a.say(&format!("That did not work: {e}")) }
                if let Some(i) = a.at(id) { a.new_pictures(i) }
                if a.edit.id == id && a.popup == "edit" && TABS.get(a.edit.tab) == Some(&k) { a.edit_tab(a.edit.tab) } else { a.dress_edit() }
            });
        });
    }
    fn saves_anew(&mut self) { self.forget_saves(); self.look_for_saves() }
    /// A picture of the player's own, from the file window or dropped on the pop-up.
    pub fn own_picture(&mut self, p: PathBuf) {
        let Some(&k) = TABS.get(self.edit.tab) else { return self.say("Open the tab this picture is for, then drop it again") };
        match std::fs::read(&p) {
            Ok(b) => { self.use_picture(k, &b, String::new()); self.edit_tab(self.edit.tab) }
            Err(e) => self.say(&format!("{} cannot be read: {e}", p.display())),
        }
    }

    // ---- which game this is on Steam
    pub fn find_on_steam(&mut self, words: &str) {
        let name = self.at(self.edit.id).map_or(String::new(), |i| self.lib.games[i].name.clone());
        let words = if words.trim().is_empty() { &name } else { words };
        self.set("steam-words", Value::String(words.into()));
        self.set("steam-open", Value::Bool(true));
        let (words, id) = (words.to_string(), self.edit.id);
        let _ = self.net.send(Box::new(move || {
            let r = art::search(&words);
            later(move |a| {
                if a.edit.id != id { return }
                match r { Ok(m) => a.edit.matches = m.into_iter().take(8).collect(), Err(e) => a.say(&format!("Steam cannot be reached: {e}")) }
                a.dress_edit();
            });
        }));
    }
    pub fn choose_steam(&mut self, n: usize) {
        let (Some(i), Some((id, _))) = (self.at(self.edit.id), self.edit.matches.get(n).cloned()) else { return };
        let files = self.files(i);
        let g = &mut self.lib.games[i];
        (g.steam, g.looked_up) = (Some(id), false);
        self.about_id = None;
        // pictures of the wrong game go, the player's own stay
        for k in TABS { if g.from.get(k.name()).is_some_and(|u| !u.is_empty()) { g.from.remove(k.name()); if let Some(p) = files.path(k) { let _ = std::fs::remove_file(p); } } }
        self.edit.matches.clear();
        self.set("steam-open", Value::Bool(false));
        self.new_pictures(i);
        self.fetch_missing();
        self.edit_tab(self.edit.tab);
        self.save();
    }

    pub fn dress_edit(&self) {
        self.set("pics", Value::Model(ModelRc::from(self.edit.rows.clone())));
        self.set("edit-tab", num(self.edit.tab as f32));
        let story = self.pic_story();
        self.set("edit-note", Value::String(if self.edit.tab == GAME { "Every change is kept at once." } else if self.edit.tab == SAVES { "Only about this game. Settings > Backup shows all of them." } else if self.edit.tab == MUSIC { "Search YouTube, listen, and choose the one to download." } else { &story }.into()));
        self.set("steam-matches", add::texts(self.edit.matches.iter().map(|m| m.1.clone())));
        let page = self.at(self.edit.id).and_then(|i| self.lib.games[i].steam).map_or("Not matched with a game on Steam".into(), |id| format!("Steam game {id}"));
        self.set("steam-page", Value::String(page.into()));
        let word = match (self.at(self.edit.id), TABS.get(self.edit.tab)) {
            _ if self.edit.sharpening.is_some() => "Working".into(),
            (Some(i), Some(&k)) if self.keep => { let f = self.files(i); if f.path(k).is_none() { String::new() } else if f.before(k).is_some() { "Undo sharpening".into() } else { format!("Sharpen this {}{}", k.name_to_read(), if SHARPENER.here() { String::new() } else { format!(" ({} MB download)", SHARPENER.mb) }) } }
            _ => String::new(),
        };
self.set("sharp-word", Value::String(word.into()));
    }
}
/// The same row with the picture it already had.
pub fn keep_image(mut row: Value, old: &Struct) -> Value {
    if let (Value::Struct(s), Some(p)) = (&mut row, old.get_field("picture")) { s.set_field("picture".into(), p.clone()) }
    row
}
