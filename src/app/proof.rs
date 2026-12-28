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
pub fn sample() -> Library {
    const GAMES: [(u32, &str, u64, i64); 18] = [(3489700, "Stellar Blade", 31, 0), (1245620, "Elden Ring", 118, 1), (1621690, "Core Keeper", 46, 2), (764790, "The Messenger", 9, 4), (2322010, "God of War Ragnarök", 27, 7), (1671210, "Deltarune", 14, 8), (1657630, "Slime Rancher 2", 22, 14), (368340, "CrossCode", 38, 21), (108600, "Project Zomboid", 64, 30), (2420110, "Horizon Forbidden West", 17, 31), (606160, "Routine", 5, 60), (1227690, "Severed Steel", 7, 61), (1478500, "Big Walk", 3, 90), (1086940, "Baldur's Gate 3", 1, 370), (413150, "Stardew Valley", 80, 371), (2161700, "Persona 3 Reload", 12, 372), (1623730, "Palworld", 6, 373), (234140, "Mad Max", 2, 374)];
    let games = (0..50).map(|i| {
        let (id, name, h, days) = GAMES[i % 18];
        library::Game { id: i as u32 + 1, steam: Some(id), name: if i < 18 { name.into() } else { format!("{name} {}", i / 18 + 1) }, seconds: h * 3600, played: data::now() - days * 86400 - (i / 18) as i64 * 400 * 86400, ..Default::default() }
    }).collect();
    let mut l = Library::default();
    l.games = games;
    l
}

/// The parts asked for on the command line.
pub fn steps() -> Vec<&'static Step> {
    let only = std::env::args().skip_while(|x| x != "--proof").nth(1).unwrap_or_default();
    let mut on = true;
    STEPS.iter().filter(|x| { if !x.1.is_empty() { on = ["starting", "end"].contains(&x.1) || only.split(',').any(|w| x.1.contains(w)) } on }).collect()
}
