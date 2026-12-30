//! The open game: its picture, trailer, description and buttons.
use super::*;
use crate::{about::{self, About}, net, trailer};

/// Which cut of a game's background: blurred for behind the grid, for a whole screen, for the top of the pop-up, for the side panel.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Cut { Soft, Full, Wide, Panel }

impl App {
    /// The picture on the page itself. Names has none: its page shows the library's background.
    pub fn page_cut(&self) -> Option<Cut> { match self.opens() { Opens::Side => Some(Cut::Panel), Opens::Pop => Some(Cut::Wide), Opens::In => Some(Cut::Full), Opens::Always => None } }
    /// Shows the selected game's picture on the page. `fade`: over the one before; a page that is just opening starts with it.
    pub fn page_picture(&mut self, fade: bool) {
        let Some(cut) = self.page_cut() else { return };
        let key = (self.sel, cut);
        if self.page_shown == Some(key) && fade { return }
        let t = self.backs.get(&key).cloned();
        if t.is_none() { self.fetch_back(key) }
        if fade { if t.is_none() { return } self.page_b = !self.page_b }
        self.page_shown = t.is_some().then_some(key);
        self.set(if self.page_b { "page-b" } else { "page-a" }, t.map_or(Value::Image(Default::default()), |t| img(&t)));
        self.set("page-b-on", Value::Bool(self.page_b));
    }

    /// The page picture of the selected game is decoded before the game is opened.
    pub fn ready_page(&mut self) { self.fit_panel(); if let Some(cut) = self.page_cut() { self.fetch_back((self.sel, cut)) } }

    pub fn open_game(&mut self, on: bool) {
        if on == self.open || on && self.games.get(self.sel).is_none_or(|g| !g.shown) { return }
        // a trailer that already plays behind the list goes on behind the page
        let going = (on && self.full && self.s.hover_trailer && self.s.trailers_in(true) && self.trailer == 3 && self.clip.is_none()).then_some(self.opened_at);
        self.open = on;
        self.set("glide", num(500.));
        self.glide_until = self.now() + 0.6 / self.pace() as f64;
        if on && self.opens() != Opens::Always { self.feel(1) }
        if on {
            if self.opens() == Opens::In && self.list() == List::Strips {
                let h = self.size().1 * self.inst.window().scale_factor();
                self.soft = Some(gfx::texture(&self.g.device, (h * 0.667) as u32, h as u32));
                // the first picture of the movement is drawn before `frame` knows about it
                if let (Some(soft), Some(tall)) = (&self.soft, &self.games[self.sel].tall) { self.g.draw(soft, tall, Effect { mode: 1., alpha: 1., ..Default::default() }) }
                self.set("soft-cover", img(self.soft.as_ref().unwrap()));
            }
            self.page_picture(false);
            self.page_game();
            if let Some(at) = going {
                (self.trailer, self.opened_at) = (3, at);
                self.set("video-on", Value::Bool(true));
                if let Some(p) = &self.player { p.send(Cmd::Play) }
            }
            self.to_page(true);
        } else {
            if let Some(p) = &self.player { p.send(Cmd::Stop) }
            // unused, the video player still holds 85 MB: it goes when no game was opened for a while
            let closed = self.now();
            self.closed_at = closed;
            slint::Timer::single_shot(std::time::Duration::from_secs(10), move || { app(|a| if !a.open && a.closed_at == closed { a.set("video", Value::Image(Default::default())); (a.player, a.pictures, a.player_asked) = (None, vec![], false) }); });
            if self.full && self.s.hover_trailer { self.closed_at = -1. }
            (self.trailer, self.clip) = (0, None);
            self.set("video-on", Value::Bool(false));
            self.set("clip-at", num(-1.));
            self.to_page(false);
            self.held.clear();
        }
        (self.page, self.page_moves) = (Camera::default(), false);
        self.set("page-scroll", num(0.));
        self.set("open", Value::Bool(on));
        if !on { self.tune(); self.tunes.due = self.now() + 0.4 }
        // a slice widens until it is the page, so the list has to go along
        if self.list() == List::Strips { self.following = Follow::Middle } else { self.follow(on) }
        self.inst.window().request_redraw();
    }
    /// Nothing that played before goes on.
    pub fn stop_trailer(&mut self) {
        (self.trailer, self.clip) = (0, None);
        if let Some(p) = &self.player { p.send(Cmd::Pause) }
        self.set("video-on", Value::Bool(false));
    }
    /// Full screen, a game that is only rested on: its music and trailer start over after a moment.
    pub fn rest(&mut self) {
        if self.open { return }
        self.stop_trailer();
        self.opened_at = self.now();
        self.tunes.due = self.now() + 0.6;
        if !self.full { self.tune() }
        self.inst.window().request_redraw();
    }
    /// The open page is about the selected game now: trailer and description start over, after a moment of rest.
    pub fn page_game(&mut self) {
        (self.opened_at, self.trailer, self.clip) = (self.now(), 0, None);
        self.tunes.due = self.now() + 0.4;
        self.set("clip-at", num(-1.));
        if let Some(p) = &self.player { p.send(Cmd::Pause) }
        self.set("video-on", Value::Bool(false));
        self.trailer_words();
        // moving fast: the text waits until the player has landed
        self.about_at = self.now() + if self.fast { 0.22 } else { 0. };
    }
    pub fn trailer_words(&mut self) {
        let Some(g) = self.lib.games.get(self.sel) else { return };
        self.set("trailer-word", Value::String(if g.no_trailer { "Trailer off" } else { "Trailer on" }.into()));
        let has = matches!(self.trailer_of(self.sel), Some(Some(_)));
        self.set("has-trailer", Value::Bool(has));
    }
    /// The address of a game's trailer. Some(None): it has none. None: Steam is being asked.
    fn trailer_of(&mut self, i: usize) -> Option<Option<String>> {
        let g = &self.lib.games[i];
        if g.no_trailer || !self.s.trailers_in(self.full) { return Some(None) }
        let (Some(id), game, files) = (g.steam, g.id, self.files(i)) else { return Some(None) };
        if self.keep && trailer::kept(files.dir()) { return Some(trailer::address(data::dir().join("art"), game)) }
        if let Some(t) = self.trailers.get(&id) { return Some(t.clone()) }
        if !self.keep { return Some(Some(root().join(format!("mockups/art/{id}_t.mp4"))).filter(|p| p.exists()).map(|p| p.display().to_string())) }
        if self.trailers_asked.insert(id) {
            let _ = self.net.send(Box::new(move || {
                let t = trailer::find(&files.made(&format!("trailer-{id}.txt")), id);
                edit::later(move |a| {
                    // out of reach: asked again the next time the launcher starts
                    a.trailers.insert(id, t.unwrap_or_else(|e| { data::log(&format!("trailer of {id}: {e}")); None }));
                    if a.lib.games.get(a.sel).is_some_and(|g| g.steam == Some(id)) { a.trailer_words() }
                });
            }));
        }
        None
    }
    /// It played from Steam and the player wants to keep them: saved for the next time.
    fn keep_trailer(&self) {
        let Some(g) = self.lib.games.get(self.sel) else { return };
        let (Some(Some(url)), dir, name) = (g.steam.and_then(|s| self.trailers.get(&s).cloned()), self.files(self.sel).dir().to_path_buf(), g.name.clone()) else { return };
        if self.keep && self.s.keep_trailers && !trailer::kept(&dir) { let _ = self.net.send(Box::new(move || if let Err(e) = trailer::keep(&url, &dir, &{ let job = crate::progress::Job::new(&name); job.of("Trailer", "starting the download"); job }) { data::log(&format!("trailer of {name} was not kept: {e}")) })); }
    }
    /// A minimized window is silent.
    /// Behind a running game: nothing plays, nothing moves, and work waits.
    pub fn behind(&self) -> bool { self.playing && !self.awake && !self.driven }
    pub fn asleep(&mut self) {
        crate::play::quiet(self.behind());
        if self.trailer == 3 && let Some(p) = &self.player { p.send(if self.behind() || self.away || self.inst.window().is_minimized() { Cmd::Pause } else { Cmd::Play }) }
        self.tune();
    }
    /// The player let go of the page's edge.
    pub fn keep_panel(&mut self) {
        let p = self.told("panel") as f64;
        if p > 0. { self.s.panels.insert(self.theme.clone(), p); } else { self.s.panels.remove(&self.theme); }
        self.save();
    }
    /// A page at the side can have any size, and it can grow: then its pictures are made again, sharp enough.
    fn fit_panel(&mut self) {
        let need = self.told("page-wide").max(self.told("page-art") * 16. / 9.) * self.inst.window().scale_factor();
        let px = [1280, 1920, 2560].into_iter().find(|&p| p as f32 >= need).unwrap_or(2560);
        if px <= self.panel_px { return }
        self.panel_px = px;
        self.asked.retain(|k| k.1 != Cut::Panel);
        // what is shown stays until the sharper one is there
        let shown = self.page_shown;
        self.backs.retain(|k, _| k.1 != Cut::Panel);
        self.back_order.retain(|k| k.1 != Cut::Panel);
        if let Some(k) = shown.filter(|k| k.1 == Cut::Panel) { self.fetch_back(k) }
    }
    /// What the open page says about itself.
    pub fn told(&self, what: &str) -> f32 { match self.inst.get_global_property("App", what) { Ok(Value::Number(n)) => n as f32, _ => 0. } }
    fn art_high(&self) -> f32 { let h = self.size().1; match self.opens() { Opens::Side | Opens::Pop => self.told("page-art"), _ => h } }

    // ---- the description
    fn show_about(&mut self) {
        let Some((id, steam)) = self.lib.games.get(self.sel).map(|g| (g.id, g.steam)) else { return };
        if self.about_id == Some(id) { return }
        self.about_id = Some(id);
        self.dress_stats();
        (self.page.target, self.page_moves) = (0., true);
        self.dress_about(&About::default());
        let _ = self.trailer_of(self.sel);
        let (file, name) = (self.files(self.sel).made(&format!("about-{}.json", steam.unwrap_or(0))), self.lib.games[self.sel].name.clone());
        let _ = self.net.send(Box::new(move || {
            let a = match steam { Some(s) => about::load(&file, s), None => None };
            edit::later(move |x| if x.about_id == Some(id) { let none = About { short: format!("Steam has no description of {name}."), ..Default::default() }; x.dress_about(a.as_ref().unwrap_or(&none)) });
        }));
    }
    /// Total, last time, how often, and when: at the top of the page's lower part.
    pub fn dress_stats(&self) {
        let Some(g) = self.lib.games.get(self.sel) else { return };
        let s = crate::stats::of(g, data::now(), data::day);
        let most = s.bars.iter().map(|b| b.1).max().unwrap_or(1).max(1) as f32;
        let text = |t: String| Value::String(t.into());
        let list = |v: Vec<Value>| Value::Model(ModelRc::new(VecModel::from(v)));
        self.set("facts", list(s.facts.into_iter().map(|(k, v)| Value::Struct(Struct::from_iter([("k".into(), text(k.into())), ("v".into(), text(v))]))).collect()));
        self.set("bars", list(s.bars.into_iter().map(|(k, n)| Value::Struct(Struct::from_iter([("part".into(), num(n as f32 / most)), ("text".into(), text(format!("{k}: {}", if n == 0 { "not played".into() } else { crate::stats::length(n) })))]))).collect()));
        self.set("bars-title", text(s.title));
    }
    pub fn dress_about(&mut self, a: &About) {
        for (n, v) in [("about-short", &a.short), ("about-by", &a.by), ("about-date", &a.date), ("about-type", &a.kinds)] { self.set(n, Value::String(v.as_str().into())) }
        // room between two pieces is the larger of what each asks for, like on a web page
        let (over, under) = (|k: &str| match k { "h" => 34., "p" => 10., "l" => 6., _ => 18. }, |k: &str| match k { "h" | "p" => 10., "l" => 6., _ => 18. });
        let mut last = 26f32;
        let v: Vec<Value> = a.parts.iter().map(|p| {
            let gap = last.max(over(&p.kind));
            last = under(&p.kind);
            Value::Struct(Struct::from_iter([("kind".into(), Value::String(p.kind.as_str().into())), ("text".into(), Value::String(if ["i", "v"].contains(&p.kind.as_str()) { "" } else { &p.text }.into())), ("picture".into(), Value::Image(Default::default())), ("wide".into(), num(p.wide)), ("high".into(), num(p.high)), ("gap".into(), num(gap))]))
        }).collect();
        self.clips = a.parts.iter().map(|p| (p.kind == "v").then(|| p.text.clone())).collect();
        self.about_pics = a.parts.iter().enumerate().filter_map(|(i, p)| match p.kind.as_str() { "i" => Some((i, p.text.clone())), "v" if !p.poster.is_empty() => Some((i, p.poster.clone())), _ => None }).collect();
        SEEN.take();
        (self.seen, self.clip) = (Default::default(), None);
        // laying out a whole description takes 70 ms, so `page_frame` adds it piece by piece
        self.about_rows = Default::default();
        self.set("about", Value::Model(ModelRc::from(self.about_rows.clone())));
        self.about_left = v.into();
        self.inst.window().request_redraw();
    }
    /// The description's pictures, once the player stays with this game.
    fn fetch_about_pics(&mut self) {
        let (Some(id), files) = (self.about_id, self.files(self.sel)) else { return };
        let most = (760. * self.inst.window().scale_factor()) as u32;
        let job = std::sync::Arc::new(crate::progress::Job::steps("Pictures of the description", self.about_pics.len(), "pictures"));
        for (i, url) in std::mem::take(&mut self.about_pics) {
            let job = job.clone();
            // kept under the last part of its address, which is different for every picture
            let name = url.split('?').next().unwrap_or("").rsplit('/').next().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.').collect::<String>();
            let (d, q, file) = (self.g.device.clone(), self.g.queue.clone(), files.made(&format!("about-{name}")));
            let _ = self.net.send(Box::new(move || {
                let b = std::fs::read(&file).ok().or_else(|| { let b = net::get(&url, "").ok()?; let _ = std::fs::create_dir_all(file.parent()?).and_then(|_| std::fs::write(&file, &b)); Some(b) });
                job.step();
                drop(job);
                let Some(p) = b.and_then(|b| gfx::decode(&b)) else { return };
                let (w, h) = p.dimensions();
                let t = gfx::upload(&d, &q, if w > most { gfx::fill(&p, most, (h * most / w).max(1)) } else { p });
                edit::later(move |a| if a.about_id == Some(id) && let Some(Value::Struct(mut s)) = a.about_rows.row_data(i) {
                    s.set_field("picture".into(), img(&t));
                    // the page rarely leaves the size out; then it is known only now
                    if App::field(&s, "wide") <= 0. || App::field(&s, "high") <= 0. { s.set_field("wide".into(), num(w as f32)); s.set_field("high".into(), num(h as f32)) }
                    a.about_rows.set_row_data(i, Value::Struct(s));
                });
            }));
        }
    }
    pub fn scroll_page(&mut self, by: f32) { self.page.target += by; self.page_moves = true; self.inst.window().request_redraw() }
    pub fn to_about(&mut self) {
        let h = self.size().1;
        self.page.target = if self.opens() == Opens::Pop { h * 0.6 + 116. } else { h };
        self.page_moves = true;
    }

    // ---- the buttons
    pub fn mute(&mut self) {
        self.muted = !self.muted;
        if !self.muted && self.s.trailer_volume <= 0. { self.s.trailer_volume = 0.5 }
        self.sound()
    }
    /// Zero mutes, and unmuting goes back to the last volume.
    pub fn set_volume(&mut self, v: f64) {
        self.muted = v <= 0.;
        if v > 0. { self.s.trailer_volume = v.min(1.) }
        self.sound()
    }
    pub fn sound(&mut self) {
        self.s.muted = self.muted;
        self.set("muted", Value::Bool(self.muted));
        self.set("volume", num(self.s.trailer_volume as f32));
        if let Some(p) = &self.player { p.send(Cmd::Sound(!self.muted && self.clip.is_none(), self.s.trailer_volume)) }
        self.tune();
    }
    pub fn favorite(&mut self) {
        let Some(g) = self.lib.games.get_mut(self.sel) else { return };
        g.favorite = !g.favorite;
        let on = g.favorite;
        self.row(self.sel, |s| s.set_field("favorite".into(), Value::Bool(on)));
        self.relist();
        self.save();
    }
    pub fn hide(&mut self) {
        let i = self.sel;
        let Some(g) = self.lib.games.get_mut(i) else { return };
        g.hidden = !g.hidden;
        let on = g.hidden;
        self.row(i, |s| s.set_field("hidden".into(), Value::Bool(on)));
        if self.opens() != Opens::Always { self.open_game(false) }
        self.relist();
        self.save();
    }
    pub fn trailer_on_off(&mut self) {
        let Some(g) = self.lib.games.get_mut(self.sel) else { return };
        g.no_trailer = !g.no_trailer;
        let at = self.about_at;
        self.page_game();
        self.about_at = at;
        self.save();
    }

    /// Once per picture on screen while a game is open. True while something still has to happen.
    pub fn page_frame(&mut self, now: f64, dt: f32) -> bool {
        let mut busy = false;
        if self.open && self.page_cut() == Some(Cut::Panel) { self.fit_panel() }
        if self.page_moves {
            let room = self.told("page-room");
            self.page.target = self.page.target.clamp(0., room);
            if self.calm { (self.page.pos, self.page.speed) = (self.page.target, 0.) }
            self.page_moves = self.page.step(dt, room, self.stiff());
            self.set("page-scroll", num(self.page.pos));
            busy = true;
        }
        if let Some(v) = self.about_left.pop_front() { self.about_rows.push(v); busy = true }
        // resting on a game: its description is ready before the game is opened
        if !self.open && !self.fast && now - self.picked_at > 0.6 { self.show_about() }
        if self.tunes.due > 0. { if now >= self.tunes.due { self.tune() } else { busy = true } }
        let resting = self.full && self.s.hover_trailer && self.opens() != Opens::Always && !self.popup_on && !self.launching && !self.away;
        if !self.open && !resting { return busy }
        if self.about_at > 0. { if now >= self.about_at { self.about_at = 0.; self.show_about() } else { busy = true } }
        for (i, on) in SEEN.take() { if on { self.seen.insert(i); } else { self.seen.remove(&i); } }
        if !self.about_pics.is_empty() { if self.launching {} else if now - self.opened_at > 1.2 && self.about_left.is_empty() { self.fetch_about_pics() } else { busy = true } }
        // one player for all: the trailer, or once that is scrolled away, the description's video in the middle of the window
        let past = self.page.pos > 0.6 * self.art_high();
        let clip = if !past { None } else if self.page_moves { self.clip } else {
            let v: Vec<usize> = self.seen.iter().copied().filter(|&i| self.clips.get(i).is_some_and(|c| c.is_some())).collect();
            v.get(v.len() / 2).copied()
        };
        if clip != self.clip && !self.launching {
            (self.clip, self.trailer, self.opened_at) = (clip, 0, now);
            self.set("video-on", Value::Bool(false));
            self.set("clip-at", num(-1.));
            if let Some(p) = &self.player { p.send(Cmd::Pause) }
        }
        // loading starts after 200 ms of rest, playing after 1 second. Starting the player itself takes 45 ms: not during the movement
        let t = now - self.opened_at;
        let mut idle = past && clip.is_none();
        if self.trailer == 0 && !idle && t > if self.player.is_some() { 0.2 } else { 0.8 } {
            let from = match clip { Some(i) => Some(self.clips[i].clone()), None => self.trailer_of(self.sel) };
            match from {
                None => idle = true,
                Some(None) => self.trailer = 9,
                Some(Some(url)) => {
                    self.make_player();
                    let sound = !self.muted && clip.is_none();
                    if let Some(p) = &mut self.player { self.trailer = 1; p.reset(); p.send(Cmd::Load(url)); p.send(Cmd::Sound(sound, self.s.trailer_volume)) }
                }
            }
        } else if self.trailer == 1 && (clip.is_some() || t > self.s.trailer_delay) { self.trailer = 2; if let Some(p) = &self.player { p.send(Cmd::Play) } }
        let g = self.g.clone();
        if self.trailer >= 1 && let Some(p) = &mut self.player {
            if let Some(e) = p.error() { data::log(&e); self.trailer = 9; if let Some(s) = &mut self.script { s.notes.push(e) } }
            if let Some(i) = p.newest(&g) {
                let v = Value::Image(self.pictures[i].clone());
                self.set("video", v);
                if self.trailer == 2 { self.trailer = 3; match clip { Some(i) => self.set("clip-at", num(i as f32)), None => { self.set("video-on", Value::Bool(true)); self.keep_trailer() } } self.tune(); if let Some(s) = &mut self.script { s.notes.push(format!("trailer: first picture {t:.2} s after opening")) } }
                if let Some(s) = &mut self.script { s.pictures += 1 }
            }
        }
        busy || t < 1.2 || self.trailer == 0 && !idle || self.trailer == 1
    }
    /// The video player takes a moment to start, so it is made on another thread.
    fn make_player(&mut self) {
        if self.player.is_some() || self.player_asked { return }
        self.player_asked = true;
        let g = self.g.parts();
        let _ = self.work.send(Box::new(move || {
            let p = Player::new(&g, || { let _ = slint::invoke_from_event_loop(|| { app(|a| a.inst.window().request_redraw()); }); });
            edit::later(move |a| match p {
                Ok(p) => { a.pictures = p.textures.iter().map(|t| Image::try_from(t.clone()).unwrap()).collect(); a.player = Some(p) }
                Err(e) => { data::log(&format!("no trailers: {e}")); a.trailer = 9 }
            });
        }));
    }
}
