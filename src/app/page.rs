//! The open game: its picture, trailer, description and buttons.
use super::*;
use crate::about::{self, About};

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
    pub fn ready_page(&mut self) { if let Some(cut) = self.page_cut() { self.fetch_back((self.sel, cut)) } }

    pub fn open_game(&mut self, on: bool) {
        if on == self.open || on && self.games.get(self.sel).is_none_or(|g| !g.shown) { return }
        self.open = on;
        self.set("glide", num(500.));
        self.glide_until = self.now() + 0.6;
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
            self.to_page(true);
        } else {
            if let Some(p) = &self.player { p.send(Cmd::Stop) }
            // unused, the video player still holds 85 MB: it goes when no game was opened for a while
            let closed = self.now();
            self.closed_at = closed;
            slint::Timer::single_shot(std::time::Duration::from_secs(10), move || { app(|a| if !a.open && a.closed_at == closed { a.set("video", Value::Image(Default::default())); (a.player, a.pictures, a.player_asked) = (None, vec![], false) }); });
            self.trailer = 0;
            self.set("video-on", Value::Bool(false));
            self.to_page(false);
            self.held.clear();
        }
        (self.page, self.page_moves) = (Camera::default(), false);
        self.set("page-scroll", num(0.));
        self.set("open", Value::Bool(on));
        self.following = true;
        self.inst.window().request_redraw();
    }
    /// The open page is about the selected game now: trailer and description start over, after a moment of rest.
    pub fn page_game(&mut self) {
        (self.opened_at, self.trailer) = (self.now(), 0);
        if let Some(p) = &self.player { p.send(Cmd::Pause) }
        self.set("video-on", Value::Bool(false));
        self.trailer_words();
        // moving fast: the text waits until the player has landed
        self.about_at = self.now() + if self.fast { 0.22 } else { 0. };
    }
    pub fn trailer_words(&self) {
        let Some(g) = self.lib.games.get(self.sel) else { return };
        self.set("trailer-word", Value::String(if g.no_trailer { "Trailer off" } else { "Trailer on" }.into()));
        self.set("has-trailer", Value::Bool(self.trailer_file(self.sel).is_some()));
    }
    fn trailer_file(&self, i: usize) -> Option<String> {
        let g = &self.lib.games[i];
        if g.no_trailer { return None }
        let id = g.steam?;
        self.trailers.get(&id).cloned().or_else(|| Some(root().join(format!("mockups/art/{id}_t.mp4"))).filter(|p| p.exists()).map(|p| p.display().to_string()))
    }

    // ---- the description
    fn show_about(&mut self) {
        let Some((id, steam)) = self.lib.games.get(self.sel).map(|g| (g.id, g.steam)) else { return };
        if self.about_id == Some(id) { return }
        self.about_id = Some(id);
        (self.page.target, self.page_moves) = (0., true);
        self.dress_about(&About::default());
        let (file, name) = (self.files(self.sel).made("about.json"), self.lib.games[self.sel].name.clone());
        let _ = self.net.send(Box::new(move || {
            let a = match steam { Some(s) => about::load(&file, s), None => None };
            edit::later(move |x| if x.about_id == Some(id) { let none = About { short: format!("Steam has no description of {name}."), ..Default::default() }; x.dress_about(a.as_ref().unwrap_or(&none)) });
        }));
    }
    pub fn dress_about(&mut self, a: &About) {
        for (n, v) in [("about-short", &a.short), ("about-by", &a.by), ("about-date", &a.date), ("about-type", &a.kinds)] { self.set(n, Value::String(v.as_str().into())) }
        // room between two pieces is the larger of what each asks for, like on a web page
        let (over, under) = (|k: &str| match k { "h" => 34., "p" => 10., "l" => 6., _ => 18. }, |k: &str| match k { "h" | "p" => 10., "l" => 6., _ => 18. });
        let mut last = 26f32;
        let v: Vec<Value> = a.parts.iter().filter(|(k, _)| ["h", "p", "l"].contains(&k.as_str())).map(|(k, t)| {
            let gap = last.max(over(k));
            last = under(k);
            Value::Struct(Struct::from_iter([("kind".into(), Value::String(k.as_str().into())), ("text".into(), Value::String(t.as_str().into())), ("picture".into(), Value::Image(Default::default())), ("wide".into(), num(0.)), ("high".into(), num(0.)), ("gap".into(), num(gap))]))
        }).collect();
        // laying out a whole description takes 70 ms, so `page_frame` adds it piece by piece
        self.about_rows = Default::default();
        self.set("about", Value::Model(ModelRc::from(self.about_rows.clone())));
        self.about_left = v.into();
        self.inst.window().request_redraw();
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
    fn sound(&mut self) {
        self.s.muted = self.muted;
        self.set("muted", Value::Bool(self.muted));
        self.set("volume", num(self.s.trailer_volume as f32));
        if let Some(p) = &self.player { p.send(Cmd::Sound(!self.muted, self.s.trailer_volume)) }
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
        if self.page_moves {
            let room = match self.inst.get_global_property("App", "page-room") { Ok(Value::Number(n)) => n as f32, _ => 0. };
            self.page.target = self.page.target.clamp(0., room);
            self.page_moves = self.page.step(dt, room);
            self.set("page-scroll", num(self.page.pos));
            busy = true;
        }
        if let Some(v) = self.about_left.pop_front() { self.about_rows.push(v); busy = true }
        // resting on a game: its description is ready before the game is opened
        if !self.open && !self.fast && now - self.picked_at > 0.6 { self.show_about() }
        if !self.open { return busy }
        if self.about_at > 0. { if now >= self.about_at { self.about_at = 0.; self.show_about() } else { busy = true } }
        // loading starts after 200 ms of rest, playing after 1 second. Starting the player itself takes 45 ms: not during the movement
        let t = now - self.opened_at;
        if self.trailer == 0 && t > if self.player.is_some() { 0.2 } else { 0.8 } {
            self.trailer = 1;
            match self.trailer_file(self.sel) {
                None => self.trailer = 9,
                Some(url) => {
                    self.make_player();
                    if let Some(p) = &mut self.player { p.reset(); p.send(Cmd::Load(url)); p.send(Cmd::Sound(!self.muted, self.s.trailer_volume)) } else { self.trailer = 0 }
                }
            }
        } else if self.trailer == 1 && t > 1. { self.trailer = 2; if let Some(p) = &self.player { p.send(Cmd::Play) } }
        let g = self.g.clone();
        if self.trailer >= 1 && let Some(p) = &mut self.player {
            if let Some(e) = p.error() { data::log(&e); if let Some(s) = &mut self.script { s.notes.push(e) } }
            if let Some(i) = p.newest(&g) {
                let v = Value::Image(self.pictures[i].clone());
                self.set("video", v);
                if self.trailer == 2 { self.trailer = 3; self.set("video-on", Value::Bool(true)); if let Some(s) = &mut self.script { s.notes.push(format!("trailer: first picture {t:.2} s after opening")) } }
                if let Some(s) = &mut self.script { s.pictures += 1 }
            }
        }
        busy || t < 1.2 || self.trailer == 0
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
