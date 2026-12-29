//! Which key and which controller button does what.
use super::*;
use slint::platform::Key;

/// Action, its words, its key and its button. Enter and Esc always open and go back.
pub const ACTIONS: [(&str, &str, &str, &str); 9] = [
    ("enter", "Open or press", "Enter", "a"), ("back", "Back", "Esc", "b"), ("favorite", "Favorite", "", "x"), ("search", "Search", "", "y"),
    ("full", "Full screen on and off", "F11", "view"), ("settings", "Settings", "", "menu"), ("mute", "Trailer sound on and off", "", ""),
    ("prev", "Jump back, or the game before", "Page up", "lb"), ("next", "Jump on, or the next game", "Page down", "rb"),
];
/// Keys that write nothing: letters start a search.
const KEYS: [(Key, &str); 18] = [(Key::F1, "F1"), (Key::F2, "F2"), (Key::F3, "F3"), (Key::F4, "F4"), (Key::F5, "F5"), (Key::F6, "F6"), (Key::F7, "F7"), (Key::F8, "F8"), (Key::F9, "F9"), (Key::F10, "F10"), (Key::F11, "F11"), (Key::F12, "F12"),
    (Key::Insert, "Insert"), (Key::Delete, "Delete"), (Key::Home, "Home"), (Key::End, "End"), (Key::PageUp, "Page up"), (Key::PageDown, "Page down")];
pub fn key_name(t: &str) -> Option<&'static str> { KEYS.iter().find(|k| t.starts_with(char::from(k.0))).map(|k| k.1) }
pub const PADS: [(&str, &str, &str); 12] = [("a", "A", "Cross"), ("b", "B", "Circle"), ("x", "X", "Square"), ("y", "Y", "Triangle"), ("menu", "Menu", "Options"), ("view", "View", "Create"),
    ("lb", "LB", "L1"), ("rb", "RB", "R1"), ("lt", "LT", "L2"), ("rt", "RT", "R2"), ("ls", "Left stick", "L3"), ("rs", "Right stick", "R3")];
pub fn pad_name(b: &str, sony: bool) -> &'static str { PADS.iter().find(|p| p.0 == b).map_or("", |p| if sony { p.2 } else { p.1 }) }

type Map = std::collections::BTreeMap<String, String>;
fn of<'a>(m: &'a Map, id: &str, pad: bool) -> &'a str { m.get(id).map(|s| s.as_str()).unwrap_or_else(|| ACTIONS.iter().find(|a| a.0 == id).map_or("", |a| if pad { a.3 } else { a.2 })) }
fn who(m: &Map, name: &str, pad: bool) -> Option<&'static str> { ACTIONS.iter().map(|a| a.0).find(|id| of(m, id, pad) == name) }
/// `id` gets `name`. Whatever had it takes over the old one, so nothing is there twice. Opening and going back are never left without one.
fn give(m: &mut Map, id: &str, name: &str, pad: bool) -> Result<(), &'static str> {
    let old = of(m, id, pad).to_string();
    if let Some(other) = who(m, name, pad).filter(|o| *o != id) {
        if old.is_empty() && ["enter", "back"].contains(&other) { return Err(other) }
        m.insert(other.into(), old);
    }
    m.insert(id.into(), name.into());
    Ok(())
}

impl App {
    pub fn bound(&self, id: &str, pad: bool) -> &str { of(if pad { &self.s.pads } else { &self.s.keys }, id, pad) }
    pub fn action_of(&self, name: &str, pad: bool) -> Option<&'static str> { who(if pad { &self.s.pads } else { &self.s.keys }, name, pad) }
    /// Waits for the new key or button of action `n`; the same click again stops waiting.
    pub fn catch(&mut self, n: usize, pad: bool) {
        if n < 2 && !pad { return self.say("Enter always opens, and Esc always goes back") }
        self.catching = if self.catching == Some((n, pad)) { None } else { Some((n, pad)) };
    }
    /// A key or button came while one is waited for. True: it was meant for that.
    pub fn caught(&mut self, name: Option<&str>, pad: bool, stop: bool) -> bool {
        let Some((n, for_pad)) = self.catching else { return false };
        match name {
            Some(name) if pad == for_pad && !stop => {
                self.catching = None;
                let m = if pad { &mut self.s.pads } else { &mut self.s.keys };
                if let Err(other) = give(m, ACTIONS[n].0, name, pad) { let w = ACTIONS.iter().find(|a| a.0 == other).map_or("", |a| a.1); self.say(&format!("\"{w}\" needs this button. Give it another one first.")) }
                self.dress_pads();
                self.save();
            }
            _ if stop || pad != for_pad => self.catching = None,
            _ => self.say("Letters start a search. Use a key like F5, Insert or Home."),
        }
        self.dress_settings();
        true
    }
    /// Are buttons drawn like PlayStation's?
    pub fn like_sony(&self) -> bool { match self.s.icons { 0 => self.sony, n => n == 2 } }
    /// The buttons in the hints: the six with a picture by their name, others in words.
    pub fn dress_pads(&self) {
        self.set("buttons", num(self.like_sony() as i32 as f32));
        self.set("pads", add::texts(ACTIONS.iter().take(6).chain(&ACTIONS[7..]).map(|a| { let b = self.bound(a.0, true); if PADS[..6].iter().any(|p| p.0 == b) { b.into() } else { pad_name(b, self.like_sony()).into() } })));
    }
    /// What a key or button is set to do.
    pub fn act(&mut self, id: &str) {
        match id {
            "enter" => self.enter(), "back" => self.go_back(), "full" => self.mode(!self.full), "mute" => self.mute(),
            "prev" => self.jump(-1), "next" => self.jump(1),
            _ if self.popup_on => {}
            "favorite" => self.favorite(),
            "settings" => { let (w, h) = self.size(); self.action("settings", [w / 2., h / 2.]) }
            "search" => if self.full { self.action("search", [0.; 2]) } else { self.focus("") },
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_button_does_one_thing() {
        let mut m = Map::new();
        give(&mut m, "favorite", "view", true).unwrap();
        assert_eq!((of(&m, "favorite", true), of(&m, "full", true), who(&m, "x", true)), ("view", "x", Some("full")));
        assert_eq!(give(&mut m, "mute", "a", true), Err("enter"), "A must go on opening something");
        assert_eq!(of(&m, "enter", true), "a");
        give(&mut m, "mute", "lt", true).unwrap();
        give(&mut m, "enter", "lt", true).unwrap();
        assert_eq!((of(&m, "enter", true), of(&m, "mute", true)), ("lt", "a"));
        for a in ACTIONS { assert!(a.0 == "mute" || !of(&m, a.0, true).is_empty()) }
    }
}
