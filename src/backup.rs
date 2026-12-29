//! Copies of game saves and of the library, on this PC and in the player's own Google Drive.
//! Ludusavi knows where nearly every game keeps its saves; rclone brings them to Google. Neither ever deletes a save.
use crate::{data::{self, Settings}, library::{Backup, Game, Library}, net, progress::Job, scan, shell, tools::{LUDUSAVI, RCLONE}};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::{BTreeMap, BTreeSet}, ffi::OsStr, io::{BufRead, BufReader, Read}, path::{Path, PathBuf}, process::{Command, Stdio}, sync::atomic::{AtomicBool, Ordering::Relaxed}, time::{Duration, Instant}};

/// How the last one went. `cloud`: it is in Google Drive too.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Last { pub at: i64, pub games: u64, pub cloud: bool, pub problem: String,
    /// Every game by its id.
    pub each: BTreeMap<u32, Kept> }
/// What is known about the backups of one game. Times are seconds since 1970, 0 for never.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Kept { /** Ludusavi knows where it saves */ pub known: bool, /** its saves were compared with the backup */ pub checked: i64, /** the newest backup here */ pub at: i64, /** the newest that reached Google Drive */ pub cloud: i64, folder: String, /** the file of the newest backup here */ newest: String }
fn note() -> PathBuf { data::dir().join("backup.json") }
pub fn last() -> Last { if note().exists() { data::load(&note()) } else { Last::default() } }

pub fn folder(s: &Settings) -> PathBuf { s.backup_to.clone().unwrap_or_else(|| data::dir().join("backups")) }
fn saves(s: &Settings) -> PathBuf { folder(s).join("saves") }

/// One backup at a time, also when the launcher and a game's watcher want one at the same moment.
struct Turn(windows::Win32::Foundation::HANDLE);
impl Turn {
    fn wait() -> Option<Self> {
        use windows::Win32::{Foundation::*, System::Threading::*};
        unsafe {
            let h = CreateMutexW(None, false, &windows::core::HSTRING::from(format!("Local\\{}", data::kept_as("Gameluncher backup").replace('\\', "/")))).ok()?;
            if [WAIT_OBJECT_0, WAIT_ABANDONED].contains(&WaitForSingleObject(h, 600_000)) { Some(Self(h)) } else { let _ = CloseHandle(h); None }
        }
    }
}
impl Drop for Turn { fn drop(&mut self) { unsafe { let _ = windows::Win32::System::Threading::ReleaseMutex(self.0); let _ = windows::Win32::Foundation::CloseHandle(self.0); } } }

/// Backs up the saves of one game or of all, then the library, then sends what is new to Google Drive.
pub fn run(only: Option<u32>, job: &Job) -> Result<Last, String> {
    let _turn = Turn::wait().ok_or("another backup does not end")?;
    let (s, lib): (Settings, Library) = (data::load(&data::dir().join("settings.json")), data::load(&data::dir().join("library.json")));
    let mut l = Last { at: data::now(), ..last() };
    let r = (|| {
        job.now("Looking for saves");
        let names = titles(&lib, &lib.games.iter().collect::<Vec<_>>())?;
        let todo = wanted(&lib, &names, only);
        let now = data::now();
        let n = keep_saves(&lib, &saves(&s), &todo)?;
        if only.is_none() { l.games = n }
        for (g, name) in lib.games.iter().zip(&names) { if only.is_none_or(|id| g.id == id) && name.as_ref().is_none_or(|n| todo.contains(n)) { l.each.entry(g.id).or_default().checked = now } }
        look(&lib, &s, &names, &mut l)?;
        keep_library(&folder(&s))?;
        l.cloud = false;
        if signed_in() { job.now("Google Drive"); upload(&lib, &s, &names, only, &mut l, job)?; l.cloud = true; }
        Ok(())
    })();
    l.problem = r.as_ref().err().cloned().unwrap_or_default();
    let _ = data::save(&note(), &l);
    r.map(|_| l)
}
/// The names to back up. Two entries of one game share their saves: then the stricter choice counts.
fn wanted(lib: &Library, names: &[Option<String>], only: Option<u32>) -> Vec<String> {
    let never: BTreeSet<&String> = lib.games.iter().zip(names).filter(|x| x.0.backup == Backup::Never).filter_map(|x| x.1.as_ref()).collect();
    lib.games.iter().zip(names).filter(|x| only.is_none_or(|id| x.0.id == id)).filter_map(|x| x.1.clone()).filter(|n| !never.contains(n)).collect()
}
/// Notes which backups there are.
fn look(lib: &Library, s: &Settings, names: &[Option<String>], l: &mut Last) -> Result<(), String> {
    let v = if saves(s).exists() { ludusavi(lib, &["backups".as_ref(), "--api".as_ref(), "--path".as_ref(), saves(s).as_os_str()])? } else { Value::Null };
    l.each.retain(|id, _| lib.games.iter().any(|g| g.id == *id));
    for (g, name) in lib.games.iter().zip(names) {
        let k = l.each.entry(g.id).or_default();
        k.known = name.is_some();
        (k.newest, k.at) = name.as_ref().and_then(|n| versions(&v, n).into_iter().next()).unwrap_or_default();
        if let Some(f) = name.as_ref().and_then(|n| v["games"][n]["backupPath"].as_str()).and_then(|p| p.rsplit(['/', '\\']).next()) { k.folder = f.into() }
    }
    Ok(())
}
/// The games whose newest backup goes to Google Drive, as places in the library. Two entries of one game: the stricter choice counts.
fn online(lib: &Library, names: &[Option<String>], only: Option<u32>) -> Vec<usize> {
    let kept_home: BTreeSet<&String> = lib.games.iter().zip(names).filter(|x| x.0.backup != Backup::Online).filter_map(|x| x.1.as_ref()).collect();
    (0..lib.games.len()).filter(|&i| only.is_none_or(|id| lib.games[i].id == id) && names[i].as_ref().is_some_and(|n| !kept_home.contains(n))).collect()
}
/// The library, and each online game's newest backup in place of what Google Drive had of it.
fn upload(lib: &Library, s: &Settings, names: &[Option<String>], only: Option<u32>, l: &mut Last, job: &Job) -> Result<(), String> {
    let mut c = RCLONE.run();
    let there = drive(&mut c)?;
    c.arg("copy").arg(folder(s).join("library")).arg(format!("{there}/library")).args(["--exclude", "new.zip"]);
    told(c, job)?;
    for i in online(lib, names, only) {
        let Some(k) = l.each.get_mut(&lib.games[i].id) else { continue };
        // nothing here: an empty PC must not empty the one good copy
        if k.newest.is_empty() || !one_folder(&k.folder) || !saves(s).join(&k.folder).join(&k.newest).exists() { continue }
        let mut c = RCLONE.run();
        let there = drive(&mut c)?;
        // what it replaces goes to Google Drive's trash, where it stays for 30 days
        c.arg("sync").arg(saves(s).join(&k.folder)).arg(format!("{there}/saves/{}", k.folder)).args(["--include", "/mapping.yaml", "--include", &format!("/{}", k.newest), "--delete-excluded"]);
        told(c, job)?;
        k.cloud = k.at;
    }
    Ok(())
}
/// Never more than one game's folder.
fn one_folder(name: &str) -> bool { !name.trim_matches(['.', ' ']).is_empty() && !name.contains(['/', '\\']) }
/// Ludusavi names a game's folder after it, with "_" for what a folder cannot be called.
fn safe(name: &str) -> String { name.replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], "_") }
/// Without backing up anything: for a launcher that made backups before it wrote down which.
pub fn survey() -> Result<(), String> {
    let _turn = Turn::wait().ok_or("another backup does not end")?;
    let (s, lib): (Settings, Library) = (data::load(&data::dir().join("settings.json")), data::load(&data::dir().join("library.json")));
    let mut l = last();
    let names = titles(&lib, &lib.games.iter().collect::<Vec<_>>())?;
    look(&lib, &s, &names, &mut l)?;
    if l.problem.is_empty() { let at = l.at; for k in l.each.values_mut().filter(|k| k.checked == 0) { k.checked = at } }
    // the last one took the whole folder along
    if l.cloud { for k in l.each.values_mut() { k.cloud = k.at } }
    data::save(&note(), &l).map_err(|e| e.to_string())
}
/// Goes on when the launcher has closed.
pub fn send() { if let Ok(me) = std::env::current_exe() { let _ = Command::new(me).arg("--backup").spawn(); } }
/// For the programs without a window: how it went is only noted.
pub fn quiet(only: Option<u32>) { let s: Settings = data::load(&data::dir().join("settings.json")); if s.backup && LUDUSAVI.here() { let _ = run(only, &Job::new("Backup")); } }

// ---- Ludusavi

fn ludusavi(lib: &Library, args: &[&OsStr]) -> Result<Value, String> {
    let home = data::dir().join("tools/ludusavi-settings");
    let roots: Vec<Value> = scan::steam_libraries().iter().map(|p| json!({ "store": "steam", "path": p })).chain(lib.folders.iter().map(|p| json!({ "store": "other", "path": p }))).collect();
    // JSON is also YAML
    let c = json!({ "release": { "check": false }, "manifest": { "enable": true }, "roots": roots, "cloud": { "synchronize": false },
        "backup": { "path": home.join("unused"), "format": { "chosen": "zip" }, "retention": { "full": 5, "differential": 0 } }, "restore": { "path": home.join("unused") } });
    std::fs::create_dir_all(&home).and_then(|_| std::fs::write(home.join("config.yaml"), c.to_string())).map_err(|e| e.to_string())?;
    let o = LUDUSAVI.run().arg("--config").arg(&home).args(["--try-manifest-update", "--no-interactive"]).args(args).stdin(Stdio::null()).output().map_err(|e| format!("Ludusavi: {e}"))?;
    // some games failing is no reason to say nothing about the others
    serde_json::from_slice(&o.stdout).map_err(|_| { let e = String::from_utf8_lossy(&o.stderr); format!("Ludusavi: {}", e.lines().find(|l| !l.trim().is_empty()).unwrap_or("no answer")) })
}
/// What Ludusavi calls each game, None for those it does not know.
fn titles(lib: &Library, games: &[&Game]) -> Result<Vec<Option<String>>, String> {
    if games.is_empty() { return Ok(vec![]) }
    let ask: Vec<Value> = games.iter().map(|g| json!({ "findTitle": match g.steam { Some(id) => json!({ "names": [], "steamId": id }), None => json!({ "names": [g.name], "normalized": true }) } })).collect();
    let v = ludusavi(lib, &["api".as_ref(), json!({ "requests": ask }).to_string().as_ref()])?;
    Ok((0..games.len()).map(|i| v["responses"][i]["findTitle"]["titles"][0].as_str().map(String::from)).collect())
}
/// How many of these games have saves here.
fn keep_saves(lib: &Library, to: &Path, names: &[String]) -> Result<u64, String> {
    // without a name it would take every game it has ever heard of
    if names.is_empty() { return Ok(0) }
    let args: Vec<&OsStr> = ["backup", "--api", "--force", "--path"].iter().map(|a| a.as_ref()).chain([to.as_os_str()]).chain(names.iter().map(|n| n.as_ref())).collect();
    let v = ludusavi(lib, &args)?;
    let bad: Vec<&str> = v["games"].as_object().into_iter().flatten().filter(|g| g.1["files"].as_object().is_some_and(|f| f.values().any(|f| f["failed"] == true))).map(|g| g.0.as_str()).collect();
    if !bad.is_empty() { return Err(format!("some saves of {} could not be read", bad.join(", "))) }
    Ok(v["overall"]["processedGames"].as_u64().unwrap_or(0))
}
/// What one game has saved here.
pub struct Found { pub name: String, pub files: Vec<PathBuf>, pub keys: Vec<String> }
/// Every file and registry key Ludusavi would back up for it. Another game with the same saves is a reason to say no.
pub fn found(id: u32) -> Result<Found, String> {
    let (s, lib): (Settings, Library) = (data::load(&data::dir().join("settings.json")), data::load(&data::dir().join("library.json")));
    let all: Vec<&Game> = lib.games.iter().collect();
    let names = titles(&lib, &all)?;
    let i = all.iter().position(|g| g.id == id).ok_or("It is not in the library")?;
    let name = names[i].clone().ok_or("Ludusavi does not know where this game keeps its saves")?;
    if let Some(o) = (0..all.len()).find(|&o| o != i && names[o].as_deref() == Some(&name)) { return Err(format!("{} uses the same saves, so they are left alone", all[o].name)) }
    let v = ludusavi(&lib, &["backup".as_ref(), "--preview".as_ref(), "--api".as_ref(), "--path".as_ref(), saves(&s).as_os_str(), name.as_ref()])?;
    let keys = |what: &str| v["games"][&name][what].as_object().into_iter().flatten().map(|x| x.0.clone()).collect::<Vec<_>>();
    Ok(Found { files: keys("files").iter().map(|p| PathBuf::from(p.replace('/', "\\"))).collect(), keys: keys("registry"), name })
}
/// "Software\\Maker\\Game" for a key that is one game's own, and nothing for one that could hold more.
fn own_key(k: &str) -> Option<String> {
    let parts: Vec<&str> = k.split(['/', '\\']).filter(|p| !p.is_empty()).collect();
    let [hive, software, rest @ ..] = &parts[..] else { return None };
    let shared = ["microsoft", "classes", "wow6432node", "policies"];
    (hive.eq_ignore_ascii_case("HKEY_CURRENT_USER") && software.eq_ignore_ascii_case("Software") && rest.len() >= 2 && !shared.contains(&rest[0].to_lowercase().as_str())).then(|| format!("Software\\{}", rest.join("\\")))
}
/// Removes a game's saves, its backups here, and those in Google Drive. There is no way back.
pub fn forget(f: &Found) -> Result<(), String> {
    let _turn = Turn::wait().ok_or("another backup does not end")?;
    let (s, lib): (Settings, Library) = (data::load(&data::dir().join("settings.json")), data::load(&data::dir().join("library.json")));
    let windows = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_default();
    for p in f.files.iter().filter(|p| p.is_absolute() && !crate::manage::inside(p, &windows)) {
        let _ = std::fs::remove_file(p);
        // folders it leaves empty go too; one with anything in it stays
        for d in p.ancestors().skip(1).take(2) { if std::fs::remove_dir(d).is_err() { break } }
    }
    for k in f.keys.iter().filter_map(|k| own_key(k)) {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &windows::core::HSTRING::from(k)) };
    }
    let _ = std::fs::remove_dir_all(named(&s, &f.name));
    remove(&lib, &s, &f.name, true, signed_in())
}
/// Deletes the backups of one game, `here` on this PC and `online` in Google Drive. Its real saves are not touched.
pub fn drop_backups(id: u32, here: bool, online: bool) -> Result<(), String> {
    let _turn = Turn::wait().ok_or("another backup does not end")?;
    let (s, lib): (Settings, Library) = (data::load(&data::dir().join("settings.json")), data::load(&data::dir().join("library.json")));
    if online && !signed_in() { return Err("Sign in to Google Drive in Settings > Backup first".into()) }
    let name = titles(&lib, &lib.games.iter().filter(|g| g.id == id).collect::<Vec<_>>())?.into_iter().flatten().next().ok_or("Ludusavi does not know this game")?;
    remove(&lib, &s, &name, here, online)?;
    let mut l = last();
    // another entry of the same game has the same backups
    let folder = l.each.get(&id).map(|k| k.folder.clone()).unwrap_or_default();
    for (i, k) in &mut l.each { if *i == id || !folder.is_empty() && k.folder == folder { if here { k.at = 0 } if online { k.cloud = 0 } } }
    data::save(&note(), &l).map_err(|e| e.to_string())
}
fn remove(lib: &Library, s: &Settings, name: &str, here: bool, online: bool) -> Result<(), String> {
    let mut there = safe(name);
    for base in [saves(s), folder(s).join("before-restore")] {
        if !base.exists() { continue }
        let v = ludusavi(lib, &["backups".as_ref(), "--api".as_ref(), "--path".as_ref(), base.as_os_str(), name.as_ref()])?;
        let Some(at) = v["games"][name]["backupPath"].as_str().map(|p| PathBuf::from(p.replace('/', "\\"))) else { continue };
        if !crate::manage::inside(&at, &base) || crate::manage::same(&at, &base) { continue }
        if base == saves(s) && let Some(n) = at.file_name() { there = n.to_string_lossy().into_owned() }
        if here { std::fs::remove_dir_all(&at).map_err(|e| format!("its backups could not be removed: {e}"))? }
    }
    if !one_folder(&there) { return Ok(()) }
    if here { let _ = std::fs::remove_dir_all(saves(s).join(&there)); }
    if online { purge(&there)? }
    Ok(())
}
/// Takes one game's backups out of Google Drive.
fn purge(name: &str) -> Result<(), String> {
    if !one_folder(name) { return Ok(()) }
    let mut c = RCLONE.run();
    let there = drive(&mut c)?;
    let o = c.arg("purge").arg(format!("{there}/saves/{name}")).args(["--contimeout", "15s", "--retries", "2"]).stdin(Stdio::null()).output().map_err(|e| format!("rclone: {e}"))?;
    // 3: it is not there, which is what was wanted
    if o.status.success() || o.status.code() == Some(3) { Ok(()) } else { Err("its backups in Google Drive could not be removed".into()) }
}

/// One backup of a game. `undo`: what was there before an older save was put back. `kept`: a save the player named, and its folder.
#[derive(Clone, Debug, PartialEq)]
pub struct Copy { pub name: String, pub at: i64, pub undo: bool, pub kept: Option<(String, PathBuf)> }

/// The saves a player kept by name: a folder for each, which no automatic backup ever touches.
fn named(s: &Settings, game: &str) -> PathBuf { folder(s).join("named").join(safe(game)) }
/// Keeps how the game is now, under the player's own name for it. On this PC only.
pub fn keep_named(id: u32, label: &str) -> Result<(), String> {
    let _turn = Turn::wait().ok_or("another backup does not end")?;
    let (s, lib): (Settings, Library) = (data::load(&data::dir().join("settings.json")), data::load(&data::dir().join("library.json")));
    let name = titles(&lib, &lib.games.iter().filter(|g| g.id == id).collect::<Vec<_>>())?.into_iter().flatten().next().ok_or("Ludusavi does not know where this game keeps its saves")?;
    let mut at = data::now();
    while named(&s, &name).join(at.to_string()).exists() { at += 1 }
    let dir = named(&s, &name).join(at.to_string());
    let r = keep_saves(&lib, &dir, std::slice::from_ref(&name)).and_then(|n| if n == 0 { Err("there are no saves to keep yet".into()) } else { std::fs::write(dir.join("name.txt"), label).map_err(|e| e.to_string()) });
    if r.is_err() { let _ = std::fs::remove_dir_all(&dir); }
    r
}
pub fn drop_named(c: &Copy) -> Result<(), String> {
    let _turn = Turn::wait().ok_or("another backup does not end")?;
    let s: Settings = data::load(&data::dir().join("settings.json"));
    let Some((_, dir)) = &c.kept else { return Ok(()) };
    if !crate::manage::inside(dir, &folder(&s).join("named")) { return Err("that is not one of its saves".into()) }
    std::fs::remove_dir_all(dir).map_err(|e| e.to_string())
}
/// The saves kept by name, the backups of one game, the newest first, and the last thing that putting one back has replaced.
pub fn list(id: u32) -> Result<Vec<Copy>, String> {
    let (s, lib): (Settings, Library) = (data::load(&data::dir().join("settings.json")), data::load(&data::dir().join("library.json")));
    let Some(name) = titles(&lib, &lib.games.iter().filter(|g| g.id == id).collect::<Vec<_>>())?.into_iter().flatten().next() else { return Err("Ludusavi does not know where this game keeps its saves".into()) };
    let there = |base: PathBuf| if base.exists() { ludusavi(&lib, &["backups".as_ref(), "--api".as_ref(), "--path".as_ref(), base.as_os_str(), name.as_ref()]).map(|v| versions(&v, &name)) } else { Ok(vec![]) };
    let copy = |undo| move |(name, at)| Copy { name, at, undo, kept: None };
    let mut mine = vec![];
    for dir in std::fs::read_dir(named(&s, &name)).into_iter().flatten().flatten().map(|e| e.path()) {
        let Some(at) = dir.file_name().and_then(|n| n.to_str()?.parse::<i64>().ok()) else { continue };
        let label = std::fs::read_to_string(dir.join("name.txt")).unwrap_or_default();
        if let Some(b) = there(dir.clone())?.into_iter().next() { mine.push(Copy { name: b.0, at, undo: false, kept: Some((label, dir)) }) }
    }
    mine.sort_by_key(|c| -c.at);
    // only the newest: putting it back keeps one more there, and at most five stay
    Ok(mine.into_iter().chain(there(saves(&s))?.into_iter().map(copy(false))).chain(there(folder(&s).join("before-restore"))?.into_iter().take(1).map(copy(true))).collect())
}
fn versions(v: &Value, name: &str) -> Vec<(String, i64)> {
    let mut l: Vec<(String, i64)> = v["games"][name]["backups"].as_array().into_iter().flatten().filter_map(|b| Some((b["name"].as_str()?.into(), data::time(b["when"].as_str()?)?))).collect();
    // the index also lists what is not here: of an online game only the newest was sent
    if let Some(dir) = v["games"][name]["backupPath"].as_str() { l.retain(|b| Path::new(dir).join(&b.0).exists()) }
    l.sort_by_key(|b| -b.1);
    l
}
/// Puts one backup in place of the saves there are now. Those are kept in `before-restore` first; if that fails, nothing is replaced.
pub fn restore(id: u32, which: &Copy) -> Result<(), String> {
    let _turn = Turn::wait().ok_or("another backup does not end")?;
    let (s, lib): (Settings, Library) = (data::load(&data::dir().join("settings.json")), data::load(&data::dir().join("library.json")));
    let name = titles(&lib, &lib.games.iter().filter(|g| g.id == id).collect::<Vec<_>>())?.into_iter().flatten().next().ok_or("Ludusavi does not know this game")?;
    let before = folder(&s).join("before-restore");
    keep_saves(&lib, &before, std::slice::from_ref(&name))?;
    let from = match &which.kept { Some((_, dir)) => dir.clone(), None if which.undo => before, None => saves(&s) };
    let v = ludusavi(&lib, &["restore".as_ref(), "--api".as_ref(), "--force".as_ref(), "--path".as_ref(), from.as_os_str(), "--backup".as_ref(), which.name.as_ref(), name.as_ref()])?;
    if v["overall"]["processedGames"].as_u64().unwrap_or(0) == 0 || v["errors"].is_object() { return Err("Ludusavi could not put it back".into()) }
    Ok(())
}

// ---- the library

/// A small zip file that Settings > App > Restore reads. One a day, the last ten stay.
fn keep_library(to: &Path) -> Result<(), String> {
    let (dir, home) = (to.join("library"), data::dir());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let (file, new) = (dir.join(format!("Gameluncher {}.zip", data::today())), dir.join("new.zip"));
    let mut args: Vec<&OsStr> = vec!["-a".as_ref(), "-cf".as_ref(), new.as_os_str(), "-C".as_ref(), home.as_os_str()];
    args.extend(["library.json", "settings.json", "themes"].iter().filter(|n| home.join(n).exists()).map(|n| AsRef::<OsStr>::as_ref(*n)));
    shell::tar(&args).and_then(|_| std::fs::rename(&new, &file).map_err(|e| e.to_string())).map_err(|e| format!("the library: {e}"))?;
    let mut old: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Gameluncher 20"))).collect();
    old.sort();
    for p in old.iter().rev().skip(10) { let _ = std::fs::remove_file(p); }
    Ok(())
}

// ---- Google Drive

const TOKEN: &str = "Gameluncher Google Drive";
/// The player's own "ID secret" from Google, only ever both: they are asked for together and kept once Google knows them.
/// (rclone has one for everybody, but Google turns people away there: too many use it.)
pub const OWN: &str = "Gameluncher Google ID";
pub fn signed_in() -> bool { data::secret(TOKEN).is_some() }
pub fn sign_out() -> Result<(), String> { data::set_secret(TOKEN, "") }
/// The maker's own, put in when the launcher is built (`release.ps1`), so that everybody only presses Sign in. It is never in the repository.
/// Google does not treat the secret of a desktop app as a secret: it opens no one's files.
pub fn built_in() -> Option<(String, String)> { pair(option_env!("GAMELUNCHER_GOOGLE_ID")?) }
pub fn own() -> Option<(String, String)> { built_in().or_else(|| pair(&data::secret(OWN)?)) }
fn pair(s: &str) -> Option<(String, String)> { s.split_once(' ').filter(|(a, b)| !a.is_empty() && !b.is_empty()).map(|(a, b)| (a.into(), b.into())) }
pub fn keep_own(id: &str, secret: &str) -> Result<(), String> { data::set_secret(OWN, &format!("{id} {secret}")) }
pub fn forget_own() -> Result<(), String> { data::set_secret(OWN, "") }

/// Does Google know this ID, and is this its secret? Asked with a made-up sign-in: Google looks at the two before it refuses that.
pub fn check_own(id: &str, secret: &str) -> Result<(), String> {
    use std::{io::Write, os::windows::process::CommandExt};
    if [id, secret].iter().any(|t| t.contains(char::is_whitespace)) { return Err("There is a space in one of them. Copy it again with the copy button in Google Cloud".into()) }
    let to = std::env::var("GAMELUNCHER_GOOGLE").unwrap_or("https://oauth2.googleapis.com/token".into()); // another address for tests
    let exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32\\curl.exe");
    // the secret goes in through the pipe: other programs can read a command line
    let mut p = Command::new(exe).args(["-s", "--max-time", "15", "--data", "@-", &to]).creation_flags(0x0800_0000).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("curl: {e}"))?;
    let ask = format!("grant_type=authorization_code&code=x&redirect_uri={}&client_id={}&client_secret={}", net::escape("http://127.0.0.1:53682/"), net::escape(id), net::escape(secret));
    p.stdin.take().unwrap().write_all(ask.as_bytes()).map_err(|e| e.to_string())?;
    known(&p.wait_with_output().map_err(|e| e.to_string())?.stdout)
}
fn known(answer: &[u8]) -> Result<(), String> {
    let v: Value = serde_json::from_slice(answer).map_err(|_| "Google cannot be reached. Look at your internet connection and press Connect again")?;
    match (v["error"].as_str().unwrap_or(""), v["error_description"].as_str().unwrap_or("")) {
        ("invalid_client", d) if d.contains("not found") => Err("Google does not know this client ID. Copy it again: it ends in .apps.googleusercontent.com".into()),
        ("invalid_client" | "unauthorized_client", _) => Err("The ID is right, but the secret is not the one that belongs to it. Copy the secret again, or add a new one in Google Cloud".into()),
        ("redirect_uri_mismatch", _) => Err("This ID is not for a desktop app. Make a new client in Google Cloud and choose Desktop app".into()),
        // "invalid_grant": the two are right, only the made-up sign-in is not. Anything else shows in the browser
        _ => Ok(()),
    }
}

/// Google asks in the browser. The answer is kept by Windows, never in our files.
pub fn sign_in(stop: &AtomicBool) -> Result<(), String> {
    let conf = data::dir().join("tools/sign-in.conf");
    let _ = std::fs::remove_file(&conf);
    // "drive.file": it sees only what it put there itself
    let mut c = RCLONE.run();
    c.env("RCLONE_CONFIG", &conf).args(["config", "create", "gameluncher", "drive", "scope=drive.file", "config_is_local=true"]);
    let (id, secret) = own().ok_or("Paste your Google ID and secret first")?;
    c.arg(format!("client_id={id}")).arg(format!("client_secret={secret}"));
    let r = (|| {
        let mut p = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        let from = Instant::now();
        while p.try_wait().map_err(|e| e.to_string())?.is_none() {
            if stop.load(Relaxed) || from.elapsed() > Duration::from_secs(300) { let _ = p.kill(); let _ = p.wait(); return Err("Google did not finish the sign-in. If its page showed an error, compare your steps with Show me how, then sign in again".into()) }
            std::thread::sleep(Duration::from_millis(200));
        }
        let t = std::fs::read_to_string(&conf).unwrap_or_default();
        let Some(t) = token(&t) else {
            let mut said = String::new();
            let _ = p.stderr.take().unwrap().read_to_string(&mut said);
            return Err(refused(&said))
        };
        data::set_secret(TOKEN, t)
    })();
    let _ = std::fs::remove_file(conf);
    r
}
/// What rclone says, in words that help.
fn refused(said: &str) -> String {
    let has = |w: &[&str]| w.iter().any(|w| said.contains(w));
    if has(&["accessNotConfigured", "SERVICE_DISABLED", "has not been used in project"]) { "Google Drive is not turned on for your Google Cloud project. Open the Google Drive API page there, press Enable, wait a minute and sign in again".into() }
    else if has(&["access_denied"]) { "Google was told not to allow it. Sign in again and press Allow or Continue".into() }
    else if has(&["invalid_client", "deleted_client"]) { "Google does not accept this ID and secret any more. Press Use others and paste them again".into() }
    else if has(&["53682"]) && has(&["bind", "address"]) { "Another sign-in is still waiting. Restart your PC and sign in again".into() }
    else if has(&["invalid_grant", "token"]) { "Google Drive wants you to sign in again".into() }
    else { format!("Google Drive: {}", said.trim().lines().last().unwrap_or("it did not say why").chars().take(160).collect::<String>()) }
}
fn token(conf: &str) -> Option<&str> { conf.lines().find_map(|l| l.strip_prefix("token = ")).map(str::trim).filter(|t| t.starts_with('{')) }

/// Tells rclone how to reach the player's Google Drive, and gives the launcher's folder there.
fn drive(c: &mut Command) -> Result<String, String> {
    c.env("RCLONE_CONFIG", "");
    Ok(match std::env::var("GAMELUNCHER_CLOUD") {
        Ok(p) => p, // a folder instead of Google, for tests
        Err(_) => {
            c.env("RCLONE_CONFIG_GAMELUNCHER_TYPE", "drive").env("RCLONE_CONFIG_GAMELUNCHER_SCOPE", "drive.file").env("RCLONE_CONFIG_GAMELUNCHER_TOKEN", data::secret(TOKEN).ok_or("not signed in")?);
            if let Some((id, secret)) = own() { c.env("RCLONE_CONFIG_GAMELUNCHER_CLIENT_ID", id).env("RCLONE_CONFIG_GAMELUNCHER_CLIENT_SECRET", secret); }
            "gameluncher:Gameluncher".into()
        }
    })
}
/// Runs rclone and shows how far it is.
fn told(mut c: Command, job: &Job) -> Result<(), String> {
    c.args(["--use-json-log", "--stats", "300ms", "--stats-log-level", "NOTICE", "--contimeout", "15s", "--retries", "2"]);
    let mut p = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("rclone: {e}"))?;
    let mut why = String::new();
    for l in BufReader::new(p.stderr.take().unwrap()).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&l) else { continue };
        if let Some(of) = v["stats"]["totalBytes"].as_u64().filter(|n| *n > 0) { job.bytes(v["stats"]["bytes"].as_u64().unwrap_or(0), of, false) }
        if ["error", "critical"].contains(&v["level"].as_str().unwrap_or("")) { why = v["msg"].as_str().unwrap_or("").trim().into() }
    }
    let s = p.wait().map_err(|e| e.to_string())?;
    if s.success() { Ok(()) } else if s.code() == Some(3) { Err(NOTHING.into()) } else { Err(refused(&why)) }
}
/// rclone's way to say the folder is not there.
const NOTHING: &str = "it is not in Google Drive";
/// Everything in Google Drive that is not here.
pub fn fetch(job: &Job) -> Result<(), String> {
    let _turn = Turn::wait().ok_or("another backup does not end")?;
    let to = folder(&data::load(&data::dir().join("settings.json")));
    std::fs::create_dir_all(&to).map_err(|e| e.to_string())?;
    let mut c = RCLONE.run();
    let there = drive(&mut c)?;
    // coming back, a newer file here stays. Nothing ever deletes: a new, empty PC only takes
    c.arg("copy").arg(there).arg(&to).args(["--exclude", "new.zip", "--update"]);
    // the folder is not there when nothing was ever sent
    match told(c, job) { Err(e) if e == NOTHING => Ok(()), r => r }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_a_games_own_key_is_removed() {
        assert_eq!(own_key("HKEY_CURRENT_USER/Software/Maker/Game").as_deref(), Some("Software\\Maker\\Game"));
        for k in ["HKEY_CURRENT_USER/Software/Maker", "HKEY_CURRENT_USER/Software/Microsoft/Windows", "HKEY_LOCAL_MACHINE/Software/Maker/Game", "HKEY_CURRENT_USER/Environment/A/B", ""] { assert_eq!(own_key(k), None, "{k}") }
    }
    #[test]
    fn each_game_decides_about_its_backup() {
        let mut lib = Library::default();
        lib.games = [(1, Backup::Online), (2, Backup::Here), (3, Backup::Never), (4, Backup::Online), (5, Backup::Online)].map(|(id, backup)| Game { id, backup, ..Default::default() }).into();
        let names: Vec<Option<String>> = [Some("A"), Some("B"), Some("C"), Some("C"), None].map(|n| n.map(String::from)).into();
        assert_eq!(wanted(&lib, &names, None), ["A", "B"], "the same game twice, once with Never, is not backed up");
        assert_eq!(wanted(&lib, &names, Some(2)), ["B"]);
        assert!(wanted(&lib, &names, Some(3)).is_empty());
        assert_eq!(online(&lib, &names, None), [0], "only what was turned on, and not a game that is also here as \"Never\"");
        assert_eq!(serde_json::from_str::<Backup>("\"Drive\"").unwrap(), Backup::Here, "what went online by itself now stays here");
    }
    #[test]
    fn a_google_id_is_whole_or_not_there() {
        assert_eq!(pair("1-a.apps.googleusercontent.com GOCSPX-b"), Some(("1-a.apps.googleusercontent.com".into(), "GOCSPX-b".into())));
        // what the version before could leave behind: one half took the place of the other
        for s in ["GOCSPX-b", "1-a.apps.googleusercontent.com", "", " GOCSPX-b"] { assert_eq!(pair(s), None, "{s}") }
    }
    #[test]
    fn hears_what_google_thinks_of_an_id() {
        let says = |error: &str, why: &str| known(json!({ "error": error, "error_description": why }).to_string().as_bytes());
        assert_eq!(says("invalid_grant", "Malformed auth code."), Ok(()));
        assert!(says("invalid_client", "The OAuth client was not found.").unwrap_err().contains("client ID"));
        assert!(says("invalid_client", "The provided client secret is invalid.").unwrap_err().contains("secret"));
        assert!(known(b"").unwrap_err().contains("reached"));
        assert!(refused("googleapi: Error 403: Google Drive API has not been used in project 1 before or it is disabled., accessNotConfigured").contains("Enable"));
        assert!(refused("couldn't fetch token: invalid_grant").contains("sign in again"));
    }
    #[test]
    fn reads_what_the_tools_say() {
        let v = json!({ "games": { "Mad Max": { "backups": [{ "name": "backup-1.zip", "when": "1970-01-01T00:01:00Z" }, { "name": "backup-2.zip", "when": "1970-01-02T00:00:00.5Z" }, { "when": 1 }] } } });
        assert_eq!(versions(&v, "Mad Max"), [("backup-2.zip".to_string(), 86400), ("backup-1.zip".into(), 60)]);
        assert!(versions(&v, "Other").is_empty());
        assert_eq!(token("[a]\ntype = drive\ntoken = {\"access_token\":\"x\"}\n"), Some("{\"access_token\":\"x\"}"));
        assert_eq!(token("[a]\ntype = drive\n"), None);
    }
    /// With Ludusavi and rclone in the `tools` of an empty data folder, and a folder that stands in for Google Drive:
    /// `GAMELUNCHER_DATA=... GAMELUNCHER_CLOUD=... cargo test there_and_back -- --ignored`
    #[test]
    #[ignore = "needs the tools in a throwaway data folder"]
    fn a_save_goes_there_and_back() {
        let sky = PathBuf::from(std::env::var("GAMELUNCHER_CLOUD").expect("a folder instead of Google"));
        assert!(std::env::var("GAMELUNCHER_DATA").is_ok_and(|d| !d.is_empty()) && !data::dir().join("library.json").exists(), "never with real games");
        // a game of 2000 that nobody here has: it keeps its one save beside itself
        let (all, name) = (data::dir().join("games"), "Army Men: Sarge's Heroes");
        let home = all.join("Army Men Sarge's Heroes");
        let save = home.join("GameState.dat");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(&save, "level 1").unwrap();
        let mut lib = Library::default();
        (lib.folders, lib.games) = (vec![all], vec![Game { id: 7, name: name.into(), dir: home, ..Default::default() }, Game { id: 8, name: "No Such Game Anywhere 9".into(), ..Default::default() }]);
        data::save(&data::dir().join("library.json"), &lib).unwrap();
        data::save(&data::dir().join("settings.json"), &Settings::default()).unwrap();
        let job = Job::new("test");
        let l = run(None, &job).unwrap();
        assert_eq!((l.games, l.problem.as_str()), (1, ""));
        std::thread::sleep(Duration::from_millis(1100)); // backups are named by the second
        std::fs::write(&save, "level 2").unwrap();
        run(Some(7), &job).unwrap();
        let v = list(7).unwrap();
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v[0].at >= v[1].at && (data::now() - v[0].at).abs() < 60, "{v:?}");
        assert!(list(8).is_err());
        // the older one comes back, and the one it replaces is kept
        std::fs::write(&save, "broken").unwrap();
        restore(7, &v[1]).unwrap();
        assert_eq!(std::fs::read_to_string(&save).unwrap(), "level 1");
        let s = Settings::default();
        assert!(folder(&s).join("before-restore").read_dir().unwrap().count() > 0);
        let s = Settings::default();
        // kept by name: automatic backups never touch it
        std::fs::write(&save, "before the boss").unwrap();
        keep_named(7, "Before the boss").unwrap();
        for n in 0..7 { std::thread::sleep(Duration::from_millis(1100)); std::fs::write(&save, format!("later {n}")).unwrap(); run(Some(7), &job).unwrap(); }
        let mine = list(7).unwrap().into_iter().find(|c| c.kept.is_some()).unwrap();
        assert_eq!(mine.kept.as_ref().unwrap().0, "Before the boss");
        restore(7, &mine).unwrap();
        assert_eq!(std::fs::read_to_string(&save).unwrap(), "before the boss");
        // online: only the newest is there, and a new one takes its place
        data::set_secret(TOKEN, "{}").unwrap(); // the throwaway folder has its own
        let choose = |b: Backup| { let mut l = lib.clone(); l.games[0].backup = b; data::save(&data::dir().join("library.json"), &l).unwrap() };
        let in_cloud = sky.join("saves").join(name.replace(':', "_"));
        let zips = || in_cloud.read_dir().map_or(0, |d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "zip")).count());
        run(Some(7), &job).unwrap();
        assert!(!in_cloud.exists() && sky.join("library").read_dir().unwrap().count() == 1, "off until it is turned on");
        choose(Backup::Online);
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&save, "level 2").unwrap();
        let l = run(Some(7), &job).unwrap();
        assert!(l.each[&7].cloud == l.each[&7].at && zips() == 1, "{l:?}");
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&save, "level 3").unwrap();
        run(Some(7), &job).unwrap();
        assert_eq!(zips(), 1, "replaced");
        assert!(!sky.join("before-restore").exists() && !sky.join("named").exists());
        // a new PC that has nothing
        std::fs::remove_dir_all(folder(&s)).unwrap();
        std::fs::create_dir_all(folder(&s)).unwrap();
        fetch(&job).unwrap();
        std::fs::write(&save, "lost").unwrap();
        let v = list(7).unwrap();
        assert_eq!(v.iter().filter(|c| !c.undo).count(), 1, "only the one that is there is offered: {v:?}");
        restore(7, &v[0]).unwrap();
        assert_eq!(std::fs::read_to_string(&save).unwrap(), "level 3");
        // deleted with all its saves: the save, its backups here, the named ones, and in the cloud
        keep_named(7, "x").unwrap();
        run(Some(7), &job).unwrap();
        assert!(in_cloud.exists(), "Ludusavi's folder name is the game's, with _ for what cannot be in one");
        let f = found(7).unwrap();
        assert!(f.name == name && f.files.iter().any(|p| crate::manage::same(p, &save)), "{:?}", f.files);
        forget(&f).unwrap();
        assert!(!save.exists() && !folder(&s).join("saves").join(name.replace(':', "_")).exists() && !named(&s, name).exists());
        assert!(!in_cloud.exists() && sky.join("library").exists());
        purge("").unwrap();
        assert!(sky.join("saves").exists(), "never more than one game");
        // taking back an older save can itself be taken back
        std::fs::create_dir_all(save.parent().unwrap()).unwrap();
        std::fs::write(&save, "level 3").unwrap();
        run(Some(7), &job).unwrap();
        std::fs::write(&save, "level 4").unwrap();
        restore(7, &list(7).unwrap()[0]).unwrap();
        assert_eq!(std::fs::read_to_string(&save).unwrap(), "level 3");
        restore(7, list(7).unwrap().iter().find(|c| c.undo).unwrap()).unwrap();
        assert_eq!(std::fs::read_to_string(&save).unwrap(), "level 4");
        drop_backups(7, false, true).unwrap();
        assert!(!in_cloud.exists() && last().each[&7].cloud == 0 && last().each[&7].at > 0 && !list(7).unwrap().is_empty());
        drop_backups(7, true, false).unwrap();
        assert!(list(7).unwrap().is_empty() && last().each[&7].at == 0 && save.exists(), "the real save stays");
        choose(Backup::Never);
        run(Some(7), &job).unwrap();
        assert!(list(7).unwrap().is_empty());
        sign_out().unwrap();
    }
}
