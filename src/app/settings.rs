//! Settings: every line is a question with a few answers. A change shows at once.
use super::*;
use crate::{art, shell, update};

pub enum Got { Pick(usize), Text(String) }
enum Kind { /** the answers, and which one it is now */ Choice(Vec<String>, i32), /** less, the value, more */ Step(String), Text(String), /** known while it is typed, for a button beside it; true: shown as dots */ Paste(String, bool), /** the title of the lines below it */ Head }
pub struct Line { label: String, note: String, kind: Kind, /** answers below the words */ wide: bool, /** this answer is asked twice */ risky: Option<usize>, /** the answers are a list that opens */ drop: bool, /** buttons beside a field, and what it says while it is empty */ beside: Vec<String>, hint: String, picture: Option<Image>, act: Box<dyn Fn(&mut App, Got)> }
impl Line {
    fn new(label: &str, note: &str, kind: Kind, act: impl Fn(&mut App, Got) + 'static) -> Self { Self { label: label.into(), note: note.into(), kind, wide: false, risky: None, drop: false, beside: vec![], hint: String::new(), picture: None, act: Box::new(act) } }
    pub fn add_beside(&mut self, word: &str) { self.beside.push(word.into()) }
    pub fn wide(mut self) -> Self { self.wide = true; self }
    pub fn drop(mut self) -> Self { self.drop = true; self }
    /// Every answer is asked twice.
    pub fn always_risky(self) -> Self { self.risky(usize::MAX) }
    pub fn risky(mut self, k: usize) -> Self { self.risky = Some(k); self }
}

pub fn choice<S: Into<String>>(label: &str, note: &str, options: impl IntoIterator<Item = S>, now: i32, act: impl Fn(&mut App, usize) + 'static) -> Line {
    Line::new(label, note, Kind::Choice(options.into_iter().map(Into::into).collect(), now), move |a, g| if let Got::Pick(k) = g { act(a, k) })
}
pub fn button(label: &str, note: &str, word: &str, act: impl Fn(&mut App) + 'static) -> Line { choice(label, note, [word], -1, move |a, _| act(a)) }
/// Only words.
pub fn info(label: &str, note: &str) -> Line { choice(label, note, [""; 0], -1, |_, _| {}) }
/// One button that says how it is now.
pub fn switch(label: &str, note: &str, on: bool, act: impl Fn(&mut App, bool) + 'static) -> Line { choice(label, note, [if on { "On" } else { "Off" }], -1, move |a, _| act(a, !on)) }
/// Off, or on in a window, in full screen or in both.
fn places(label: &str, on: bool, only: u8, of: fn(&mut Settings) -> (&mut bool, &mut u8)) -> Line {
    choice(label, "", ["Off", "Window", "Full screen", "Both"], if !on { 0 } else if only == 0 { 3 } else { only as i32 }, move |a, k| { let (on, only) = of(&mut a.s); (*on, *only) = (k > 0, k as u8 % 3) })
}
/// Hears every change at once, so it needs no Enter. It must not dress the lines: the player is still typing.
pub fn paste(label: &str, note: &str, now: &str, dots: bool, act: impl Fn(&mut App, String) + 'static) -> Line { Line::new(label, note, Kind::Paste(now.into(), dots), move |a, g| if let Got::Text(t) = g { act(a, t) }) }
/// A field with a button beside it. Hears every change like `paste`, and the button as `Got::Pick`.
pub fn field(label: &str, hint: &str, now: &str, word: &str, act: impl Fn(&mut App, Got) + 'static) -> Line { let mut l = Line::new(label, "", Kind::Paste(now.into(), false), act); (l.beside, l.hint) = (vec![word.into()], hint.into()); l }
/// What the lines below it have in common.
pub fn head(label: &str) -> Line { Line::new(label, "", Kind::Head, |_, _| {}) }
/// `act` gets -1 or 1.
pub fn step(label: &str, note: &str, now: String, act: impl Fn(&mut App, f64) + 'static) -> Line { Line::new(label, note, Kind::Step(now), move |a, g| if let Got::Pick(k) = g { act(a, if k == 0 { -1. } else { 1. }) }) }
pub fn text(label: &str, note: &str, now: &str, act: impl Fn(&mut App, String) + 'static) -> Line { Line::new(label, note, Kind::Text(now.into()), move |a, g| if let Got::Text(t) = g { act(a, t) }) }
fn percent(v: f64) -> String { format!("{:.0}%", v * 100.) }
/// One step further, on a round number, inside its limits.
fn go(v: f64, by: f64, min: f64, max: f64) -> f64 { (((v + by) / by.abs()).round() * by.abs()).clamp(min, max) }
/// The next size up, with one word for it.
pub(super) fn mb(n: u64) -> String { if n >= 1 << 30 { format!("{:.1} GB", n as f64 / (1u64 << 30) as f64) } else { format!("{} MB", (n + (1 << 19)) >> 20) } }

const HUES: [(&str, i32); 9] = [("From each cover", -1), ("Blue", 210), ("Teal", 175), ("Green", 130), ("Yellow", 48), ("Orange", 25), ("Red", 0), ("Pink", 330), ("Purple", 270)];
/// The sections: name, lines, and what "Reset to default" puts back.
type Part = (&'static str, fn(&App) -> Vec<Line>, Option<fn(&mut Settings, Settings)>);
pub(super) const PARTS: &[Part] = &[
    ("Themes", App::theme_lines, None),
    ("Look", App::look_lines, Some(|s, d| {
        (s.edge, s.accent, s.cover, s.row, s.names, s.hours, s.blur, s.dark, s.size) = (d.edge, d.accent, d.cover, d.row, d.names, d.hours, d.blur, d.dark, d.size);
        (s.speed, s.calm, s.shine, s.orbit, s.camera, s.panels) = (d.speed, d.calm, d.shine, d.orbit, d.camera, d.panels.clone())
    })),
    ("Music and trailers", App::media_lines, Some(|s, d| {
        (s.trailer_volume, s.muted, s.music, s.music_volume, s.clicks) = (d.trailer_volume, d.muted, d.music, d.music_volume, d.clicks);
        (s.trailers_only, s.music_only, s.clicks_only) = (d.trailers_only, d.music_only, d.clicks_only);
        (s.trailers, s.trailer_delay, s.keep_trailers, s.hover_music, s.hover_trailer) = (d.trailers, d.trailer_delay, d.keep_trailers, d.hover_music, d.hover_trailer)
    })),
    ("Controls", App::control_lines, Some(|s, d| (s.icons, s.repeat_after, s.repeat_every, s.rumble, s.keys, s.pads) = (d.icons, d.repeat_after, d.repeat_every, d.rumble, d.keys, d.pads))),
    ("Library", App::library_lines, Some(|s, d| (s.look_at_start, s.sort) = (d.look_at_start, d.sort))),
    ("Pictures", App::picture_lines, Some(|s, d| s.grid_first = d.grid_first)),
    ("Backup", App::backup_lines, None),
    ("Storage", App::storage_lines, None),
    ("App", App::app_lines, Some(|s, d| (s.starts, s.pad_full, s.tray, s.while_playing) = (d.starts, d.pad_full, d.tray, d.while_playing))),
    ("About", App::about_lines, None),
];

impl App {
    fn look_lines(&self) -> Vec<Line> {
        vec![
            head("Everywhere"),
            choice("Accent color", "", HUES.map(|h| h.0), HUES.iter().position(|h| h.1 == self.s.accent).map_or(-1, |n| n as i32), |a, k| a.s.accent = HUES[k].1).drop(),
            step("Size of everything", "", percent(self.s.size), |a, by| a.s.size = go(a.s.size, by * 0.1, 0.8, 1.5)),
            switch("Names of games", "", self.s.names, |a, on| a.s.names = on), switch("Hours played", "", self.s.hours, |a, on| a.s.hours = on),
            head("Movement"),
            step("Speed", "", percent(self.s.speed), |a, by| a.s.speed = go(a.s.speed, by * 0.1, 0.5, 1.5)),
            choice("Scrolling", "", ["Soft", "Normal", "Quick"], self.s.camera as i32, |a, k| a.s.camera = k as u8),
            choice("Reduce motion", "", ["Like Windows", "On", "Off"], match self.s.calm { None => 0, Some(true) => 1, _ => 2 }, |a, k| a.s.calm = [None, Some(true), Some(false)][k]),
            head("Glow in a window"),
            step("Size of covers", "", format!("{:.0} px", self.s.cover), |a, by| a.s.cover = go(a.s.cover, by * 10., 120., 300.)),
            step("Background blur", "", format!("{:.0} px", self.s.blur), |a, by| a.s.blur = go(a.s.blur, by * 10., 10., 100.)),
            step("Background darkness", "", percent(self.s.dark), |a, by| a.s.dark = go(a.s.dark, by * 0.04, 0.2, 0.96)),
            head("Glow in full screen"),
            step("Size of covers", "", format!("{:.0} px", self.s.row), |a, by| a.s.row = go(a.s.row, by * 10., 150., 300.)),
            choice("Light around the game", "", ["Light", "Spill", "Combined"], self.s.edge as i32, |a, k| a.s.edge = k as u8),
            switch("Light crosses the cover", "", self.s.shine, |a, on| a.s.shine = on),
            switch("Light keeps circling", "", self.s.orbit, |a, on| a.s.orbit = on),
        ]
    }
    fn media_lines(&self) -> Vec<Line> {
        let (note, word) = match &self.tunes.all { Some((n, of, _)) => (format!("{n} of {of} games"), "Stop"), None => (String::new(), "Download") };
        vec![
            head("Music"),
            places("Music", self.s.music, self.s.music_only, |s| (&mut s.music, &mut s.music_only)),
            step("Volume", "", percent(self.s.music_volume), |a, by| a.s.music_volume = go(a.s.music_volume, by * 0.1, 0.1, 1.)),
            switch("Play while choosing in full screen", "", self.s.hover_music, |a, on| a.s.hover_music = on),
            head("Trailers"),
            places("Trailers", self.s.trailers, self.s.trailers_only, |s| (&mut s.trailers, &mut s.trailers_only)),
            switch("Sound", "", !self.s.muted, |a, on| a.s.muted = !on),
            step("Volume", "", percent(self.s.trailer_volume), |a, by| a.s.trailer_volume = go(a.s.trailer_volume, by * 0.1, 0.1, 1.)),
            step("Start after", "", format!("{} s", self.s.trailer_delay), |a, by| a.s.trailer_delay = go(a.s.trailer_delay, by * 0.5, 0.5, 5.)),
            switch("Play while choosing in full screen", "", self.s.hover_trailer, |a, on| a.s.hover_trailer = on),
            switch("Keep watched trailers on this PC", "", self.s.keep_trailers, |a, on| a.s.keep_trailers = on),
            head("Every game"),
            button("All trailers and music", &note, word, App::download_all),
            head("Launcher"),
            places("Small sounds", self.s.clicks, self.s.clicks_only, |s| (&mut s.clicks, &mut s.clicks_only)),
        ]
    }
    fn library_lines(&self) -> Vec<Line> {
        let mut v = vec![head("Game folders")];
        for p in self.lib.folders.iter().cloned() { v.push(button(&p.display().to_string(), "", "Remove", move |a| a.folder(p.clone(), false))) }
        v.push(button("Another folder", "", "Add", |a| a.choose_path(true, |a, p| { a.folder(p, true); a.dress_settings() })));
        v.push(head("New games"));
        v.push(switch("Look at every start", "", self.s.look_at_start, |a, on| a.s.look_at_start = on));
        v.push(button("Look for new games", "", "Look now", |a| { let (w, h) = a.size(); a.action("add", [w / 2., h / 2.]) }));
        if !self.lib.ignored.is_empty() {
            v.push(head("Left out"));
            for (k, p) in self.lib.ignored.iter().enumerate() { v.push(button(&p.display().to_string(), "", "Offer again", move |a| { if k < a.lib.ignored.len() { a.lib.ignored.remove(k); } a.look_for_games() })) }
        }
        v.push(head("Games"));
        v.push(choice("Sort by", "", ["Last played", "Name", "Playtime"], self.s.sort as i32, |a, k| a.s.sort = [Sort::Played, Sort::Name, Sort::Playtime][k]));
        let hidden = self.lib.games.iter().filter(|g| g.hidden).count();
        if hidden > 0 { v.push(button("Hidden games", &hidden.to_string(), "Show", |a| { a.close_popup(); if a.show != Show::Hidden { a.show(Show::Hidden) } })) }
        v.push(button("Hours from Playnite", "", "Copy", App::copy_playnite));
        v
    }
    fn picture_lines(&self) -> Vec<Line> {
        let first = |label, n: usize| choice(label, "", ["Steam first", "SteamGridDB first"], self.s.grid_first[n] as i32, move |a, k| a.s.grid_first[n] = k == 1);
        let mut v = vec![head("SteamGridDB")];
        if art::grid_key().is_some() {
            v.push(button("Key", "", "Remove", |a| if let Err(e) = art::set_grid_key("") { a.say(&e) }));
            v.extend([first("Covers", 1), first("Backgrounds", 0), first("Logos", 2)]);
        } else {
            let mut key = Line::new("Key", "", Kind::Text(String::new()), |a, g| match g { Got::Text(t) => a.new_grid_key(t), Got::Pick(_) => if let Err(e) = shell::start("https://www.steamgriddb.com/profile/preferences/api", "") { a.say(&e) } });
            key.beside = vec!["Get a free one".into()];
            v.push(key);
        }
        v.push(head("All games"));
        v.push(choice("Pictures", "", ["Get missing ones", "Get all again"], -1, |a, k| { a.fetch_again(k == 1); a.say("Looking for pictures") }));
        v.push(head("Blurry pictures"));
        v.extend(self.sharpen_lines());
        v
    }
    fn new_grid_key(&mut self, t: String) {
        if t.trim().is_empty() { return }
        std::thread::spawn(move || {
            // only a key that works is kept
            let r = art::try_grid_key(&t).map_err(|e| if e == crate::net::Error::Missing { "SteamGridDB does not know this key".to_string() } else { format!("SteamGridDB: {e}") }).and_then(|_| art::set_grid_key(&t));
            edit::later(move |a| { match r { Ok(()) => { a.say("The key works"); a.fetch_again(false) } Err(e) => a.say(&e) } a.dress_settings() });
        });
    }
    /// How much the launcher keeps, counted beside.
    pub fn count_used(&mut self) {
        self.used = None;
        std::thread::spawn(|| {
            fn all(d: &std::path::Path, add: &mut impl FnMut(&std::path::Path, u64)) { for e in std::fs::read_dir(d).into_iter().flatten().flatten() { let p = e.path(); if p.is_dir() { all(&p, add) } else { add(&p, e.metadata().map_or(0, |m| m.len())) } } }
            let mut n = [0u64; 4];
            all(&data::dir().join("art"), &mut |p, z| {
                let has = |w: &str| p.parent().is_some_and(|d| d.components().any(|c| c.as_os_str() == w));
                n[if has("made") { 3 } else if has("trailer") { 1 } else if p.file_stem().is_some_and(|s| s == "music") { 2 } else { 0 }] += z
            });
            edit::later(move |a| { a.used = Some(n); a.dress_settings() });
        });
    }
    /// Copies made from the originals, and descriptions: all come back by themselves.
    pub fn clear_made(&mut self) {
        if self.keep { for i in 0..self.lib.games.len() { let _ = std::fs::remove_dir_all(self.files(i).dir().join("made")); } }
        if self.keep { let _ = std::fs::remove_dir_all(crate::music::tried()); }
        self.count_used();
    }
    fn control_lines(&self) -> Vec<Line> {
        let mut v = vec![
            head("Controller"),
            choice("Button pictures", "", ["Automatic", "Xbox", "PlayStation"], self.s.icons as i32, |a, k| a.s.icons = k as u8),
            switch("Vibration", "", self.s.rumble, |a, on| a.s.rumble = on),
            head("Holding a direction"),
            step("Repeat after", "", format!("{:.0} ms", self.s.repeat_after * 1000.), |a, by| a.s.repeat_after = go(a.s.repeat_after, by * 0.02, 0.2, 0.8)),
            step("Then every", "", format!("{:.0} ms", self.s.repeat_every * 1000.), |a, by| a.s.repeat_every = go(a.s.repeat_every, by * 0.01, 0.05, 0.2)),
            head("Keyboard and controller"),
        ];
        for (n, x) in keys::ACTIONS.iter().enumerate() {
            let wait = self.catching.filter(|c| c.0 == n).map(|c| c.1);
            let word = |pad: bool| if wait == Some(pad) { "Press it now".into() } else { let b = self.bound(x.0, pad); if b.is_empty() { if pad { "No button" } else { "No key" }.into() } else if pad { keys::pad_name(b, self.like_sony()).into() } else { b.to_string() } };
            v.push(choice(x.1, "", [word(false), word(true)], wait.map_or(-1, |p| p as i32), move |a, k| a.catch(n, k == 1)));
        }
        v
    }
    fn app_lines(&self) -> Vec<Line> {
        vec![
            head("Starting"),
            switch("Start with Windows", "", shell::starts_with_windows(), |a, on| if let Err(e) = shell::start_with_windows(on) { a.say(&format!("Windows did not allow it: {}", e.message())) }),
            choice("Open", "", ["Like last time", "In a window", "In full screen"], self.s.starts as i32, |a, k| a.s.starts = k as u8),
            switch("Full screen when a controller is used", "", self.s.pad_full, |a, on| a.s.pad_full = on),
            head("Closing"),
            choice("When a game starts", "", ["Close", "Minimize", "Stay"], self.s.while_playing as i32, |a, k| a.s.while_playing = k as u8),
            switch("Closing leaves an icon beside the clock", "", self.s.tray, |a, on| a.s.tray = on),
        ]
    }
    fn theme_lines(&self) -> Vec<Line> {
        let used = |label, full: bool, now: &str| {
            let t = self.themes_for(full);
            let at = t.iter().position(|x| x.0 == now).map_or(-1, |n| n as i32);
            choice(label, "", t.iter().map(|x| x.1.clone()).collect::<Vec<_>>(), at, move |a, k| *(if full { &mut a.s.theme_full } else { &mut a.s.theme_normal }) = t[k].0.clone()).drop()
        };
        let mut v = vec![head("In use"), used("In a window", false, &self.s.theme_normal), used("In full screen", true, &self.s.theme_full), head("On this PC")];
        for (key, t) in &self.themes {
            let mut words = vec![];
            if t.wrong.is_empty() { words.push("Make a copy") }
            if !t.ours { words.push("Remove") }
            let by = [t.info.maker.as_str(), &if t.info.version.is_empty() { String::new() } else { format!("version {}", t.info.version) }].iter().filter(|x| !x.is_empty()).map(|x| x.to_string()).collect::<Vec<_>>().join(", ");
            let (note, remove, key) = (if t.wrong.is_empty() { by } else { format!("Does not work: {}", t.wrong.lines().next().unwrap_or("")) }, t.wrong.is_empty() as usize, key.clone());
            let mut l = choice(&t.info.name, &note, words, -1, move |a, k| if k < remove { a.copy_theme(&key) } else { a.remove_theme(&key) });
            if !t.ours { l = l.risky(remove) }
            l.picture = Some(t.dir.join("preview.jpg")).filter(|p| p.exists()).and_then(|p| Image::load_from_path(&p).ok());
            v.push(l);
        }
        let folder = || { let d = data::dir().join("themes"); let _ = std::fs::create_dir_all(&d); d };
        v.push(head("More"));
        v.push(choice("Add a theme", "", ["From a zip file", "From a folder"], -1, |a, k| a.choose_path(k == 1, |a, p| a.add_theme(p))));
        v.push(choice("Make your own", "", ["Show me how", "Open the folder", "Reload"], -1, move |a, k| match k {
            0 => { let d = data::dir().join("make-a-theme"); match super::themes::kit(&d) { Ok(()) => shell::open(&d), Err(e) => a.say(&format!("It could not be made: {e}")) } }
            1 => shell::open(&folder()),
            _ => a.reload_themes(),
        }));
        v
    }
    fn about_lines(&self) -> Vec<Line> {
        let mut v = vec![head("Version")];
        let now = concat!("Gameluncher ", env!("CARGO_PKG_VERSION"));
        if update::possible() {
            v.push(match &self.newer { _ if self.updating => button(now, "", "Updating", |_| {}), Some(n) => button(now, &format!("Version {} is ready", n.version), "Update", App::update), None => button(now, "", "Look for updates", |a| a.look_for_update(true)) });
            v.push(switch("Look for updates by itself", "", self.s.updates, |a, on| a.s.updates = on));
        } else { v.push(info(now, "")) }
        v.push(head("Files"));
        v.push(choice("The launcher's own files", &data::dir().display().to_string(), ["Open the folder", "Open the log"], -1, |_, k| shell::open(&if k == 0 { data::dir().to_path_buf() } else { data::dir().join("log.txt") })));
        v.push(head("Made with"));
        v.push(button("The work of many others", "", "Licenses", |_| shell::open(&root().join("docs/licenses.txt"))));
        v
    }

    /// The lines on the screen now: a section of Settings, or the Game tab of Edit.
    fn lines(&self) -> Vec<Line> { match self.popup { "edit" if self.edit.tab == edit::SAVES => self.save_lines(), "edit" => self.game_lines(), "ask" => self.ask_lines(), _ => PARTS[self.part].1(self) } }
    /// Rows change in place, so the focus and a half written text stay where they are.
    pub fn dress_settings(&self) {
        let v: Vec<Value> = self.lines().into_iter().enumerate().map(|(n, l)| {
            let (kind, mut options, now, text) = match l.kind { Kind::Head => ("head", vec![], 0, String::new()), Kind::Choice(o, n) => (if l.drop { "drop" } else { "choice" }, o, n, String::new()), Kind::Step(t) => ("step", vec![], 0, t), Kind::Text(t) => ("text", l.beside, 0, t), Kind::Paste(t, dots) => (if dots { "secret" } else { "paste" }, l.beside, 0, t) };
            if let Some((line, k)) = self.sure && line == n && let Some(o) = options.get_mut(k) { *o = "Really?".into() }
            Value::Struct(Struct::from_iter([
                ("kind".into(), Value::String(kind.into())), ("label".into(), Value::String(l.label.into())), ("note".into(), Value::String(l.note.into())), ("options".into(), add::texts(options)), ("value".into(), num(now as f32)), ("text".into(), Value::String(text.into())), ("hint".into(), Value::String(l.hint.into())),
                ("wide".into(), Value::Bool(l.wide)), ("pictured".into(), Value::Bool(l.picture.is_some())), ("picture".into(), Value::Image(l.picture.unwrap_or_default())),
            ]))
        }).collect();
        if v.len() == self.setting_rows.row_count() { for (i, x) in v.into_iter().enumerate() { self.setting_rows.set_row_data(i, x) } } else { self.setting_rows.set_vec(v) }
        self.set("settings", Value::Model(ModelRc::from(self.setting_rows.clone())));
        self.set("settings-parts", add::texts(PARTS.iter().map(|p| p.0.to_string())));
        self.set("settings-part", num(self.part as f32));
        self.set("settings-reset", Value::Bool(PARTS[self.part].2.is_some()));
        self.set("settings-about", Value::Bool(PARTS[self.part].0 == "About"));
    }
    /// Other lines than before: none of the old ones stays.
    pub fn fresh_lines(&mut self) {
        (self.sure, self.catching) = (None, None);
        self.menu_shut();
        self.setting_rows.set_vec(vec![]);
        self.dress_settings();
    }
    pub fn settings_to(&mut self, n: usize) {
        self.part = n.min(PARTS.len() - 1);
        match PARTS[self.part].0 { "Storage" => { self.count_used(); self.count_sizes() } "Backup" => self.look_for_libraries(), _ => {} }
        self.fresh_lines();
    }
    pub fn settings_named(&mut self, part: &str) { self.settings_to(PARTS.iter().position(|p| p.0 == part).unwrap_or(0)) }
    pub fn answered(&mut self, line: usize, got: Got) {
        let mut l = self.lines();
        if line >= l.len() { return }
        let l = l.swap_remove(line);
        if matches!((&l.kind, &got), (Kind::Paste(..), Got::Text(_))) { return (l.act)(self, got) }
        if let Got::Pick(k) = got && (l.risky == Some(k) || l.risky == Some(usize::MAX)) && self.sure != Some((line, k)) { self.sure = Some((line, k)); return self.dress_settings() }
        self.sure = None;
        let old = self.s.clone();
        (l.act)(self, got);
        self.apply(&old);
        self.dress_settings();
        self.save();
    }
    // ---- a list that opens over everything
    /// The button of line `i` is at `at`: x, y, width, height.
    pub fn menu_open(&mut self, i: usize, at: [f32; 4]) {
        let Some(l) = self.lines().into_iter().nth(i) else { return };
        let Kind::Choice(_, now) = l.kind else { return };
        for (n, v) in ["menu-x", "menu-y", "menu-w", "menu-h"].iter().zip(at) { self.set(n, num(v)) }
        self.menu = Some((i, l.label));
        self.set("menu", num(i as f32));
        self.before.push(self.focus.clone());
        self.focus(&format!("menu-{}", now.max(0)));
    }
    pub fn menu_shut(&mut self) {
        if self.menu.take().is_none() { return }
        self.set("menu", num(-1.));
        let f = self.before.pop().unwrap_or_default();
        self.focus(&f);
    }
    pub fn menu_pick(&mut self, k: usize) {
        let Some((i, label)) = self.menu.clone() else { return };
        self.menu_shut();
        // the lines may have changed since it opened: never answer for another one
        if self.lines().get(i).is_some_and(|l| l.label == label) { self.answered(i, Got::Pick(k)) }
    }
    pub fn reset_part(&mut self) {
        let Some(f) = PARTS[self.part].2 else { return };
        let old = self.s.clone();
        f(&mut self.s, Settings::default());
        self.apply(&old);
        self.fresh_lines();
        self.save();
    }
    /// Makes everything on the screen follow the settings that differ from `old`.
    pub fn apply(&mut self, old: &Settings) {
        let new = self.s.clone();
        if new == *old { return }
        self.dress_looks();
        if new.accent != old.accent { for i in 0..self.games.len() { self.paint(i) } }
        if new.blur != old.blur {
            self.backs.retain(|k, _| k.1 != Cut::Soft);
            self.back_order.retain(|k| k.1 != Cut::Soft);
            self.asked.retain(|k| k.1 != Cut::Soft);
            if self.cut() == Cut::Soft { self.back_shown = None; self.back() }
        }
        if new.row != old.row { self.make_rims() }
        // Spill's light reaches further and needs its own picture
        if self.sharp != self.sharpness() || (new.edge > 0) != (old.edge > 0) { self.sharp = self.sharpness(); for i in 0..self.games.len() { self.load_art(i) } }
        if new.size != old.size { self.rescale() }
        if new.sort != old.sort { self.sort(new.sort as i32) }
        if self.full && new.theme_full != old.theme_full || !self.full && new.theme_normal != old.theme_normal { self.mode(self.full) }
        if (new.muted, new.trailer_volume) != (old.muted, old.trailer_volume) { self.muted = new.muted; self.sound() }
        if new.trailers_in(self.full) != old.trailers_in(self.full) { self.page_game() }
        if (new.hover_music, new.hover_trailer) != (old.hover_music, old.hover_trailer) { self.rest() }
        if new.tray != old.tray && !self.driven { shell::tray(new.tray) }
        self.tune();
        self.follow(false);
    }

    // ---- a newer launcher
    pub fn updates_on(&mut self) { if self.s.updates && self.newer.is_none() { self.look_for_update(false) } launch::after(6 * 3_600_000, |a| a.updates_on()) }
    /// `loud`: the player asked, so every answer is shown.
    pub fn look_for_update(&mut self, loud: bool) {
        if !update::possible() { return }
        std::thread::spawn(move || {
            let r = update::look();
            edit::later(move |a| {
                match r {
                    Ok(Some(n)) => { a.tell(&format!("Version {} is ready. Update", n.version), "update"); a.newer = Some(n); a.dress_update() }
                    Ok(None) => if loud { a.say("This is the newest version") },
                    Err(e) => { data::log(&format!("looking for a new version: {e}")); if loud { a.say(&format!("Could not look for a new version: {e}")) } }
                }
                if a.popup == "settings" && a.popup_on { a.dress_settings() }
            });
        });
    }
    /// For looking at it in the test window.
    pub fn pretend_newer(&mut self) { self.newer = Some(Default::default()); self.dress_update(); self.dress_settings() }
    fn dress_update(&self) { self.set("update-word", Value::String(if self.updating { "Updating" } else if self.newer.is_some() { "Update" } else { "" }.into())) }
    /// The new version is downloaded beside. Its installer then asks this one to end, takes its place and starts it again.
    pub fn update(&mut self) {
        let Some(n) = self.newer.clone() else { return };
        if std::mem::replace(&mut self.updating, true) { return }
        self.dress_update();
        std::thread::spawn(move || {
            let r = update::fetch(&n).and_then(|p| std::process::Command::new(p).args(["--install", "--quiet"]).spawn().map(|_| ()).map_err(|e| e.to_string()));
            if let Err(e) = r { edit::later(move |a| { data::log(&format!("new version: {e}")); a.updating = false; a.dress_update(); a.dress_settings(); a.say(&format!("The update did not work: {e}")) }) }
        });
    }

    // ---- the whole library in one file
    pub fn back_up(&mut self, to: PathBuf) {
        self.save();
        self.say("Backing up");
        std::thread::spawn(move || {
            let (file, home) = (to.join(format!("Gameluncher {}.zip", data::today())), data::dir());
            let mut args: Vec<std::ffi::OsString> = vec!["-a".into(), "-cf".into(), file.clone().into(), "--exclude".into(), "*/made".into(), "--exclude".into(), "*/trailer".into(), "-C".into(), home.into()];
            args.extend(WHOLE.iter().filter(|n| home.join(n).exists()).map(|n| n.into()));
            let r = shell::tar(&args.iter().map(|a| a.as_os_str()).collect::<Vec<_>>());
            edit::later(move |a| a.say(&match r { Ok(()) => format!("Saved as {}", file.display()), Err(e) => format!("The backup did not work: {e}") }));
        });
    }
    /// What is replaced goes to the folder `replaced`, so a wrong file loses nothing.
    pub fn restore(&mut self, zip: PathBuf) {
        self.say("Restoring");
        std::thread::spawn(move || {
            let new = data::dir().join("restore");
            let _ = std::fs::remove_dir_all(&new);
            let r = std::fs::create_dir_all(&new).map_err(|e| e.to_string()).and_then(|_| shell::tar(&["-xf".as_ref(), zip.as_os_str(), "-C".as_ref(), new.as_os_str()]))
                .and_then(|_| if data::load::<Library>(&new.join("library.json")).games.is_empty() { Err("there is no library in it".into()) } else { Ok(()) });
            edit::later(move |a| {
                if let Err(e) = r { return a.say(&format!("This file cannot be restored: {e}")) }
                // music and trailers let go of their files first
                a.close_popup();
                a.launching = true;
                a.open_game(false);
                a.tune();
                launch::after(1500, move |a| {
                    let old = data::dir().join("replaced");
                    let _ = std::fs::remove_dir_all(&old);
                    match std::fs::create_dir_all(&old).and_then(|_| swap(data::dir(), &new, &old)) {
                        Ok(()) => shell::again(),
                        Err(e) => { a.launching = false; a.say(&format!("Nothing was restored: {e}")) }
                    }
                });
            });
        });
    }
}
const WHOLE: [&str; 4] = ["library.json", "settings.json", "art", "themes"];
/// Puts what is in `new` in place and what was there into `old`. If one thing fails, everything goes back.
fn swap(home: &std::path::Path, new: &std::path::Path, old: &std::path::Path) -> std::io::Result<()> {
    let mut done: Vec<(PathBuf, PathBuf)> = vec![];
    let r = WHOLE.iter().filter(|n| new.join(n).exists()).flat_map(|n| [(home.join(n), old.join(n)), (new.join(n), home.join(n))]).filter(|m| m.0.exists() || m.0.starts_with(new)).try_for_each(|m| { std::fs::rename(&m.0, &m.1)?; done.push(m); Ok(()) });
    if r.is_err() { for (from, to) in done.into_iter().rev() { let _ = std::fs::rename(to, from); } }
    r
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn steps_stay_round() {
        assert_eq!([go(0.3, 0.1, 0.1, 1.), go(0.1, -0.1, 0.1, 1.), go(1., 0.1, 0.1, 1.), go(0.33, 0.1, 0.1, 1.), go(1., -0.5, 0.5, 5.)].map(|v| (v * 100.).round()), [40., 10., 100., 40., 50.]);
        assert_eq!((go(172., 10., 120., 300.), go(172., -10., 120., 300.), mb(300 << 20), mb(3 << 29)), (180., 160., "300 MB".into(), "1.5 GB".into()));
    }
    #[test]
    fn a_restore_that_fails_changes_nothing() {
        let d = std::env::temp_dir().join(format!("gameluncher-swap-{}", std::process::id()));
        let (home, new, old) = (d.join("home"), d.join("new"), d.join("old"));
        for p in [&home, &new, &old] { std::fs::create_dir_all(p).unwrap(); }
        let read = |p: PathBuf| std::fs::read_to_string(p).unwrap_or_default();
        for (p, t) in [(home.join("library.json"), "mine"), (new.join("library.json"), "theirs"), (new.join("settings.json"), "s")] { std::fs::write(p, t).unwrap() }
        // something in the way of the second file
        std::fs::create_dir_all(home.join("settings.json/x")).unwrap();
        std::fs::create_dir_all(old.join("settings.json/x")).unwrap();
        assert!(swap(&home, &new, &old).is_err());
        assert_eq!((read(home.join("library.json")), read(new.join("library.json"))), ("mine".into(), "theirs".into()));
        std::fs::remove_dir_all(old.join("settings.json")).unwrap();
        swap(&home, &new, &old).unwrap();
        assert_eq!((read(home.join("library.json")), read(old.join("library.json")), read(home.join("settings.json"))), ("theirs".into(), "mine".into(), "s".into()));
        std::fs::remove_dir_all(d).unwrap();
    }
}
