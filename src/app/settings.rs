//! Settings: every line is a question with a few answers. A change shows at once.
use super::*;

/// (name, note, answers, which one it is now)
type Line = (String, &'static str, Vec<String>, i32);
const EDGES: [&str; 3] = ["Light", "Spill", "Combined"];

impl App {
    /// The themes that work in normal mode, or in full screen.
    fn themes_for(&self, full: bool) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = self.looks.iter().filter(|(_, l)| if full { l.info.full.is_some() } else { l.info.normal.is_some() }).map(|(k, l)| (k.clone(), l.info.name.clone())).collect();
        // the default one first
        v.sort_by_key(|x| (x.0 != if full { "slices" } else { "glow" }, x.0.clone()));
        v
    }
    fn lines(&self) -> Vec<Line> {
        let theme = |label: &str, full, now: &str| { let t = self.themes_for(full); (label.to_string(), "", t.iter().map(|x| x.1.clone()).collect(), t.iter().position(|x| x.0 == now).map_or(-1, |n| n as i32)) };
        vec![
            theme("Theme in normal mode", false, &self.s.theme_normal), theme("Theme in full screen", true, &self.s.theme_full),
            ("Light around the selected game".into(), "Glow in full screen", EDGES.iter().map(|e| e.to_string()).collect(), self.s.edge as i32),
        ]
    }
    pub fn dress_settings(&self) {
        let v: Vec<Value> = self.lines().into_iter().map(|(l, n, o, k)| Value::Struct(Struct::from_iter([
            ("kind".into(), Value::String("choice".into())), ("label".into(), Value::String(l.into())), ("note".into(), Value::String(n.into())), ("options".into(), add::texts(o)), ("value".into(), num(k as f32)),
        ]))).collect();
        self.set("settings", Value::Model(ModelRc::new(VecModel::from(v))));
        self.set("edge", num(self.s.edge as f32));
    }
    pub fn set_to(&mut self, line: usize, k: usize) {
        match line {
            0 | 1 => {
                let full = line == 1;
                let Some((t, _)) = self.themes_for(full).into_iter().nth(k) else { return };
                *(if full { &mut self.s.theme_full } else { &mut self.s.theme_normal }) = t;
                if full == self.full { self.mode(full) }
            }
            _ => {
                let wide = (self.s.edge > 0) != (k > 0);
                self.s.edge = k as u8;
                // Spill's light reaches further and needs its own picture
                if wide { for i in 0..self.games.len() { self.load_art(i) } }
            }
        }
        self.dress_settings();
        self.save();
    }
}
