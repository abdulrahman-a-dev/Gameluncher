//! Step 0: can Slint do this smoothly? One window, 50 games, both kinds of mode, every hard effect, all measured.
//! `gameluncher` lets you try it, `gameluncher --proof` plays a fixed script and writes data/proof.txt.
use crate::{gfx::{self, Effect, Gfx}, motion::{Camera, EASE, Held, bezier}, video::{Cmd, Player}};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, wgpu_30::wgpu};
use slint_interpreter::{Compiler, ComponentDefinition, ComponentInstance, Struct, Value};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, time::Instant};
use slint::winit_030::WinitWindowAccessor;

type R<T> = Result<T, Box<dyn std::error::Error>>;
const NAMES: [(u32, &str, u32, &str); 18] = [(3489700, "Stellar Blade", 31, "Today"), (1245620, "Elden Ring", 118, "Yesterday"), (1621690, "Core Keeper", 46, "2 days ago"), (764790, "The Messenger", 9, "4 days ago"), (2322010, "God of War Ragnarök", 27, "Last week"), (1671210, "Deltarune", 14, "Last week"), (1657630, "Slime Rancher 2", 22, "2 weeks ago"), (368340, "CrossCode", 38, "3 weeks ago"), (108600, "Project Zomboid", 64, "Last month"), (2420110, "Horizon Forbidden West", 17, "Last month"), (606160, "Routine", 5, "2 months ago"), (1227690, "Severed Steel", 7, "2 months ago"), (1478500, "Big Walk", 3, "3 months ago"), (1086940, "Baldur's Gate 3", 1, "Last year"), (413150, "Stardew Valley", 80, "Last year"), (2161700, "Persona 3 Reload", 12, "Last year"), (1623730, "Palworld", 6, "Last year"), (234140, "Mad Max", 2, "Last year")];
const COUNT: usize = 50;

struct Game { id: u32, name: String, slot: usize, shown: bool, rim: Option<wgpu::Texture>, tall: Option<wgpu::Texture>, glow: [f32; 3], open: f32, from: f32 }

/// A picture made on a worker thread, on its way to a game.
enum Art { Cover { cover: wgpu::Texture, bloom: wgpu::Texture, rim: wgpu::Texture, hue: f32 }, Tall(wgpu::Texture), Logo(wgpu::Texture), Back(bool, wgpu::Texture) }

struct App {
    g: Rc<Gfx>, inst: ComponentInstance, defs: HashMap<&'static str, ComponentDefinition>,
    theme: &'static str, full: bool,
    games: Vec<Game>, rows: Rc<VecModel<Value>>, slices: Rc<VecModel<Value>>,
    sel: usize, query: String, count: usize,
    held: Held<i8>, last_pick: f64, fast_until: f64, fast: bool,
    camera: Camera, following: bool, wheel: bool,
    picked_at: f64, quick: bool, rims: [wgpu::Texture; 3], lit: [i32; 3], lit_now: usize,
    slice_at: f64, slice_time: f32, slice_curve: [f32; 4],
    backs: HashMap<(usize, bool), wgpu::Texture>, back_order: Vec<(usize, bool)>, back_shown: Option<(usize, bool)>, back_b: bool, asked: Vec<(usize, bool)>,
    soft: Option<wgpu::Texture>, open: bool, opened_at: f64, trailer: u8, muted: bool,
    player: Option<Player>, pictures: Vec<Image>, trailers: HashMap<u32, String>,
    work: std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>>,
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

    /// The game `step` places further, if there is one.
    fn neighbor(&self, step: isize) -> Option<usize> {
        let at = self.games[self.sel].slot as isize + step;
        self.games.iter().position(|g| g.shown && g.slot as isize == at)
    }
    fn step(&mut self, dir: i8) {
        if self.open { return }
        let cols = if self.full { 1 } else { ((self.size().0 - 74.) / 194.).floor().max(1.) as isize };
        let by = match dir { 0 => -1, 1 => 1, 2 if !self.full => -cols, 3 if !self.full => cols, _ => return };
        if let Some(i) = self.neighbor(by) { self.following = true; self.wheel = false; self.select(i) }
    }

    fn select(&mut self, i: usize) {
        if i == self.sel && self.lit[self.lit_now] == i as i32 { return }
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
        let (d, q, id, dir) = (self.g.device.clone(), self.g.queue.clone(), self.games[i].id, root());
        let _ = self.work.send(Box::new(move || {
            let kept = dir.join(format!("data/cache/{id}_{}.png", if key.1 { "full" } else { "soft" })).with_extension(if key.1 { "jpg" } else { "png" });
            let p = gfx::open(&kept).unwrap_or_else(|| {
                let hero = gfx::open(&dir.join(format!("mockups/art/{id}_h.jpg"))).unwrap_or_else(|| image::RgbaImage::new(16, 9));
                let p = if key.1 { gfx::fill(&hero, 1920, 1080) } else { gfx::blurred_stage(&hero) };
                let _ = std::fs::create_dir_all(kept.parent().unwrap());
                if key.1 { if let Ok(f) = std::fs::File::create(&kept) { let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(f, 93).encode_image(&image::DynamicImage::from(p.clone()).into_rgb8()); } }
                else { let _ = p.save(&kept); }
                p
            });
            send(i, Art::Back(key.1, gfx::upload(&d, &q, p)));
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

    fn arrived(&mut self, i: usize, a: Art) {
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
        let mut n = 0;
        let mut changed = vec![];
        for (i, g) in self.games.iter_mut().enumerate() {
            let on = g.name.to_lowercase().contains(&q.to_lowercase());
            if on { if !g.shown || g.slot != n { changed.push((i, n, true, !g.shown)) } g.slot = n; n += 1 }
            else if g.shown { changed.push((i, g.slot, false, false)) }
            g.shown = on;
        }
        self.count = n;
        self.set("glide", Value::Bool(true));
        for (i, slot, shown, jump) in changed {
            self.row(i, |s| {
                s.set_field("slot".into(), num(slot as f32));
                s.set_field("shown".into(), Value::Bool(shown));
                s.set_field("jump".into(), Value::Bool(jump));
            });
        }
        self.set("count", num(n as f32));
        self.unglide = 3;
        if !self.games[self.sel].shown { if let Some(f) = self.games.iter().position(|g| g.shown) { self.select(f) } }
        self.following = true;
    }

    fn open_game(&mut self, on: bool) {
        if !self.slicing() || on == self.open { return }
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
        self.set("muted", Value::Bool(self.muted));
        if let Some(p) = &self.player { p.send(Cmd::Sound(!self.muted, 0.6)) }
    }

    /// Swap the theme inside the same window.
    fn look(&mut self, theme: &'static str, full: bool) -> R<()> {
        self.open_game(false);
        self.held.clear();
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
        self.games[self.sel].open = 1.;
        self.following = true;
        Ok(())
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
    }

    fn key(&mut self, t: &str, repeat: bool) -> bool {
        use slint::platform::Key::*;
        let is = |k: slint::platform::Key| t.starts_with(char::from(k));
        let now = self.now();
        if let Some(d) = arrow(t) { if !repeat { self.step(d); self.held.press(d, now) } return true }
        if repeat && !is(Backspace) { return true }
        if is(Escape) { if self.open { self.open_game(false) } else if self.full { self.look("glow", false).ok(); } else { self.search("") } }
        else if is(Return) { self.open_game(true) }
        else if is(F11) { let f = !self.full; self.look(if f { "slices" } else { "glow" }, f).ok(); }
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
                        Err(e) => eprintln!("no trailers: {e}"),
                    }
                }
                if let Some(p) = &mut self.player {
                    p.reset();
                    let id = self.games[self.sel].id;
                    let url = self.trailers.get(&id).cloned().unwrap_or_else(|| root().join(format!("mockups/art/{id}_t.mp4")).display().to_string());
                    p.send(Cmd::Load(url));
                    p.send(Cmd::Sound(!self.muted, 0.6));
                }
            } else if self.trailer == 1 && t > 1. { self.trailer = 2; if let Some(p) = &self.player { p.send(Cmd::Play) } }
            let g = self.g.clone();
            if let Some(p) = &mut self.player {
                if let Some(e) = p.error() { eprintln!("{e}"); if let Some(s) = &mut self.script { s.notes.push(e) } }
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

/// For the measured run: when a picture has been handed over.
struct Awake;
impl slint::winit_030::CustomApplicationHandler for Awake {
    fn about_to_wait(&mut self, _: &slint::winit_030::winit::event_loop::ActiveEventLoop) -> slint::winit_030::EventResult {
        app(|a| {
            if let Some(s) = &mut a.script { s.idle() }
        });
        slint::winit_030::EventResult::Propagate
    }
}

fn send(i: usize, a: Art) { let _ = slint::invoke_from_event_loop(move || { app(|x| x.arrived(i, a)); }); }

fn make(def: &ComponentDefinition, old: Option<&ComponentInstance>) -> R<ComponentInstance> {
    let inst = match old { Some(o) => def.create_with_existing_window(o.window())?, None => def.create()? };
    let on = |name: &str, f: Box<dyn Fn(&[Value]) -> Value>| inst.set_global_callback("App", name, f).map_err(|e| format!("{name}: {e}"));
    let int = |v: &[Value]| match v.first() { Some(Value::Number(n)) => *n as f32, _ => 0. };
    on("hover", Box::new(move |v| { let i = int(v) as usize; app(|a| if i != a.sel && !a.open { a.select(i) }); Value::Void }))?;
    on("press", Box::new(move |v| { let i = int(v) as usize; app(|a| { a.select(i); a.open_game(true) }); Value::Void }))?;
    on("close", Box::new(|_| { app(|a| a.open_game(false)); Value::Void }))?;
    on("mute", Box::new(|_| { app(|a| a.mute()); Value::Void }))?;
    on("play", Box::new(|_| Value::Void))?;
    on("wheel", Box::new(move |v| { let d = int(v); app(|a| { a.following = false; a.wheel = true; a.camera.target -= d * 1.6; a.inst.window().request_redraw() }); Value::Void }))?;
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

pub fn run() -> R<()> {
    let start = Instant::now();
    let arg = |s: &str| std::env::args().any(|a| a == s);
    let g = Rc::new(Gfx::new());
    slint::BackendSelector::new().backend_name("winit".into()).renderer_name("skia".into()).with_winit_custom_application_handler(Awake)
        .require_wgpu_30(slint::wgpu_30::WGPUConfiguration::Manual { instance: g.instance.clone(), adapter: g.adapter.clone(), device: g.device.clone(), queue: g.queue.clone() })
        .select()?;
    let gpu = start.elapsed().as_secs_f64();

    let dir = root();
    let mut defs = HashMap::new();
    for t in ["glow", "slices"] {
        let mut c = Compiler::new();
        c.set_library_paths(HashMap::from([("launcher".into(), dir.join("themes/shared"))]));
        c.set_edition((1, 19));
        let r = wait(c.build_from_path(dir.join("themes").join(t).join("theme.slint")));
        if r.has_errors() { return Err(r.diagnostics().map(|d| d.to_string()).collect::<Vec<_>>().join("\n").into()) }
        for d in r.diagnostics() { eprintln!("{d}") }
        defs.insert(t, r.component("Theme").ok_or("theme.slint must export `Theme`")?);
    }
    let themes = start.elapsed().as_secs_f64();

    let (work, jobs) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
    let jobs = std::sync::Arc::new(std::sync::Mutex::new(jobs));
    for _ in 0..4 {
        let jobs = jobs.clone();
        std::thread::spawn(move || loop { let Ok(j) = jobs.lock().unwrap().recv() else { break }; j() });
    }

    let inst = make(&defs["glow"], None)?;
    inst.window().set_size(slint::LogicalSize::new(1600., 900.));
    let empty = gfx::texture(&g.device, 1, 1);
    let games: Vec<Game> = (0..COUNT).map(|i| { let (id, name, ..) = NAMES[i % 18]; Game { id, name: if i < 18 { name.into() } else { format!("{name} {}", i / 18 + 1) }, slot: i, shown: true, rim: None, tall: None, glow: [1.; 3], open: 0., from: 0. } }).collect();
    let rows = Rc::new(VecModel::from(games.iter().enumerate().map(|(i, x)| {
        let (_, _, h, when) = NAMES[i % 18];
        Value::Struct(Struct::from_iter([
            ("name".into(), Value::String(x.name.as_str().into())), ("line".into(), Value::String(format!("{h} hours, {}", when.to_lowercase()).into())),
            ("hours".into(), Value::String(format!("{h} hours played").into())), ("when".into(), Value::String(when.into())),
            ("cover".into(), img(&empty)), ("tall".into(), img(&empty)), ("bloom".into(), img(&empty)), ("logo".into(), img(&empty)),
            ("accent".into(), color([0.5; 3])), ("on-accent".into(), color([0.043, 0.051, 0.063])), ("glow".into(), color([0.; 3])),
            ("slot".into(), num(i as f32)), ("shown".into(), Value::Bool(true)), ("jump".into(), Value::Bool(false)),
        ]))
    }).collect::<Vec<_>>()));
    let slices = Rc::new(VecModel::from(vec![Value::Struct(Struct::from_iter([("x".into(), num(0.)), ("w".into(), num(58.))])); COUNT]));
    let k = 1.12;
    let rims = std::array::from_fn(|_| gfx::texture(&g.device, (338. * k) as u32, (443. * k) as u32));
    let trailers = std::fs::read_to_string(dir.join("mockups/art/trailers.js")).unwrap_or_default().lines()
        .filter_map(|l| { let mut p = l.split('"'); Some((p.nth(1)?.parse().ok()?, p.nth(1)?.to_string())) }).collect();

    let mut a = App {
        g: g.clone(), inst, defs, theme: "glow", full: false, games, rows, slices, sel: 0, query: String::new(), count: COUNT,
        held: Held::default(), last_pick: -9., fast_until: 0., fast: false, camera: Camera::default(), following: false, wheel: false,
        picked_at: 0., quick: false, rims, lit: [-1; 3], lit_now: 0, slice_at: 0., slice_time: 0.55, slice_curve: EASE,
        backs: HashMap::new(), back_order: vec![], back_shown: None, back_b: false, asked: vec![], soft: None, open: false, opened_at: 0., trailer: 0, muted: true,
        player: None, pictures: vec![], trailers, work, start, last: 0., unglide: 0,
        script: arg("--proof").then(Script::default), first_frame: None, pictures_ready: None, waiting: COUNT,
    };
    a.dress();
    a.select(0);
    for (i, x) in a.games.iter().enumerate() {
        let (d, q, id, dir) = (g.device.clone(), g.queue.clone(), x.id, dir.clone());
        a.work.send(Box::new(move || {
            let c = gfx::open(&dir.join(format!("mockups/art/{id}_c.jpg"))).unwrap_or_else(|| image::RgbaImage::new(2, 3));
            send(i, Art::Cover {
                cover: gfx::upload(&d, &q, gfx::fill(&c, 236, 354)), bloom: gfx::upload(&d, &q, gfx::bloom(&c)),
                rim: gfx::upload(&d, &q, gfx::rim_colors(&c)), hue: gfx::hue(&c),
            });
            send(i, Art::Tall(gfx::upload(&d, &q, c)));
            if let Some(l) = gfx::open(&dir.join(format!("mockups/art/{id}_l.png"))) {
                let h = (l.height() * 640 / l.width().max(1)).max(1);
                send(i, Art::Logo(gfx::upload(&d, &q, image::imageops::resize(&l, 640, h, image::imageops::FilterType::Triangle))));
            }
        }))?;
    }
    eprintln!("graphics card {gpu:.2} s, themes {:.2} s, window made {:.2} s", themes - gpu, start.elapsed().as_secs_f64() - themes);
    a.inst.window().set_rendering_notifier(|s, _| match s {
        slint::RenderingState::BeforeRendering => { app(|a| { a.tick_script(); if let Some(s) = &mut a.script { s.begin() } a.frame() }); }
        slint::RenderingState::AfterRendering => { app(|a| { let g = a.g.clone(); if let Some(s) = &mut a.script { s.end(&g) } }); }
        _ => {}
    }).map_err(|e| format!("{e:?}"))?;
    if let Some(s) = &mut a.script {
        // `--proof full,light`: only the parts whose name has one of these words
        let only = std::env::args().skip_while(|x| x != "--proof").nth(1).unwrap_or_default();
        let mut on = true;
        s.steps = STEPS.iter().filter(|x| { if !x.1.is_empty() { on = ["starting", "end"].contains(&x.1) || only.split(',').any(|w| x.1.contains(w)) } on }).collect();
        s.clock = gfx::Clock::new(&g);
        a.inst.window().on_winit_window_event(|_, e| {
            if matches!(e, slint::winit_030::winit::event::WindowEvent::RedrawRequested) { app(|a| { let g = a.g.clone(); if let Some(s) = &mut a.script { s.asked(&g) } }); }
            slint::winit_030::EventResult::Propagate
        });
    }
    let handle = a.inst.clone_strong();
    APP.with(|x| *x.borrow_mut() = Some(a));
    handle.run()?;
    APP.with(|x| x.borrow_mut().take());
    Ok(())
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

// ---- the measured run
/// One picture. Milliseconds: since the one before, waiting for a free picture, drawing, handing over and the event loop, and the card's own time.
#[derive(Default, Clone, Copy)]
struct Shot { at: f64, gap: f32, wait: f32, work: f32, hand: f32, rest: f32, card: (u32, u32) }
#[derive(Default)]
struct Script { at: usize, began: f64, part: &'static str, parts: Vec<(&'static str, Vec<Shot>, f64)>, prev: Option<Instant>, asked: Option<Instant>, done: Option<Instant>, now: Shot, clock: Option<gfx::Clock>, notes: Vec<String>, pictures: u32, steps: Vec<&'static Step>, born: Option<Instant> }

fn ms(t: Option<Instant>) -> f32 { t.map_or(0., |t| t.elapsed().as_secs_f32() * 1000.) }
impl Script {
    /// The window asks for a picture: the one before is completely handed over.
    fn asked(&mut self, g: &Gfx) {
        if let Some(d) = self.done.take() {
            self.now.rest = ms(Some(d));
            if let Some(c) = &mut self.clock { self.now.card.1 = c.mark(g) }
            if let Some(x) = self.parts.last_mut() { x.1.push(self.now) }
        }
        self.asked = Some(Instant::now());
    }
    fn idle(&mut self) { if self.now.hand == 0. && self.done.is_some() { self.now.hand = ms(self.done) } }
    fn begin(&mut self) {
        self.now = Shot { at: self.born.get_or_insert_with(Instant::now).elapsed().as_secs_f64(), gap: ms(self.prev), wait: ms(self.asked), ..Default::default() };
        self.prev = Some(Instant::now());
    }
    fn end(&mut self, g: &Gfx) {
        self.now.work = ms(self.prev);
        if let Some(c) = &mut self.clock { self.now.card.0 = c.mark(g) }
        self.done = Some(Instant::now());
    }
}

type Step = (f64, &'static str, fn(&mut App));
/// (seconds after the previous step, name of the part that starts here or "", what to do)
const STEPS: &[Step] = &[
    (0.0, "starting", |_| {}),
    (3.0, "grid: holding a direction", |a| { let n = a.now(); a.step(1); a.held.press(1, n) }),
    (5.2, "", |a| a.held.clear()),
    (0.8, "search: typing fast", |a| a.search("s")),
    (0.12, "", |a| a.search("st")), (0.12, "", |a| a.search("ste")), (0.7, "", |a| a.search("st")), (0.1, "", |a| a.search("s")), (0.1, "", |a| a.search("")),
    (0.9, "", |a| a.search("e")), (0.15, "", |a| a.search("")), (0.7, "", |a| a.search("ro")), (0.7, "", |a| a.search("")),
    (0.9, "switching to full screen", |a| { a.look("glow", true).unwrap() }),
    (2.0, "light border: slow steps", |a| a.step(1)),
    (1.2, "", |a| a.step(1)), (1.2, "", |a| a.step(1)),
    (1.2, "light border: holding a direction", |a| { let n = a.now(); a.step(1); a.held.press(1, n) }),
    (4.8, "", |a| a.held.clear()),
    (0.8, "switching theme", |a| { a.select(0); a.look("slices", true).unwrap() }),
    (2.0, "slices: holding a direction", |a| { let n = a.now(); a.step(1); a.held.press(1, n) }),
    (5.0, "", |a| a.held.clear()),
    (0.6, "", |a| a.select(3)), (0.8, "", |a| a.following = true),
    (1.2, "slice widening and closing", |a| a.open_game(true)),
    (0.95, "", |a| a.open_game(false)), (0.9, "", |a| a.open_game(true)), (0.95, "", |a| a.open_game(false)),
    (0.9, "trailer with sound", |a| { a.open_game(true); if a.muted { a.mute() } }),
    (9.0, "", |a| { a.mute(); a.open_game(false) }),
    (1.0, "end", |_| {}),
];

impl App {
    fn tick_script(&mut self) {
        let now = self.now();
        let Some(s) = &mut self.script else { return };
        while let Some(&&(after, name, f)) = s.steps.get(s.at) && now >= s.began + after {
            s.at += 1;
            s.began = now;
            if !name.is_empty() {
                let m = memory();
                if let Some(x) = s.parts.last_mut() { x.2 = m }
                s.part = name;
                s.parts.push((name, vec![], m));
            }
            if name == "end" { self.report(); let _ = slint::quit_event_loop(); return }
            f(self);
            return;
        }
    }
    fn report(&self) {
        let s = self.script.as_ref().unwrap();
        let hz = self.inst.window().with_winit_window(|w| w.current_monitor().and_then(|m| m.refresh_rate_millihertz())).flatten().unwrap_or(60000) as f32 / 1000.;
        let period = 1000. / hz;
        let mut o = format!("window {:?}, screen {hz:.0} Hz ({period:.2} ms), first picture after {:.2} s, all {COUNT} covers after {:.2} s\n", self.inst.window().size(), self.first_frame.unwrap_or(0.), self.pictures_ready.unwrap_or(0.));
        let card = s.clock.as_ref().map(|c| c.read(&self.g)).unwrap_or_default();
        o += &format!("{:<36}{:>7}{:>6}{:>8}{:>9}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>8}{:>6}\n", "part (ms)", "frames", "late", "late %", "worst", "wait", "work", "w 99%", "hand", "rest", "card", "c 99%", "MB");
        for (name, shots, mb) in &s.parts {
            if shots.is_empty() { continue }
            let n = shots.len();
            let late: usize = shots.iter().map(|x| (x.gap / period - 0.5).floor().max(0.) as usize).sum();
            let col = |f: &dyn Fn(&Shot) -> f32| { let mut v: Vec<f32> = shots.iter().map(f).collect(); v.sort_by(f32::total_cmp); (v.iter().sum::<f32>() / n as f32, v[n * 99 / 100], v[n - 1]) };
            let (work, gpu) = (col(&|x| x.work), col(&|x| card.get(x.card.1 as usize).map_or(0., |b| (b - card[x.card.0 as usize]) as f32)));
            o += &format!("{name:<36}{n:>7}{late:>6}{:>7.2}%{:>9.1}{:>8.2}{:>8.2}{:>8.2}{:>8.2}{:>8.2}{:>8.2}{:>8.2}{mb:>6.0}\n", 100. * late as f32 / (n + late) as f32, col(&|x| x.gap).2, col(&|x| x.wait).0, work.0, work.1, col(&|x| x.hand).0, col(&|x| x.rest).0, gpu.0, gpu.1);
        }
        o += "\nlate pictures (seconds into the part: ms since the one before, of which wait + work + rest)\n";
        for (name, shots, _) in s.parts.iter().skip(1) {
            let list: Vec<String> = shots.iter().enumerate().filter(|(i, x)| *i > 0 && x.gap > period * 1.5).map(|(i, x)| { let b = &shots[i - 1]; format!("{:.2}: {:.0}={:.0}+{:.0}+{:.0}", x.at - shots[0].at, x.gap, x.wait, b.work, b.rest) }).collect();
            if !list.is_empty() { o += &format!("  {name}: {}\n", list[..list.len().min(12)].join(", ")) }
        }
        o += &format!("trailer pictures shown: {}\n{}\n", s.pictures, s.notes.join("\n"));
        let _ = std::fs::create_dir_all(root().join("data"));
        let _ = std::fs::write(root().join("data/proof.txt"), &o);
        println!("{o}");
    }
}
