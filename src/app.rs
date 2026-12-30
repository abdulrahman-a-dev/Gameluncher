//! The launcher itself: one window, the games in it, and everything that moves by the app's own clock.
use crate::{art::{self, Kind}, data::{self, Place, Settings}, shell, library::{self, Library, Show, Sort}, gfx::{self, Effect, Gfx}, motion::{Camera, EASE, Follow, Held, bezier}, video::{Cmd, Player}};
use slint::{ComponentHandle, Image, Model, ModelRc, VecModel, wgpu_30::wgpu};
use slint_interpreter::{Compiler, ComponentDefinition, ComponentInstance, Struct, Value};
use std::{cell::RefCell, collections::HashMap, path::PathBuf, rc::Rc, time::Instant};
use slint::winit_030::WinitWindowAccessor;

mod add;
mod edit;
mod game;
mod input;
mod keys;
mod launch;
mod page;
mod proof;
mod saves;
mod settings;
mod songs;
mod storage;
mod themes;
use {page::Cut, proof::Script};

pub type R<T> = Result<T, Box<dyn std::error::Error>>;
type Jobs = std::sync::mpsc::Sender<Box<dyn FnOnce() + Send>>;

/// theme.json: what the launcher has to know before the theme itself runs.
#[derive(serde::Deserialize, Clone, Debug, Default)]
pub struct Info { name: String, #[serde(default)] maker: String, #[serde(default)] version: String, #[serde(default)] normal: Option<Shape>, #[serde(default)] full: Option<Shape>, #[serde(default)] list: List }
#[derive(serde::Deserialize, Clone, Copy, Debug)]
struct Shape { opens: Opens, back: Back }
/// How a game opens: a panel at the side, a pop-up from the bottom, filling the window, or always there behind the list.
#[derive(serde::Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum Opens { Side, Pop, In, Always }
#[derive(serde::Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(rename_all = "lowercase")]
enum Back { Soft, Sharp }
/// Who works out the places: the theme (grid), or the launcher because each depends on all before it.
#[derive(serde::Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
enum List { #[default] Grid, Strips, Lines }
pub struct Look { info: Info, def: ComponentDefinition }

/// What the screen needs to know about a game. Same place in the list as in `lib.games`.
struct Tile { slot: usize, shown: bool, rim: Option<wgpu::Texture>, /** of the cover */ hue: f32, tall: Option<wgpu::Texture>, glow: [f32; 3], open: f32, from: f32,
    /// Along a list of strips or lines: where it is drawn, how long, and how far that still is from its new place after a search.
    at: f32, long: f32, off: [f32; 2], /** what a line says about itself */ high: f32, wide: f32 }

/// A picture made on a worker thread, on its way to a game.
enum Art { Cover { cover: wgpu::Texture, bloom: wgpu::Texture, rim: wgpu::Texture, hue: f32 }, Tall(wgpu::Texture), Logo(wgpu::Texture), Icon(wgpu::Texture), Back(Cut, wgpu::Texture) }

struct App {
    s: Settings, keep: bool, /** a test window outside the screen */ driven: bool,
    g: Rc<Gfx>, inst: ComponentInstance, looks: HashMap<String, Look>,
    theme: String, full: bool, themes: std::collections::BTreeMap<String, themes::Theme>,
    /// Nothing moves, only short fades. How sharp the covers are made. The window is only an icon beside the clock.
    calm: bool, sharp: f32, away: bool,
    /// Only this collection is shown, or "" for all.
    within: String,
    /// A newer launcher that can be installed.
    newer: Option<crate::update::New>,
    /// In Settings: the answer that is asked twice, the action that waits for its key, and the space used.
    sure: Option<(usize, usize)>, catching: Option<(usize, bool)>, /** pictures, trailers, music, prepared copies */ used: Option<[u64; 4]>, /** the line whose list is open, and its label */ menu: Option<(usize, String)>, /** the new version is on its way */ updating: bool, /** a game that was started here runs */ playing: bool,
    lib: Library, games: Vec<Tile>, show: Show, add: add::Adding, edit: edit::Editing, fetching: std::collections::HashSet<u32>, popup: &'static str, popup_on: bool, said: u32, fresh_until: f64,
    rows: Rc<VecModel<Value>>, slices: Rc<VecModel<Value>>,
    sel: usize, query: String, count: usize,
    held: Held<i8>, /** right stick, -1 to 1 */ roll: f32, cloud: i32, cloud_round: u32, storage: storage::Storage, last_pick: f64, fast_until: f64, fast: bool,
    camera: Camera, following: Follow, /** the selected game was in view on the last picture */ in_view: bool, /** the selected game, its slot, and where that was on the last picture of the grid */ stood: Option<(usize, usize, f32)>, wheel: bool, mouse: (f64, f64), mouse_moved: bool,
    picked_at: f64, quick: bool, rims: [wgpu::Texture; 3], lit: [i32; 3], lit_now: usize,
    slice_at: f64, slice_time: f32, slice_curve: [f32; 4], slide_at: f64, slide_new: bool, list_wide: f32, glide_until: f64,
    backs: HashMap<(usize, Cut), wgpu::Texture>, back_order: Vec<(usize, Cut)>, back_shown: Option<(usize, Cut)>, back_b: bool, asked: Vec<(usize, Cut)>, /** how wide the pictures for a page at the side are made */ panel_px: u32, screen: (u32, u32),
    soft: Option<wgpu::Texture>, open: bool, opened_at: f64, trailer: u8, muted: bool,
    page: Camera, page_moves: bool, page_b: bool, page_shown: Option<(usize, Cut)>, about_at: f64, about_id: Option<u32>, about_rows: Rc<VecModel<Value>>, about_left: std::collections::VecDeque<Value>, player_asked: bool, closed_at: f64, launching: bool,
    // where the focus is: a spot, or "" for the games (or for the page while `in_page`)
    focus: String, in_page: bool, by_keys: bool, level: bool, before: Vec<String>, want: u8, ask: u32, push: u32, reveal: u32, done: u32,
    keys_on: bool, keys_search: bool, typed: String, pad: bool, sony: bool, awake: bool,
    peek: bool, trail: Vec<(f32, f32, f64)>, aiming: bool, wait_hover: Option<(usize, f64)>,
    player: Option<Player>, pictures: Vec<Image>, /** by Steam id; None: it has none */ trailers: HashMap<u32, Option<String>>, trailers_asked: std::collections::HashSet<u32>,
    tunes: songs::Tunes, saves: saves::Saves, part: usize, setting_rows: Rc<VecModel<Value>>,
    /// The description: its videos by row, the rows in view, the one that plays, and pictures not fetched yet.
    clips: Vec<Option<String>>, seen: std::collections::BTreeSet<usize>, clip: Option<usize>, about_pics: Vec<(usize, String)>,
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
    // beside the program once installed, at the top of the project while building
    let mut p = std::env::current_exe().unwrap_or_default();
    while p.pop() { if p.join("themes/shared").is_dir() { return p } }
    ".".into()
}
pub fn files_here() -> bool { root().join("themes/shared").is_dir() }

impl App {
    fn now(&self) -> f64 { self.start.elapsed().as_secs_f64() }
    fn set(&self, name: &str, v: Value) { self.inst.set_global_property("App", name, v).unwrap_or_else(|e| panic!("{name}: {e}")) }
    fn info(&self) -> &Info { &self.looks[&self.theme].info }
    fn shape(&self) -> Shape { let i = self.info(); (if self.full { i.full } else { i.normal }).or(i.full).or(i.normal).unwrap_or(Shape { opens: Opens::Side, back: Back::Soft }) }
    fn opens(&self) -> Opens { self.shape().opens }
    fn list(&self) -> List { self.info().list }

    /// The window's number in Windows.
    fn hwnd(&self) -> isize {
        use slint::winit_030::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        self.inst.window().with_winit_window(|w| match w.window_handle().map(|h| h.as_raw()) { Ok(RawWindowHandle::Win32(h)) => h.hwnd.get(), _ => 0 }).unwrap_or(0)
    }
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
        (self.slice_at, self.slice_time) = (now, if self.list() == List::Grid { 0.5 } else { self.prop(if self.fast { "list-fast" } else { "list-time" }) / 1000. / self.pace() });
        self.slice_curve = if self.fast { [0.3, 0.6, 0.4, 1.] } else { EASE };
        if self.first_frame.is_some() { self.feel(0) }
        self.back();
        for d in [1, -1, 2, 3] { if let Some(n) = self.neighbor(d) { self.fetch_back((n, self.cut())) } }
        if !self.fast { self.ready_page() }
        if self.open { self.page_picture(true); self.page_game() } else if self.full { self.rest() }
    }

    // ---- backgrounds: decoded before they are needed, the last ones kept
    fn cut(&self) -> Cut { if self.shape().back == Back::Soft { Cut::Soft } else { Cut::Full } }
    fn fetch_back(&mut self, key: (usize, Cut)) {
        if self.backs.contains_key(&key) || self.asked.contains(&key) { return }
        self.asked.push(key);
        let (d, q, files, id, (sw, sh), blur, px) = (self.g.device.clone(), self.g.queue.clone(), self.files(key.0), self.lib.games[key.0].id, self.screen, self.s.blur as f32, self.panel_px);
        let _ = self.work.send(Box::new(move || {
            let kept = files.made(&match key.1 { Cut::Soft if blur == 50. => "soft.png".into(), Cut::Soft => format!("soft-{blur}.png"), Cut::Panel => format!("panel-{px}.jpg"), Cut::Full => format!("full-{sw}x{sh}.jpg"), Cut::Wide => format!("wide-{sw}x{sh}.jpg") });
            let p = gfx::open(&kept).unwrap_or_else(|| {
                let hero = files.open(Kind::Back);
                // cut to the shape it is shown in, never larger than the picture really is
                let to = |h: &image::RgbaImage, w: u32, high: u32| { let k = (h.height() as f32 / high as f32).min(h.width() as f32 / w as f32).min(1.); gfx::fill(h, (w as f32 * k) as u32, (high as f32 * k) as u32) };
                // without a background the cover's colors stand in: blurred, because enlarging it sharp would look bad
                let p = match (&hero, key.1) {
                    (Some(h), Cut::Soft) => gfx::blurred_stage(h, blur), (Some(h), Cut::Full) => to(h, sw, sh), (Some(h), Cut::Wide) => to(h, sw, sh * 6 / 10), (Some(h), Cut::Panel) => to(h, px, px * 9 / 16),
                    (None, _) => gfx::blurred_stage(&files.cover(""), 50.),
                };
                let _ = std::fs::create_dir_all(kept.parent().unwrap());
                if key.1 == Cut::Soft { let _ = p.save(&kept); }
                else if let Ok(f) = std::fs::File::create(&kept) { let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(f, 93).encode_image(&image::DynamicImage::from(p.clone()).into_rgb8()); }
                p
            });
            send(id, Art::Back(key.1, gfx::upload(&d, &q, p)));
        }));
    }
    fn back(&mut self) {
        let key = (self.sel, self.cut());
        if self.back_shown == Some(key) { return }
        let Some(t) = self.backs.get(&key).cloned() else { return self.fetch_back(key) };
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
                self.games[i].hue = hue;
                self.paint(i);
                self.row(i, |s| {
                    s.set_field("cover".into(), img(&cover));
                    s.set_field("bloom".into(), img(&bloom));
                    s.set_field("glow".into(), color(gfx::hsl(hue, 0.70, 0.45)));
                });
                self.waiting = self.waiting.saturating_sub(1);
                if self.waiting == 0 && self.pictures_ready.is_none() { self.pictures_ready = Some(self.now()) }
            }
            Art::Tall(t) => { self.row(i, |s| s.set_field("tall".into(), img(&t))); self.games[i].tall = Some(t) }
            Art::Logo(t) => self.row(i, |s| s.set_field("logo".into(), img(&t))),
            Art::Icon(t) => self.row(i, |s| s.set_field("icon".into(), img(&t))),
            Art::Back(cut, t) => {
                let key = (i, cut);
                self.asked.retain(|k| *k != key);
                self.backs.insert(key, t);
                // the same picture again, sharper
                if cut == Cut::Panel && self.page_shown == Some(key) { self.page_shown = None }
                self.back_order.push(key);
                // at most 100 MB on the graphics card
                let bytes = |t: &wgpu::Texture| t.width() as usize * t.height() as usize * 4;
                let mut n = 0;
                while self.backs.values().map(bytes).sum::<usize>() > 100 << 20 && n < self.back_order.len() {
                    let old = self.back_order[n];
                    if Some(old) == self.back_shown || Some(old) == self.page_shown || old == key { n += 1 } else { self.back_order.remove(n); self.backs.remove(&old); }
                }
                if key == (self.sel, self.cut()) { self.back() }
                if self.launching && key == (self.sel, Cut::Full) { self.launch_picture() }
                if self.open && self.page_cut() == Some(cut) && i == self.sel { self.page_picture(true) }
            }
        }
        self.inst.window().request_redraw();
    }

    /// The accent color of a game: from its cover, or the one chosen for all.
    fn paint(&self, i: usize) {
        let hue = if self.s.accent < 0 { self.games[i].hue } else { self.s.accent as f32 };
        self.row(i, |s| { s.set_field("accent".into(), color(gfx::hsl(hue, 0.72, 0.74))); s.set_field("accent-deep".into(), color(gfx::hsl(hue, 0.62, 0.30))) });
    }
    /// How much faster than the mockup everything moves.
    fn pace(&self) -> f32 { if self.calm { 1000. } else { self.s.speed as f32 } }
    fn stiff(&self) -> f32 { Camera::W * [0.65, 1., 1.6][self.s.camera.min(2) as usize] * self.s.speed as f32 }
    /// A small sound and a push in the controller, if wanted. 0: moved, 1: opened.
    fn feel(&self, n: usize) {
        if self.s.clicks_in(self.full) { shell::sound(n) }
        if n == 1 && self.s.rumble && self.pad { input::rumble() }
    }
    /// How many times larger than for the mockup's sizes a cover has to be made to stay sharp.
    fn sharpness(&self) -> f32 { ((self.s.row / 210.).max(self.s.cover / 172.) as f32 * self.inst.window().scale_factor()).clamp(1., 2.5) }
    fn make_rims(&mut self) {
        let (r, k) = (self.s.row as f32, 1.12 * self.inst.window().scale_factor());
        self.rims = std::array::from_fn(|_| gfx::texture(&self.g.device, ((r + 128.) * k) as u32, ((r * 1.5 + 128.) * k) as u32));
        self.set("rims", Value::Model(ModelRc::new(VecModel::from(self.rims.iter().map(img).collect::<Vec<_>>()))));
    }
    /// Windows' scaling times the size chosen in Settings.
    fn rescale(&self) {
        // Slint calls back while it does this, so the launcher must be free
        slint::Timer::single_shot(Default::default(), || {
            let Some((inst, size)) = app(|a| (a.inst.clone_strong(), a.s.size as f32)) else { return };
            let w = inst.window();
            let Some(k) = w.with_winit_window(|w| w.scale_factor() as f32 * size) else { return };
            if (w.scale_factor() - k).abs() > 0.001 {
                w.dispatch_event(slint::platform::WindowEvent::ScaleFactorChanged { scale_factor: k });
                w.dispatch_event(slint::platform::WindowEvent::Resized { size: w.size().to_logical(k) });
            }
            app(|a| if a.sharp != a.sharpness() { a.sharp = a.sharpness(); a.make_rims(); for i in 0..a.games.len() { a.load_art(i) } a.inst.window().request_redraw() });
        });
    }
    /// The settings themes and movements read.
    fn dress_looks(&mut self) {
        self.calm = self.s.calm.unwrap_or_else(shell::calm);
        (self.held.after, self.held.every) = (self.s.repeat_after, self.s.repeat_every);
        for (n, v) in [("speed", self.s.speed), ("cover-size", self.s.cover), ("row-size", self.s.row), ("dark", self.s.dark)] { self.set(n, num(v as f32)) }
        for (n, v) in [("calm", self.calm), ("names", self.s.names), ("hours", self.s.hours)] { self.set(n, Value::Bool(v)) }
        self.set("edge", num(self.s.edge as f32));
        self.set("panel", num(self.s.panels.get(&self.theme).map_or(0., |&p| p as f32)));
        self.dress_pads();
    }

    fn search(&mut self, q: &str) {
        self.query = q.into();
        self.set("query", Value::String(q.into()));
        if self.keys_search { self.set_typed(q.into()) }
        self.relist();
    }
    /// Search, sort, filter or library changed: every game glides, fades or comes back from where it is.
    fn relist(&mut self) {
        let list = self.lib.list(&self.query, self.show, &self.within, self.s.sort);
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
        self.set("glide", num(520.));
        self.glide_until = self.now() + 0.6 / self.pace() as f64;
        (self.slide_at, self.slide_new) = (self.now(), true);
        self.widen_list();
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
        self.follow(false);
        self.inst.window().request_redraw();
    }
    /// Something changed. With the keys the list keeps the selected game in the middle part. The mouse decides for itself
    /// where the list is: then it only moves if the change took the game out of sight. `must`: also if it was not in view before.
    fn follow(&mut self, must: bool) {
        if self.by_keys { self.following = Follow::Middle }
        else if (must || self.in_view) && self.following != Follow::Middle { self.following = Follow::Look }
    }
    /// Lines: the list is as wide as its longest name needs.
    fn widen_list(&mut self) {
        self.list_wide = self.games.iter().filter(|g| g.shown).map(|g| g.wide).fold(0., f32::max);
        self.set("list-wide", num(self.list_wide));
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
        let when = x.when(now, data::day);
        self.rows.push(Value::Struct(Struct::from_iter([
            ("name".into(), Value::String(x.name.as_str().into())), ("line".into(), Value::String(x.line(now, data::day).into())),
            ("hours".into(), Value::String(if x.seconds == 0 { "New".into() } else { format!("{} played", library::hours(x.seconds)) }.into())), ("when".into(), Value::String(when.into())),
            ("cover".into(), img(&empty)), ("tall".into(), img(&empty)), ("bloom".into(), img(&empty)), ("logo".into(), img(&empty)), ("icon".into(), img(&empty)), ("favorite".into(), Value::Bool(x.favorite)), ("kept".into(), num(0.)), ("kept-word".into(), Value::String("".into())), ("hidden".into(), Value::Bool(x.hidden)), ("accent-deep".into(), color([0.3; 3])),
            ("accent".into(), color([0.5; 3])), ("on-accent".into(), color([0.043, 0.051, 0.063])), ("glow".into(), color([0.; 3])),
            ("slot".into(), num(i as f32)), ("shown".into(), Value::Bool(true)), ("jump".into(), Value::Bool(false)), ("fresh".into(), Value::Bool(fresh)),
        ])));
        self.slices.push(Value::Struct(Struct::from_iter([("x".into(), num(0.)), ("w".into(), num(58.))])));
        self.games.push(Tile { slot: i, shown: true, rim: None, hue: 0., tall: None, glow: [1.; 3], open: 0., from: 0., at: 0., long: 0., off: [0.; 2], high: 60., wide: 0. });
        if fresh { self.fresh_until = self.now() + 1. / self.s.speed }
        self.load_art(i);
    }
    fn load_art(&mut self, i: usize) {
        self.waiting += 1;
        let (d, q, files, id, name, spill, k) = (self.g.device.clone(), self.g.queue.clone(), self.files(i), self.lib.games[i].id, self.lib.games[i].name.clone(), self.s.edge > 0, self.sharp);
        let _ = self.work.send(Box::new(move || {
            let c = files.cover(&name);
            send(id, Art::Cover {
                cover: gfx::upload(&d, &q, gfx::fill(&c, (236. * k) as u32, (354. * k) as u32)), bloom: gfx::upload(&d, &q, gfx::bloom(&c, spill)),
                rim: gfx::upload(&d, &q, gfx::rim_colors(&c)), hue: gfx::hue(&c),
            });
            send(id, Art::Icon(gfx::upload(&d, &q, files.open(Kind::Icon).map_or_else(|| gfx::fill(&c, 160, 160), |i| gfx::inside(&i, 160, 160)))));
            // originals can be larger than any screen needs
            send(id, Art::Tall(gfx::upload(&d, &q, if c.height() > 1200 { gfx::fill(&c, 800, 1200) } else { c })));
            if let Some(l) = files.open(Kind::Logo) { send(id, Art::Logo(gfx::upload(&d, &q, gfx::inside(&l, 1120, 640)))) }
        }));
    }

    /// Swap the theme inside the same window.
    fn look(&mut self, theme: &str, full: bool) -> R<()> {
        self.open_game(false);
        self.held.clear();
        self.remember();
        if self.popup != "settings" { self.focus("") }
        let theme = if self.ready(theme) { theme } else { "glow" }.to_string();
        if !self.ready(&theme) { return Err("Glow itself does not work".into()) }
        if theme != self.theme { self.inst = make(&self.looks[&theme].def, Some(&self.inst))?; self.theme = theme }
        // each theme takes about 30 MB: only the ones in use stay
        if self.keep { self.looks.retain(|k, _| *k == self.theme || *k == self.s.theme_normal || *k == self.s.theme_full) }
        self.full = full;
        self.dress();
        if !self.driven { self.inst.window().set_fullscreen(full) }
        self.camera = Camera::default();
        // the new theme knows nothing of the description yet
        (self.back_shown, self.page_shown, self.about_id) = (None, None, None);
        self.lit = [-1; 3];
        self.last_pick = 0.;
        self.select(self.sel);
        for g in &mut self.games { (g.open, g.from, g.off) = (0., 0., [0.; 2]) }
        if let Some(g) = self.games.get_mut(self.sel) { g.open = 1. }
        self.slide_new = false;
        self.slide_at = -9.;
        if self.opens() == Opens::Always { self.open_game(true); self.peek = false; self.peek(true) }
        self.following = Follow::Middle;
        Ok(())
    }
    /// Normal mode or full screen, each with the theme chosen for it.
    fn mode(&mut self, full: bool) {
        if self.keys_on { self.keyboard(false) }
        let theme = if full { &self.s.theme_full } else { &self.s.theme_normal }.clone();
        if let Err(e) = self.look(&theme, full) { data::log(&format!("theme {theme}: {e}")) }
        self.rest();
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
    fn dress_progress(&self) {
        let v: Vec<Value> = crate::progress::cards().into_iter().map(|(n, l, p)| Value::Struct(Struct::from_iter([("name".into(), Value::String(n.into())), ("line".into(), Value::String(l.into())), ("part".into(), num(p))]))).collect();
        self.set("jobs", Value::Model(ModelRc::new(VecModel::from(v))));
    }
    fn dress(&mut self) {
        self.dress_progress();
        self.set("cloud", num(self.cloud as f32));
        self.dress_looks();
        self.dress_collections();
        self.set("games", Value::Model(ModelRc::from(self.rows.clone())));
        self.set("slices", Value::Model(ModelRc::from(self.slices.clone())));
        self.set("rims", Value::Model(ModelRc::new(VecModel::from(self.rims.iter().map(img).collect::<Vec<_>>()))));
        self.set("count", num(self.count as f32));
        self.set("full", Value::Bool(self.full));
        self.set("query", Value::String(self.query.as_str().into()));
        self.set("muted", Value::Bool(self.muted));
        self.set("sort", num(self.s.sort as i32 as f32));
        self.set("show", num(self.show as i32 as f32));
        self.set("volume", num(self.s.trailer_volume as f32));
        self.set("selected", num(self.sel as f32));
        self.set("list-wide", num(self.list_wide));
        self.set("focus", Value::String(self.focus.as_str().into()));
        self.set("by-keys", Value::Bool(self.by_keys));
        self.dress_settings();
        self.dress_add();
        self.dress_edit();
        self.dress_songs();
        self.set("clip-at", num(-1.));
    }

    /// Everything that moves by the launcher's own clock, once per picture on screen.
    fn frame(&mut self) {
        let now = self.now();
        let dt = (now - self.last).clamp(0., 0.05) as f32;
        self.last = now;
        if self.first_frame.is_none() { self.first_frame = Some(now); shell::window_icon(self.hwnd()); self.rescale() }
        if self.unglide > 0 { self.unglide -= 1; if self.unglide == 0 {
            for i in 0..self.games.len() { if let Some(Value::Struct(s)) = self.rows.row_data(i) { if matches!(s.get_field("jump"), Some(Value::Bool(true))) { self.row(i, |s| s.set_field("jump".into(), Value::Bool(false))) } } }
        } }
        if self.fresh_until > 0. && now > self.fresh_until {
            self.fresh_until = 0.;
            for i in 0..self.games.len() { self.row(i, |s| s.set_field("fresh".into(), Value::Bool(false))) }
        }
        if self.games.is_empty() { return }
        for (i, h, w) in MEASURED.take() {
            if let Some(g) = self.games.get_mut(i) && (g.high, g.wide) != (h, w) { (g.high, g.wide) = (h, w); self.widen_list(); self.follow(false) }
        }
        if self.glide_until > 0. && now > self.glide_until { self.glide_until = 0.; self.set("glide", num(0.)) }
        if let Some((i, at)) = self.wait_hover && now >= at { self.wait_hover = None; self.hovered(i) }
        if self.fast && now > self.fast_until { self.fast = false; self.set("fast", Value::Bool(false)); self.ready_page() }
        let mut moving = self.held.active() || self.fast || self.unglide > 0 || self.script.is_some() || self.wait_hover.is_some() || self.want > 0 || self.glide_until > 0.;
        let (w, h) = self.size();
        let t = (now - self.picked_at) as f32;
        let stiff = self.stiff();

        let (mut from, mut size, mut view) = (0., 0., w);
        let content;
        let lines = self.list() == List::Lines;
        if self.list() != List::Grid {
            let p = bezier(self.slice_curve, ((now - self.slice_at) as f32) / self.slice_time);
            let slide = 1. - bezier(EASE, (now - self.slide_at) as f32 * self.pace() / 0.52);
            let (gap, grown, n) = (self.prop("list-gap"), self.prop("list-open"), self.count.max(1) as f32);
            let thin = ((w - grown - gap * (n - 1.)) / (n - 1.).max(1.)).max(self.prop("list-min"));
            let mut order: Vec<usize> = (0..self.games.len()).filter(|&i| self.games[i].shown).collect();
            order.sort_by_key(|&i| self.games[i].slot);
            let mut x = self.prop("list-from");
            for i in order {
                let to = if i == self.sel { 1. } else { 0. };
                let g = &mut self.games[i];
                g.open = g.from + (to - g.from) * p;
                let wide = if lines { g.high + grown * g.open } else { thin + (grown - thin) * g.open };
                // after a search every game starts from where it is and glides; one that comes back appears at its place
                if self.slide_new { g.off = if g.long > 0. { [g.at - x, g.long - wide] } else { [0.; 2] } }
                (g.at, g.long) = (x + g.off[0] * slide, wide + g.off[1] * slide);
                if i == self.sel { (from, size) = (x, wide) }
                let v = Value::Struct(Struct::from_iter([("x".into(), num(g.at)), ("w".into(), num(g.long))]));
                if self.slices.row_data(i) != Some(v.clone()) { self.slices.set_row_data(i, v) }
                x += wide + gap;
            }
            self.slide_new = false;
            for g in &mut self.games { if !g.shown { g.long = 0. } }
            content = x - gap + self.prop("list-end");
            if lines { view = h }
            moving |= slide > 0.;
            moving |= p < 1.;
        } else {
            let (p, e) = (self.call("place", &[num(self.games[self.sel].slot as f32)]), self.call("extent", &[]));
            if self.full { (from, size) = (Self::field(&p, "x"), Self::field(&p, "w")); content = Self::field(&e, "w") }
            else { (from, size, view) = (Self::field(&p, "y"), Self::field(&p, "h"), h); content = Self::field(&e, "h") }
        }
        let mut max = (content - view).max(0.);
        let stands = (self.list() == List::Grid && !self.full).then_some((self.sel, self.games[self.sel].slot, from));
        if let (Some(a), Some(b)) = (self.stood, stands) && (a.0, a.1) == (b.0, b.1) && a.2 != b.2 && self.in_view { self.camera.go_along(b.2 - a.2, now) }
        self.stood = stands;
        let along = self.camera.going_along(now, if self.glide_until > 0. && !self.calm { 0.5 / self.pace() } else { 0. });
        // the list is shorter at once, its covers still have a way to go
        if along { max = f32::INFINITY }
        else if self.following != Follow::No { self.following = self.camera.follow(self.following, from, size, view, content) }
        if !along { self.in_view = (0. ..view).contains(&(from + size / 2. - self.camera.target.clamp(0., max))) }
        if along || self.following != Follow::No || self.wheel || self.camera.pos > max {
            self.camera.target = self.camera.target.clamp(0., max);
            if self.calm { (self.camera.pos, self.camera.speed) = (self.camera.target, 0.) }
            let going = self.camera.step(dt, max, stiff);
            self.set("camera", num(self.camera.pos));
            if !going && !along && t > 0.7 { self.following = Follow::No; self.wheel = false }
            moving = true;
        }

        if self.full && self.list() == List::Grid {
            // the light, second by second (section 5 of the spec)
            let (real, t) = (t, t * self.pace());
            let (r, orbit) = (self.s.row as f32, self.s.orbit && !self.calm);
            let k = |a: f32, b: f32| if self.quick { b } else { a };
            let b = t / k(0.9, 0.18);
            let (size, light) = if b < 0.55 { let e = bezier(EASE, b / 0.55); (0.8 + 0.32 * e, e) } else { let e = bezier(EASE, (b - 0.55) / 0.45); (1.12 - 0.08 * e, 1. - 0.2 * e) };
            self.set("bloom-size", num(size));
            self.set("bloom-light", num(light));
            if let Some(rim) = &self.games[self.sel].rim {
                let line = self.s.edge != 1; // Spill has only the sheet of light
                let after = k(0.8, 0.2);
                let s = t / k(1., 0.24);
                self.g.draw(&self.rims[self.lit_now], rim, Effect {
                    size: [r + 128., r * 1.5 + 128.], cover: [r, r * 1.5],
                    race: if line { 181. * bezier([0.62, 0.02, 0.18, 1.], t / k(0.68, 0.16)) } else { -20. },
                    sparks: if line { 1. - ((s - 0.66) / 0.34).clamp(0., 1.) } else { 0. },
                    orbit: 20. + 360. * ((real - after).max(0.) / 5.5).fract(),
                    orbit_light: if line && orbit { 0.85 } else { 0. } * bezier([0.25, 0.1, 0.25, 1.], (t - after) / k(0.6, 0.2)),
                    glow: { let [r, g, b] = self.games[self.sel].glow; [r, g, b, 1.] },
                    // off like in the mockup, where the cover hides it
                    sheen: if self.s.shine { -0.7 + 1.4 * bezier([0.4, 0., 0.2, 1.], (t - k(0.12, 0.)) / k(0.85, 0.22)) } else { -0.7 },
                    ..Default::default()
                });
            }
            moving = true;
        }

        let p = if self.list() == List::Strips { self.prop("opening") } else { 0. };
        if p > 0. && p < 0.86 && let (Some(soft), Some(tall)) = (&self.soft, &self.games[self.sel].tall) {
            let (f, a) = if p < 0.3 { (0.18 * p / 0.3, 1.) } else { let e = ((p - 0.3) / 0.55).min(1.); (0.18 + 0.32 * e, 1. - e) };
            self.g.draw(soft, tall, Effect { mode: 1., soft: f, alpha: a, ..Default::default() });
        }
        // the right stick reads the description
        if self.roll != 0. && self.open && !self.popup_on && !self.keys_on && !(self.opens() == Opens::Always && self.peek) { self.scroll_page(-self.roll * 1.4 * h * dt); moving = true }
        moving |= self.page_frame(now, dt);
        if moving {
            // straight to the window: Slint's own request goes through a 6 ms timer, which beats against a 165 Hz screen
            self.inst.window().with_winit_window(|w| w.request_redraw());
        }
    }
}

fn send(id: u32, a: Art) { let _ = slint::invoke_from_event_loop(move || { app(|x| x.arrived(id, a)); }); }

// a line tells its size while Slint builds it, when the launcher itself may be busy
thread_local!(static MEASURED: RefCell<Vec<(usize, f32, f32)>> = const { RefCell::new(vec![]) });
// and so does a piece of a description that comes into view, or leaves it
thread_local!(static SEEN: RefCell<Vec<(usize, bool)>> = const { RefCell::new(vec![]) });

fn make(def: &ComponentDefinition, old: Option<&ComponentInstance>) -> R<ComponentInstance> {
    let inst = match old { Some(o) => def.create_with_existing_window(o.window())?, None => def.create()? };
    let on = |name: &str, f: Box<dyn Fn(&[Value]) -> Value>| inst.set_global_callback("App", name, f).map_err(|e| format!("{name}: {e}"));
    let int = |v: &[Value]| match v.first() { Some(Value::Number(n)) => *n as f32, _ => 0. };
    on("hover", Box::new(move |v| { let i = int(v) as usize; app(|a| a.hover(i)); Value::Void }))?;
    on("press", Box::new(move |v| { let i = int(v) as usize; app(|a| a.press_game(i)); Value::Void }))?;
    on("spot", Box::new(|v| { input::spot(v); Value::Void }))?;
    on("new-id", Box::new(|_| Value::String(input::new_id().into())))?;
    on("measured", Box::new(move |v| { MEASURED.with_borrow_mut(|m| m.push((int(v) as usize, int(&v[1..]), int(&v[2..])))); Value::Void }))?;
    on("set-volume", Box::new(move |v| { let x = int(v); app(|a| a.set_volume(x as f64)); Value::Void }))?;
    on("keep-panel", Box::new(|_| { edit::later(|a| a.keep_panel()); Value::Void }))?;
    on("page-wheel", Box::new(move |v| { let d = int(v); app(|a| a.scroll_page(-d * 1.6)); Value::Void }))?;
    on("set-to", Box::new(move |v| { let (l, k) = (int(v) as usize, int(&v[1..]) as usize); edit::later(move |a| a.answered(l, settings::Got::Pick(k))); Value::Void }))?;
    on("set-text", Box::new(move |v| { let l = int(v) as usize; if let Some(Value::String(t)) = v.get(1) { let t = t.to_string(); edit::later(move |a| a.answered(l, settings::Got::Text(t))) } Value::Void }))?;
    on("menu-open", Box::new(move |v| { let (i, at) = (int(v) as usize, [1, 2, 3, 4].map(|n| int(&v[n..]))); app(|a| { a.menu_open(i, at); a.inst.window().request_redraw() }); Value::Void }))?;
    on("menu-shut", Box::new(|_| { app(|a| { a.menu_shut(); a.inst.window().request_redraw() }); Value::Void }))?;
    on("menu-pick", Box::new(move |v| { let k = int(v) as usize; edit::later(move |a| a.menu_pick(k)); Value::Void }))?;
    on("settings-to", Box::new(move |v| { let n = int(v) as usize; app(|a| a.settings_to(n)); Value::Void }))?;
    on("seen", Box::new(move |v| { let i = int(v) as usize; SEEN.with_borrow_mut(|s| s.push((i, matches!(v.get(1), Some(Value::Bool(true)))))); Value::Void }))?;
    on("find-songs", Box::new(|v| { if let Some(Value::String(t)) = v.first() { app(|a| a.find_songs(t)); } Value::Void }))?;
    on("listen", Box::new(move |v| { let n = int(v) as usize; app(|a| a.listen(n)); Value::Void }))?;
    on("seek-song", Box::new(|v| { if let Some(Value::Number(n)) = v.first() { let n = *n; app(|a| a.seek_song(n)); } Value::Void }))?;
    on("choose-song", Box::new(move |v| { let n = int(v) as usize; app(|a| a.choose_song(n)); Value::Void }))?;
    on("write", Box::new(|v| { if let Some(Value::String(t)) = v.first() { app(|a| a.write(t)); } Value::Void }))?;
    on("type-key", Box::new(|v| { if let Some(Value::String(t)) = v.first() { app(|a| a.type_key(t)); } Value::Void }))?;
    on("close", Box::new(|_| { app(|a| a.open_game(false)); Value::Void }))?;
    on("mute", Box::new(|_| { app(|a| a.mute()); Value::Void }))?;
    on("play", Box::new(|_| Value::Void))?;
    on("wheel", Box::new(move |v| { let d = int(v); app(|a| { a.following = Follow::No; a.wheel = true; a.camera.target -= d * 1.6; a.inst.window().request_redraw() }); Value::Void }))?;
    on("show-collection", Box::new(move |v| { let n = int(v) as usize; app(|a| a.within(n)); Value::Void }))?;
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
        Value::Bool(input::key(t.as_str(), *r))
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

fn workers(n: usize) -> Jobs {
    let (work, jobs) = std::sync::mpsc::channel::<Box<dyn FnOnce() + Send>>();
    let jobs = std::sync::Arc::new(std::sync::Mutex::new(jobs));
    for _ in 0..n {
        let jobs = jobs.clone();
        std::thread::spawn(move || loop { let Ok(j) = jobs.lock().unwrap().recv() else { break }; crate::play::rest(); j() });
    }
    work
}

/// `settings` is None for the measured run: it always starts the same and changes nothing.
pub fn run(settings: Option<Settings>) -> R<()> {
    let start = Instant::now();
    let keep = settings.is_some();
    let s = settings.unwrap_or_default();
    let arg = |s: &str| std::env::args().any(|a| a == s);
    // the graphics card takes as long to open as the themes take to read: both at once
    let card = std::thread::spawn(move || (Gfx::new(), start.elapsed().as_secs_f64()));
    let dir = root();
    let full = match s.starts { 1 => false, 2 => true, _ => s.full };
    let (mut themes, mut looks) = (themes::all(), HashMap::new());
    // the measured run walks through all of them
    let wanted: Vec<String> = if keep { vec![s.theme_normal.clone(), s.theme_full.clone()] } else { themes.keys().cloned().collect() };
    for name in wanted {
        if looks.contains_key(&name) { continue }
        if let Some(t) = themes.get_mut(&name) { match themes::load(&t.dir) { Ok(l) => { looks.insert(name, l); } Err(e) => { data::log(&format!("theme {name} does not work, using Glow instead:\n{e}")); t.wrong = e } } }
    }
    let mut first = if full { s.theme_full.clone() } else { s.theme_normal.clone() };
    if !looks.contains_key(&first) { first = "glow".into(); if !looks.contains_key("glow") { looks.insert(first.clone(), themes::load(&dir.join("themes/glow"))?); } }
    let read = start.elapsed().as_secs_f64();
    let (g, gpu) = card.join().map_err(|_| "the graphics card could not be opened")?;
    let g = Rc::new(g);
    slint::BackendSelector::new().backend_name("winit".into()).renderer_name("skia".into()).with_winit_custom_application_handler(proof::Awake)
        .require_wgpu_30(slint::wgpu_30::WGPUConfiguration::Manual { instance: g.instance.clone(), adapter: g.adapter.clone(), device: g.device.clone(), queue: g.queue.clone() })
        .select()?;
    let (work, net) = (workers(4), workers(4));

    let inst = make(&looks[&first].def, None)?;
    match s.window.filter(on_a_screen) {
        Some(p) => {
            inst.window().set_position(slint::PhysicalPosition::new(p.x, p.y));
            inst.window().set_size(slint::PhysicalSize::new(p.w, p.h));
            inst.window().set_maximized(p.max);
        }
        None => inst.window().set_size(slint::LogicalSize::new(1600., 900.)),
    }
    let lib = match keep { true => data::load(&data::dir().join("library.json")), false => proof::sample(if arg("--sample") { 13 } else { 50 }) };
    let screen = unsafe { use windows::Win32::UI::WindowsAndMessaging::*; (GetSystemMetrics(SM_CXSCREEN).max(1280) as u32, GetSystemMetrics(SM_CYSCREEN).max(720) as u32) };
    let rims = std::array::from_fn(|_| gfx::texture(&g.device, 1, 1));
    let trailers = std::fs::read_to_string(dir.join("mockups/art/trailers.js")).unwrap_or_default().lines()
        .filter_map(|l| { let mut p = l.split('"'); Some((p.nth(1)?.parse().ok()?, Some(p.nth(1)?.to_string()))) }).filter(|_| !keep).collect();

    let muted = s.muted;
    let mut lib = lib;
    // names that are still just the folder's, with a word at the end that is known as junk by now
    for g in &mut lib.games { let c = crate::scan::clean_name(&g.name); if !c.is_empty() && c != g.name && g.dir.file_name().is_some_and(|d| d == g.name.as_str()) { g.name = c } }
    let sel = lib.games.iter().position(|x| x.name == s.selected).unwrap_or(0);
    let mut a = App {
        s, keep, driven: arg("--drive"), g: g.clone(), inst, looks, theme: first.clone(), full: false, themes, calm: false, sharp: 1., away: false, within: String::new(), newer: None, sure: None, catching: None, used: None, menu: None, updating: false, playing: false, lib, games: vec![], show: Show::All, add: Default::default(), edit: Default::default(), fetching: Default::default(), popup: "", popup_on: false, said: 0, fresh_until: 0., rows: Default::default(), slices: Default::default(), sel, query: String::new(), count: 0,
        held: Held::default(), roll: 0., cloud: 0, cloud_round: 0, storage: Default::default(), last_pick: -9., fast_until: 0., fast: false, camera: Camera::default(), following: Follow::No, in_view: true, stood: None, wheel: false, mouse: (0., 0.), mouse_moved: false,
        picked_at: 0., quick: false, rims, lit: [-1; 3], lit_now: 0, slice_at: 0., slice_time: 0.55, slice_curve: EASE, slide_at: -9., slide_new: false, list_wide: 0., glide_until: 0., screen,
        page: Camera::default(), page_moves: false, page_b: false, page_shown: None, about_at: 0., about_id: None, about_rows: Default::default(), about_left: Default::default(), player_asked: false, closed_at: 0., launching: false,
        focus: String::new(), in_page: false, by_keys: false, level: false, before: vec![], want: 0, ask: 0, push: 0, reveal: 0, done: 0, keys_on: false, keys_search: false, typed: String::new(), pad: false, sony: false, awake: true, peek: false, trail: vec![], aiming: false, wait_hover: None,
        backs: HashMap::new(), back_order: vec![], back_shown: None, back_b: false, asked: vec![], panel_px: 1280, soft: None, open: false, opened_at: 0., trailer: 0, muted,
        player: None, pictures: vec![], trailers, trailers_asked: Default::default(), tunes: Default::default(), saves: Default::default(), part: 0, setting_rows: Default::default(), clips: vec![], seen: Default::default(), clip: None, about_pics: vec![], work, net, start, last: 0., unglide: 0,
        script: arg("--proof").then(Script::default), first_frame: None, pictures_ready: None, waiting: 0,
    };
    for i in 0..a.lib.games.len() { a.tile(i, false) }
    a.make_rims();
    a.dress();
    a.relist();
    a.unglide = 0;
    a.set("glide", num(0.));
    a.glide_until = 0.;
    a.select(sel);
    if keep { if a.s.look_at_start || a.lib.games.is_empty() { a.look_for_games() } a.fetch_missing() }
    a.following = Follow::Middle;
    // the first look: the theme chosen for this mode
    if full || first != "glow" { a.mode(full) }
    // hours were copied from Playnite before every single time played was kept: once more, without asking again
    if keep && !a.driven && a.lib.games.iter().any(|g| g.played > 0) && a.lib.games.iter().all(|g| g.plays.is_empty()) && a.copy_plays() { a.save() }
    a.first_look();
    a.played();
    a.jumps();
    if keep && !a.driven {
        std::thread::spawn(crate::setup::tidy);
        // Google Drive is asked again and again, GitHub every few hours
        a.sync_on();
        a.updates_on();
        if arg("--updated") { a.say(concat!("Updated to version ", env!("CARGO_PKG_VERSION"))) }
    }
    if keep && data::CRASHED.get() == Some(&true) { a.tell("The launcher crashed last time. Click here for the log.", "crash-log") }
    data::log(&format!("graphics card {gpu:.2} s, themes {:.2} s, ready to show after {:.2} s", read, start.elapsed().as_secs_f64()));
    a.inst.window().set_rendering_notifier(|s, _| match s {
        slint::RenderingState::BeforeRendering => { input::go_on(); app(|a| { a.tick_script(); if let Some(s) = &mut a.script { s.begin() } a.frame() }); }
        slint::RenderingState::AfterRendering => { app(|a| { let g = a.g.clone(); if let Some(s) = &mut a.script { s.end(&g) } }); }
        _ => {}
    }).map_err(|e| format!("{e:?}"))?;
    if let Some(s) = &mut a.script { s.steps = proof::steps(); s.clock = gfx::Clock::new(&g) }
    a.inst.window().on_winit_window_event(|_, e| {
        use slint::winit_030::winit::event::WindowEvent::*;
        match e {
            RedrawRequested => { app(|a| { let g = a.g.clone(); if let Some(s) = &mut a.script { s.asked(&g) } }); }
            CursorMoved { position: p, .. } => { app(|a| a.mouse_at(p.x, p.y)); }
            ScaleFactorChanged { .. } => { app(|a| a.rescale()); }
            Focused(on) => { app(|a| { a.awake = *on; if !on { a.held.clear(); a.roll = 0. } a.asleep() }); }
            DroppedFile(p) => { let p = p.clone(); app(|a| a.dropped(p)); }
            _ => {}
        }
        slint::winit_030::EventResult::Propagate
    });
    let handle = a.inst.clone_strong();
    a.inst.window().on_close_requested(|| {
        // with an icon beside the clock the window only hides
        if app(|a| { if !a.s.tray || a.driven { return false } a.away = true; a.inst.window().with_winit_window(|w| w.set_visible(false)); a.asleep(); a.save(); true }) != Some(true) { let _ = slint::quit_event_loop(); }
        slint::CloseRequestResponse::KeepWindowShown
    });
    let (tray, quiet) = (a.s.tray && !a.driven && keep, arg("--at-start"));
    if quiet && !tray { a.inst.window().set_minimized(true) }
    a.away = quiet && tray;
    if a.driven { a.inst.window().set_position(slint::PhysicalPosition::new(-9000, 0)); a.inst.window().set_size(slint::PhysicalSize::new(1920, 1080)); proof::drive() }
    else if a.script.is_none() { input::listen() }
    APP.with(|x| *x.borrow_mut() = Some(a));
    handle.show()?;
    // a game was closed: Windows would leave the launcher behind the other windows
    if arg("--back") { launch::after(1, |a| if !a.driven { a.inst.window().with_winit_window(|w| w.focus_window()); }) }
    if tray { shell::tray(true); if quiet { handle.window().with_winit_window(|w| w.set_visible(false)); } }
    slint::run_event_loop_until_quit()?;
    shell::tray(false);
    let back_up = app(|a| { a.save(); a.keep && !a.driven && a.s.backup }) == Some(true);
    if back_up && !saves::NO_BACKUP.load(std::sync::atomic::Ordering::Relaxed) { crate::backup::send() }
    // leave at once: taking the graphics down piece by piece while the card still draws the last picture
    // crashes inside Direct3D (0x87A), and Windows frees everything anyway
    std::process::exit(0)
}

/// The installer needs this one gone.
pub fn leave() { saves::NO_BACKUP.store(true, std::sync::atomic::Ordering::Relaxed); let _ = slint::quit_event_loop(); }

/// The cards at the top right follow what is going on.
pub fn show_progress() { edit::later(|a| a.dress_progress()) }

/// Someone started the launcher again: show this one.
pub fn come_forward() {
    let _ = slint::invoke_from_event_loop(|| { app(|a| {
        if std::mem::take(&mut a.away) { a.inst.window().with_winit_window(|w| w.set_visible(true)); a.asleep(); }
        a.inst.window().set_minimized(false);
        if !a.driven { a.inst.window().with_winit_window(|w| w.focus_window()); }
        a.played();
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
