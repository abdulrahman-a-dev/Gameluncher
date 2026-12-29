//! The Game tab of the Edit pop-up: everything about one game that is not a picture or a song.
use super::{settings::{Line, button, choice, switch, text}, *};
use crate::shell;

/// "31", "31.5" or "31,5" hours, in seconds.
fn hours(t: &str) -> Option<u64> { t.trim().replace(',', ".").parse::<f64>().ok().filter(|h| (0. ..1e6).contains(h)).map(|h| (h * 3600.).round() as u64) }

impl App {
    /// The game that is edited.
    fn game(&mut self) -> Option<(usize, &mut library::Game)> { let i = self.at(self.edit.id)?; Some((i, &mut self.lib.games[i])) }
    pub fn game_lines(&self) -> Vec<Line> {
        let Some(g) = self.at(self.edit.id).map(|i| &self.lib.games[i]) else { return vec![] };
        let show = |p: &std::path::Path| p.display().to_string();
        let mut v = vec![text("Name", "", &g.name, |a, t| a.rename(t))];
        match &g.exe {
            None => v.push(button("Started by", "Steam", "Use a file instead", |a| a.choose_path(false, |a, p| a.new_exe(p)))),
            Some(e) => {
                v.push(button("Started by", &show(e), "Choose another file", |a| a.choose_path(false, |a, p| a.new_exe(p))));
                v.push(text("Launch options", "Words the game gets when it starts, like -windowed", &g.args, |a, t| if let Some((_, g)) = a.game() { g.args = t.trim().into() }));
                let own = g.start_in.is_some();
                v.push(choice("Runs in the folder", &g.start_in.as_deref().or(e.parent()).map_or(String::new(), show), if own { vec!["Choose", "Its own folder"] } else { vec!["Choose"] }, -1, |a, k| if k == 1 { if let Some((_, g)) = a.game() { g.start_in = None } } else { a.choose_path(true, |a, p| { if let Some((_, g)) = a.game() { g.start_in = Some(p) } a.save(); a.dress_settings() }) }));
                v.push(switch("Run as administrator", "Windows then asks every time", g.admin, |a, on| if let Some((_, g)) = a.game() { g.admin = on }));
            }
        }
        v.push(text("Hours played", "", &format!("{:.1}", g.seconds as f64 / 3600.).trim_end_matches(".0").to_string(), |a, t| match (hours(&t), a.game()) {
            (Some(s), Some((i, g))) => { g.seconds = s; a.words(i); a.relist(); a.dress_stats() }
            (None, _) => a.say("Hours are a number, like 31 or 2.5"), _ => {}
        }));
        let (all, mine) = (self.lib.collections(), g.collections.clone());
        if !all.is_empty() {
            v.push(choice("Collections", "", all.iter().map(|c| if mine.contains(c) { format!("✓ {c}") } else { c.clone() }).collect::<Vec<_>>(), -1, move |a, k| a.collect_into(&all[k])).wide());
        }
        v.push(text("New collection", "Collections can be chosen in the bar", "", |a, t| if !t.trim().is_empty() { a.collect_into(t.trim()) }));
        v.push(switch("Trailer", "", !g.no_trailer, |a, on| { if let Some((_, g)) = a.game() { g.no_trailer = !on } a.page_game() }));
        v.push(switch("Music", "", !g.no_music, |a, on| if let Some((_, g)) = a.game() { g.no_music = !on }));
        v.extend(self.save_lines());
        if !g.dir.as_os_str().is_empty() { v.push(button("Its folder", &show(&g.dir), "Open", |a| if let Some((_, g)) = a.game() { shell::open(&g.dir) })) }
        v.push(button("Take it out of the library", "Deletes its hours, pictures and music here. The game itself stays on your PC.", "Remove", |a| { let id = a.edit.id; a.close_popup(); a.take_out(id, true) }).risky(0));
        v.push(button("Delete the game", "Removes its files from this PC. You are asked first, also about its saves.", "Delete", |a| { let id = a.edit.id; a.ask_about(id, false) }));
        v
    }
    fn rename(&mut self, t: String) {
        let t = t.trim().to_string();
        let Some((i, g)) = self.game() else { return };
        if t.is_empty() || t == g.name { return }
        g.name = t;
        // another name may be one that Steam knows
        if g.steam.is_none() { g.looked_up = false }
        self.set("edit-title", Value::String(format!("Edit {}", self.lib.games[i].name).into()));
        self.words(i);
        self.relist();
        self.fetch_missing();
    }
    fn new_exe(&mut self, p: PathBuf) {
        let Some((i, g)) = self.game() else { return };
        // hours count while something from the game's folder runs
        if !p.starts_with(&g.dir) || g.dir.as_os_str().is_empty() { g.dir = p.parent().unwrap_or(&p).into() }
        (g.exe, g.start_in) = (Some(p), None);
        self.words(i);
        self.save();
        self.dress_settings();
    }
    /// Puts the game into a collection, or takes it out.
    fn collect_into(&mut self, c: &str) {
        let Some((_, g)) = self.game() else { return };
        if g.collections.iter().any(|x| x == c) { g.collections.retain(|x| x != c) } else { g.collections.push(c.into()) }
        self.dress_collections();
        self.relist();
    }
    /// 0: all games.
    pub fn within(&mut self, n: usize) {
        self.within = n.checked_sub(1).and_then(|n| self.lib.collections().get(n).cloned()).unwrap_or_default();
        self.dress_collections();
        self.relist();
    }
    pub fn dress_collections(&mut self) {
        let all = self.lib.collections();
        let at = all.iter().position(|c| *c == self.within).map_or(0, |n| n + 1);
        if at == 0 { self.within.clear() }
        self.set("collection", num(at as f32));
        self.set("collections", add::texts(if all.is_empty() { vec![] } else { [vec!["All games".to_string()], all].concat() }));
    }
    /// `stays`: its folder is left on the PC, so a later scan must not offer it again.
    pub fn take_out(&mut self, id: u32, stays: bool) {
        let Some(i) = self.at(id) else { return };
        let dir = self.files(i).dir().to_path_buf();
        self.open_game(false);
        self.tune();
        let g = self.lib.games.remove(i);
        // or it would be offered as new at the next start
        if stays && !g.dir.as_os_str().is_empty() && !self.lib.ignored.contains(&g.dir) { self.lib.ignored.push(g.dir) }
        self.games.remove(i);
        self.rows.remove(i);
        self.slices.remove(i);
        // these know games by their place in the list
        (self.backs, self.back_order, self.asked, self.wait_hover) = (Default::default(), vec![], vec![], None);
        self.sel = 0;
        self.relist();
        if let Some(f) = (0..self.games.len()).filter(|&i| self.games[i].shown).min_by_key(|&i| self.games[i].slot) { self.sel = f }
        let theme = self.theme.clone();
        if let Err(e) = self.look(&theme, self.full) { data::log(&format!("theme {theme}: {e}")) }
        self.dress_collections();
        self.save();
        if stays { self.say(&format!("{} is out of your library", g.name)) }
        // its music may still be fading out
        if self.keep { launch::after(1500, move |_| { let _ = std::fs::remove_dir_all(dir); }) }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn hours_are_numbers() {
        assert_eq!(["31", " 2,5 ", "0.1", "", "many", "-1", "NaN", "1e9"].map(super::hours), [Some(111600), Some(9000), Some(360), None, None, None, None, None]);
    }
}
