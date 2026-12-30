//! Play: the launch animation, and what comes back when the game has ended.
use super::*;
use crate::{play, playnite, scan::same_name};
use std::sync::atomic::Ordering::SeqCst;

impl App {
    pub fn play(&mut self) {
        let Some(g) = self.lib.games.get(self.sel) else { return };
        if self.launching { return }
        if self.keep && g.missing() {
            self.say(&format!("{} is not where it was. Show me the file that starts it.", g.name));
            return self.choose_path(false, |a, p| a.moved(p));
        }
        if self.keep && play::sessions().1.contains(&g.id) { return self.say(&format!("{} is already running", g.name)) }
        if self.storage.busy == Some(g.id) { return self.say(&format!("Wait until {} is done", g.name)) }
        let (id, keep) = (g.id, self.keep);
        // first this, then the question: whoever puts a save in place does it the other way round
        if keep { play::STARTING.store(true, SeqCst); if self.wait_for_save(id) { return play::STARTING.store(false, SeqCst) } }
        self.launching = true;
        self.held.clear();
        if let Some(p) = &self.player { p.send(Cmd::Pause) }
        self.trailer = 9;
        self.tune();
        self.launch_picture();
        self.set("launch", num(1.));
        // the game starts when the movement has settled, and the launcher goes when both have faded
        let ms = |t: f64| (t / self.s.speed) as u64;
        after(ms(1200.), move |a| if keep && a.launching {
            a.save();
            let from = data::now();
            match play::send_watcher(id) { Ok(()) => a.wait_open(id, from), Err(e) => { data::log(&format!("no watcher: {e}")); a.launched(false); a.say("Windows did not let me start it") } }
        });
        if !keep { after(ms(2200.), |a| a.set("launch", num(2.))); after(ms(3000.), |a| a.launched(true)) }
    }
    /// The picture stays until the game's window is there.
    fn wait_open(&mut self, id: u32, from: i64) {
        if !self.launching { return }
        match play::opening(id, from) {
            play::Opening::Open(w) => {
                // what it shows first is often still black
                after(500, move |a| if a.launching { play::to_front(w); a.set("launch", num(2.)); after((800. / a.s.speed) as u64, |a| if a.launching { a.launched(true) }) });
            }
            play::Opening::Over => self.played(),
            // a game without a window that can be seen: its programs run
            play::Opening::Waiting if data::now() - from > 90 => self.launched(true),
            play::Opening::Waiting => after(120, move |a| a.wait_open(id, from)),
        }
    }
    /// Esc or B while a game loads: back to the library, the game goes on opening.
    pub fn leave_launch(&mut self) {
        // a library that is being restored must not be disturbed
        if !play::STARTING.load(SeqCst) { return }
        (self.launching, self.playing) = (false, true);
        play::STARTING.store(false, SeqCst);
        self.set("launch", num(0.));
        self.tune();
    }
    /// The sharpest picture there is; the full one may still be on its way.
    pub fn launch_picture(&mut self) {
        let full = (self.sel, Cut::Full);
        if !self.backs.contains_key(&full) { self.fetch_back(full) }
        let t = [Cut::Full, Cut::Wide, Cut::Panel, Cut::Soft].iter().find_map(|c| self.backs.get(&(self.sel, *c)));
        self.set("launch-picture", t.map_or(Value::Image(Default::default()), img));
    }
    fn launched(&mut self, on: bool) {
        self.launching = false;
        play::STARTING.store(false, SeqCst);
        self.playing = on && self.keep;
        self.tune();
        if on && self.keep && self.s.while_playing == 0 { saves::NO_BACKUP.store(true, std::sync::atomic::Ordering::Relaxed); let _ = slint::quit_event_loop(); return }
        self.set("launch", num(0.));
        if on && self.keep && self.s.while_playing == 1 { self.inst.window().set_minimized(true) }
    }
    /// The player showed where the game is now.
    fn moved(&mut self, p: PathBuf) {
        let i = self.sel;
        let Some(g) = self.lib.games.get_mut(i) else { return };
        g.dir = p.parent().unwrap_or(&p).into();
        g.exe = Some(p);
        self.words(i);
        self.save();
    }
    /// Adds the time played since last asked. A game that ended just now is shown.
    pub fn played(&mut self) {
        if !self.keep { return }
        let (over, on) = play::sessions();
        // it ended before it had a window: the loading picture goes
        if self.launching && play::STARTING.load(SeqCst) && let Some(g) = self.lib.games.get(self.sel) && over.iter().any(|o| o.1.game == g.id) { self.launched(false) }
        // a game that is still ending: show it now, count it once it is over
        let closing = play::closing();
        self.playing = on.len() > closing.is_some() as usize;
        self.asleep();
        thread_local!(static SHOWN: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) });
        if let Some(id) = closing {
            if SHOWN.replace(Some(id)) != Some(id) && let Some(i) = self.at(id) { self.show_played(i) }
            after(500, |a| a.played());
        }
        let mut back = None;
        for (file, s) in &over {
            if let Some(i) = self.at(s.game) {
                let g = &mut self.lib.games[i];
                if s.seconds > 0 { g.seconds += s.seconds; g.played = s.began + s.seconds as i64; g.add_plays(&[(s.began, s.seconds)]); }
                self.words(i);
                if data::now() - s.began - (s.seconds as i64) < 180 { back = Some((i, s.problem.clone())) }
            }
            play::forget(file);
        }
        if over.is_empty() { return }
        self.relist();
        self.dress_stats();
        self.save();
        self.jumps();
        self.dress_kept();
        // the saves are new now
        if self.s.backup { self.back_up_saves(if let [(_, s)] = &over[..] { Some(s.game) } else { None }, false) }
        if let Some((i, problem)) = back {
            if SHOWN.take() != Some(self.lib.games[i].id) { self.show_played(i) }
            if !problem.is_empty() { let n = self.lib.games[i].name.clone(); self.say(&format!("{n} did not start: {problem}")) }
        }
    }
    fn show_played(&mut self, i: usize) {
        self.select(i);
        self.follow(true);
        if self.opens() != Opens::Always { self.open_game(true) }
    }
    /// The last games, for a right click on the taskbar button.
    pub fn jumps(&self) {
        if !self.keep || self.driven { return }
        let mut l: Vec<&library::Game> = self.lib.games.iter().filter(|g| g.played > 0 && !g.hidden).collect();
        l.sort_by_key(|g| -g.played);
        shell::jump_list(l.into_iter().take(8).map(|g| (g.id, g.name.clone(), g.exe.clone())).collect());
    }
    /// The words of game `i` that depend on the time.
    pub fn words(&self, i: usize) {
        let (x, now) = (&self.lib.games[i], data::now());
        let when = x.when(now, data::day);
        self.row(i, |s| for (k, v) in [("name", x.name.clone()), ("line", x.line(now, data::day)), ("hours", if x.seconds == 0 { "New".into() } else { format!("{} played", library::hours(x.seconds)) }), ("when", when)] { s.set_field(k.into(), Value::String(v.into())) });
    }
    /// Every single time played, if Playnite's GameActivity wrote them down. Only read, like everything of Playnite's.
    pub fn copy_plays(&mut self) -> bool {
        let old = playnite::plays();
        let mut any = false;
        for i in 0..self.lib.games.len() {
            let g = &mut self.lib.games[i];
            let name = g.name.clone();
            for (_, p) in old.iter().filter(|o| same_name(&o.0, &name)) { any |= g.add_plays(p) }
            g.seconds = g.seconds.max(g.plays.iter().map(|p| p.1).sum());
            g.played = g.played.max(g.plays.last().map_or(0, |p| p.0 + p.1 as i64));
            self.words(i);
        }
        any
    }
    /// Takes over hours and last played from Playnite, never making either less.
    pub fn copy_playnite(&mut self) {
        let old = match playnite::games() { Ok(o) => o, Err(e) => return self.say(&format!("Hours from Playnite: {e}")) };
        let mut n = 0;
        self.copy_plays();
        for i in 0..self.lib.games.len() {
            let g = &mut self.lib.games[i];
            // the same game can be there twice, from two sources
            let (seconds, played) = old.iter().filter(|o| o.steam.is_some() && o.steam == g.steam || same_name(&o.name, &g.name)).fold((0, 0), |a, o| (a.0.max(o.seconds), a.1.max(o.played)));
            if seconds > g.seconds || played > g.played { n += 1; g.seconds = g.seconds.max(seconds); g.played = g.played.max(played); self.words(i) }
        }
        self.relist();
        self.dress_stats();
        self.save();
        self.say(&match n { 0 => "Nothing new in Playnite".into(), 1 => "Copied the hours of 1 game".into(), _ => format!("Copied the hours of {n} games") });
    }
}
/// Later, on the window's own thread.
pub fn after(ms: u64, f: impl FnOnce(&mut App) + 'static) {
    slint::Timer::single_shot(std::time::Duration::from_millis(ms), move || { app(|a| { f(a); a.inst.window().request_redraw() }); });
}
