//! Settings > Storage: what takes room, and the two questions asked before a game is moved or deleted.
use super::{edit::later, launch::after, settings::{Line, button, choice, mb}, *};
use crate::{backup, manage, music, play, progress::Job, shell, tools::LUDUSAVI};

#[derive(Default)]
pub struct Storage {
    /// Of each game: its own files, its trailer, its music. None while they are counted.
    sizes: Option<HashMap<u32, [u64; 3]>>,
    /// The game that is asked about: true to move it, false to delete it.
    asked: (u32, bool),
    /// Its saves, once they are found.
    saves: Option<Result<backup::Found, String>>,
    /// The game that is moved or deleted right now.
    pub busy: Option<u32>,
}

impl App {
    pub fn count_sizes(&mut self) {
        self.storage.sizes = None;
        let all: Vec<(u32, PathBuf, PathBuf)> = (0..self.lib.games.len()).map(|i| {
            let g = &self.lib.games[i];
            // only a folder that is the game's alone is counted as its size
            let own = if manage::from_steam(g) { g.dir.clone() } else { manage::unit(&self.lib.folders, g).ok().filter(|u| manage::others(&self.lib.games, g.id, u).is_empty()).unwrap_or_else(|| g.dir.clone()) };
            let own = if self.lib.folders.contains(&own) { PathBuf::new() } else { own };
            (g.id, own, self.files(i).dir().to_path_buf())
        }).collect();
        std::thread::spawn(move || {
            let sizes = all.into_iter().map(|(id, own, ours)| (id, [if own.as_os_str().is_empty() { 0 } else { manage::size(&own) }, manage::size(&ours.join("trailer")), music::kept(&ours).and_then(|p| p.metadata().ok()).map_or(0, |m| m.len())])).collect();
            later(move |a| { a.storage.sizes = Some(sizes); a.dress_settings() });
        });
    }

    pub fn storage_lines(&self) -> Vec<Line> {
        let Some(sizes) = &self.storage.sizes else { return vec![button("Counting", "Looking at how much room everything takes", "Count again", App::count_sizes)] };
        let sum = |k: usize| sizes.values().map(|s| s[k]).sum::<u64>();
        let room = self.lib.folders.iter().filter_map(|f| Some(format!("{}: {} free", f.display(), mb(manage::free(f)?)))).collect::<Vec<_>>().join("\n");
        let mut v = vec![
            button("All trailers", &format!("{}. A game's trailer stays off until you turn it on again in Edit > Game.", mb(sum(1))), "Delete all", |a| a.drop_media(None, 1)).risky(0),
            button("All music", &format!("{}.", mb(sum(2))), "Delete all", |a| a.drop_media(None, 2)).risky(0),
            button("Game folders", &room, "Count again", App::count_sizes),
        ];
        let mut games: Vec<&library::Game> = self.lib.games.iter().collect();
        games.sort_by_key(|g| (std::cmp::Reverse(sizes.get(&g.id).map_or(0, |s| s.iter().sum::<u64>())), g.name.to_lowercase()));
        for g in games {
            let s = sizes.get(&g.id).copied().unwrap_or_default();
            let mut note = vec![if g.missing() { "Its files are not there".into() } else if s[0] > 0 { format!("{} in {}", mb(s[0]), g.dir.display()) } else { g.dir.display().to_string() }];
            if s[1] > 0 { note.push(format!("trailer {}", mb(s[1]))) }
            if s[2] > 0 { note.push(format!("music {}", mb(s[2]))) }
            let mut words = vec![];
            if g.missing() { words.push("Take out of library") } else {
                if manage::unit(&self.lib.folders, g).is_ok() { words.push("Move") }
                words.push("Delete game");
            }
            if s[1] > 0 { words.push("Delete trailer") }
            if s[2] > 0 { words.push("Delete music") }
            let id = g.id;
            v.push(choice(&g.name, &note.join("  ·  "), words.clone(), -1, move |a, k| match words[k] {
                "Move" => a.ask_about(id, true),
                "Delete game" => a.ask_about(id, false),
                "Delete trailer" => a.drop_media(Some(id), 1),
                "Delete music" => a.drop_media(Some(id), 2),
                _ => { a.take_out(id, true); a.count_sizes() }
            }).wide());
        }
        v
    }

    /// Trailers (1) or music (2), of one game or of all. They are not fetched again by themselves.
    fn drop_media(&mut self, only: Option<u32>, kind: usize) {
        let mut gone = vec![];
        for i in 0..self.lib.games.len() {
            if only.is_some_and(|id| id != self.lib.games[i].id) { continue }
            let dir = self.files(i).dir().to_path_buf();
            let there = if kind == 1 { dir.join("trailer").exists() } else { music::kept(&dir).is_some() };
            if !there { continue }
            let g = &mut self.lib.games[i];
            if kind == 1 { g.no_trailer = true } else { g.music = None }
            gone.push((g.id, dir));
        }
        if self.lib.games.get(self.sel).is_some_and(|g| gone.iter().any(|x| x.0 == g.id)) { self.stop_trailer() }
        self.tune();
        if let Some(s) = &mut self.storage.sizes { for x in &gone { if let Some(s) = s.get_mut(&x.0) { s[kind] = 0 } } }
        self.save();
        if !self.keep { return }
        // what plays now may still be fading out
        after(1500, move |_| for (_, dir) in gone {
            if kind == 1 { let _ = std::fs::remove_dir_all(dir.join("trailer")); } else if let Some(p) = music::kept(&dir) { let _ = std::fs::remove_file(p); }
        });
    }

    // ---- the questions
    /// Opens the question about moving (true) or deleting a game.
    pub fn ask_about(&mut self, id: u32, to_move: bool) {
        if self.storage.busy.is_some() { return self.say("Wait until the one before is done") }
        if self.at(id).is_none() { return }
        self.close_popup();
        self.storage.asked = (id, to_move);
        self.storage.saves = None;
        let (w, h) = self.size();
        self.open_popup("ask", [w / 2., h / 2.]);
        self.fresh_lines();
        if to_move || !self.keep || !LUDUSAVI.here() { return }
        self.save();
        std::thread::spawn(move || { let r = backup::found(id); later(move |a| if a.storage.asked == (id, false) { a.storage.saves = Some(r); if a.popup == "ask" { a.fresh_lines() } }) });
    }
    fn back_to_storage(&mut self) {
        let (w, h) = self.size();
        self.close_popup();
        self.open_popup("settings", [w / 2., h / 2.]);
        self.settings_named("Storage");
    }
    pub fn ask_lines(&self) -> Vec<Line> {
        let (id, to_move) = self.storage.asked;
        let Some(i) = self.at(id) else { return vec![] };
        let g = &self.lib.games[i];
        let name = g.name.clone();
        let size = self.storage.sizes.as_ref().and_then(|s| s.get(&id)).filter(|s| s[0] > 0).map_or(String::new(), |s| format!(" ({})", mb(s[0])));
        let unit = manage::unit(&self.lib.folders, g);
        if manage::from_steam(g) {
            let steam = g.steam;
            return vec![choice(&format!("Delete {name}?"), "Steam installed it, so Steam removes it and asks you once more. Its saves are Steam's to keep.", ["Open Steam's uninstall", "Cancel"], -1, move |a, k| match (k, steam) {
                (0, Some(n)) => { if let Err(e) = shell::start(&format!("steam://uninstall/{n}"), "") { a.say(&e) } a.close_popup() }
                (0, None) => a.say("I do not know its Steam number. Remove it in Steam"),
                _ => a.back_to_storage(),
            }).wide()];
        }
        let unit = match unit {
            Ok(u) => u,
            Err(why) => return vec![choice(&format!("{name}"), &format!("{why}."), ["Open its folder", "Take out of library", "Cancel"], -1, move |a, k| match k {
                0 => { if let Some(i) = a.at(id) { shell::open(&a.lib.games[i].dir) } }
                1 => { a.close_popup(); a.take_out(id, true) }
                _ => a.back_to_storage(),
            }).wide()],
        };
        let with: Vec<&str> = manage::others(&self.lib.games, id, &unit).iter().map(|o| o.name.as_str()).collect();
        if to_move {
            let to: Vec<PathBuf> = self.lib.folders.iter().filter(|f| !manage::inside(&unit, f) && !manage::inside(f, &unit)).cloned().collect();
            let mut words: Vec<String> = to.iter().map(|f| format!("{}{}", f.display(), manage::free(f).map_or(String::new(), |n| format!("  ({} free)", mb(n))))).collect();
            words.push("Cancel".into());
            let note = format!("{}{size} moves as it is.{} {}", unit.display(), if with.is_empty() { String::new() } else { format!(" {} is in the same folder and goes along.", with.join(" and ")) },
                if to.is_empty() { "Add another game folder in Settings > Library first." } else { "Where to?" });
            return vec![choice(&format!("Move {name}"), &note, words, -1, move |a, k| match to.get(k) { Some(f) => a.move_game(id, f.clone()), None => a.back_to_storage() }).wide()];
        }
        let found = match &self.storage.saves {
            _ if !LUDUSAVI.here() => Err("Saves can only be found once backups are turned on in Settings. Any saved inside its folder go with it.".to_string()),
            None => Err("Looking for its saves.".into()),
            Some(Err(e)) => Err(format!("{e}. Any saved inside its folder go with it.")),
            Some(Ok(f)) if f.files.is_empty() && f.keys.is_empty() => Err("It has no saves here that I know of.".into()),
            Some(Ok(f)) => Ok(format!("Its saves: {} files{}{}. Deleting them also removes its backups{}.", f.files.len(), f.files.first().and_then(|p| p.parent()).map_or(String::new(), |d| format!(", in {}", d.display())), if f.keys.is_empty() { "" } else { " and entries in the registry" }, if backup::signed_in() { ", also in Google Drive" } else { "" })),
        };
        let both = found.is_ok();
        let note = format!("{}{size} is deleted for good, not to the Recycle Bin.{} {}", unit.display(), if with.is_empty() { String::new() } else { format!(" {} stays.", with.join(" and ")) }, found.unwrap_or_else(|e| e));
        let mut words = vec!["Delete, keep my saves"];
        if both { words.push("Delete with all saves") }
        words.push("Cancel");
        let line = choice(&format!("Delete {name}?"), &note, words.clone(), -1, move |a, k| match words[k] {
            "Delete, keep my saves" => a.delete_game(id, false),
            "Delete with all saves" => a.delete_game(id, true),
            _ => a.back_to_storage(),
        }).wide();
        vec![if both { line.risky(1) } else { line }]
    }

    // ---- doing it
    /// The folder of a game that may be touched now, or why not.
    fn free_to_touch(&mut self, id: u32) -> Option<(usize, PathBuf)> {
        if !self.keep || self.storage.busy.is_some() { return None }
        let i = self.at(id)?;
        let unit = match manage::unit(&self.lib.folders, &self.lib.games[i]) { Ok(u) => u, Err(e) => { self.say(&e); return None } };
        let running = play::sessions().1;
        if running.contains(&id) || manage::others(&self.lib.games, id, &unit).iter().any(|o| running.contains(&o.id)) || play::busy(&unit) { self.say("Close the game first"); return None }
        Some((i, unit))
    }
    fn move_game(&mut self, id: u32, to: PathBuf) {
        let Some((i, unit)) = self.free_to_touch(id) else { return };
        let name = self.lib.games[i].name.clone();
        self.storage.busy = Some(id);
        self.close_popup();
        self.say(&format!("Moving {name}"));
        std::thread::spawn(move || {
            let r = manage::move_to(&unit, &to, &name);
            later(move |a| {
                a.storage.busy = None;
                match r {
                    Ok(new) => {
                        for g in &mut a.lib.games { manage::moved(g, &unit, &new) }
                        for d in &mut a.lib.ignored { if manage::inside(d, &unit) { *d = new.join(d.strip_prefix(&unit).unwrap_or(std::path::Path::new(""))) } }
                        a.storage.sizes = None;
                        a.save();
                        a.say(&format!("{name} is in {} now", to.display()));
                    }
                    Err(e) => { data::log(&format!("move {name}: {e}")); a.say(&format!("{name} was not moved: {e}")) }
                }
            });
        });
    }
    fn delete_game(&mut self, id: u32, saves_too: bool) {
        let Some((i, unit)) = self.free_to_touch(id) else { return };
        let g = self.lib.games[i].clone();
        let keep = match manage::keep(&self.lib.games, &g, &unit) { Ok(k) => k, Err(e) => return self.say(&e) };
        self.storage.busy = Some(id);
        self.save();
        self.close_popup();
        self.open_game(false);
        self.stop_trailer();
        self.tune();
        std::thread::spawn(move || {
            let name = g.name.clone();
            let r = (|| -> Result<Option<String>, String> {
                let _job = Job::new(&format!("Deleting {name}"));
                let found = if LUDUSAVI.here() { Some(backup::found(g.id)) } else { None };
                let found = found.and_then(Result::ok);
                // saves that stay are backed up first, and those inside the game's folder are left where they are
                let mut keep = keep;
                if !saves_too && let Some(f) = &found {
                    if !f.files.is_empty() { backup::run(Some(g.id), &Job::new("Backup")).map_err(|e| format!("Nothing was deleted, its saves could not be backed up: {e}"))?; }
                    keep.extend(f.files.iter().filter(|p| manage::inside(p, &unit)).cloned());
                }
                let alone = keep.iter().all(|k| k.is_file());
                if alone { manage::uninstaller(&unit, &g.dir); }
                if unit.exists() { manage::erase(&unit, &g.dir, &keep).map_err(|e| format!("Not everything could be deleted. Is something from it still open? ({e})"))?; }
                manage::shortcuts(if alone { &unit } else { &g.dir });
                let mut left = None;
                if saves_too && let Some(f) = &found { left = backup::forget(f).err() }
                Ok(left)
            })();
            later(move |a| {
                a.storage.busy = None;
                match r {
                    Ok(left) => {
                        a.take_out(g.id, false);
                        match left { Some(e) => { data::log(&format!("delete {name}: {e}")); a.say(&format!("{name} is deleted, but: {e}")) } None => a.say(&format!("{name} is deleted{}", if saves_too { ", with its saves" } else { "" })) }
                    }
                    Err(e) => { data::log(&format!("delete {name}: {e}")); a.say(&e) }
                }
            });
        });
    }
}
