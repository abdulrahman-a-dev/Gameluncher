//! Game music: what is heard while a game is open, and the Music tab of the Edit pop-up.
use super::{edit::later, *};
use crate::{music::{self, Ask, Song}, net, progress::Job, trailer};
use std::sync::{Arc, atomic::{AtomicBool, AtomicU32, Ordering::Relaxed}, mpsc::Sender};

#[derive(Default)]
pub struct Tunes {
    out: Option<Sender<Ask>>, pub now: Option<(String, f64)>, pub due: f64,
    songs: Vec<Song>, rows: Rc<VecModel<Value>>, round: u32, words: String, note: String, button: &'static str,
    /// The song that is tried, and its file once it is here.
    listen: Option<(usize, Option<String>)>, saving: Option<String>,
    /// Where in the tried song it is, and how long that is, in seconds. Paused.
    at: (f64, f64), paused: bool,
    /// "Download all": how many are done, of how many, and the switch that ends it.
    pub all: Option<(usize, usize, Arc<AtomicBool>)>,
}
/// Changes whenever another song is wanted, or none: a wait for the one before then ends.
static WANTED: AtomicU32 = AtomicU32::new(0);
/// What to say and what to offer when YouTube did not give it. Asks GitHub, so not on the screen's thread.
fn failed(e: &str) -> (String, &'static str) {
    if e == music::BUSY { ("YouTube is still asking us to wait. Try again in a few minutes.".into(), "") }
    else if music::newer() { (format!("{e}. There is a newer yt-dlp, which may help."), "Get the newest yt-dlp") }
    else { (format!("{e}. Try another song, or try again later."), "") }
}
const WAITING: &str = "YouTube is asking us to wait. Trying again in 45 seconds.";
const ASK: &str = "Music comes from YouTube, fetched by yt-dlp, a free separate program (about 18 MB, from github.com/yt-dlp). YouTube does not allow saving its videos, so this is up to you.";

impl App {
    /// Plays what belongs to this moment, or nothing.
    pub fn tune(&mut self) {
        self.tunes.due = 0.;
        let away = self.launching || self.away || self.behind() || self.inst.window().is_minimized();
        let loud = self.trailer == 3 && self.clip.is_none() && !self.muted;
        let want = match &self.tunes.listen {
            _ if away => None,
            Some((_, file)) => file.clone().map(|f| (f, 0.7)),
            None if (self.open || self.full && self.s.hover_music) && self.keep && self.s.music_in(self.full) && !loud => self.lib.games.get(self.sel).filter(|g| !g.no_music && g.music.is_some()).and_then(|_| music::kept(self.files(self.sel).dir())).map(|p| (p.display().to_string(), self.s.music_volume)),
            None => None,
        };
        if want == self.tunes.now { return }
        if want.is_some() && self.tunes.out.is_none() { self.tunes.out = Some(music::player(|| later(|a| a.music_failed()), |t, long| later(move |a| a.song_at(t, long)))) }
        if let Some(o) = &self.tunes.out { let _ = o.send(match &want { Some((w, v)) => Ask::Play(w.clone(), *v), None => Ask::Stop }); }
        self.tunes.now = want;
    }
    fn music_failed(&mut self) { if self.tunes.listen.is_some() { self.hush(); self.song_note("This one cannot be played here. Downloading it may still work.", "") } }
    fn song_at(&mut self, t: f64, long: f64) {
        if !matches!(self.tunes.listen, Some((_, Some(_)))) { return }
        self.tunes.at = (t, long);
        self.dress_time();
    }
    fn dress_time(&self) {
        let ((t, long), clock) = (self.tunes.at, |s: f64| format!("{}:{:02}", s as u64 / 60, s as u64 % 60));
        self.set("song-part", num(if long > 0. { (t / long) as f32 } else { 0. }));
        self.set("song-clock", Value::String(if long > 0. { format!("{} / {}", clock(t), clock(long)) } else { String::new() }.into()));
        self.set("song-paused", Value::Bool(self.tunes.paused));
    }
    /// To this part of the tried song, 0 to 1; or some seconds on or back.
    pub fn seek_song(&mut self, part: f64) {
        if !matches!(self.tunes.listen, Some((_, Some(_)))) { return }
        if let Some(o) = &self.tunes.out { let _ = o.send(Ask::Seek(part)); }
    }
    pub fn skip_song(&mut self, seconds: f64) { let (t, long) = self.tunes.at; if long > 0. { self.seek_song((t + seconds) / long) } }
    pub fn pause_song(&mut self) {
        if !matches!(self.tunes.listen, Some((_, Some(_)))) { return }
        self.tunes.paused = !self.tunes.paused;
        if let Some(o) = &self.tunes.out { let _ = o.send(Ask::Pause(self.tunes.paused)); }
        self.dress_time();
    }
    /// Ends the listening in the pop-up; the trailer goes on.
    pub fn hush(&mut self) {
        WANTED.fetch_add(1, Relaxed);
        (self.tunes.at, self.tunes.paused) = ((0., 0.), false);
        self.dress_time();
        if let Some((i, _)) = self.tunes.listen.take() { self.song_row(i); self.tune(); if self.trailer == 3 && let Some(p) = &self.player { p.send(Cmd::Play) } }
    }

    // ---- the Music tab
    pub fn songs_tab(&mut self) {
        let Some(i) = self.at(self.edit.id) else { return };
        let words = format!("{} main theme", self.lib.games[i].name);
        self.find_songs(&words);
    }
    pub fn find_songs(&mut self, words: &str) {
        self.hush();
        self.tunes.round += 1;
        self.tunes.words = words.trim().into();
        self.tunes.songs.clear();
        self.tunes.rows.set_vec(vec![]);
        self.dress_songs();
        if !self.keep { return self.song_note("Nothing is searched in this test.", "") }
        if !music::tool().exists() { return self.song_note(ASK, "Download yt-dlp") }
        if self.tunes.words.is_empty() { return self.song_note("What should I look for?", "") }
        self.song_note("Searching YouTube", "");
        let (round, words) = (self.tunes.round, self.tunes.words.clone());
        let mine = WANTED.load(Relaxed);
        std::thread::spawn(move || {
            let r = music::patiently(|| music::search(&words), || WANTED.load(Relaxed) == mine, || later(move |a| if a.tunes.round == round { a.song_note(WAITING, "") })).map_err(|e| failed(&e));
            later(move |a| if a.tunes.round == round { a.found_songs(r) })
        });
    }
    fn found_songs(&mut self, r: Result<Vec<Song>, (String, &'static str)>) {
        match r {
            Err((note, button)) => self.song_note(&note, button),
            Ok(s) if s.is_empty() => self.song_note("Nothing found. Try other words.", ""),
            Ok(s) => {
                self.tunes.songs = s;
                let rows: Vec<Value> = (0..self.tunes.songs.len()).map(|i| self.song(i)).collect();
                self.tunes.rows.set_vec(rows);
                self.song_note("", "");
                let round = self.tunes.round;
                let job = Arc::new(Job::steps("Pictures of the songs", self.tunes.songs.len(), "pictures"));
                for (i, s) in self.tunes.songs.iter().enumerate() {
                    let job = job.clone();
                    let (d, q, url) = (self.g.device.clone(), self.g.queue.clone(), format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", s.id));
                    let _ = self.net.send(Box::new(move || {
                        if let Some(p) = net::get(&url, "").ok().and_then(|b| gfx::decode(&b)) {
                        let t = gfx::upload(&d, &q, gfx::fill(&p, 224, 126));
                        later(move |a| if a.tunes.round == round && let Some(Value::Struct(mut s)) = a.tunes.rows.row_data(i) { s.set_field("picture".into(), img(&t)); a.tunes.rows.set_row_data(i, Value::Struct(s)) });
                    } job.step() }));
                }
            }
        }
    }
    fn song(&self, i: usize) -> Value {
        let s = &self.tunes.songs[i];
        let chosen = self.at(self.edit.id).and_then(|g| self.lib.games[g].music.as_ref()).is_some_and(|m| m.0 == s.id);
        let listen = match &self.tunes.listen { Some((n, None)) if *n == i => "Loading", Some((n, _)) if *n == i => "Stop", _ => "Listen" };
        let get = if self.tunes.saving.as_ref() == Some(&s.id) { "Downloading" } else if chosen { "Chosen ✓" } else { "Download" };
        let line = [&s.by, &s.length, &s.views].into_iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" · ");
        Value::Struct(Struct::from_iter([("picture".into(), Value::Image(Default::default()))].into_iter().chain([("title", s.title.as_str()), ("line", &line), ("listen", listen), ("get", get)].map(|(k, v)| (k.into(), Value::String(v.into()))))))
    }
    fn song_row(&self, i: usize) {
        if i < self.tunes.songs.len() && let Some(Value::Struct(old)) = self.tunes.rows.row_data(i) { self.tunes.rows.set_row_data(i, edit::keep_image(self.song(i), &old)) }
    }
    fn song_note(&mut self, note: &str, button: &'static str) { (self.tunes.note, self.tunes.button) = (note.into(), button); self.dress_songs() }
    pub fn dress_songs(&self) {
        let now = self.at(self.edit.id).and_then(|i| self.lib.games[i].music.as_ref()).map(|m| m.1.as_str());
        self.set("songs", Value::Model(ModelRc::from(self.tunes.rows.clone())));
        self.set("song-now", Value::String(now.unwrap_or("").into()));
        for (k, v) in [("song-words", self.tunes.words.as_str()), ("song-note", &self.tunes.note), ("song-button", self.tunes.button)] { self.set(k, Value::String(v.into())) }
    }

    pub fn listen(&mut self, i: usize) {
        let on = self.tunes.listen.as_ref().map(|l| l.0);
        self.hush();
        if on == Some(i) { return }
        let Some(id) = self.tunes.songs.get(i).map(|s| s.id.clone()) else { return };
        if let Some(p) = &self.player { p.send(Cmd::Pause) }
        self.tunes.listen = Some((i, None));
        self.tune();
        self.song_row(i);
        self.song_note("", "");
        let (round, mine) = (self.tunes.round, WANTED.load(Relaxed));
        std::thread::spawn(move || {
            let wanted = move || WANTED.load(Relaxed) == mine;
            let r = music::patiently(|| music::fetch(&id, &Job::new("Getting the song")), wanted, || later(move |a| if WANTED.load(Relaxed) == mine { a.song_note(WAITING, "") })).map_err(|e| if wanted() { failed(&e) } else { (e, "") });
            later(move |a| {
                if a.tunes.round != round || !wanted() || a.tunes.listen != Some((i, None)) { return }
                match r {
                    Ok(file) => { a.song_note("", ""); a.tunes.listen = Some((i, Some(file.display().to_string()))); a.tune(); a.song_row(i) }
                    Err((note, button)) => { a.hush(); a.song_note(&note, button) }
                }
            })
        });
    }
    pub fn choose_song(&mut self, i: usize) {
        let (Some(s), Some(g)) = (self.tunes.songs.get(i).cloned(), self.at(self.edit.id)) else { return };
        if self.tunes.saving.is_some() { return }
        self.tunes.saving = Some(s.id.clone());
        self.song_row(i);
        let (game, dir) = (self.edit.id, self.files(g).dir().to_path_buf());
        // the old file cannot be replaced while it plays
        if self.tunes.now.as_ref().is_some_and(|n| Path::new(&n.0).starts_with(&dir)) { self.lib.games[g].music = None; self.tune() }
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(700));
            let r = music::patiently(|| music::download(&s.id, &dir, &Job::new(&format!("Music: {}", s.title))), || true, || later(|a| a.song_note(WAITING, ""))).map_err(|e| failed(&e));
            later(move |a| {
                a.tunes.saving = None;
                match r {
                    Ok(()) => { a.song_note("", ""); a.has_song(game, s) }
                    Err((note, button)) => a.song_note(&note, button),
                }
                for n in 0..a.tunes.songs.len() { a.song_row(n) }
                a.dress_songs();
            });
        });
    }
    fn has_song(&mut self, game: u32, s: Song) {
        let Some(g) = self.at(game) else { return };
        (self.lib.games[g].music, self.lib.games[g].no_music) = (Some((s.id, s.title)), false);
        self.save();
        self.tune();
    }
    pub fn forget_song(&mut self) {
        let Some(g) = self.at(self.edit.id) else { return };
        self.lib.games[g].music = None;
        self.tune();
        // it may still be fading out
        let dir = self.files(g).dir().to_path_buf();
        launch::after(1500, move |_| if let Some(p) = music::kept(&dir) { let _ = std::fs::remove_file(p); });
        for n in 0..self.tunes.songs.len() { self.song_row(n) }
        self.dress_songs();
        self.save();
    }
    /// Only ever after a click on the button that says so.
    pub fn get_tool(&mut self) {
        self.song_note("Downloading yt-dlp", "");
        std::thread::spawn(|| { let r = music::get_tool(); later(move |a| match r {
            Ok(()) => { let w = a.tunes.words.clone(); a.find_songs(&w) }
            Err(e) => a.song_note(&format!("yt-dlp could not be downloaded: {e}"), "Try again"),
        }) });
    }

    // ---- trailers and music for every game
    pub fn download_all(&mut self) {
        if let Some((_, _, stop)) = self.tunes.all.take() { stop.store(true, Relaxed); return self.dress_settings() }
        let with_music = music::tool().exists();
        let list: Vec<_> = (0..self.lib.games.len()).filter(|&i| !self.lib.games[i].hidden).map(|i| (self.lib.games[i].clone(), self.files(i))).filter(|(g, f)| g.steam.is_some() && !g.no_trailer && !trailer::kept(f.dir()) || with_music && g.music.is_none() && !g.no_music).collect();
        if list.is_empty() { return self.say("Everything is on your PC already") }
        let stop = Arc::new(AtomicBool::new(false));
        self.tunes.all = Some((0, list.len(), stop.clone()));
        self.dress_settings();
        std::thread::spawn(move || {
            let mut failed = 0;
            let all = Job::steps("Trailers and music", list.len(), "games");
            for (n, (g, f)) in list.into_iter().enumerate() {
                crate::play::rest();
                if stop.load(Relaxed) { return }
                let one = Job::new(&g.name);
                if let Some(id) = g.steam && !g.no_trailer && !trailer::kept(f.dir()) {
                    one.of("Trailer", "looking on Steam");
                    match trailer::find(&f.made(&format!("trailer-{id}.txt")), id).map_err(|e| e.to_string()).and_then(|u| u.map_or(Ok(()), |u| { one.of("Trailer", "starting the download"); trailer::keep(&u, f.dir(), &one) })) { Ok(()) => {} Err(e) => { failed += 1; data::log(&format!("trailer of {}: {e}", g.name)) } }
                }
                if stop.load(Relaxed) { return }
                if with_music && g.music.is_none() && !g.no_music {
                    let going = || !stop.load(Relaxed);
                    let waiting = || one.of("Music", "YouTube asks us to wait 45 seconds");
                    one.of("Music", "searching YouTube");
                    match music::patiently(|| music::search(&format!("{} main theme", g.name)), going, waiting) {
                        Ok(l) => if let Some(s) = music::sure(&g.name, &l).cloned() { if music::patiently(|| { one.of("Music", "asking YouTube for the song"); music::download(&s.id, f.dir(), &one) }, going, waiting).is_ok() { later(move |a| a.has_song(g.id, s)) } else { failed += 1 } },
                        Err(_) => failed += 1,
                    }
                }
                drop(one);
                all.step();
                let stop = stop.clone();
                later(move |a| if !stop.load(Relaxed) {
                    if let Some(x) = &mut a.tunes.all { x.0 = n + 1; if x.0 == x.1 { a.tunes.all = None; a.say(&if failed == 0 { "Everything is on your PC now".into() } else { format!("Done. {failed} could not be downloaded, try again later") }) } }
                    a.dress_settings();
                });
            }
        });
    }
}
use std::path::Path;
