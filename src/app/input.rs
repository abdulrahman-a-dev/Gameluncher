//! Keyboard, controller and mouse: where the focus is, and which thing is nearest in a direction.
use super::*;
use crate::motion::aiming;

/// Something that can be pressed, and where it is on the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot { pub id: String, pub layer: i32, pub at: [f32; 4] }
// filled while no `App` is borrowed: Slint calls back from inside its own work
thread_local!(static SPOTS: RefCell<Vec<Spot>> = const { RefCell::new(vec![]) });
pub fn spot(v: &[Value]) {
    let n = |i: usize| match v.get(i) { Some(Value::Number(n)) => *n as f32, _ => 0. };
    if let Some(Value::String(id)) = v.first() { SPOTS.with_borrow_mut(|s| s.push(Spot { id: id.to_string(), layer: n(1) as i32, at: [n(2), n(3), n(4), n(5)] })) }
}
pub fn new_id() -> String { thread_local!(static N: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }); N.set(N.get() + 1); format!("#{}", N.get()) }

/// Every spot that can be reached now, in reading order.
fn look_around() -> Vec<Spot> {
    SPOTS.take();
    app(|a| { a.ask += 1; a.set("ask", num(a.ask as f32)) });
    slint::platform::update_timers_and_animations(); // runs the `changed ask` of every spot
    let mut s = SPOTS.take();
    s.sort_by(|a, b| ((a.at[1] + a.at[3] / 2.) / 24.).round().total_cmp(&((b.at[1] + b.at[3] / 2.) / 24.).round()).then(a.at[0].total_cmp(&b.at[0])));
    s
}
/// A step in a direction: 0 left, 1 right, 2 up, 3 down. `again`: the button is held.
pub fn go(d: i8, again: bool) {
    let simple = app(|a| again && a.focus.is_empty() && a.layer() == 0).unwrap_or(true);
    let spots = if simple { vec![] } else { look_around() };
    app(|a| { a.travel(d, &spots, again); a.inst.window().request_redraw() });
}
/// The measured run steps from inside.
pub fn go_in(a: &mut App, d: i8) { a.travel(d, &[], false) }
pub fn go_on() {
    let due = app(|a| { let n = a.now(); a.held.due(n) }).flatten();
    if let Some(d) = due { go(d, true) }
    // a pop-up that just opened: the first thing in it gets the focus
    if app(|a| { if a.want > 0 { a.want -= 1; a.want == 0 && a.layer() == 2 && a.focus.is_empty() } else { false } }) == Some(true) {
        let s = look_around();
        app(|a| if let Some(f) = first(&s, 2) { a.focus(&f) });
    }
}
fn first(s: &[Spot], layer: i32) -> Option<String> { s.iter().filter(|s| s.layer == layer).min_by_key(|s| s.id == "shut").map(|s| s.id.clone()) }

/// The nearest in a direction. Things in line with the current one come first, by distance; without that, down in Names skips games.
pub fn nearest(from: [f32; 4], d: i8, to: &[Spot]) -> Option<&Spot> {
    let [ax, ay, aw, ah] = from;
    let flat = d < 2;
    let rank = |s: &Spot| {
        let [x, y, w, h] = s.at;
        let gap = match d { 0 => ax - (x + w), 1 => x - (ax + aw), 2 => ay - (y + h), _ => y - (ay + ah) };
        let lap = if flat { y < ay + ah && y + h > ay } else { x < ax + aw && x + w > ax };
        let off = if flat { (y + h / 2. - ay - ah / 2.).abs() } else { (x + w / 2. - ax - aw / 2.).abs() };
        (gap >= -14.).then_some(if lap { (0, gap.round(), off) } else { (1, gap + 2.5 * off, 0.) })
    };
    to.iter().filter_map(|s| Some((rank(s)?, s))).min_by(|(a, _), (b, _)| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)).then(a.2.total_cmp(&b.2))).map(|x| x.1)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pad { Dir(i8), /** by its name in `keys` */ Btn(&'static str) }
/// A short push in every controller that can.
static RUMBLE: std::sync::Mutex<Option<gilrs::ff::Effect>> = std::sync::Mutex::new(None);
pub fn rumble() { if let Ok(r) = RUMBLE.lock() && let Some(r) = &*r { let _ = r.play(); } }
fn make_rumble(g: &mut gilrs::Gilrs) {
    use gilrs::ff::*;
    let can: Vec<_> = g.gamepads().filter(|p| p.1.is_ff_supported()).map(|p| p.0).collect();
    let push = BaseEffect { kind: BaseEffectType::Weak { magnitude: 30_000 }, scheduling: Replay { play_for: Ticks::from_ms(60), ..Default::default() }, ..Default::default() };
    let e = if can.is_empty() { None } else { EffectBuilder::new().add_effect(push).repeat(Repeat::For(Ticks::from_ms(60))).gamepads(&can).finish(g).ok() };
    if let Ok(mut r) = RUMBLE.lock() { *r = e }
}
/// Any controller Windows knows, on a thread of its own.
pub fn listen() {
    std::thread::spawn(|| {
        use gilrs::{Axis, Button, EventType::*, Gilrs};
        let mut g = match Gilrs::new() { Ok(g) => g, Err(e) => return data::log(&format!("no controllers: {e}")) };
        let (mut x, mut y, mut stick) = (0f32, 0f32, None);
        let turn = |to: Option<i8>, stick: &mut Option<i8>, send: &dyn Fn(Pad, bool)| if to != *stick { if let Some(d) = *stick { send(Pad::Dir(d), false) } if let Some(d) = to { send(Pad::Dir(d), true) } *stick = to };
        let roll = |v: f32| { let _ = slint::invoke_from_event_loop(move || rolled(v)); };
        make_rumble(&mut g);
        loop {
            let Some(e) = g.next_event_blocking(Some(std::time::Duration::from_millis(500))) else { continue };
            let sony = g.connected_gamepad(e.id).is_some_and(|p| p.vendor_id() == Some(0x054c));
            let send = |b: Pad, down: bool| { let _ = slint::invoke_from_event_loop(move || pressed(b, down, sony)); };
            let which = |b| Some(match b {
                Button::DPadLeft => Pad::Dir(0), Button::DPadRight => Pad::Dir(1), Button::DPadUp => Pad::Dir(2), Button::DPadDown => Pad::Dir(3),
                Button::South => Pad::Btn("a"), Button::East => Pad::Btn("b"), Button::West => Pad::Btn("x"), Button::North => Pad::Btn("y"), Button::Start => Pad::Btn("menu"), Button::Select => Pad::Btn("view"),
                Button::LeftTrigger => Pad::Btn("lb"), Button::RightTrigger => Pad::Btn("rb"), Button::LeftTrigger2 => Pad::Btn("lt"), Button::RightTrigger2 => Pad::Btn("rt"), Button::LeftThumb => Pad::Btn("ls"), Button::RightThumb => Pad::Btn("rs"), _ => return None,
            });
            match e.event {
                ButtonPressed(b, _) => if let Some(b) = which(b) { send(b, true) },
                ButtonReleased(b, _) => if let Some(b) = which(b) { send(b, false) },
                AxisChanged(a @ (Axis::LeftStickX | Axis::LeftStickY), v, _) => {
                    if a == Axis::LeftStickX { x = v } else { y = v }
                    turn(stick_dir(x, y, stick), &mut stick, &send)
                }
                // outside the middle only, and slow near it
                AxisChanged(Axis::RightStickY, v, _) => roll(if v.abs() < 0.2 { 0. } else { v * v.abs() }),
                Connected => make_rumble(&mut g),
                Disconnected => { (x, y) = (0., 0.); turn(None, &mut stick, &send); roll(0.) }
                _ => {}
            }
        }
    });
}
/// The one direction the left stick points. Never two at once: a push that is a little slanted must not go sideways and down.
pub fn stick_dir(x: f32, y: f32, now: Option<i8>) -> Option<i8> {
    // it lets go later than it takes hold, so it never flickers at the edge
    if x.abs().max(y.abs()) < if now.is_some() { 0.45 } else { 0.6 } { return None }
    // and a held direction turns only when the stick is clearly more the other way
    let flat = match now { Some(0 | 1) => x.abs() * 1.3 >= y.abs(), Some(_) => x.abs() > y.abs() * 1.3, None => x.abs() >= y.abs() };
    Some(if flat { if x < 0. { 0 } else { 1 } } else if y > 0. { 2 } else { 3 })
}
pub fn rolled(v: f32) { app(|a| if a.awake { a.roll = v; a.inst.window().request_redraw() }); }
pub fn pressed(b: Pad, down: bool, sony: bool) {
    if app(|a| a.awake) != Some(true) { return }
    if app(|a| a.launching) == Some(true) { if down && b == Pad::Btn("b") { app(|a| a.leave_launch()); } return }
    // the first touch of a controller can bring full screen
    if down && app(|a| { let go = a.s.pad_full && !a.full && a.catching.is_none(); if go { a.pad = true; a.mode(true); a.inst.window().request_redraw() } go }) == Some(true) { return }
    if let Pad::Dir(d) = b {
        if down { app(|a| { let n = a.now(); a.held.press(d, n) }); go(d, false) } else { app(|a| a.held.release(d)); }
    } else if let Pad::Btn(name) = b && down {
        app(|a| {
            a.by_keys(true);
            a.pad = true;
            if a.sony != sony { a.sony = sony; a.dress_pads() }
            if !a.caught(Some(name), true, false) {
                match name {
                    "x" if a.keys_on => a.type_key("back"), "y" if a.keys_on => a.type_key(" "), "view" | "menu" if a.keys_on => a.type_key("done"),
                    _ => if let Some(id) = a.action_of(name, true) && (!a.keys_on || ["enter", "back"].contains(&id)) { a.act(id) }
                }
            }
            a.inst.window().request_redraw();
        });
    }
}

impl App {
    /// What the keys work on: 4 an open list, 3 on-screen keyboard, 2 pop-up, 1 open game, 0 library.
    pub fn layer(&self) -> i32 {
        if self.keys_on { 3 } else if self.menu.is_some() { 4 } else if self.popup_on { 2 } else if self.open && (matches!(self.opens(), Opens::In | Opens::Pop) || self.in_page) { 1 } else { 0 }
    }
    pub fn focus(&mut self, id: &str) {
        if self.focus != id { self.focus = id.into(); self.set("focus", Value::String(id.into())) }
        if self.level { self.level = false; self.set("level", Value::Bool(false)) }
    }
    /// The game page gets the focus, or the list does.
    pub fn to_page(&mut self, on: bool) { self.in_page = on; self.focus(if on { "play" } else { "" }) }
    pub fn by_keys(&mut self, on: bool) {
        if self.by_keys == on { return }
        self.by_keys = on;
        self.set("by-keys", Value::Bool(on));
        let show = !(on && self.full);
        self.inst.window().with_winit_window(|w| w.set_cursor_visible(show));
    }
    fn focus_on(&mut self, s: &Spot) {
        self.focus(&s.id);
        self.reveal += 1;
        self.set("reveal-y", num(s.at[1]));
        self.set("reveal-h", num(s.at[3]));
        self.set("reveal", num(self.reveal as f32));
    }
    fn travel(&mut self, d: i8, spots: &[Spot], again: bool) {
        self.by_keys(true);
        let layer = self.layer();
        let here: Vec<Spot> = spots.iter().filter(|s| s.layer == layer).cloned().collect();
        let cur = here.iter().find(|s| s.id == self.focus).cloned();
        if layer >= 2 {
            let Some(c) = cur else { if let Some(f) = first(&here, layer) { self.focus(&f) } return };
            if let Some(s) = nearest(c.at, d, &here).cloned() { self.focus_on(&s) }
            return
        }
        if layer == 1 {
            if self.focus == "sound" {
                if self.level && d < 2 {
                    let v = if self.muted { 0. } else { self.s.trailer_volume };
                    if d == 0 && v <= 0. { self.focus("play"); self.focus("sound") } else { self.set_volume(((v * 10.).round() + if d == 1 { 1. } else { -1. }).clamp(0., 10.) / 10.) }
                    return
                }
                if d == 1 { self.level = true; return self.set("level", Value::Bool(true)) }
            }
            let Some(c) = cur else { return self.focus("play") };
            let view = self.size().1;
            if d == 2 && self.page.target > 5. { return self.scroll_page(-0.45 * view) }
            match nearest(c.at, d, &here) {
                Some(s) => { let id = s.id.clone(); self.focus(&id) }
                None if d == 0 && self.opens() == Opens::Always => self.peek(true),
                None if d == 0 && self.opens() == Opens::Side => self.to_page(false),
                None if d == 3 => self.scroll_page(0.45 * view),
                None => {}
            }
            return
        }
        // the library: the games, and the bar beyond them
        if !self.focus.is_empty() {
            match cur.and_then(|c| nearest(c.at, d, &here).cloned()) { Some(s) => self.focus(&s.id), None if d >= 2 => self.focus(""), None => {} }
            return
        }
        if let Some(i) = self.game_in(d) { self.following = Follow::Middle; self.wheel = false; return self.select(i) }
        if again { return }
        if d == 1 && self.open && self.opens() == Opens::Always { return self.peek(false) }
        if d == 1 && self.open { return self.to_page(true) }
        let (w, h) = self.size();
        if let Some(s) = nearest(if d == 2 { [0., h, w, 0.] } else { [0., 0., w, 0.] }, d, &here) && d >= 2 { let id = s.id.clone(); self.focus(&id) }
    }
    /// The game one step away on the screen.
    fn game_in(&self, d: i8) -> Option<usize> {
        let at = self.games.get(self.sel).filter(|g| g.shown)?.slot as isize;
        let cols = if self.list() == List::Grid && !self.full { self.prop("columns").max(1.) as isize } else { 1 };
        let by = match (self.list(), d) {
            (List::Grid, 0) if cols > 1 && at % cols == 0 && self.script.is_none() => return None,
            (List::Grid, 1) if cols > 1 && at % cols == cols - 1 && self.script.is_none() => return None,
            (List::Grid, 2 | 3) if self.full => return None,
            (List::Grid, 2) => -cols,
            // the last row may be shorter: its last game is the nearest then
            (List::Grid, 3) => { let last = self.count as isize - 1; if at / cols < last / cols { cols.min(last - at) } else { return None } }
            (List::Grid | List::Strips, 0) | (List::Lines, 2) => -1,
            (List::Grid | List::Strips, 1) | (List::Lines, 3) => 1,
            _ => return None,
        };
        self.neighbor(by)
    }
    /// Tab: the next thing in reading order.
    fn tab(&mut self, spots: &[Spot]) {
        self.by_keys(true);
        let here: Vec<&Spot> = spots.iter().filter(|s| s.layer == self.layer()).collect();
        let next = here.iter().position(|s| s.id == self.focus).map_or(0, |i| i + 1);
        match here.get(next) { Some(s) => self.focus_on(s), None if self.layer() == 0 => self.focus(""), None => if let Some(s) = here.first() { self.focus_on(s) } }
    }

    /// LB and RB: the game before or after an open one, five games on in the list, or the next part of a pop-up.
    pub fn jump(&mut self, by: isize) {
        if self.keys_on || self.menu.is_some() { return }
        self.by_keys(true);
        if self.popup_on {
            let settings = self.popup == "settings";
            let (at, n) = match self.popup { "settings" => (self.part, settings::PARTS.len()), "edit" => (self.edit.tab, edit::SAVES + 1), _ => return };
            let to = (at as isize + by).rem_euclid(n as isize) as usize;
            if settings { self.settings_to(to) } else { self.edit_tab(to) }
            return self.focus(&format!("{}-{to}", if settings { "part" } else { "tab" }))
        }
        // a grid in a window has rows: two of them
        let far = if self.open { 1 } else if self.list() == List::Grid && !self.full { 2 * self.prop("columns").max(1.) as isize } else { 5 };
        let Some(i) = (1..=far).rev().find_map(|n| self.neighbor(n * by)) else { return };
        if self.open { (self.page, self.page_moves) = (Camera::default(), false); self.set("page-scroll", num(0.)) } else { self.focus("") }
        (self.following, self.wheel) = (Follow::Middle, false);
        self.select(i);
    }

    /// Enter or A.
    pub fn enter(&mut self) {
        self.by_keys(true);
        if self.focus.is_empty() {
            if self.layer() == 0 && self.games.get(self.sel).is_some_and(|g| g.shown) { self.press_game(self.sel) }
        } else { self.push += 1; self.set("push", num(self.push as f32)) }
    }
    /// Esc or B: closes the topmost thing.
    pub fn go_back(&mut self) {
        if self.keys_on { self.keyboard(false) }
        else if self.menu.is_some() { self.menu_shut() }
        else if self.popup_on { self.close_popup() }
        else if self.open && self.opens() == Opens::Always { if !self.peek { self.page.target = 0.; self.page_moves = true; self.peek(true) } else if !self.query.is_empty() { self.search("") } }
        else if self.open { self.open_game(false) }
        else if !self.query.is_empty() { self.search("") }
        else { self.focus("") }
    }
    /// A game was clicked, or opened with a button.
    pub fn press_game(&mut self, i: usize) {
        self.select(i);
        match self.opens() { Opens::Always => self.peek(false), Opens::Side if self.open => self.to_page(true), _ => self.open_game(true) }
    }

    pub fn key(&mut self, t: &str, repeat: bool, spots: &[Spot]) -> bool {
        use slint::platform::Key::*;
        let is = |k: slint::platform::Key| t.starts_with(char::from(k));
        if self.launching { if is(Escape) { self.leave_launch() } return true }
        if repeat && !is(Backspace) && !is(Tab) { return true }
        self.pad = false;
        if is(Escape) { if self.full && !self.keys_on && !self.popup_on && !self.open && self.query.is_empty() { self.mode(false) } else if self.full && self.opens() == Opens::Always && self.peek && !self.keys_on && !self.popup_on && self.query.is_empty() { self.mode(false) } else { self.go_back() } }
        else if is(Return) { self.enter() }
        else if is(Tab) { self.tab(spots) }
        else if let Some(id) = keys::key_name(t).and_then(|k| self.action_of(k, false)) { self.act(id) }
        else if self.popup_on { return false }
        else if t == " " && !self.focus.is_empty() { self.enter() }
        else if is(Backspace) { let mut q = self.query.clone(); q.pop(); if q != self.query { self.search(&q) } }
        else if t.chars().all(|c| !c.is_control() && !('\u{E000}'..='\u{F8FF}').contains(&c)) && !t.is_empty() && !(t == " " && self.query.is_empty()) {
            if self.opens() == Opens::Always && !self.peek { self.peek(true) }
            if self.full && !self.keys_on { self.action("search", [0.; 2]) }
            let q = self.query.clone() + t;
            self.search(&q)
        }
        else { return false }
        true
    }

    // ---- the on-screen keyboard
    pub fn keyboard(&mut self, on: bool) {
        if on == self.keys_on { return }
        self.keys_on = on;
        if on { self.before.push(self.focus.clone()); self.focus("key-q") }
        else { let f = self.before.pop().unwrap_or_default(); self.focus(&f) }
        self.set("keys-on", Value::Bool(on));
    }
    pub fn typing_search(&mut self, on: bool) {
        self.keys_search = on;
        self.set("keys-search", Value::Bool(on));
    }
    pub fn set_typed(&mut self, t: String) { self.set("typed", Value::String(t.as_str().into())); self.typed = t }
    /// A text field was pressed: with a controller it needs the on-screen keyboard.
    pub fn write(&mut self, text: &str) {
        if !self.pad { return }
        self.typing_search(false);
        self.set("field", Value::String(self.focus.as_str().into()));
        self.set_typed(text.into());
        self.keyboard(true);
    }
    pub fn type_key(&mut self, k: &str) {
        if k == "done" {
            self.keyboard(false);
            if !self.keys_search { self.done += 1; self.set("typed-done", num(self.done as f32)) }
            return
        }
        let mut t = if self.keys_search { self.query.clone() } else { self.typed.clone() };
        if k == "back" { t.pop(); } else { t += k }
        if self.keys_search { self.search(&t) } else { self.set_typed(t) }
    }

    // ---- the mouse
    /// Where the mouse is now, before Slint tells what is under it.
    pub fn mouse_at(&mut self, x: f64, y: f64) {
        if self.mouse == (x, y) { return }
        (self.mouse, self.mouse_moved) = ((x, y), true);
        self.by_keys(false);
        if self.opens() != Opens::Always || !self.open || self.popup_on { return }
        let k = self.inst.window().scale_factor() as f64;
        let (x, y, now) = ((x / k) as f32, (y / k) as f32, self.now());
        let (w, h) = self.size();
        let right = self.list_wide.clamp(0.34 * w, 0.6 * w);
        self.wait_hover = None;
        self.trail.retain(|p| now - p.2 < 0.120);
        self.aiming = self.peek && x < right && aiming(self.trail.first().map(|p| (p.0, p.1)), (x, y), right, h);
        if x < right { self.trail.push((x, y, now)) } else { self.trail.clear() }
        // the list goes when the mouse leaves it to the right, and comes back at the left edge
        let on_bar = y < 72. && x < self.prop("bar-width") + 8.;
        let on_sound = self.hot_sound(x, y, h);
        if x < w * 0.05 && !on_sound { if !self.peek { self.peek(true) } }
        else if self.peek && x > right - 60. && !on_bar { self.peek(false) }
    }
    fn hot_sound(&self, x: f32, y: f32, h: f32) -> bool { let up = if self.full { 196. } else { 138. }; !self.peek && x > 60. && (h - up - 52. ..h - up + 4.).contains(&y) }
    /// Only a mouse that really moved chooses a game, not covers that slide under a resting one. The camera finishes its way and stays.
    pub fn hover(&mut self, i: usize) {
        if !std::mem::take(&mut self.mouse_moved) || self.popup_on || self.open && self.opens() != Opens::Always { return }
        if i == self.sel { return }
        if self.aiming { let n = self.now(); self.wait_hover = Some((i, n + 0.120)); return self.inst.window().request_redraw() }
        self.hovered(i)
    }
    pub fn hovered(&mut self, i: usize) {
        (self.following, self.wheel) = (Follow::No, self.following != Follow::No || self.wheel);
        self.select(i)
    }
    /// Names: the list in view, or only the page.
    pub fn peek(&mut self, on: bool) {
        self.trail.clear();
        self.wait_hover = None;
        self.to_page(!on);
        if self.peek != on { self.peek = on; self.set("peek", Value::Bool(on)); self.inst.window().request_redraw() }
        if on && self.by_keys { self.follow(false) }
    }
}

/// The key callback: arrows move, everything else is handled at once.
pub fn key(t: &str, repeat: bool) -> bool {
    if !repeat && app(|a| a.caught(keys::key_name(t), false, t.starts_with(char::from(slint::platform::Key::Escape)))) == Some(true) { return true }
    if let Some(d) = arrow(t) {
        if !repeat && app(|a| a.launching) != Some(true) { app(|a| { let n = a.now(); a.held.press(d, n); a.pad = false }); go(d, false) }
        return true
    }
    let spots = if t.starts_with(char::from(slint::platform::Key::Tab)) { look_around() } else { vec![] };
    app(|a| { let hit = a.key(t, repeat, &spots); a.inst.window().request_redraw(); hit }).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(id: &str, at: [f32; 4]) -> Spot { Spot { id: id.into(), layer: 0, at } }
    #[test]
    fn the_stick_points_one_way() {
        assert_eq!(stick_dir(0.3, 0.3, None), None);
        // slanted: the stronger side only
        assert_eq!((stick_dir(0.9, -0.65, None), stick_dir(0.65, -0.9, None)), (Some(1), Some(3)));
        // held to the right, a little more down than right changes nothing; clearly down does
        assert_eq!((stick_dir(0.7, -0.75, Some(1)), stick_dir(0.4, -0.9, Some(1))), (Some(1), Some(3)));
        assert_eq!((stick_dir(0.5, 0., Some(1)), stick_dir(0.4, 0., Some(1))), (Some(1), None));
    }
    #[test]
    fn things_in_line_come_first() {
        // names of different length below each other: the next one, not the one whose middle is closer
        let names = [s("long", [48., 200., 700., 60.]), s("short", [48., 260., 200., 60.]), s("same", [48., 320., 300., 60.])];
        assert_eq!(nearest([48., 140., 300., 60.], 3, &names).unwrap().id, "long");
        assert_eq!(nearest(names[2].at, 2, &names).unwrap().id, "short");
        let bar = [s("a", [0., 0., 50., 40.]), s("b", [60., 0., 50., 40.]), s("far", [55., 300., 50., 40.])];
        assert_eq!(nearest(bar[0].at, 1, &bar).unwrap().id, "b");
        assert_eq!(nearest(bar[1].at, 0, &bar).unwrap().id, "a");
        assert!(nearest(bar[0].at, 0, &bar).is_none());
        // nothing straight below: the nearest one to the side
        assert_eq!(nearest([400., 0., 50., 40.], 3, &bar).unwrap().id, "far");
    }
}
