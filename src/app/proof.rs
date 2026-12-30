//! `gameluncher --proof [words]`: plays a fixed script, measures it and writes data/proof.txt.
//! With words, only the parts whose name has one of them: `--proof grid,light`.
use super::*;

/// For the measured run: when a picture has been handed over.
pub struct Awake;
impl slint::winit_030::CustomApplicationHandler for Awake {
    fn about_to_wait(&mut self, _: &slint::winit_030::winit::event_loop::ActiveEventLoop) -> slint::winit_030::EventResult {
        app(|a| {
            if let Some(s) = &mut a.script { s.idle() }
        });
        slint::winit_030::EventResult::Propagate
    }
}

/// One picture. Milliseconds: since the one before, waiting for a free picture, drawing, handing over and the event loop, and the card's own time.
#[derive(Default, Clone, Copy)]
pub struct Shot { at: f64, gap: f32, wait: f32, work: f32, hand: f32, rest: f32, card: (u32, u32) }
#[derive(Default)]
pub struct Script { pub at: usize, pub began: f64, pub part: &'static str, pub parts: Vec<(&'static str, Vec<Shot>, f64)>, pub prev: Option<Instant>, pub asked: Option<Instant>, pub done: Option<Instant>, pub now: Shot, pub clock: Option<gfx::Clock>, pub notes: Vec<String>, pub pictures: u32, pub steps: Vec<&'static Step>, pub born: Option<Instant> }

fn ms(t: Option<Instant>) -> f32 { t.map_or(0., |t| t.elapsed().as_secs_f32() * 1000.) }
impl Script {
    /// The window asks for a picture: the one before is completely handed over.
    pub fn asked(&mut self, g: &Gfx) {
        if let Some(d) = self.done.take() {
            self.now.rest = ms(Some(d));
            if let Some(c) = &mut self.clock { self.now.card.1 = c.mark(g) }
            if let Some(x) = self.parts.last_mut() { x.1.push(self.now) }
        }
        self.asked = Some(Instant::now());
    }
    pub fn idle(&mut self) { if self.now.hand == 0. && self.done.is_some() { self.now.hand = ms(self.done) } }
    pub fn begin(&mut self) {
        self.now = Shot { at: self.born.get_or_insert_with(Instant::now).elapsed().as_secs_f64(), gap: ms(self.prev), wait: ms(self.asked), ..Default::default() };
        self.prev = Some(Instant::now());
    }
    pub fn end(&mut self, g: &Gfx) {
        self.now.work = ms(self.prev);
        if let Some(c) = &mut self.clock { self.now.card.0 = c.mark(g) }
        self.done = Some(Instant::now());
    }
}

pub type Step = (f64, &'static str, fn(&mut App));
/// (seconds after the previous step, name of the part that starts here or "", what to do)
const STEPS: &[Step] = &[
    (0.0, "starting", |_| {}),
    (3.0, "grid: holding a direction", |a| { let n = a.now(); input::go_in(a, 1); a.held.press(1, n) }),
    (5.2, "", |a| a.held.clear()),
    (0.8, "search: typing fast", |a| a.search("s")),
    (0.12, "", |a| a.search("st")), (0.12, "", |a| a.search("ste")), (0.7, "", |a| a.search("st")), (0.1, "", |a| a.search("s")), (0.1, "", |a| a.search("")),
    (0.9, "", |a| a.search("e")), (0.15, "", |a| a.search("")), (0.7, "", |a| a.search("ro")), (0.7, "", |a| a.search("")),
    (0.9, "switching to full screen", |a| { a.look("glow", true).unwrap() }),
    (2.0, "light border: slow steps", |a| input::go_in(a, 1)),
    (1.2, "", |a| input::go_in(a, 1)), (1.2, "", |a| input::go_in(a, 1)),
    (1.2, "light border: holding a direction", |a| { let n = a.now(); input::go_in(a, 1); a.held.press(1, n) }),
    (4.8, "", |a| a.held.clear()),
    (0.8, "switching theme", |a| { a.select(0); a.look("slices", true).unwrap() }),
    (2.0, "slices: holding a direction", |a| { let n = a.now(); input::go_in(a, 1); a.held.press(1, n) }),
    (5.0, "", |a| a.held.clear()),
    (0.6, "", |a| a.select(3)), (0.8, "", |a| a.following = Follow::Middle),
    (1.5, "slice widening and closing", |a| a.open_game(true)),
    (0.95, "", |a| a.open_game(false)), (0.9, "", |a| a.open_game(true)), (0.95, "", |a| a.open_game(false)),
    (0.9, "trailer with sound", |a| { a.open_game(true); if a.muted { a.mute() } }),
    (9.0, "", |a| { a.mute(); a.open_game(false) }),
    (1.0, "back to Glow", |a| { a.look("glow", true).unwrap() }), (2.0, "pop-up from the bottom", |a| a.open_game(true)), (1.0, "", |a| a.open_game(false)), (0.6, "", |a| a.open_game(true)), (1.0, "", |a| a.open_game(false)),
    (1.0, "leaving full screen", |a| { a.look("glow", false).unwrap() }), (2.0, "side panel", |a| a.open_game(true)), (0.9, "", |a| a.open_game(false)), (0.8, "", |a| a.open_game(true)), (0.9, "", |a| a.open_game(false)),
    (1.0, "Settings, Edit and Add", |a| a.action("settings", [960., 1000.])), (0.9, "", |a| a.close_popup()), (0.6, "", |a| a.action("edit", [1700., 600.])), (0.9, "", |a| a.close_popup()), (0.6, "", |a| a.action("add", [960., 1000.])), (0.9, "", |a| a.close_popup()),
    (1.0, "names: holding a direction", |a| { a.look("names", false).unwrap(); a.select(0) }), (1.5, "", |a| { let n = a.now(); a.held.press(3, n) }), (5.0, "", |a| a.held.clear()),
    (3.0, "names: hide, show and search", |a| a.peek(false)), (0.9, "", |a| a.peek(true)), (0.9, "", |a| a.search("s")), (0.3, "", |a| a.search("st")), (0.8, "", |a| a.search("")),
    (1.0, "end", |_| {}),
];

impl App {
    pub fn tick_script(&mut self) {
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
        let mut o = format!("window {:?}, screen {hz:.0} Hz ({period:.2} ms), first picture after {:.2} s, all {} covers after {:.2} s\n", self.inst.window().size(), self.first_frame.unwrap_or(0.), self.games.len(), self.pictures_ready.unwrap_or(0.));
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

/// 50 made-up games with the mockup's pictures: Steam id, name, hours, days since played.
pub fn sample(n: usize) -> Library {
    const GAMES: [(u32, &str, u64, i64); 18] = [(3489700, "Stellar Blade", 31, 0), (1245620, "Elden Ring", 118, 1), (1621690, "Core Keeper", 46, 2), (764790, "The Messenger", 9, 4), (2322010, "God of War Ragnarök", 27, 7), (1671210, "Deltarune", 14, 8), (1657630, "Slime Rancher 2", 22, 14), (368340, "CrossCode", 38, 21), (108600, "Project Zomboid", 64, 30), (2420110, "Horizon Forbidden West", 17, 31), (606160, "Routine", 5, 60), (1227690, "Severed Steel", 7, 61), (1478500, "Big Walk", 3, 90), (1086940, "Baldur's Gate 3", 1, 370), (413150, "Stardew Valley", 80, 371), (2161700, "Persona 3 Reload", 12, 372), (1623730, "Palworld", 6, 373), (234140, "Mad Max", 2, 374)];
    let games = (0..n).map(|i| {
        let (id, name, h, days) = GAMES[i % 18];
        library::Game { id: i as u32 + 1, steam: Some(id), name: if i < 18 { name.into() } else { format!("{name} {}", i / 18 + 1) }, seconds: h * 3600, played: data::now() - days * 86400 - (i / 18) as i64 * 400 * 86400, ..Default::default() }
    }).collect();
    let mut l = Library::default();
    l.games = games;
    l
}

/// `gameluncher --sample --drive`: a window outside the screen that does what it reads, for checking looks without disturbing anyone.
/// One order per line: wait MS, key NAME, down NAME, up NAME, pad a, mouse X Y, click X Y, drag X Y X2, wheel X Y D, look THEME full|normal, edge N, cloud N, size W H, shot FILE, film NAME MS MS ..., quit
pub fn drive() {
    use slint::{LogicalPosition, platform::{Key, PointerEventButton, WindowEvent as E}};
    std::thread::spawn(|| for line in std::io::stdin().lines().map_while(Result::ok) {
        let w: Vec<String> = line.split_whitespace().map(String::from).collect();
        let Some(what) = w.first().cloned() else { continue };
        if what == "wait" { std::thread::sleep(std::time::Duration::from_millis(w[1].parse().unwrap_or(0))); continue }
        // film NAME MS MS ...: pictures at these times after the order before, written when the last one is taken
        if what == "film" {
            let (from, (tx, rx)) = (Instant::now(), std::sync::mpsc::channel());
            for t in &w[2..] {
                std::thread::sleep(std::time::Duration::from_millis(t.parse().unwrap_or(0)).saturating_sub(from.elapsed()));
                let tx = tx.clone();
                let _ = slint::invoke_from_event_loop(move || { let at = from.elapsed().as_millis(); if let Some(Ok(p)) = app(|a| a.inst.clone_strong()).map(|i| i.window().take_snapshot()) { let _ = tx.send((at, p)); } });
            }
            for t in &w[2..] { if let Ok((at, p)) = rx.recv_timeout(std::time::Duration::from_secs(5)) { println!("film {} {t} at {at}", w[1]); image::RgbaImage::from_raw(p.width(), p.height(), p.as_bytes().to_vec()).unwrap().save(format!("{}-{t}.png", w[1])).unwrap() } }
            continue
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let _ = slint::invoke_from_event_loop(move || {
            let Some(win) = app(|a| a.inst.clone_strong()) else { return };
            let n = |i: usize| w.get(i).and_then(|x| x.parse::<f32>().ok()).unwrap_or(0.);
            let text = || -> slint::SharedString { match w[1].as_str() { "Left" => Key::LeftArrow.into(), "Right" => Key::RightArrow.into(), "Up" => Key::UpArrow.into(), "Down" => Key::DownArrow.into(), "Enter" => Key::Return.into(), "Esc" => Key::Escape.into(), "Tab" => Key::Tab.into(), "Back" => Key::Backspace.into(), "F11" => Key::F11.into(), t => t.into() } };
            let at = LogicalPosition::new(n(1), n(2));
            let send = |e| win.window().dispatch_event(e);
            let mouse = || { let k = win.window().scale_factor(); app(|a| a.mouse_at((at.x * k) as f64, (at.y * k) as f64)); send(E::PointerMoved { position: at }) };
            match what.as_str() {
                "key" => { send(E::KeyPressed { text: text() }); send(E::KeyReleased { text: text() }) }
                "down" => send(E::KeyPressed { text: text() }), "up" => send(E::KeyReleased { text: text() }),
                "pad" => { let b = match keys::PADS.iter().find(|p| p.0 == w[1]) { Some(p) => input::Pad::Btn(p.0), None => input::Pad::Dir(["left", "right", "up", "down"].iter().position(|x| *x == w[1]).unwrap_or(0) as i8) }; app(|a| a.awake = true); input::pressed(b, true, false); input::pressed(b, false, false) }
                "mouse" => mouse(),
                "click" => { mouse(); send(E::PointerPressed { position: at, button: PointerEventButton::Left }); send(E::PointerReleased { position: at, button: PointerEventButton::Left }) }
                // drag X Y X2: held and moved sideways
                "drag" => { mouse(); let b = PointerEventButton::Left; send(E::PointerPressed { position: at, button: b }); let mut p = at; for i in 1..=10 { p.x = at.x + (n(3) - at.x) * i as f32 / 10.; send(E::PointerMoved { position: p }); slint::platform::update_timers_and_animations() } send(E::PointerReleased { position: p, button: b }) }
                "wheel" => send(E::PointerScrolled { position: at, delta_x: 0., delta_y: n(3) }),
                "look" => { app(|a| a.look(&w[1], w[2] == "full").unwrap()); }
                "edge" => { app(|a| { let old = a.s.clone(); a.s.edge = n(1) as u8; a.apply(&old); a.dress_settings() }); }
                "size" => win.window().set_size(slint::LogicalSize::new(n(1), n(2))),
                "shot" => match win.window().take_snapshot() { Ok(p) => { image::RgbaImage::from_raw(p.width(), p.height(), p.as_bytes().to_vec()).unwrap().save(&w[1]).unwrap() } Err(e) => println!("no picture: {e}") },
                "answer" => { app(|a| a.answered(n(1) as usize, match w[2].strip_prefix('=') { Some(t) => settings::Got::Text(format!("{t} {}", w[3..].join(" ")).trim().into()), None => settings::Got::Pick(n(2) as usize) })); }
                "section" => { app(|a| { let (x, y) = a.size(); if !a.popup_on { a.action("settings", [x / 2., y / 2.]) } a.settings_named(&w[1..].join(" ")) }); }
                "tab" => { app(|a| { let (x, y) = a.size(); if !a.popup_on { a.action("edit", [x / 2., y / 2.]) } a.edit_tab(n(1) as usize) }); }
                "theme" => { app(|a| a.add_theme(w[1..].join(" ").into())); }
                "close" => win.window().dispatch_event(E::CloseRequested),
                "state" => { app(|a| println!("theme {} full {} open {} peek {} game {} focus {:?} layer {} count {} camera {:.0} page {:.0} trailer {} music {}", a.theme, a.full, a.open, a.peek, a.lib.games[a.sel].name, a.focus, a.layer(), a.count, a.camera.pos, a.page.pos, a.trailer, a.tunes.now.is_some())); app(|a| println!("page {:.0} x {:.0}, picture {}", a.told("page-wide"), a.told("page-art"), a.panel_px)); }
                "sync" => { app(|a| a.sync_saves(true)); }
                "newer" => { app(|a| a.pretend_newer()); }
                "cloud" => { app(|a| a.cloud_is(n(1) as i32)); }
                "quit" => std::process::exit(0),
                x => println!("what is {x}?"),
            }
            app(|a| a.inst.window().request_redraw());
            let _ = tx.send(());
        });
        let _ = rx.recv_timeout(std::time::Duration::from_secs(5));
    });
}

/// The parts asked for on the command line.
pub fn steps() -> Vec<&'static Step> {
    let only = std::env::args().skip_while(|x| x != "--proof").nth(1).unwrap_or_default();
    let mut on = true;
    STEPS.iter().filter(|x| { if !x.1.is_empty() { on = ["starting", "end"].contains(&x.1) || only.split(',').any(|w| x.1.contains(w)) } on }).collect()
}
