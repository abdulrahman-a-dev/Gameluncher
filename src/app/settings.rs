//! Settings: every line is a question with a few answers. A change shows at once.
use super::*;

pub enum Got { Pick(usize), Text(String) }
enum Kind { /** the answers, and which one it is now */ Choice(Vec<String>, i32), /** less, the value, more */ Step(String), Text(String) }
pub struct Line { label: String, note: String, kind: Kind, act: Box<dyn Fn(&mut App, Got)> }

fn choice<S: Into<String>>(label: &str, note: &str, options: impl IntoIterator<Item = S>, now: i32, act: impl Fn(&mut App, usize) + 'static) -> Line {
    Line { label: label.into(), note: note.into(), kind: Kind::Choice(options.into_iter().map(Into::into).collect(), now), act: Box::new(move |a, g| if let Got::Pick(k) = g { act(a, k) }) }
}
fn button(label: &str, note: &str, word: &str, act: impl Fn(&mut App) + 'static) -> Line { choice(label, note, [word], -1, move |a, _| act(a)) }
/// One button that says how it is now.
fn switch(label: &str, note: &str, on: bool, act: impl Fn(&mut App, bool) + 'static) -> Line { choice(label, note, [if on { "On" } else { "Off" }], -1, move |a, _| act(a, !on)) }
fn step(label: &str, note: &str, now: String, act: impl Fn(&mut App, f64) + 'static) -> Line {
    Line { label: label.into(), note: note.into(), kind: Kind::Step(now), act: Box::new(move |a, g| if let Got::Pick(k) = g { act(a, if k == 0 { -1. } else { 1. }) }) }
}
fn percent(v: f64) -> String { format!("{:.0}%", v * 100.) }
/// One step further, on a round number, inside its limits.
fn go(v: f64, by: f64, min: f64, max: f64) -> f64 { (((v + by) / by.abs()).round() * by.abs()).clamp(min, max) }

const EDGES: [&str; 3] = ["Light", "Spill", "Combined"];
/// The sections: name, lines, and what "Reset to default" puts back.
type Part = (&'static str, fn(&App) -> Vec<Line>, Option<fn(&mut Settings, Settings)>);
const PARTS: &[Part] = &[
    ("Look", App::look_lines, Some(|s, d| (s.theme_normal, s.theme_full, s.edge) = (d.theme_normal, d.theme_full, d.edge))),
    ("Sound", App::sound_lines, Some(|s, d| (s.trailer_volume, s.muted, s.music, s.music_volume) = (d.trailer_volume, d.muted, d.music, d.music_volume))),
    ("Trailers and music", App::trailer_lines, Some(|s, d| (s.trailers, s.trailer_delay, s.keep_trailers) = (d.trailers, d.trailer_delay, d.keep_trailers))),
    ("Library", App::library_lines, None),
];

impl App {
    /// The themes that work in normal mode, or in full screen.
    fn themes_for(&self, full: bool) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = self.looks.iter().filter(|(_, l)| if full { l.info.full.is_some() } else { l.info.normal.is_some() }).map(|(k, l)| (k.clone(), l.info.name.clone())).collect();
        // the default one first
        v.sort_by_key(|x| (x.0 != if full { "slices" } else { "glow" }, x.0.clone()));
        v
    }
    fn look_lines(&self) -> Vec<Line> {
        let theme = |label, full: bool, now: &str| { let t = self.themes_for(full); let at = t.iter().position(|x| x.0 == now).map_or(-1, |n| n as i32); choice(label, "", t.iter().map(|x| x.1.clone()).collect::<Vec<_>>(), at, move |a, k| a.choose_theme(full, &t[k].0)) };
        vec![
            theme("Theme in normal mode", false, &self.s.theme_normal), theme("Theme in full screen", true, &self.s.theme_full),
            choice("Light around the selected game", "Glow in full screen", EDGES, self.s.edge as i32, |a, k| a.edge(k as u8)),
        ]
    }
    fn sound_lines(&self) -> Vec<Line> {
        vec![
            switch("Trailer sound", "The speaker on an open game does the same", !self.muted, |a, _| a.mute()),
            step("Trailer volume", "", percent(self.s.trailer_volume), |a, by| { let v = go(a.s.trailer_volume, by * 0.1, 0.1, 1.); a.s.trailer_volume = v; a.sound() }),
            switch("Game music", "Plays softly while a game is open", self.s.music, |a, on| { a.s.music = on; a.tune() }),
            step("Music volume", "", percent(self.s.music_volume), |a, by| { a.s.music_volume = go(a.s.music_volume, by * 0.1, 0.1, 1.); a.tune() }),
        ]
    }
    fn trailer_lines(&self) -> Vec<Line> {
        let (note, word) = match &self.tunes.all { Some((n, of, _)) => (format!("{n} of {of} games done"), "Stop"), None => ("Saved on your PC. A trailer takes about 100 MB".into(), "Download all") };
        vec![
            switch("Trailers", "Play behind an open game", self.s.trailers, |a, on| { a.s.trailers = on; a.page_game() }),
            step("Wait before a trailer starts", "", format!("{} s", self.s.trailer_delay), |a, by| a.s.trailer_delay = go(a.s.trailer_delay, by * 0.5, 0.5, 5.)),
            choice("Trailers come from", "Kept ones play without internet", ["The internet", "This PC, once seen"], self.s.keep_trailers as i32, |a, k| a.s.keep_trailers = k == 1),
            button("Trailers and music for every game", &note, word, App::download_all),
        ]
    }
    fn library_lines(&self) -> Vec<Line> {
        vec![button("Playtime from Playnite", "Copies it once. Playnite stays unchanged.", "Copy playtime", App::copy_playnite)]
    }

    fn lines(&self) -> Vec<Line> { PARTS[self.part].1(self) }
    /// Rows change in place, so the focus and a half written text stay where they are.
    pub fn dress_settings(&self) {
        let v: Vec<Value> = self.lines().into_iter().map(|l| {
            let (kind, options, now, text) = match l.kind { Kind::Choice(o, n) => ("choice", o, n, String::new()), Kind::Step(t) => ("step", vec![], 0, t), Kind::Text(t) => ("text", vec![], 0, t) };
            Value::Struct(Struct::from_iter([
                ("kind".into(), Value::String(kind.into())), ("label".into(), Value::String(l.label.into())), ("note".into(), Value::String(l.note.into())), ("options".into(), add::texts(options)), ("value".into(), num(now as f32)), ("text".into(), Value::String(text.into())),
            ]))
        }).collect();
        if v.len() == self.setting_rows.row_count() { for (i, x) in v.into_iter().enumerate() { self.setting_rows.set_row_data(i, x) } } else { self.setting_rows.set_vec(v) }
        self.set("settings", Value::Model(ModelRc::from(self.setting_rows.clone())));
        self.set("settings-parts", add::texts(PARTS.iter().map(|p| p.0.to_string())));
        self.set("settings-part", num(self.part as f32));
        self.set("settings-reset", Value::Bool(PARTS[self.part].2.is_some()));
        self.set("edge", num(self.s.edge as f32));
    }
    pub fn settings_to(&mut self, n: usize) {
        self.part = n.min(PARTS.len() - 1);
        self.setting_rows.set_vec(vec![]);
        self.dress_settings();
    }
    pub fn answered(&mut self, line: usize, got: Got) {
        let mut l = self.lines();
        if line >= l.len() { return }
        (l.swap_remove(line).act)(self, got);
        self.dress_settings();
        self.save();
    }
    pub fn reset_part(&mut self) {
        let Some(f) = PARTS[self.part].2 else { return };
        let old = self.s.clone();
        f(&mut self.s, Settings::default());
        self.apply(&old);
        self.dress_settings();
        self.save();
    }
    /// Makes everything on the screen follow the settings that differ from `old`.
    fn apply(&mut self, old: &Settings) {
        let new = self.s.clone();
        if (new.edge > 0) != (old.edge > 0) { for i in 0..self.games.len() { self.load_art(i) } }
        if self.full && new.theme_full != old.theme_full || !self.full && new.theme_normal != old.theme_normal { self.mode(self.full) }
        self.muted = new.muted;
        self.sound();
        if new.trailers != old.trailers { self.page_game() }
        self.tune();
    }
    fn choose_theme(&mut self, full: bool, t: &str) {
        *(if full { &mut self.s.theme_full } else { &mut self.s.theme_normal }) = t.into();
        if full == self.full { self.mode(full) }
    }
    pub fn edge(&mut self, k: u8) {
        let wide = (self.s.edge > 0) != (k > 0);
        self.s.edge = k;
        // Spill's light reaches further and needs its own picture
        if wide { for i in 0..self.games.len() { self.load_art(i) } }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn steps_stay_round() {
        let g = super::go;
        assert_eq!([g(0.3, 0.1, 0.1, 1.), g(0.1, -0.1, 0.1, 1.), g(1., 0.1, 0.1, 1.), g(0.33, 0.1, 0.1, 1.), g(1., -0.5, 0.5, 5.)].map(|v| (v * 100.).round()), [40., 10., 100., 40., 50.]);
    }
}
