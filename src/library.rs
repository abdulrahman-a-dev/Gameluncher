//! The player's games: what is remembered about each, and which are shown in which order.
use crate::scan::{Found, norm};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::{Path, PathBuf}};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Game {
    /// Ours, never reused: pictures and music are filed under it.
    pub id: u32,
    pub name: String,
    pub dir: PathBuf,
    /// None: started through Steam.
    pub exe: Option<PathBuf>,
    pub steam: Option<u32>,
    pub args: String,
    /// Empty: the folder of the exe.
    pub start_in: Option<PathBuf>,
    pub admin: bool,
    pub seconds: u64,
    /// Seconds since 1970, 0 for never.
    pub played: i64,
    /// Every time it was played: when it began, and the seconds.
    pub plays: Vec<(i64, u64)>,
    pub added: i64,
    pub favorite: bool,
    pub hidden: bool,
    pub no_trailer: bool,
    pub no_music: bool,
    pub collections: Vec<String>,
    /// Where its saves are backed up.
    pub backup: Backup,
    /// The player chose that on this PC. Otherwise a game that another PC keeps in Google Drive is kept there from here too.
    pub chosen: bool,
    /// A folder the player pointed at, for saves that Ludusavi does not find by itself.
    pub save_dir: Option<PathBuf>,
    /// The song that was chosen for it: its id on YouTube, and its title.
    pub music: Option<(String, String)>,
    /// Pictures were looked for, and everything that exists was reached.
    pub looked_up: bool,
    /// Where each picture came from; empty for the player's own file.
    pub from: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Library { pub games: Vec<Game>, next: u32, pub folders: Vec<PathBuf>, pub ignored: Vec<PathBuf> }

/// Here: on this PC only. Online: also in Google Drive, where each backup replaces the one before. Until 2026-12-29 every game went online
/// by itself and was written down as "Drive": that now reads as Here, as the owner wanted.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
pub enum Backup { Online, #[default] #[serde(alias = "Drive")] Here, Never }
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
pub enum Sort { #[default] Played, Name, Playtime }
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Show { #[default] All, Favorites, Hidden }

impl Library {
    pub fn add(&mut self, f: &Found, exe: Option<PathBuf>, now: i64) -> u32 {
        self.next = self.next.max(self.games.iter().map(|g| g.id).max().unwrap_or(0)) + 1;
        self.games.push(Game { id: self.next, name: f.name.clone(), dir: f.dir.clone(), exe, steam: f.steam, args: f.args.clone(), added: now, ..Default::default() });
        self.next
    }
    /// What a scan found that is neither here already nor refused before.
    pub fn new_ones(&self, found: Vec<Found>) -> Vec<Found> {
        let same = |a: &Path, b: &Path| a.as_os_str().eq_ignore_ascii_case(b.as_os_str());
        found.into_iter().filter(|f| {
            !self.ignored.iter().any(|d| same(d, &f.dir)) && !self.games.iter().any(|g|
                g.exe.is_none() && f.exes.is_empty() && g.steam == f.steam
                || g.exe.as_ref().is_some_and(|x| f.exes.iter().any(|e| same(e, x))))
        }).collect()
    }
    /// The games to show, in order, as places in `games`.
    /// `within`: only this collection, or "" for all.
    pub fn list(&self, query: &str, show: Show, within: &str, sort: Sort) -> Vec<usize> {
        let q = norm(query);
        let mut l: Vec<usize> = (0..self.games.len()).filter(|&i| {
            let g = &self.games[i];
            let on = match show { Show::All => !g.hidden, Show::Favorites => g.favorite && !g.hidden, Show::Hidden => g.hidden };
            on && (within.is_empty() || g.collections.iter().any(|c| c == within)) && norm(&g.name).contains(&q)
        }).collect();
        l.sort_by_cached_key(|&i| {
            let g = &self.games[i];
            // games never played follow the played ones, the newest first
            (match sort { Sort::Played => (-g.played, -g.added), Sort::Name => (0, 0), Sort::Playtime => (-(g.seconds as i64), 0) }, g.name.to_lowercase())
        });
        l
    }
    /// Every collection that has a game in it.
    pub fn collections(&self) -> Vec<String> {
        let mut v: Vec<String> = self.games.iter().flat_map(|g| g.collections.clone()).collect();
        v.sort_by_key(|c| c.to_lowercase());
        v.dedup();
        v
    }
}
impl Game {
    /// Adds times played that are not known yet. Two that begin within two minutes are the same one, seen by two programs.
    pub fn add_plays(&mut self, new: &[(i64, u64)]) -> bool {
        let n = self.plays.len();
        for p in new { if p.1 > 0 && !self.plays.iter().any(|o| (o.0 - p.0).abs() < 120) { self.plays.push(*p) } }
        self.plays.sort();
        self.plays.len() > n
    }
    /// "Today, played 5 times"
    pub fn when(&self, now: i64, day: impl Fn(i64) -> i64) -> String {
        if self.played == 0 { return "Not played yet".into() }
        let w = when(day(now) - day(self.played));
        match self.plays.len() { 0 => w, 1 => format!("{w}, played once"), n => format!("{w}, played {n} times") }
    }
    pub fn missing(&self) -> bool { self.exe.as_ref().is_some_and(|e| !e.exists()) }
    /// "31 hours, today"
    pub fn line(&self, now: i64, day: impl Fn(i64) -> i64) -> String {
        if self.missing() { return "Can't find it".into() }
        if self.played == 0 && self.seconds == 0 { return "Not played yet".into() }
        if self.played == 0 { return hours(self.seconds) }
        format!("{}, {}", hours(self.seconds), when(day(now) - day(self.played)).to_lowercase())
    }
}
pub fn hours(s: u64) -> String {
    let some = |n: u64, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    if s < 3600 { some((s / 60).max(1), "minute") } else { some((s + 1800) / 3600, "hour") }
}
/// How long ago, from the number of midnights in between.
pub fn when(days: i64) -> String {
    let some = |n: i64, w: &str| if n == 1 { format!("Last {w}") } else { format!("{n} {w}s ago") };
    match days { ..=0 => "Today".into(), 1 => "Yesterday".into(), 2..=6 => format!("{days} days ago"), 7..=29 => some(days / 7, "week"), 30..=364 => some(days / 30, "month"), _ => some(days / 365, "year") }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DAY: i64 = 86400;
    fn found(name: &str, exe: &str) -> Found { Found { name: name.into(), dir: format!("D:\\{name}").into(), exes: vec![exe.into()], ready: true, steam: None, args: String::new() } }

    #[test]
    fn words_match_the_mockup() {
        let now = 1000 * DAY;
        // steam games have no exe that could be missing
        let g = |h: u64, d: i64| Game { seconds: h * 3600, played: now - d * DAY, ..Default::default() }.line(now, |t| t / DAY);
        assert_eq!([g(31, 0), g(118, 1), g(46, 2), g(27, 7), g(22, 14), g(38, 21), g(64, 30), g(5, 60), g(1, 400)],
            ["31 hours, today", "118 hours, yesterday", "46 hours, 2 days ago", "27 hours, last week", "22 hours, 2 weeks ago", "38 hours, 3 weeks ago", "64 hours, last month", "5 hours, 2 months ago", "1 hour, last year"]);
        assert_eq!(Game::default().line(now, |t| t / DAY), "Not played yet");
        assert_eq!((hours(20), hours(1500)), ("1 minute".into(), "25 minutes".into()));
    }
    #[test]
    fn list_filters_and_sorts() {
        let mut l = Library::default();
        for (i, n) in ["Elden Ring", "Core Keeper", "Baldur's Gate 3"].iter().enumerate() { l.add(&found(n, n), Some((*n).into()), i as i64); }
        l.games[0].played = 50; l.games[1].seconds = 9; l.games[1].favorite = true;
        let names = |l: &Library, q, show, sort| l.list(q, show, "", sort).iter().map(|&i| l.games[i].name[..4].to_string()).collect::<Vec<_>>();
        assert_eq!(names(&l, "", Show::All, Sort::Played), ["Elde", "Bald", "Core"]);
        // what the owner had: everything added today, one game played a month ago
        for g in &mut l.games { g.added = 100 }
        assert_eq!(names(&l, "", Show::All, Sort::Played), ["Elde", "Bald", "Core"], "a game that was played comes before one that was only added");
        assert_eq!(names(&l, "", Show::All, Sort::Name), ["Bald", "Core", "Elde"]);
        assert_eq!(names(&l, "", Show::All, Sort::Playtime), ["Core", "Bald", "Elde"]);
        assert_eq!(names(&l, "baldurs g", Show::All, Sort::Name), ["Bald"]);
        l.games[2].hidden = true;
        assert_eq!(names(&l, "", Show::Hidden, Sort::Name), ["Bald"]);
        assert_eq!(names(&l, "", Show::Favorites, Sort::Name), ["Core"]);
        assert_eq!(names(&l, "gate", Show::All, Sort::Name), [""; 0]);
        l.games[0].collections = vec!["Hard".into(), "RPG".into()]; l.games[1].collections = vec!["Hard".into()];
        assert_eq!((l.collections(), l.list("", Show::All, "Hard", Sort::Name), l.list("elden", Show::All, "RPG", Sort::Name)), (vec!["Hard".to_string(), "RPG".into()], vec![1, 0], vec![0]));
    }
    #[test]
    fn a_time_played_counts_once() {
        let mut g = Game { played: 1000, ..Default::default() };
        assert!(g.add_plays(&[(1000, 60), (500, 60), (1050, 61), (2000, 0)]) && !g.add_plays(&[(480, 60)]));
        assert_eq!((g.plays.clone(), g.when(1000, |t| t / DAY)), (vec![(500, 60), (1000, 60)], "Today, played 2 times".into()));
    }
    #[test]
    fn only_new_games_are_offered() {
        let mut l = Library::default();
        let (a, b) = (found("A", "D:\\A\\a.exe"), found("B", "D:\\B\\b.exe"));
        let first = l.add(&a, Some("d:\\a\\A.EXE".into()), 0);
        assert_eq!(l.new_ones(vec![a.clone(), b.clone()]), [b.clone()]);
        l.ignored.push("D:\\B".into());
        assert!(l.new_ones(vec![a.clone(), b.clone()]).is_empty());
        l.games.clear();
        assert_ne!(l.add(&b, None, 0), first, "ids are never used twice");
    }
}
