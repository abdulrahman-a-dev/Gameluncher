//! The launcher itself: one window, the games in it, and everything that moves by the app's own clock.
use crate::{art::{self, Kind}, data::{self, Place, Settings}, library::{self, Library, Show, Sort}, gfx::{self, Effect, Gfx}, motion::{Camera, EASE, Held, bezier}, video::{Cmd, Player}};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, wgpu_30::wgpu};
use slint_interpreter::{Compiler, ComponentDefinition, ComponentInstance, Struct, Value};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, time::Instant};
use slint::winit_030::WinitWindowAccessor;

mod add;
mod edit;
mod proof;
use proof::Script;

pub type R<T> = Result<T, Box<dyn std::error::Error>>;
type Jobs = std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>>;
const THEMES: [&str; 2] = ["glow", "slices"];

/// What the screen needs to know about a game. Same place in the list as in `lib.games`.
struct Tile { slot: usize, shown: bool, rim: Option<wgpu::Texture>, tall: Option<wgpu::Texture>, glow: [f32; 3], open: f32, from: f32 }

/// A picture made on a worker thread, on its way to a game.
enum Art { Cover { cover: wgpu::Texture, bloom: wgpu::Texture, rim: wgpu::Texture, hue: f32 }, Tall(wgpu::Texture), Logo(wgpu::Texture), Back(bool, wgpu::Texture) }

struct App {
    s: Settings, keep: bool,
    g: Rc<Gfx>, inst: ComponentInstance, defs: HashMap<&'static str, ComponentDefinition>,
    theme: &'static str, full: bool,
    lib: Library, games: Vec<Tile>, show: Show, add: add::Adding, edit: edit::Editing, fetching: std::collections::HashSet<u32>, popup: &'static str, popup_on: bool, said: u32, fresh_until: f64,
    rows: Rc<VecModel<Value>>, slices: Rc<VecModel<Value>>,
    sel: usize, query: String, count: usize,
    held: Held<i8>, last_pick: f64, fast_until: f64, fast: bool,
    camera: Camera, following: bool, wheel: bool, mouse: (f64, f64), mouse_moved: bool,
    picked_at: f64, quick: bool, rims: [wgpu::Texture; 3], lit: [i32; 3], lit_now: usize,
    slice_at: f64, slice_time: f32, slice_curve: [f32; 4],
    backs: HashMap<(usize, bool), wgpu::Texture>, back_order: Vec<(usize, bool)>, back_shown: Option<(usize, bool)>, back_b: bool, asked: Vec<(usize, bool)>,
    soft: Option<wgpu::Texture>, open: bool, opened_at: f64, trailer: u8, muted: bool,
    player: Option<Player>, pictures: Vec<Image>, trailers: HashMap<u32, String>,
    /// Work for other threads: `work` for pictures, `net` for downloads, so a slow download never holds up a picture.
    work: Jobs, net: Jobs,
    start: Instant, last: f64, unglide: u8,
    script: Option<Script>, first_frame: Option<f64>, pictures_ready: Option<f64>, waiting: usize,
}
thread_local!(static APP: RefCell<Option<App>> = const { RefCell::new(None) });
fn app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> { APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f)) }

fn img(t: &wgpu::Texture) -> Value { Value::Image(Image::try_from(t.clone()).expect("texture format")) }
fn color([r, g, b]: [f32; 3]) -> Value { Value::Brush(slint::Color::from_rgb_f32(r, g, b).into()) }
fn num(v: f32) -> Value { Value::Number(v as f64) }
fn root() -> PathBuf {
    // shortcut: finds themes/ and mockups/ next to the project; step 1 gives the app its real folders
    let mut p = std::env::current_exe().unwrap_or_default();
    while p.pop() { if p.join("themes").is_dir() { return p } }
    ".".into()
}

impl App {
    fn now(&self) -> f64 { self.start.elapsed().as_secs_f64() }
    fn set(&self, name: &str, v: Value) { self.inst.set_global_property("App", name, v).unwrap_or_else(|e| panic!("{name}: {e}")) }
    fn slicing(&self) -> bool { self.theme == "slices" }

    fn size(&self) -> (f32, f32) {
        let (s, k) = (self.inst.window().size(), self.inst.window().scale_factor());
        (s.width as f32 / k, s.height as f32 / k)
    }
    fn call(&self, f: &str, args: &[Value]) -> Struct { match self.inst.invoke(f, args) { Ok(Value::Struct(s)) => s, e => panic!("{f}: {e:?}") } }
    fn field(s: &Struct, n: &str) -> f32 { match s.get_field(n) { Some(Value::Number(v)) => *v as f32, _ => 0. } }
    fn prop(&self, n: &str) -> f32 { match self.inst.get_property(n) { Ok(Value::Number(v)) => v as f32, _ => 0. } }

    fn row(&self, i: usize, change: impl FnOnce(&mut Struct)) {
        if let Some(Value::Struct(mut s)) = self.rows.row_data(i) { change(&mut s); self.rows.set_row_data(i, Value::Struct(s)) }
    }

    fn files(&self, i: usize) -> art::Files {
        let g = &self.lib.games[i];
        if self.keep { art::Files::of(g) } else { art::Files::sample(g.steam.unwrap_or(0), root().join("mockups/art")) }
    }

    /// The game `step` places further, if there is one.
    fn neighbor(&self, step: isize) -> Option<usize> {
        let at = self.games.get(self.sel)?.slot as isize + step;
        self.games.iter().position(|g| g.shown && g.slot as isize == at)
    }
    fn step(&mut self, dir: i8) {
        if self.open || self.popup() { return }
        let cols = if self.full { 1 } else { ((self.size().0 - 74.) / 194.).floor().max(1.) as isize };
        let by = match dir { 0 => -1, 1 => 1, 2 if !self.full => -cols, 3 if !self.full => cols, _ => return };
        if let Some(i) = self.neighbor(by) { self.following = true; self.wheel = false; self.select(i) }
    }

    /// Only a mouse that really moved chooses a game, not covers that slide under a resting one. The camera finishes its way and stays.
    fn hover(&mut self, i: usize) {
        if !std::mem::take(&mut self.mouse_moved) || i == self.sel || self.open { return }
        (self.following, self.wheel) = (false, self.following || self.wheel);
        self.select(i)
    }
    fn select(&mut self, i: usize) {
        if i >= self.games.len() || i == self.sel && self.lit[self.lit_now] == i as i32 { return }
        let now = self.now();
        self.fast = now - self.last_pick < 0.240;
        (self.last_pick, self.fast_until) = (now, now + 0.200);
        self.set("fast", Value::Bool(self.fast));
        self.sel = i;
        self.set("selected", num(i as f32));
        // the light: the next of the three pictures takes over, the old ones fade
        (self.picked_at, self.quick) = (now, self.fast);
        self.lit_now = (self.lit_now + 1) % 3;
        for l in &mut self.lit { if *l == i as i32 { *l = -1 } }
        self.lit[self.lit_now] = i as i32;
        self.set("lit", Value::Model(ModelRc::new(VecModel::from(self.lit.iter().map(|&l| num(l as f32)).collect::<Vec<_>>()))));
        self.set("lit-now", num(self.lit_now as f32));
        // slices: everything starts from where it is at this moment
        for g in &mut self.games { g.from = g.open }
        (self.slice_at, self.slice_time) = (now, if self.fast { 0.32 } else { 0.55 });
        self.slice_curve = if self.fast { [0.3, 0.6, 0.4, 1.] } else { EASE };
        self.back();
        for d in [1, -1, 2, 3] { if let Some(n) = self.neighbor(d) { self.fetch_back(n) } }
    }

    // ---- backgrounds: decoded before they are needed, the last dozen kept
    fn fetch_back(&mut self, i: usize) {
        let key = (i, self.full);
        if self.backs.contains_key(&key) || self.asked.contains(&key) { return }
        self.asked.push(key);
        let (d, q, files, id) = (self.g.device.clone(), self.g.queue.clone(), self.files(i), self.lib.games[i].id);
        let _ = self.work.send(Box::new(move || {
            let kept = files.made(if key.1 { "full.jpg" } else { "soft.png" });
            let p = gfx::open(&kept).unwrap_or_else(|| {
                let hero = files.open(Kind::Back);
                // without a background the cover's colors stand in: blurred, because enlarging it sharp would look bad
                let p = match &hero { Some(h) if key.1 => gfx::fill(h, 1920, 1080), Some(h) => gfx::blurred_stage(h), None => gfx::blurred_stage(&files.cover("")) };
                let _ = std::fs::create_dir_all(kept.parent().unwrap());
                if key.1 { if let Ok(f) = std::fs::File::create(&kept) { let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(f, 93).encode_image(&image::DynamicImage::from(p.clone()).into_rgb8()); } }
                else { let _ = p.save(&kept); }
                p
            });
            send(id, Art::Back(key.1, gfx::upload(&d, &q, p)));
        }));
    }
    fn back(&mut self) {
        let key = (self.sel, self.full);
        if self.back_shown == Some(key) { return }
        let Some(t) = self.backs.get(&key).cloned() else { return self.fetch_back(self.sel) };
        self.back_b = !self.back_b;
        self.set(if self.back_b { "back-b" } else { "back-a" }, img(&t));
        self.set("back-b-on", Value::Bool(self.back_b));
        self.back_shown = Some(key);
    }

    fn arrived(&mut self, id: u32, a: Art) {
        let Some(i) = self.at(id) else { return };
        match a {
            Art::Cover { cover, bloom, rim, hue } => {
                self.games[i].glow = gfx::hsl(hue, 0.95, 0.65);
                self.games[i].rim = Some(rim);
                self.row(i, |s| {
                    s.set_field("cover".into(), img(&cover));
                    s.set_field("bloom".into(), img(&bloom));
                    s.set_field("accent".into(), color(gfx::hsl(hue, 0.72, 0.74)));
                    s.set_field("glow".into(), color(gfx::hsl(hue, 0.70, 0.45)));
                });
                self.waiting -= 1;
                if self.waiting == 0 { self.pictures_ready = Some(self.now()) }
            }
            Art::Tall(t) => { self.row(i, |s| s.set_field("tall".into(), img(&t))); self.games[i].tall = Some(t) }
            Art::Logo(t) => self.row(i, |s| s.set_field("logo".into(), img(&t))),
            Art::Back(full, t) => {
                let key = (i, full);
                self.asked.retain(|k| *k != key);
                self.backs.insert(key, t);
                self.back_order.push(key);
                while self.back_order.len() > 12 {
                    let old = self.back_order.remove(0);
                    if Some(old) != self.back_shown { self.backs.remove(&old); } else { self.back_order.push(old) }
                }
                if key == (self.sel, self.full) { self.back() }
            }
        }
        self.inst.window().request_redraw();
    }

    fn search(&mut self, q: &str) {
        self.query = q.into();
        self.set("query", Value::String(q.into()));
        self.relist();
    }
    /// Search, sort, filter or library changed: every game glides, fades or comes back from where it is.
    fn relist(&mut self) {
        let list = self.lib.list(&self.query, self.show, self.s.sort);
        let mut slots = vec![None; self.games.len()];
        for (n, &i) in list.iter().enumerate() { slots[i] = Some(n) }
        let mut changed = vec![];
        for (i, g) in self.games.iter_mut().enumerate() {
            match slots[i] {
                Some(n) => { if !g.shown || g.slot != n { changed.push((i, n, true, !g.shown)) } g.slot = n }
                None => if g.shown { changed.push((i, g.slot, false, false)) }
            }
            g.shown = slots[i].is_some();
        }
        self.count = list.len();
        self.set("glide", Value::Bool(true));
        for (i, slot, shown, jump) in changed {
            self.row(i, |s| {
                s.set_field("slot".into(), num(slot as f32));
                s.set_field("shown".into(), Value::Bool(shown));
                s.set_field("jump".into(), Value::Bool(jump));
            });
        }
        self.set("count", num(self.count as f32));
        self.unglide = 3;
        if self.games.get(self.sel).is_some_and(|g| !g.shown) && let Some(&f) = list.first() { self.select(f) }
        self.following = true;
        self.inst.window().request_redraw();
    }
    fn sort(&mut self, n: i32) {
        self.s.sort = match n { 1 => Sort::Name, 2 => Sort::Playtime, _ => Sort::Played };
        self.set("sort", num(n as f32));
        self.relist();
    }
    fn show(&mut self, what: Show) {
        self.show = if self.show == what { Show::All } else { what };
        self.set("show", num(self.show as i32 as f32));
        self.relist();
    }
    /// Puts game `i` of the library on the screen. `fresh` ones rise into place.
    fn tile(&mut self, i: usize, fresh: bool) {
        let (x, now) = (&self.lib.games[i], data::now());
        let empty = gfx::texture(&self.g.device, 1, 1);
        let when = if x.played == 0 { "Not played yet".into() } else { library::when(data::day(now) - data::day(x.played)) };
        self.rows.push(Value::Struct(Struct::from_iter([
            ("name".into(), Value::String(x.name.as_str().into())), ("line".into(), Value::String(x.line(now, data::day).into())),
            ("hours".into(), Value::String(if x.seconds == 0 { "New".into() } else { format!("{} played", library::hours(x.seconds)) }.into())), ("when".into(), Value::String(when.into())),
            ("cover".into(), img(&empty)), ("tall".into(), img(&empty)), ("bloom".into(), img(&empty)), ("logo".into(), img(&empty)),
            ("accent".into(), color([0.5; 3])), ("on-accent".into(), color([0.043, 0.051, 0.063])), ("glow".into(), color([0.; 3])),
            ("slot".into(), num(i as f32)), ("shown".into(), Value::Bool(true)), ("jump".into(), Value::Bool(false)), ("fresh".into(), Value::Bool(fresh)),
        ])));
        self.slices.push(Value::Struct(Struct::from_iter([("x".into(), num(0.)), ("w".into(), num(58.))])));
        self.games.push(Tile { slot: i, shown: true, rim: None, tall: None, glow: [1.; 3], open: 0., from: 0. });
        if fresh { self.fresh_until = self.now() + 1. }
        self.load_art(i);
    }
    fn load_art(&mut self, i: usize) {
        self.waiting += 1;
        let (d, q, files, id, name) = (self.g.device.clone(), self.g.queue.clone(), self.files(i), self.lib.games[i].id, self.lib.games[i].name.clone());
        let _ = self.work.send(Box::new(move || {
            let c = files.cover(&name);
            send(id, Art::Cover {
                cover: gfx::upload(&d, &q, gfx::fill(&c, 236, 354)), bloom: gfx::upload(&d, &q, gfx::bloom(&c)),
                rim: gfx::upload(&d, &q, gfx::rim_colors(&c)), hue: gfx::hue(&c),
            });
            // originals can be larger than any screen needs
            send(id, Art::Tall(gfx::upload(&d, &q, if c.height() > 1200 { gfx::fill(&c, 800, 1200) } else { c })));
            if let Some(l) = files.open(Kind::Logo) { send(id, Art::Logo(gfx::upload(&d, &q, gfx::inside(&l, 1120, 640)))) }
        }));
    }

    fn open_game(&mut self, on: bool) {
        if !self.slicing() || on == self.open || self.games.is_empty() { return }
        (self.open, self.opened_at, self.trailer) = (on, self.now(), 0);
        if on {
            let k = self.inst.window().scale_factor();
            let h = self.size().1 * k;
            self.soft = Some(gfx::texture(&self.g.device, (h * 0.667) as u32, h as u32));
            self.set("soft-cover", img(self.soft.as_ref().unwrap()));
            if let Some(t) = self.backs.get(&(self.sel, true)) { self.set("page-back", img(t)) }
        } else if let Some(p) = &self.player { p.send(Cmd::Stop) }
        self.set("video-on", Value::Bool(false));
        self.set("open", Value::Bool(on));
    }
    fn mute(&mut self) {
        self.muted = !self.muted;
        self.s.muted = self.muted;
        self.set("muted", Value::Bool(self.muted));
        if let Some(p) = &self.player { p.send(Cmd::Sound(!self.muted, self.s.trailer_volume)) }
    }

    /// Swap the theme inside the same window.
    fn look(&mut self, theme: &'static str, full: bool) -> R<()> {
        self.open_game(false);
        self.held.clear();
        self.remember();
        let theme = if self.defs.contains_key(theme) { theme } else { "glow" };
        if theme != self.theme { self.inst = make(&self.defs[theme], Some(&self.inst))?; self.theme = theme }
        self.full = full;
        self.dress();
        self.inst.window().set_fullscreen(full);
        self.camera = Camera::default();
        self.back_shown = None;
        self.lit = [-1; 3];
        self.last_pick = 0.;
        self.select(self.sel);
        for g in &mut self.games { g.open = 0.; g.from = 0. }
        if let Some(g) = self.games.get_mut(self.sel) { g.open = 1. }
        self.following = true;
        Ok(())
    }
    /// Normal mode or full screen, each with the theme chosen for it.
    fn mode(&mut self, full: bool) {
        let want = if full { &self.s.theme_full } else { &self.s.theme_normal };
        let theme = THEMES.into_iter().find(|t| t == want).unwrap_or("glow");
        if let Err(e) = self.look(theme, full) { data::log(&format!("theme {theme}: {e}")) }
    }
    /// Notes where the window is. A full screen or maximized window keeps the place it goes back to.
    fn remember(&mut self) {
        let w = self.inst.window();
        if self.first_frame.is_none() || self.full || w.is_minimized() { return }
        let old = self.s.window.unwrap_or_default();
        let (p, z) = (w.position(), w.size());
        self.s.window = Some(if w.is_maximized() && old.w > 0 { Place { max: true, ..old } } else { Place { x: p.x, y: p.y, w: z.width, h: z.height, max: w.is_maximized() } });
    }
    fn save(&mut self) {
        if self.keep && let Err(e) = data::save(&data::dir().join("library.json"), &self.lib) { data::log(&format!("could not save the library: {e}")) }
        self.remember();
        (self.s.full, self.s.selected) = (self.full, self.lib.games.get(self.sel).map_or(String::new(), |g| g.name.clone()));
        if self.keep && let Err(e) = data::save(&data::dir().join("settings.json"), &self.s) { data::log(&format!("could not save the settings: {e}")) }
    }
    /// Give a fresh theme everything it needs.
    fn dress(&self) {
        self.set("games", Value::Model(ModelRc::from(self.rows.clone())));
        self.set("slices", Value::Model(ModelRc::from(self.slices.clone())));
        self.set("rims", Value::Model(ModelRc::new(VecModel::from(self.rims.iter().map(img).collect::<Vec<_>>()))));
        self.set("count", num(self.count as f32));
        self.set("full", Value::Bool(self.full));
        self.set("query", Value::String(self.query.as_str().into()));
        self.set("muted", Value::Bool(self.muted));
        self.set("sort", num(self.s.sort as i32 as f32));
        self.set("show", num(self.show as i32 as f32));
        self.dress_add();
        self.dress_edit();
    }

    fn key(&mut self, t: &str, repeat: bool) -> bool {
        use slint::platform::Key::*;
        let is = |k: slint::platform::Key| t.starts_with(char::from(k));
        let now = self.now();
        if let Some(d) = arrow(t) { if !repeat { self.step(d); self.held.press(d, now) } return true }
        if repeat && !is(Backspace) { return true }
        if self.popup() { if is(Escape) { self.close_popup() } return true }
        if is(Escape) { if self.open { self.open_game(false) } else if self.full { self.mode(false) } else { self.search("") } }
        else if is(Return) { self.open_game(true) }
        else if is(F4) { let (w, h) = self.size(); self.edit([w / 2., h / 2.]) }
        else if is(F11) { self.mode(!self.full) }
        else if is(F1) { self.look("glow", false).ok(); }
        else if is(F2) { self.look("glow", true).ok(); }
        else if is(F3) { self.look("slices", true).ok(); }
        else if is(Backspace) { let mut q = self.query.clone(); q.pop(); self.search(&q) }
        else if !self.full && t.chars().all(|c| !c.is_control() && !('\u{E000}'..='\u{F8FF}').contains(&c)) { let q = self.query.clone() + t; self.search(&q) }
        else { return false }
        true
    }

    /// Everything that moves by the launcher's own clock, once per picture on screen.
    fn frame(&mut self) {
        let now = self.now();
        let dt = (now - self.last).clamp(0., 0.05) as f32;
        self.last = now;
        if self.first_frame.is_none() { self.first_frame = Some(now) }
        if self.unglide > 0 { self.unglide -= 1; if self.unglide == 0 {
            for i in 0..self.games.len() { if let Some(Value::Struct(s)) = self.rows.row_data(i) { if matches!(s.get_field("jump"), Some(Value::Bool(true))) { self.row(i, |s| s.set_field("jump".into(), Value::Bool(false))) } } }
        } }
        if self.fresh_until > 0. && now > self.fresh_until {
            self.fresh_until = 0.;
            for i in 0..self.games.len() { self.row(i, |s| s.set_field("fresh".into(), Value::Bool(false))) }
        }
        if self.games.is_empty() { return }
        if let Some(d) = self.held.due(now) { self.step(d) }
        if self.fast && now > self.fast_until { self.fast = false; self.set("fast", Value::Bool(false)) }
        let mut moving = self.held.active() || self.fast || self.unglide > 0 || self.script.is_some();
        let (w, h) = self.size();
        let t = (now - self.picked_at) as f32;

        let (mut from, mut size, mut view) = (0., 0., w);
        let content;
        if self.slicing() {
            let p = bezier(self.slice_curve, ((now - self.slice_at) as f32) / self.slice_time);
            let (gap, open, n) = (4., h * 0.667, self.count.max(1) as f32);
            let thin = ((w - open - gap * (n - 1.)) / (n - 1.).max(1.)).max(58.);
            let mut order: Vec<usize> = (0..self.games.len()).filter(|&i| self.games[i].shown).collect();
            order.sort_by_key(|&i| self.games[i].slot);
            let mut x = 0.;
            for i in order {
                let to = if i == self.sel { 1. } else { 0. };
                let g = &mut self.games[i];
                g.open = g.from + (to - g.from) * p;
                let wide = thin + (open - thin) * g.open;
                if i == self.sel { (from, size) = (x, wide) }
                let v = Value::Struct(Struct::from_iter([("x".into(), num(x)), ("w".into(), num(wide))]));
                if self.slices.row_data(i) != Some(v.clone()) { self.slices.set_row_data(i, v) }
                x += wide + gap;
            }
            content = x - gap;
            moving |= p < 1.;
        } else {
            let (p, e) = (self.call("place", &[num(self.games[self.sel].slot as f32)]), self.call("extent", &[]));
            if self.full { (from, size) = (Self::field(&p, "x"), Self::field(&p, "w")); content = Self::field(&e, "w") }
            else { (from, size, view) = (Self::field(&p, "y"), Self::field(&p, "h"), h); content = Self::field(&e, "h") }
        }
        let max = (content - view).max(0.);
        if self.following { self.camera.aim(from, size, view, content) }
        if self.following || self.wheel || self.camera.pos > max {
            self.camera.target = self.camera.target.clamp(0., max);
            let going = self.camera.step(dt, max);
            self.set("camera", num(self.camera.pos));
            if !going && t > 0.7 { self.following = false; self.wheel = false }
            moving = true;
        }

        if self.full && !self.slicing() {
            // the light, second by second (section 5 of the spec)
            let k = |a: f32, b: f32| if self.quick { b } else { a };
            let b = t / k(0.9, 0.18);
            let (size, light) = if b < 0.55 { let e = bezier(EASE, b / 0.55); (0.8 + 0.32 * e, e) } else { let e = bezier(EASE, (b - 0.55) / 0.45); (1.12 - 0.08 * e, 1. - 0.2 * e) };
            self.set("bloom-size", num(size));
            self.set("bloom-light", num(light));
            if let Some(rim) = &self.games[self.sel].rim {
                let after = k(0.8, 0.2);
                let s = t / k(1., 0.24);
                self.g.draw(&self.rims[self.lit_now], rim, Effect {
                    size: [210. + 128., 315. + 128.], cover: [210., 315.],
                    race: 181. * bezier([0.62, 0.02, 0.18, 1.], t / k(0.68, 0.16)),
                    sparks: 1. - ((s - 0.66) / 0.34).clamp(0., 1.),
                    orbit: 20. + 360. * ((t - after).max(0.) / 5.5).fract(),
                    orbit_light: 0.85 * bezier([0.25, 0.1, 0.25, 1.], (t - after) / k(0.6, 0.2)),
                    glow: { let [r, g, b] = self.games[self.sel].glow; [r, g, b, 1.] },
                    sheen: -0.7 + 1.4 * bezier([0.4, 0., 0.2, 1.], (t - k(0.12, 0.)) / k(0.85, 0.22)),
                    ..Default::default()
                });
            }
            moving = true;
        }

        let p = if self.slicing() { self.prop("opening") } else { 0. };
        if p > 0. && p < 0.86 && let (Some(soft), Some(tall)) = (&self.soft, &self.games[self.sel].tall) {
            let (f, a) = if p < 0.3 { (0.18 * p / 0.3, 1.) } else { let e = ((p - 0.3) / 0.55).min(1.); (0.18 + 0.32 * e, 1. - e) };
            self.g.draw(soft, tall, Effect { mode: 1., soft: f, alpha: a, ..Default::default() });
        }
        if self.open {
            // loading starts after 200 ms of rest, playing after 1 second
            let t = now - self.opened_at;
            if self.trailer == 0 && t > 0.2 {
                self.trailer = 1;
                if self.player.is_none() {
                    match Player::new(&self.g, || { let _ = slint::invoke_from_event_loop(|| { app(|a| a.inst.window().request_redraw()); }); }) {
                        Ok(p) => { self.pictures = p.textures.iter().map(|t| Image::try_from(t.clone()).unwrap()).collect(); self.player = Some(p) }
                        Err(e) => data::log(&format!("no trailers: {e}")),
                    }
                }
                let id = self.lib.games[self.sel].steam.unwrap_or(0);
                if let Some(p) = &mut self.player {
                    p.reset();
                    let url = self.trailers.get(&id).cloned().unwrap_or_else(|| root().join(format!("mockups/art/{id}_t.mp4")).display().to_string());
                    p.send(Cmd::Load(url));
                    p.send(Cmd::Sound(!self.muted, self.s.trailer_volume));
                }
            } else if self.trailer == 1 && t > 1. { self.trailer = 2; if let Some(p) = &self.player { p.send(Cmd::Play) } }
            let g = self.g.clone();
            if let Some(p) = &mut self.player {
                if let Some(e) = p.error() { data::log(&e); if let Some(s) = &mut self.script { s.notes.push(e) } }
                if let Some(i) = p.newest(&g) {
                    let v = Value::Image(self.pictures[i].clone());
                    self.set("video", v);
                    if self.trailer == 2 { self.trailer = 3; self.set("video-on", Value::Bool(true)); if let Some(s) = &mut self.script { s.notes.push(format!("trailer: first picture {:.2} s after opening", t)) } }
                    if let Some(s) = &mut self.script { s.pictures += 1 }
                }
            }
            moving |= t < 1.2;
        }
        if moving {
            // straight to the window: Slint's own request goes through a 6 ms timer, which beats against a 165 Hz screen
            self.inst.window().with_winit_window(|w| w.request_redraw());
        }
    }
}

fn send(id: u32, a: Art) { let _ = slint::invoke_from_event_loop(move || { app(|x| x.arrived(id, a)); }); }

fn make(def: &ComponentDefinition, old: Option<&ComponentInstance>) -> R<ComponentInstance> {
    let inst = match old { Some(o) => def.create_with_existing_window(o.window())?, None => def.create()? };
    let on = |name: &str, f: Box<dyn Fn(&[Value]) -> Value>| inst.set_global_callback("App", name, f).map_err(|e| format!("{name}: {e}"));
    let int = |v: &[Value]| match v.first() { Some(Value::Number(n)) => *n as f32, _ => 0. };
    on("hover", Box::new(move |v| { let i = int(v) as usize; app(|a| a.hover(i)); Value::Void }))?;
    on("press", Box::new(move |v| { let i = int(v) as usize; app(|a| { a.select(i); a.open_game(true) }); Value::Void }))?;
    on("close", Box::new(|_| { app(|a| a.open_game(false)); Value::Void }))?;
    on("mute", Box::new(|_| { app(|a| a.mute()); Value::Void }))?;
    on("play", Box::new(|_| Value::Void))?;
    on("wheel", Box::new(move |v| { let d = int(v); app(|a| { a.following = false; a.wheel = true; a.camera.target -= d * 1.6; a.inst.window().request_redraw() }); Value::Void }))?;
    on("sort-by", Box::new(move |v| { let n = int(v) as i32; app(|a| a.sort(n)); Value::Void }))?;
    on("action", Box::new(|v| { if let Some(Value::String(what)) = v.first() { let at = [v.get(1), v.get(2)].map(|x| match x { Some(Value::Number(n)) => *n as f32, _ => 0. }); app(|a| a.action(what, at)); } Value::Void }))?;
    on("folder", Box::new(move |v| { let i = int(v) as usize; app(|a| a.folder_row(i)); Value::Void }))?;
    on("pick", Box::new(move |v| { let (i, k) = (int(v) as usize, int(&v[1..]) as i32); app(|a| a.pick(i, k)); Value::Void }))?;
    on("edit-tab-to", Box::new(move |v| { let n = int(v) as usize; app(|a| a.edit_tab(n)); Value::Void }))?;
    on("choose-pic", Box::new(move |v| { let n = int(v) as usize; app(|a| a.choose_pic(n)); Value::Void }))?;
    on("choose-steam", Box::new(move |v| { let n = int(v) as usize; app(|a| a.choose_steam(n)); Value::Void }))?;
    on("find-on-steam", Box::new(|v| { if let Some(Value::String(t)) = v.first() { app(|a| a.find_on_steam(t)); } Value::Void }))?;
    on("key", Box::new(|v| {
        let (Some(Value::String(t)), Some(Value::Bool(r))) = (v.first(), v.get(1)) else { return Value::Bool(false) };
        Value::Bool(app(|a| { let hit = a.key(t.as_str(), *r); a.inst.window().request_redraw(); hit }).unwrap_or(false))
    }))?;
    on("key-up", Box::new(|v| {
        if let Some(Value::String(t)) = v.first() { app(|a| if let Some(d) = arrow(t.as_str()) { a.held.release(d) }); }
        Value::Void
    }))?;
    Ok(inst)
}
fn arrow(t: &str) -> Option<i8> {
    use slint::platform::Key::*;
    [LeftArrow, RightArrow, UpArrow, DownArrow].into_iter().position(|k| t.starts_with(char::from(k))).map(|d| d as i8)
}

fn theme(dir: &std::path::Path, name: &str) -> Result<ComponentDefinition, String> {
    let mut c = Compiler::new();
    c.set_library_paths(HashMap::from([("launcher".into(), dir.join("themes/shared"))]));
    c.set_edition((1, 19));
    let r = wait(c.build_from_path(dir.join("themes").join(name).join("theme.slint")));
    let text = r.diagnostics().map(|d| d.to_string()).collect::<Vec<_>>().join("\n");
    if r.has_errors() { return Err(text) }
    if !text.is_empty() { data::log(&text) }
    r.component("Theme").ok_or("theme.slint must export `Theme`".into())
}

fn workers(n: usize) -> Jobs {
    let (work, jobs) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
    let jobs = std::sync::Arc::new(std::sync::Mutex::new(jobs));
    for _ in 0..n {
        let jobs = jobs.clone();
        std::thread::spawn(move || loop { let Ok(j) = jobs.lock().unwrap().recv() else { break }; j() });
    }
    work
}

/// `settings` is None for the measured run: it always starts the same and changes nothing.
pub fn run(settings: Option<Settings>) -> R<()> {
    let start = Instant::now();
    let keep = settings.is_some();
    let s = settings.unwrap_or_default();
    let arg = |s: &str| std::env::args().any(|a| a == s);
    let g = Rc::new(Gfx::new());
    slint::BackendSelector::new().backend_name("winit".into()).renderer_name("skia".into()).with_winit_custom_application_handler(proof::Awake)
        .require_wgpu_30(slint::wgpu_30::WGPUConfiguration::Manual { instance: g.instance.clone(), adapter: g.adapter.clone(), device: g.device.clone(), queue: g.queue.clone() })
        .select()?;
    let gpu = start.elapsed().as_secs_f64();

    let dir = root();
    let mut defs = HashMap::new();
    for t in THEMES {
        match theme(&dir, t) {
            Ok(d) => { defs.insert(t, d); }
            Err(e) if t == "glow" => return Err(e.into()),
            Err(e) => data::log(&format!("theme {t} is broken, using Glow instead:\n{e}")),
        }
    }
    let themes = start.elapsed().as_secs_f64();

    let (work, net) = (workers(4), workers(4));

    let inst = make(&defs["glow"], None)?;
    match s.window.filter(on_a_screen) {
        Some(p) => {
            inst.window().set_position(slint::PhysicalPosition::new(p.x, p.y));
            inst.window().set_size(slint::PhysicalSize::new(p.w, p.h));
            inst.window().set_maximized(p.max);
        }
        None => inst.window().set_size(slint::LogicalSize::new(1600., 900.)),
    }
    let lib = match keep { true => data::load(&data::dir().join("library.json")), false => proof::sample() };
    let k = 1.12;
    let rims = std::array::from_fn(|_| gfx::texture(&g.device, (338. * k) as u32, (443. * k) as u32));
    let trailers = std::fs::read_to_string(dir.join("mockups/art/trailers.js")).unwrap_or_default().lines()
        .filter_map(|l| { let mut p = l.split('"'); Some((p.nth(1)?.parse().ok()?, p.nth(1)?.to_string())) }).collect();

    let (muted, full) = (s.muted, s.full);
    let sel = lib.games.iter().position(|x| x.name == s.selected).unwrap_or(0);
    let mut a = App {
        s, keep, g: g.clone(), inst, defs, theme: "glow", full: false, lib, games: vec![], show: Show::All, add: Default::default(), edit: Default::default(), fetching: Default::default(), popup: "", popup_on: false, said: 0, fresh_until: 0., rows: Default::default(), slices: Default::default(), sel, query: String::new(), count: 0,
        held: Held::default(), last_pick: -9., fast_until: 0., fast: false, camera: Camera::default(), following: false, wheel: false, mouse: (0., 0.), mouse_moved: false,
        picked_at: 0., quick: false, rims, lit: [-1; 3], lit_now: 0, slice_at: 0., slice_time: 0.55, slice_curve: EASE,
        backs: HashMap::new(), back_order: vec![], back_shown: None, back_b: false, asked: vec![], soft: None, open: false, opened_at: 0., trailer: 0, muted,
        player: None, pictures: vec![], trailers, work, net, start, last: 0., unglide: 0,
        script: arg("--proof").then(Script::default), first_frame: None, pictures_ready: None, waiting: 0,
    };
    for i in 0..a.lib.games.len() { a.tile(i, false) }
    a.dress();
    a.relist();
    a.unglide = 0;
    a.set("glide", Value::Bool(false));
    a.select(sel);
    if keep { a.look_for_games(); a.fetch_missing() }
    a.following = true;
    if full { a.mode(true) }
    data::log(&format!("graphics card {gpu:.2} s, themes {:.2} s, window made {:.2} s", themes - gpu, start.elapsed().as_secs_f64() - themes));
    a.inst.window().set_rendering_notifier(|s, _| match s {
        slint::RenderingState::BeforeRendering => { app(|a| { a.tick_script(); if let Some(s) = &mut a.script { s.begin() } a.frame() }); }
        slint::RenderingState::AfterRendering => { app(|a| { let g = a.g.clone(); if let Some(s) = &mut a.script { s.end(&g) } }); }
        _ => {}
    }).map_err(|e| format!("{e:?}"))?;
    if let Some(s) = &mut a.script { s.steps = proof::steps(); s.clock = gfx::Clock::new(&g) }
    a.inst.window().on_winit_window_event(|_, e| {
        use slint::winit_030::winit::event::WindowEvent::*;
        match e {
            RedrawRequested => { app(|a| { let g = a.g.clone(); if let Some(s) = &mut a.script { s.asked(&g) } }); }
            CursorMoved { position: p, .. } => { app(|a| if a.mouse != (p.x, p.y) { (a.mouse, a.mouse_moved) = ((p.x, p.y), true) }); }
            DroppedFile(p) => { let p = p.clone(); app(|a| a.dropped(p)); }
            _ => {}
        }
        slint::winit_030::EventResult::Propagate
    });
    let handle = a.inst.clone_strong();
    APP.with(|x| *x.borrow_mut() = Some(a));
    handle.run()?;
    app(|a| a.save());
    // leave at once: taking the graphics down piece by piece while the card still draws the last picture
    // crashes inside Direct3D (0x87A), and Windows frees everything anyway
    std::process::exit(0)
}

/// Someone started the launcher again: show this one.
pub fn come_forward() {
    let _ = slint::invoke_from_event_loop(|| { app(|a| {
        a.inst.window().set_minimized(false);
        a.inst.window().with_winit_window(|w| w.focus_window());
    }); });
}

/// Is enough of the title bar on a screen that is still connected?
fn on_a_screen(p: &Place) -> bool {
    use windows::Win32::{Foundation::RECT, Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromRect}};
    let bar = RECT { left: p.x + 100, top: p.y + 10, right: p.x + p.w as i32 - 100, bottom: p.y + 30 };
    p.w >= 300 && p.h >= 200 && unsafe { !MonitorFromRect(&bar, MONITOR_DEFAULTTONULL).is_invalid() }
}

fn wait<F: Future>(f: F) -> F::Output {
    let mut f = std::pin::pin!(f);
    let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
    loop { if let std::task::Poll::Ready(v) = f.as_mut().poll(&mut cx) { return v } std::thread::yield_now() }
}

/// Private memory in MB, the number Task Manager shows.
pub fn memory() -> f64 {
    use windows::Win32::System::{ProcessStatus::*, Threading::GetCurrentProcess};
    let mut c = PROCESS_MEMORY_COUNTERS_EX2 { cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32, ..Default::default() };
    unsafe { let _ = GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast(), c.cb); }
    c.PrivateWorkingSetSize as f64 / 1048576.
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_theme_loads() { for t in super::THEMES { if let Err(e) = super::theme(&super::root(), t) { panic!("{t}:\n{e}") } } }
}
