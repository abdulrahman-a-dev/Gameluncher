//! Deleting and moving a game's files. Only ever inside one of the player's own game folders, and never another game's.
use crate::{library::Game, progress::Job, shell};
use std::{collections::BTreeMap, path::{Path, PathBuf}, sync::{Arc, atomic::{AtomicBool, Ordering::Relaxed}}, time::Duration};
use windows::core::HSTRING;

/// Same place, however it is written.
pub fn same(a: &Path, b: &Path) -> bool { inside(a, b) && inside(b, a) }
/// `p` is `dir` or lies in it. Windows does not mind capitals.
pub fn inside(p: &Path, dir: &Path) -> bool {
    let mut p = p.components();
    dir.components().all(|d| p.next().is_some_and(|c| c.as_os_str().eq_ignore_ascii_case(d.as_os_str())))
}

pub fn from_steam(g: &Game) -> bool { g.exe.is_none() || g.dir.components().any(|c| c.as_os_str().eq_ignore_ascii_case("steamapps")) }

/// Places that are never a game, nor hold the folders games are deleted from.
fn protected() -> Vec<PathBuf> {
    ["SystemRoot", "USERPROFILE", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"].iter().filter_map(|v| std::env::var_os(v)).map(PathBuf::from).collect()
}

/// The folder that is this game's alone to delete or move: the one that lies directly in a game folder.
pub fn unit(folders: &[PathBuf], g: &Game) -> Result<PathBuf, String> {
    if from_steam(g) { return Err("Steam installed this one, so Steam moves and removes it".into()) }
    let no = |why: &str| Err(why.to_string());
    let Some(home) = folders.iter().filter(|f| inside(&g.dir, f) && !same(&g.dir, f)).max_by_key(|f| f.components().count()) else {
        return no("It is not in one of your game folders, so its files are left alone");
    };
    let Some(first) = g.dir.components().nth(home.components().count()) else { return no("Its folder is not known") };
    let unit = home.join(first);
    if g.exe.as_ref().is_some_and(|e| !inside(e, &unit)) { return no("The file that starts it is in another folder, so nothing is touched. Choose the right one in Edit > Game") }
    let bad = protected();
    if bad.iter().any(|p| inside(p, &unit)) || std::env::var_os("SystemRoot").is_some_and(|w| inside(&unit, Path::new(&w))) || folders.iter().any(|f| inside(f, &unit)) {
        return no("That folder holds more than this game, so nothing is touched");
    }
    match std::fs::symlink_metadata(&unit) { Ok(m) if m.is_dir() => Ok(unit), _ => no("Its folder is not there") }
}

/// The other games whose files are in `unit`.
pub fn others<'a>(games: &'a [Game], id: u32, unit: &Path) -> Vec<&'a Game> { games.iter().filter(|o| o.id != id && !o.dir.as_os_str().is_empty() && inside(&o.dir, unit)).collect() }

/// What has to stay when this game goes: the folders inside `unit` that hold other games.
pub fn keep(games: &[Game], g: &Game, unit: &Path) -> Result<Vec<PathBuf>, String> {
    others(games, g.id, unit).into_iter().map(|o| match o.dir.components().nth(unit.components().count()) {
        // the other one has the whole folder, or this game lies in the other one's part of it
        Some(c) if !inside(&g.dir, &unit.join(c)) => Ok(unit.join(c)),
        _ if same(&o.dir, &g.dir) => Err(format!("It shares its folder with {}, so nothing is touched", o.name)),
        // one around this game, or deeper in it: with it around, only this game's own folder goes
        _ => Ok(o.dir.clone()),
    }).collect()
}

/// Deletes `unit` for good, except what is in `keep`. A game whose folder lies deeper than another's loses only its own.
pub fn erase(unit: &Path, g: &Path, keep: &[PathBuf]) -> std::io::Result<()> {
    // this game is nested inside what another game calls its folder: only its own folder goes
    if keep.iter().any(|k| inside(g, k)) { return std::fs::remove_dir_all(g) }
    if keep.is_empty() { return std::fs::remove_dir_all(unit) }
    for e in std::fs::read_dir(unit)? {
        let e = e?;
        let p = e.path();
        if keep.iter().any(|k| same(k, &p)) { continue }
        if keep.iter().any(|k| inside(k, &p)) { erase(&p, &p, &keep.to_vec())? } else if e.file_type()?.is_dir() { std::fs::remove_dir_all(p)? } else { std::fs::remove_file(p)? }
    }
    Ok(())
}

/// Every file with its size. None: there is a link to another place in it, which must not be followed.
fn listing(dir: &Path) -> Option<BTreeMap<PathBuf, u64>> {
    fn walk(base: &Path, d: &Path, all: &mut BTreeMap<PathBuf, u64>) -> Option<()> {
        for e in std::fs::read_dir(d).ok()? {
            let e = e.ok()?;
            let t = e.file_type().ok()?;
            if t.is_symlink() { return None }
            if t.is_dir() { walk(base, &e.path(), all)? } else { all.insert(e.path().strip_prefix(base).ok()?.into(), e.metadata().ok()?.len()); }
        }
        Some(())
    }
    let mut all = BTreeMap::new();
    walk(dir, dir, &mut all)?;
    Some(all)
}
/// Bytes in a folder, links not followed.
pub fn size(dir: &Path) -> u64 {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| match e.file_type() {
        Ok(t) if t.is_dir() => size(&e.path()),
        Ok(t) if t.is_file() => e.metadata().map_or(0, |m| m.len()),
        _ => 0,
    }).sum()
}
/// Bytes free for us on the drive of this folder.
pub fn free(dir: &Path) -> Option<u64> {
    let mut n = 0u64;
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&HSTRING::from(dir), Some(&mut n), None, None).ok()?; }
    Some(n)
}

/// Moves a game's folder into another game folder, and says where it is now. On the same drive it is there at once.
/// To another drive it is copied, compared file by file, and only then removed from where it was.
pub fn move_to(unit: &Path, folder: &Path, name: &str) -> Result<PathBuf, String> {
    let to = folder.join(unit.file_name().ok_or("Its folder has no name")?);
    if to.exists() { return Err(format!("There is already a folder {}", to.display())) }
    if inside(folder, unit) { return Err("A folder cannot go into itself".into()) }
    match std::fs::rename(unit, &to) {
        Ok(()) => return Ok(to),
        // 17: another drive
        Err(e) if e.raw_os_error() != Some(17) => return Err(format!("It could not be moved. Is something from it still open? ({e})")),
        Err(_) => {}
    }
    let all = listing(unit).ok_or("It has links to other places in it, so it stays where it is")?;
    let total: u64 = all.values().sum();
    if free(folder).is_some_and(|f| f < total + (200 << 20)) { return Err("Not enough room on that drive".into()) }
    let done = Arc::new(AtomicBool::new(false));
    let watch = { let (done, to, name) = (done.clone(), to.clone(), name.to_string()); std::thread::spawn(move || {
        let job = Job::new(&format!("Moving {name}"));
        while !done.load(Relaxed) { job.bytes(size(&to), total, false); std::thread::sleep(Duration::from_millis(700)) }
    }) };
    let copied = copy(unit, &to);
    done.store(true, Relaxed);
    let _ = watch.join();
    // half a copy is worth nothing: it goes, and the game is still where it was
    if let Err(e) = copied.and_then(|_| if listing(&to).as_ref() == Some(&all) { Ok(()) } else { Err("The copy is not the same as the game".into()) }) {
        let _ = std::fs::remove_dir_all(&to);
        return Err(e);
    }
    if let Err(e) = std::fs::remove_dir_all(unit) { crate::data::log(&format!("moved, but {} could not be removed: {e}", unit.display())) }
    Ok(to)
}
/// Windows' own robocopy: several files at once, and large ones past the file cache.
fn copy(from: &Path, to: &Path) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32\\robocopy.exe");
    let s = std::process::Command::new(exe).arg(from).arg(to).args(["/E", "/COPY:DAT", "/DCOPY:DAT", "/J", "/MT:8", "/R:1", "/W:1", "/XJ", "/NFL", "/NDL", "/NJH", "/NJS", "/NP"])
        .creation_flags(0x0800_0000).stdout(std::process::Stdio::null()).status().map_err(|e| format!("robocopy: {e}"))?;
    // below 8 all is well
    if s.code().is_some_and(|c| c < 8) { Ok(()) } else { Err("Not everything could be copied".into()) }
}

/// An installed game brings its own remover, which also takes its entry out of Windows. True: there was one.
pub fn uninstaller(unit: &Path, dir: &Path) -> bool {
    let Some(exe) = [dir, unit].iter().map(|d| d.join("unins000.exe")).find(|p| p.exists()) else { return false };
    if let Err(e) = shell::run_and_wait(&exe, "/VERYSILENT /SUPPRESSMSGBOXES /NORESTART") { crate::data::log(&format!("the game's uninstaller: {e}")); return false }
    // it hands the work to a copy of itself, and is gone when that is done
    for _ in 0..120 { if !exe.exists() { break } std::thread::sleep(Duration::from_millis(500)) }
    true
}

/// Shortcuts on the desktop and in the Start menu that led into the deleted folder.
pub fn shortcuts(unit: &Path) {
    fn walk(d: &Path, deep: u8, unit: &Path) {
        for p in std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()) {
            if p.is_dir() { if deep > 0 { walk(&p, deep - 1, unit); let _ = if std::fs::read_dir(&p).is_ok_and(|mut r| r.next().is_none()) && p.file_name() == unit.file_name() { std::fs::remove_dir(&p) } else { Ok(()) }; } }
            else if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) && crate::scan::shortcut(&p).is_some_and(|(t, _)| inside(&t, unit)) { let _ = std::fs::remove_file(p); }
        }
    }
    for (var, under) in [("USERPROFILE", "Desktop"), ("PUBLIC", "Desktop"), ("APPDATA", "Microsoft\\Windows\\Start Menu\\Programs"), ("ProgramData", "Microsoft\\Windows\\Start Menu\\Programs")] {
        if let Some(base) = std::env::var_os(var) { walk(&Path::new(&base).join(under), 3, unit) }
    }
}

/// Points everything in a game that was in `from` at `to`.
pub fn moved(g: &mut Game, from: &Path, to: &Path) {
    let new = |p: &Path| inside(p, from).then(|| p.components().skip(from.components().count()).fold(to.to_path_buf(), |a, c| a.join(c)));
    if let Some(d) = new(&g.dir) { g.dir = d }
    if let Some(e) = g.exe.as_deref().and_then(new) { g.exe = Some(e) }
    if let Some(s) = g.start_in.as_deref().and_then(new) { g.start_in = Some(s) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn put(p: &Path) { std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, "x").unwrap() }
    fn game(id: u32, name: &str, dir: PathBuf) -> Game { Game { id, name: name.into(), exe: Some(dir.join("game.exe")), dir, ..Default::default() } }
    /// A throwaway folder of games under the temp folder, which is inside the user's profile: so a game folder there is allowed.
    fn home(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("gameluncher-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }

    #[test]
    fn only_a_games_own_folder_is_ever_touched() {
        let h = home("unit");
        let games = h.join("Games");
        put(&games.join("A/bin/game.exe"));
        let a = game(1, "A", games.join("A/bin"));
        assert!(same(&unit(&[games.clone()], &a).unwrap(), &games.join("a")));
        // not in a game folder, or the game folder itself, or from Steam, or started from somewhere else
        assert!(unit(&[h.join("Other")], &a).is_err());
        assert!(unit(&[games.join("A/bin")], &a).is_err());
        assert!(unit(&[games.clone()], &game(1, "S", games.join("steamapps/common/S"))).is_err());
        assert!(unit(&[games.clone()], &Game { exe: Some(h.join("x.exe")), ..a.clone() }).is_err());
        // a game folder over the whole profile or drive never reaches the profile or Windows
        let profile = PathBuf::from(std::env::var("USERPROFILE").unwrap());
        assert!(unit(&[profile.parent().unwrap().into()], &game(2, "P", profile.clone())).is_err());
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn another_game_in_the_same_folder_stays() {
        let h = home("nested");
        let games = h.join("Games");
        let top = games.join("Messenger");
        for f in ["game.exe", "data/a.bin", "Village/readme.txt", "Village/x64/game.exe"] { put(&top.join(f)) }
        let all = [game(1, "Messenger", top.clone()), game(2, "Village", top.join("Village/x64"))];
        // the one inside goes: only its own folder
        let k = keep(&all, &all[1], &top).unwrap();
        erase(&top, &all[1].dir, &k).unwrap();
        assert!(!top.join("Village/x64").exists() && top.join("game.exe").exists() && top.join("data/a.bin").exists());
        // the one around goes: the other's part stays whole
        put(&top.join("Village/x64/game.exe"));
        let k = keep(&all, &all[0], &top).unwrap();
        erase(&top, &all[0].dir, &k).unwrap();
        assert!(top.join("Village/x64/game.exe").exists() && top.join("Village/readme.txt").exists() && !top.join("game.exe").exists() && !top.join("data").exists());
        // two entries for one folder: neither deletes it
        let twice = [game(1, "A", top.clone()), game(2, "B", top.clone())];
        assert!(keep(&twice, &twice[0], &top).is_err());
        std::fs::remove_dir_all(h).unwrap();
    }

    #[test]
    fn a_game_moves_with_its_paths() {
        let h = home("move");
        let (from, to) = (h.join("One"), h.join("Two"));
        put(&from.join("A/bin/game.exe"));
        std::fs::create_dir_all(&to).unwrap();
        let new = move_to(&from.join("A"), &to, "A").unwrap();
        assert!(new.join("bin/game.exe").exists() && !from.join("A").exists());
        let mut g = game(1, "A", from.join("A/bin"));
        moved(&mut g, &from.join("A"), &new);
        assert_eq!((g.dir, g.exe), (to.join("A").join("bin"), Some(to.join("A").join("bin").join("game.exe"))));
        put(&from.join("A/again"));
        assert!(move_to(&from.join("A"), &to, "A").is_err(), "nothing is ever written over");
        // the copy used between drives gives the same files
        copy(&to.join("A"), &h.join("Copy")).unwrap();
        assert_eq!(listing(&h.join("Copy")), listing(&to.join("A")));
        std::fs::remove_dir_all(h).unwrap();
    }
}
