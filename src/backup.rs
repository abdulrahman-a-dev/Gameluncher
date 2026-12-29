//! Copies of game saves and of the library, on this PC and in the player's own Google Drive.
//! Ludusavi knows where nearly every game keeps its saves; rclone brings them to Google. Neither ever deletes a save.
//! A game that is set to Google Drive is the same on every PC: the newest save goes up when it was played here, and comes down when it was played elsewhere.
use crate::{data::{self, Settings}, library::{Backup, Game, Library}, net, play, progress::Job, scan, shell, tools::{LUDUSAVI, RCLONE}};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::{BTreeMap, BTreeSet}, ffi::OsStr, io::{BufRead, BufReader, Read}, path::{Path, PathBuf}, process::{Command, Stdio}, sync::{Mutex, atomic::{AtomicBool, Ordering::{Relaxed, SeqCst}}}, time::{Duration, Instant}};

/// How the last one went. `cloud`: it is in Google Drive too.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Last { pub at: i64, pub games: u64, pub cloud: bool, pub problem: String,
    /// Every game by its id.
    pub each: BTreeMap<u32, Kept>,
    /// Only of this run: games that got a newer save from Google Drive, and games another PC keeps there, so this one does too.
    #[serde(skip)] pub took: Vec<u32>, #[serde(skip)] pub adopted: Vec<u32> }
/// What is known about the backups of one game. Times are seconds since 1970, 0 for never.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Kept { /** Ludusavi knows where it saves */ pub known: bool, /** its saves were compared with the backup */ pub checked: i64, /** the newest backup here */ pub at: i64, /** the newest that reached Google Drive */ pub cloud: i64, folder: String, /** the file of the newest backup here */ newest: String,
    /// The file in Google Drive this PC knew last, and the backup here that is the same save.
    agreed: String, base: String,
    /// The file in Google Drive that went on from another save than this PC did: the player has to choose.
    pub asked: String }
impl Kept {
    pub fn in_drive(&self) -> bool { !self.agreed.is_empty() && self.newest == self.base }
    /// When the other save was made.
    pub fn asked_at(&self) -> i64 { stamp(&self.asked) }
}
/// "backup-20261228T235733Z.zip" in seconds since 1970, or 0.
fn stamp(file: &str) -> i64 {
    let d: Vec<char> = file.chars().filter(|c| c.is_ascii_digit()).take(14).collect();
    if d.len() < 14 { return 0 }
    let n = |a: usize, z: usize| d[a..z].iter().collect::<String>();
    data::time(&format!("{}-{}-{}T{}:{}:{}Z", n(0, 4), n(4, 6), n(6, 8), n(8, 10), n(10, 12), n(12, 14))).unwrap_or(0)
}
/// The saves of a game are being replaced by newer ones at this moment: it must not start now.
pub static PUTTING: AtomicBool = AtomicBool::new(false);
struct Putting;
impl Drop for Putting { fn drop(&mut self) { PUTTING.store(false, SeqCst) } }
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

/// Backs up the saves of some games or of all, then the library, then brings this PC and Google Drive to the same saves.
pub fn run(only: Option<&[u32]>, job: &Job) -> Result<Last, String> {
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
        for (g, name) in lib.games.iter().zip(&names) { if only.is_none_or(|ids| ids.contains(&g.id)) && name.as_ref().is_none_or(|n| todo.contains(n)) { l.each.entry(g.id).or_default().checked = now } }
        look(&lib, &s, &names, &mut l)?;
        keep_library(&folder(&s))?;
        l.cloud = false;
        if signed_in() { job.now("Google Drive"); meet(&lib, &s, &names, only, &mut l, job)?; l.cloud = true; }
        Ok(())
    })();
    l.problem = r.as_ref().err().cloned().unwrap_or_default();
    let _ = data::save(&note(), &l);
    r.map(|_| l)
}
/// The names to back up. Two entries of one game share their saves: then the stricter choice counts.
fn wanted(lib: &Library, names: &[Option<String>], only: Option<&[u32]>) -> Vec<String> {
    let never: BTreeSet<&String> = lib.games.iter().zip(names).filter(|x| x.0.backup == Backup::Never).filter_map(|x| x.1.as_ref()).collect();
    lib.games.iter().zip(names).filter(|x| only.is_none_or(|ids| ids.contains(&x.0.id))).filter_map(|x| x.1.clone()).filter(|n| !never.contains(n)).collect()
}
/// Notes which backups there are.
fn look(lib: &Library, s: &Settings, names: &[Option<String>], l: &mut Last) -> Result<(), String> {
    let v = if saves(s).exists() { ludusavi(lib, &["backups".as_ref(), "--api".as_ref(), "--path".as_ref(), saves(s).as_os_str()])? } else { Value::Null };
    l.each.retain(|id, _| lib.games.iter().any(|g| g.id == *id));
    for (g, name) in lib.games.iter().zip(names) {
        let k = l.each.entry(g.id).or_default();
        k.known = name.is_some();
        (k.newest, k.at) = name.as_ref().and_then(|n| versions(&v, n).into_iter().next()).unwrap_or_default();
        if let Some(n) = name { k.folder = v["games"][n]["backupPath"].as_str().and_then(|p| p.rsplit(['/', '\\']).next()).map_or(safe(n), String::from) }
    }
    Ok(())
}
/// Is this game the same on every PC? Chosen here, or chosen on another PC while nothing was chosen here.
fn shared(g: &Game, k: Option<&Kept>, sky: &Sky) -> bool { g.backup == Backup::Online || g.backup == Backup::Here && !g.chosen && k.is_some_and(|k| sky.on.contains(&k.folder)) }
/// Those games, as places in the library. Two entries of one game: the stricter choice counts.
fn online(lib: &Library, names: &[Option<String>], only: Option<&[u32]>, l: &Last, sky: &Sky) -> Vec<usize> {
    let on = |g: &Game| shared(g, l.each.get(&g.id), sky);
    let kept_home: BTreeSet<&String> = lib.games.iter().zip(names).filter(|x| !on(x.0)).filter_map(|x| x.1.as_ref()).collect();
    (0..lib.games.len()).filter(|&i| only.is_none_or(|ids| ids.contains(&lib.games[i].id)) && names[i].as_ref().is_some_and(|n| !kept_home.contains(n))).collect()
}
/// What is in Google Drive: the newest save in each game's folder, and the folders of the games that some PC keeps there.
#[derive(Default)]
struct Sky { newest: BTreeMap<String, String>, on: BTreeSet<String> }
fn sky() -> Result<Sky, String> {
    let mut c = RCLONE.run();
    let there = drive(&mut c)?;
    let o = c.arg("lsjson").arg(there).args(["--recursive", "--files-only", "--no-modtime", "--no-mimetype", "--fast-list", "--include", "/saves/*/*.zip", "--include", "/online/*.json", "--contimeout", "15s", "--retries", "1", "--low-level-retries", "2"]).stdin(Stdio::null()).output().map_err(|e| format!("rclone: {e}"))?;
    // 3: nothing was ever sent
    if o.status.code() == Some(3) { return Ok(Sky::default()) }
    if !o.status.success() { return Err(refused(&String::from_utf8_lossy(&o.stderr))) }
    Ok(read_sky(&serde_json::from_slice(&o.stdout).map_err(|e| e.to_string())?))
}
fn read_sky(v: &Value) -> Sky {
    let mut s = Sky::default();
    for p in v.as_array().into_iter().flatten().filter_map(|f| f["Path"].as_str()) {
        match p.split('/').collect::<Vec<_>>()[..] {
            ["saves", game, file] => { let n = s.newest.entry(game.into()).or_default(); if file > n.as_str() { *n = file.into() } }
            ["online", file] => { s.on.insert(file.trim_end_matches(".json").into()); }
            _ => {}
        }
    }
    s
}
#[derive(Debug, PartialEq)]
enum Next { Nothing, /** the same save on both sides */ Same, Send, Take, /** both went on from different saves */ Ask }
/// `here`: the newest backup on this PC. `there`: the newest in Google Drive. `base` and `agreed`: the two that were the same save the last time.
fn next(here: &str, base: &str, agreed: &str, there: &str) -> Next {
    // nothing here, but this PC knew one before: its saves cannot be seen, or the player deleted the backups
    if here.is_empty() && (there.is_empty() || !agreed.is_empty()) { Next::Nothing }
    else if there == here { if agreed == there && base == here { Next::Nothing } else { Next::Same } }
    else if there.is_empty() { Next::Send }
    else if there == agreed { if here == base { Next::Nothing } else { Next::Send } }
    else if here.is_empty() || !base.is_empty() && here == base { Next::Take }
    else { Next::Ask }
}
/// Brings each shared game to the newest save, wherever that is, and the library to Google Drive.
fn meet(lib: &Library, s: &Settings, names: &[Option<String>], only: Option<&[u32]>, l: &mut Last, job: &Job) -> Result<(), String> {
    let sky = sky()?;
    let (mut send, mut wrong) = (vec![], None);
    for i in online(lib, names, only, l, &sky) {
        let (g, Some(name)) = (&lib.games[i], &names[i]) else { continue };
        if g.backup != Backup::Online { l.adopted.push(g.id) }
        let k = l.each.entry(g.id).or_default();
        if !one_folder(&k.folder) { continue }
        let there = sky.newest.get(&k.folder).cloned().unwrap_or_default();
        // sent before the launcher wrote down which file that was
        if k.agreed.is_empty() && k.cloud > 0 && stamp(&there) == k.cloud { k.agreed = there.clone() }
        k.asked.clear();
        match next(&k.newest, &k.base, &k.agreed, &there) {
            Next::Nothing => {}
            Next::Same => (k.agreed, k.base, k.cloud) = (there, k.newest.clone(), k.at),
            Next::Ask => k.asked = there,
            Next::Send => send.push(i),
            Next::Take => match take(lib, s, g, name, k, &there, job) { Ok(true) => l.took.push(g.id), Ok(false) => {} Err(e) => wrong = Some(format!("{}: {e}", g.name)) },
        }
    }
    let mut c = RCLONE.run();
    let there = drive(&mut c)?;
    c.arg("copy").arg(folder(s).join("library")).arg(format!("{there}/library")).args(["--exclude", "new.zip"]);
    told(c, job)?;
    for i in send { if let Some(k) = l.each.get_mut(&lib.games[i].id) { upload(s, &lib.games[i], k, job)? } }
    wrong.map_or(Ok(()), Err)
}
/// This PC's newest save takes the place of the one in Google Drive.
fn upload(s: &Settings, g: &Game, k: &mut Kept, job: &Job) -> Result<(), String> {
    // nothing here: an empty PC must not empty the one good copy
    if k.newest.is_empty() || !one_folder(&k.folder) || !saves(s).join(&k.folder).join(&k.newest).exists() { return Ok(()) }
    // first where things are on this PC: another one believes it only together with exactly this file
    let mut c = RCLONE.run();
    let there = drive(&mut c)?;
    let mut p = c.arg("rcat").arg(format!("{there}/online/{}.json", k.folder)).args(["--contimeout", "15s", "--retries", "2"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| format!("rclone: {e}"))?;
    let written = std::io::Write::write_all(&mut p.stdin.take().unwrap(), &serde_json::to_vec(&places(g, &k.newest)).unwrap_or_default());
    let o = p.wait_with_output().map_err(|e| e.to_string())?;
    if !o.status.success() || written.is_err() { return Err(refused(&String::from_utf8_lossy(&o.stderr))) }
    let mut c = RCLONE.run();
    let there = drive(&mut c)?;
    // what it replaces goes to Google Drive's trash, where it stays for 30 days
    c.arg("sync").arg(saves(s).join(&k.folder)).arg(format!("{there}/saves/{}", k.folder)).args(["--include", "/mapping.yaml", "--include", &format!("/{}", k.newest), "--delete-excluded"]);
    told(c, job)?;
    (k.cloud, k.agreed, k.base) = (k.at, k.newest.clone(), k.newest.clone());
    k.asked.clear();
    Ok(())
}
/// Where the things are that saves lie beside. They can be elsewhere on another PC.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
struct Places { /** the save this belongs to */ zip: String, home: String, documents: String, game: String, steam: String }
fn places(g: &Game, zip: &str) -> Places {
    use windows::Win32::{System::Com::CoTaskMemFree, UI::Shell::{FOLDERID_Documents, KF_FLAG_DEFAULT, SHGetKnownFolderPath}};
    let documents = unsafe { SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DEFAULT, None).map(|p| { let t = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0.cast())); t }) }.unwrap_or_default();
    Places { zip: zip.into(), home: std::env::var("USERPROFILE").unwrap_or_default(), documents, game: g.dir.display().to_string(), steam: scan::steam_libraries().into_iter().next().unwrap_or_default() }
}
/// From there to here, for all that is not in the same place. The longest first: Documents may lie in the home folder.
fn moves(from: &Places, to: &Places) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = [(&from.home, &to.home), (&from.documents, &to.documents), (&from.game, &to.game), (&from.steam, &to.steam)].into_iter().filter(|(a, b)| !a.is_empty() && !b.is_empty()).map(|(a, b)| (a.replace('\\', "/"), b.replace('\\', "/"))).collect();
    v.sort_by_key(|m| std::cmp::Reverse(m.0.len()));
    if v.iter().all(|(a, b)| a.eq_ignore_ascii_case(b)) { v.clear() }
    v
}
/// Fetches a game's save from Google Drive into `to`, and where things were on the PC it comes from. None: it was changed just now.
fn bring(k: &Kept, zip: &str, to: &Path, job: &Job) -> Result<Option<Places>, String> {
    let mut c = RCLONE.run();
    let there = drive(&mut c)?;
    c.arg("sync").arg(format!("{there}/saves/{}", k.folder)).arg(to).args(["--include", "/mapping.yaml", "--include", &format!("/{zip}")]);
    told(c, job)?;
    let mut c = RCLONE.run();
    let there = drive(&mut c)?;
    let o = c.arg("cat").arg(format!("{there}/online/{}.json", k.folder)).args(["--contimeout", "15s", "--retries", "2"]).stdin(Stdio::null()).output().map_err(|e| format!("rclone: {e}"))?;
    // 3 and 4: it is not there, for a save that was sent before there was such a file
    let p: Places = if o.status.success() { serde_json::from_slice(&o.stdout).unwrap_or_default() } else if matches!(o.status.code(), Some(3 | 4)) { Places { zip: zip.into(), ..Default::default() } } else { return Err(refused(&String::from_utf8_lossy(&o.stderr))) };
    Ok((p.zip == zip && to.join(zip).exists()).then_some(p))
}
const UNSEEN: &str = "its saves on this PC cannot be backed up, so nothing there was replaced";
/// The save in Google Drive takes the place of this PC's. False: not now.
fn take(lib: &Library, s: &Settings, g: &Game, name: &String, k: &mut Kept, there: &str, job: &Job) -> Result<bool, String> {
    if play::any(lib) { return Ok(false) }
    let from = folder(s).join("arriving");
    let _ = std::fs::remove_dir_all(&from);
    let r = (|| {
        let Some(p) = bring(k, there, &from.join(&k.folder), job)? else { return Ok(false) };
        // it may have been started while this was on its way. Whoever comes second sees the other
        PUTTING.store(true, SeqCst);
        let _putting = Putting;
        if play::any(lib) { return Ok(false) }
        let moved = moves(&p, &places(g, ""));
        // a save lies there that Ludusavi does not see: no copy of it could be made first
        if k.newest.is_empty() {
            let v = ludusavi_from(lib, &moved, &["restore".as_ref(), "--preview".as_ref(), "--api".as_ref(), "--path".as_ref(), from.as_os_str(), "--backup".as_ref(), there.as_ref(), name.as_ref()])?;
            if v["games"][name]["files"].as_object().is_some_and(|f| f.values().any(|f| f["change"] == "Different")) { k.agreed = there.into(); return Err(UNSEEN.into()) }
        }
        put_back(lib, s, name, &from, there, &moved)?;
        // now it is also this PC's own newest backup
        keep_saves(lib, &saves(s), std::slice::from_ref(name))?;
        let v = ludusavi(lib, &["backups".as_ref(), "--api".as_ref(), "--path".as_ref(), saves(s).as_os_str(), name.as_ref()])?;
        (k.newest, k.at) = versions(&v, name).into_iter().next().ok_or_else(|| { k.agreed = there.into(); UNSEEN.to_string() })?;
        (k.agreed, k.base, k.cloud, k.checked) = (there.into(), k.newest.clone(), stamp(there), data::now());
        k.asked.clear();
        Ok(true)
    })();
    let _ = std::fs::remove_dir_all(from);
    r
}
/// Games for which this PC and Google Drive differ. One question to Google, and nothing is changed.
fn news(lib: &Library) -> Result<Vec<u32>, String> {
    let mut l = last();
    // games that were just added
    if lib.games.iter().any(|g| l.each.get(&g.id).is_none_or(|k| k.known && k.folder.is_empty())) { survey()?; l = last() }
    let sky = sky()?;
    Ok(lib.games.iter().filter(|g| l.each.get(&g.id).is_some_and(|k| {
        let there = sky.newest.get(&k.folder).map_or("", |t| t);
        k.known && shared(g, Some(k), &sky) && (g.backup != Backup::Online || there != k.asked || there.is_empty()) && !matches!(next(&k.newest, &k.base, &k.agreed, there), Next::Nothing)
    })).map(|g| g.id).collect())
}
/// Asks Google Drive whether another PC sent something newer, and does what is to do. None: nothing was.
pub fn sync() -> Result<Option<Last>, String> {
    let lib: Library = data::load(&data::dir().join("library.json"));
    if play::any(&lib) { return Ok(None) }
    let ids = news(&lib)?;
    if ids.is_empty() { return Ok(None) }
    run(Some(&ids), &Job::new("Google Drive")).map(Some)
}
/// Two different saves: the player chose this PC's (`mine`) or Google Drive's. The other one is kept by name.
pub fn choose(id: u32, mine: bool, job: &Job) -> Result<(), String> {
    let _turn = Turn::wait().ok_or("another backup does not end")?;
    let (s, lib): (Settings, Library) = (data::load(&data::dir().join("settings.json")), data::load(&data::dir().join("library.json")));
    let (mut l, i) = (last(), lib.games.iter().position(|g| g.id == id).ok_or("It is not in the library")?);
    let name = titles(&lib, &[&lib.games[i]])?.remove(0).ok_or("Ludusavi does not know this game")?;
    let k = l.each.entry(id).or_default();
    let there = k.asked.clone();
    if there.is_empty() || !one_folder(&k.folder) { return Ok(()) }
    if mine {
        let dir = named(&s, &name).join(stamp(&there).to_string());
        let r = bring(k, &there, &dir.join(&k.folder), job).and_then(|p| p.ok_or("it changed just now. Try again".into())).and_then(|p| data::save(&dir.join("places.json"), &p).and_then(|_| std::fs::write(dir.join("name.txt"), "From Google Drive")).map_err(|e| e.to_string()));
        if r.is_err() { let _ = std::fs::remove_dir_all(&dir); }
        r?;
        upload(&s, &lib.games[i], k, job)?;
    } else {
        if play::any(&lib) { return Err("close the game first".into()) }
        keep_named(id, "From this PC")?;
        if !take(&lib, &s, &lib.games[i], &name, k, &there, job)? { return Err("it changed just now. Try again".into()) }
    }
    data::save(&note(), &l).map_err(|e| e.to_string())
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
    let first = l.each.is_empty();
    let names = titles(&lib, &lib.games.iter().collect::<Vec<_>>())?;
    look(&lib, &s, &names, &mut l)?;
    if first && l.problem.is_empty() { let at = l.at; for k in l.each.values_mut().filter(|k| k.checked == 0) { k.checked = at } }
    // the last one took the whole folder along
    if first && l.cloud { for k in l.each.values_mut() { k.cloud = k.at } }
    data::save(&note(), &l).map_err(|e| e.to_string())
}
/// Goes on when the launcher has closed.
pub fn send() { if let Ok(me) = std::env::current_exe() { let _ = Command::new(me).arg("--backup").spawn(); } }
/// For the programs without a window: how it went is only noted.
pub fn quiet(only: Option<u32>) { let s: Settings = data::load(&data::dir().join("settings.json")); if s.backup && LUDUSAVI.here() { let _ = run(only.as_ref().map(std::slice::from_ref), &Job::new("Backup")); } }

// ---- Ludusavi

fn ludusavi(lib: &Library, args: &[&OsStr]) -> Result<Value, String> { ludusavi_from(lib, &[], args) }
/// `moves`: what lay in the first folder on another PC belongs into the second on this one.
fn ludusavi_from(lib: &Library, moves: &[(String, String)], args: &[&OsStr]) -> Result<Value, String> {
    let usual = data::dir().join("tools/ludusavi-settings");
    // settings of its own: someone else may be asking something at the same time
    let home = if moves.is_empty() { usual.clone() } else { usual.with_file_name("ludusavi-settings-moved") };
    let roots: Vec<Value> = scan::steam_libraries().iter().map(|p| json!({ "store": "steam", "path": p })).chain(lib.folders.iter().map(|p| json!({ "store": "other", "path": p }))).collect();
    // a folder may be called anything: Ludusavi only knows the names the makers gave
    let known = TITLES.lock().map(|t| t.clone()).unwrap_or_default();
    let mut own: BTreeMap<&String, BTreeSet<String>> = BTreeMap::new();
    for g in lib.games.iter().filter(|g| g.dir.parent().is_some_and(|p| lib.folders.iter().any(|f| f == p))) { if let (Some(t), Some(n)) = (known.get(&g.id), g.dir.file_name()) { own.entry(t).or_default().insert(n.to_string_lossy().into_owned()); } }
    // the folders the player pointed at, beside whatever Ludusavi knows itself
    let mut files: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for g in &lib.games { if let Some(d) = &g.save_dir { files.entry(known.get(&g.id).unwrap_or(&g.name).clone()).or_default().insert(d.to_string_lossy().replace('\\', "/").replace('[', "[[]")); } }
    let names: BTreeSet<&String> = own.keys().copied().chain(files.keys()).collect();
    let own: Vec<Value> = names.into_iter().map(|n| json!({ "name": n, "integration": "extend", "installDir": own.get(n), "files": files.get(n) }))
        .map(|mut v| { v.as_object_mut().unwrap().retain(|_, x| !x.is_null()); v }).collect();
    // JSON is also YAML
    let c = json!({ "release": { "check": false }, "manifest": { "enable": true }, "roots": roots, "customGames": own, "redirects": moves.iter().map(|(a, b)| json!({ "kind": "restore", "source": a, "target": b })).collect::<Vec<_>>(), "cloud": { "synchronize": false },
        "backup": { "path": home.join("unused"), "format": { "chosen": "zip" }, "retention": { "full": 5, "differential": 0 } }, "restore": { "path": home.join("unused") } });
    std::fs::create_dir_all(&home).and_then(|_| std::fs::write(home.join("config.yaml"), c.to_string())).map_err(|e| e.to_string())?;
    if !moves.is_empty() { for f in ["manifest.yaml", "cache.yaml"] { let _ = std::fs::copy(usual.join(f), home.join(f)); } }
    let o = LUDUSAVI.run().arg("--config").arg(&home).args(["--try-manifest-update", "--no-interactive"]).args(args).stdin(Stdio::null()).output().map_err(|e| format!("Ludusavi: {e}"))?;
    // some games failing is no reason to say nothing about the others
    serde_json::from_slice(&o.stdout).map_err(|_| { let e = String::from_utf8_lossy(&o.stderr); format!("Ludusavi: {}", e.lines().find(|l| !l.trim().is_empty()).unwrap_or("no answer")) })
}
/// What Ludusavi calls each game, by the game's id. It gives the names first, and then needs them itself.
static TITLES: Mutex<BTreeMap<u32, String>> = Mutex::new(BTreeMap::new());
/// What Ludusavi calls each game, None for those it does not know.
fn titles(lib: &Library, games: &[&Game]) -> Result<Vec<Option<String>>, String> {
    if games.is_empty() { return Ok(vec![]) }
    let ask: Vec<Value> = games.iter().map(|g| json!({ "findTitle": match g.steam { Some(id) => json!({ "names": [], "steamId": id }), None => json!({ "names": [g.name], "normalized": true }) } })).collect();
    let v = ludusavi(lib, &["api".as_ref(), json!({ "requests": ask }).to_string().as_ref()])?;
    let names: Vec<Option<String>> = (0..games.len()).map(|i| v["responses"][i]["findTitle"]["titles"][0].as_str().map(String::from).or_else(|| games[i].save_dir.is_some().then(|| games[i].name.clone()))).collect();
    if let Ok(mut t) = TITLES.lock() { for (g, n) in games.iter().zip(&names) { match n { Some(n) => { t.insert(g.id, n.clone()); } None => { t.remove(&g.id); } } } }
    Ok(names)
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
pub struct Found { pub name: String, pub files: Vec<PathBuf>, pub keys: Vec<String>, /** the folder the player chose */ pub own: Option<PathBuf> }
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
    Ok(Found { files: keys("files").iter().map(|p| PathBuf::from(p.replace('/', "\\"))).collect(), keys: keys("registry"), name, own: all[i].save_dir.clone() })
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
    // what lies in a folder the player chose is never deleted: it may hold more than saves
    for p in f.files.iter().filter(|p| p.is_absolute() && !crate::manage::inside(p, &windows) && !f.own.as_ref().is_some_and(|d| crate::manage::inside(p, d))) {
        let _ = std::fs::remove_file(p);
        // folders it leaves empty go too; one with anything in it stays
        for d in p.ancestors().skip(1).take(2) { if std::fs::remove_dir(d).is_err() { break } }
    }
    for k in f.keys.iter().filter_map(|k| own_key(k)) {
        use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, &windows::core::HSTRING::from(k)) };
    }
    let _ = std::fs::remove_dir_all(named(&s, &f.name));
    remove(&lib, &s, &f.name, true, signed_in())?;
    if f.own.as_ref().is_some_and(|d| d.exists()) { return Err("the save folder you chose was left as it is".into()) }
    Ok(())
}
/// A folder that holds one game's saves, from what was pasted or picked. One that holds much more is refused: all of it would be copied.
pub fn save_folder(g: &Game, lib: &Library, typed: &str) -> Result<PathBuf, String> {
    let p = PathBuf::from(typed.trim().trim_matches('"').trim());
    if !p.is_absolute() || !p.exists() { return Err("There is no such folder".into()) }
    let p = if p.is_file() { p.parent().map(Path::to_path_buf).unwrap_or(p) } else { p };
    let var = |v: &str| std::env::var_os(v).map(PathBuf::from).unwrap_or_default();
    let home = var("USERPROFILE");
    let mut wide: Vec<PathBuf> = ["Documents", "Documents/My Games", "Desktop", "Downloads", "Saved Games", "AppData/LocalLow"].iter().map(|x| home.join(x)).collect();
    wide.extend(["APPDATA", "LOCALAPPDATA", "ProgramData", "ProgramFiles", "ProgramFiles(x86)", "SystemRoot", "PUBLIC"].map(var));
    wide.extend([home, PathBuf::from(places(g, "").documents), g.dir.clone()]);
    wide.extend(lib.folders.iter().cloned());
    wide.extend(scan::steam_libraries().iter().map(PathBuf::from));
    let holds = |w: &PathBuf| !w.as_os_str().is_empty() && (crate::manage::same(w, &p) || crate::manage::inside(w, &p));
    if p.parent().is_none() || crate::manage::inside(&p, &var("SystemRoot")) || wide.iter().any(holds) { return Err("That folder holds much more than this game's saves. Choose the game's own save folder".into()) }
    Ok(p)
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
    for (i, k) in &mut l.each { if *i == id || !folder.is_empty() && k.folder == folder { if here { (k.at, k.newest) = (0, String::new()) } if online { k.cloud = 0; for t in [&mut k.agreed, &mut k.base, &mut k.asked] { t.clear() } } } }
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
    let _ = c.arg("deletefile").arg(format!("{there}/online/{name}.json")).args(["--contimeout", "15s", "--retries", "2"]).stdin(Stdio::null()).output();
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
    let (from, moved) = match &which.kept {
        // one that came from another PC
        Some((_, dir)) => (dir.clone(), if dir.join("places.json").exists() { lib.games.iter().find(|g| g.id == id).map_or(vec![], |g| moves(&data::load(&dir.join("places.json")), &places(g, ""))) } else { vec![] }),
        None if which.undo => (folder(&s).join("before-restore"), vec![]), None => (saves(&s), vec![]),
    };
    put_back(&lib, &s, &name, &from, &which.name, &moved)
}
/// The saves there are now are kept in `before-restore` first; if that fails, nothing is replaced.
fn put_back(lib: &Library, s: &Settings, name: &String, from: &Path, zip: &str, moved: &[(String, String)]) -> Result<(), String> {
    keep_saves(lib, &folder(s).join("before-restore"), std::slice::from_ref(name))?;
    let v = ludusavi_from(lib, moved, &["restore".as_ref(), "--api".as_ref(), "--force".as_ref(), "--path".as_ref(), from.as_os_str(), "--backup".as_ref(), zip.as_ref(), name.as_ref()])?;
    if v["overall"]["processedGames"].as_u64().unwrap_or(0) == 0 || v["errors"].is_object() { return Err("Ludusavi could not put it back".into()) }
    Ok(())
}

// ---- the library

/// A small zip file that Settings > App > Restore reads. One a day, the last ten stay.
fn keep_library(to: &Path) -> Result<(), String> {
    let (dir, home) = (to.join("library"), data::dir());
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let (file, new) = (dir.join(format!("Gameluncher {} {}.zip", data::today(), std::env::var("COMPUTERNAME").unwrap_or_default())), dir.join("new.zip"));
    let mut args: Vec<&OsStr> = vec!["-a".as_ref(), "-cf".as_ref(), new.as_os_str(), "-C".as_ref(), home.as_os_str()];
    args.extend(["library.json", "settings.json", "themes"].iter().filter(|n| home.join(n).exists()).map(|n| AsRef::<OsStr>::as_ref(*n)));
    shell::tar(&args).and_then(|_| std::fs::rename(&new, &file).map_err(|e| e.to_string())).map_err(|e| format!("the library: {e}"))?;
    for p in libraries(to).iter().skip(10) { let _ = std::fs::remove_file(p); }
    Ok(())
}
/// The copies of the library in this folder, the newest first.
pub fn libraries(to: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(to.join("library")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Gameluncher 20"))).collect();
    v.sort_by(|a, b| b.cmp(a));
    v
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
    if s.success() { Ok(()) } else { Err(refused(&why)) }
}
/// Does Google Drive answer?
pub fn reach() -> Result<(), String> { sky().map(|_| ()) }
/// The copies of the library that other PCs sent.
pub fn fetch_libraries() -> Result<(), String> {
    let to = folder(&data::load(&data::dir().join("settings.json"))).join("library");
    let mut c = RCLONE.run();
    let there = drive(&mut c)?;
    let o = c.arg("copy").arg(format!("{there}/library")).arg(&to).args(["--exclude", "new.zip", "--max-age", "60d", "--update", "--contimeout", "15s", "--retries", "1"]).stdin(Stdio::null()).output().map_err(|e| format!("rclone: {e}"))?;
    if o.status.success() || o.status.code() == Some(3) { Ok(()) } else { Err(refused(&String::from_utf8_lossy(&o.stderr))) }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// With the real Ludusavi, in a data folder of its own: `GAMELUNCHER_DATA=... SAVES_OF_A_REAL_GAME=... cargo test --release chosen_folder -- --ignored`
    #[test]
    #[ignore = "needs Ludusavi"]
    fn chosen_folder() {
        assert!(std::env::var_os("GAMELUNCHER_DATA").is_some(), "never on the real library");
        let made = data::dir().join("made up [save]");
        std::fs::create_dir_all(&made).unwrap();
        std::fs::write(made.join("slot.sav"), "one").unwrap();
        let mut lib = Library::default();
        let real = std::env::var_os("SAVES_OF_A_REAL_GAME").map(PathBuf::from);
        lib.games = vec![Game { id: 1, name: "Zz Made Up Game".into(), dir: data::dir().join("game"), ..Default::default() }];
        if let Some(d) = &real { lib.games.push(Game { id: 2, name: "BOOST VECTOR EX".into(), steam: Some(3832030), dir: data::dir().join("game2"), save_dir: Some(d.clone()), ..Default::default() }) }
        for wrong in ["", "Z:\\no such", "C:\\", &std::env::var("USERPROFILE").unwrap(), &std::env::var("APPDATA").unwrap()] { assert!(save_folder(&lib.games[0], &lib, wrong).is_err(), "{wrong}") }
        lib.games[0].save_dir = Some(save_folder(&lib.games[0], &lib, &format!("\"{}\"", made.display())).unwrap());
        data::save(&data::dir().join("library.json"), &lib).unwrap();
        let l = run(None, &Job::new("")).unwrap();
        for g in &lib.games { assert!(l.each[&g.id].known && l.each[&g.id].at > 0, "{}: {:?}", g.name, l.each[&g.id]) }
        let first = list(1).unwrap().remove(0);
        std::fs::write(made.join("slot.sav"), "two").unwrap();
        restore(1, &first).unwrap();
        assert_eq!(std::fs::read_to_string(made.join("slot.sav")).unwrap(), "one");
        forget(&found(1).unwrap()).unwrap_err();
        assert!(made.join("slot.sav").exists(), "a chosen folder is never emptied");
    }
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
        assert_eq!(wanted(&lib, &names, Some(&[2])), ["B"]);
        assert!(wanted(&lib, &names, Some(&[3])).is_empty());
        let mut l = Last::default();
        assert_eq!(online(&lib, &names, None, &l, &Sky::default()), [0], "only what was turned on, and not a game that is also here as \"Never\"");
        // turned on at another PC
        l.each.insert(2, Kept { folder: "B".into(), ..Default::default() });
        let sky = read_sky(&json!([{ "Path": "online/B.json" }, { "Path": "saves/B/backup-1.zip" }, { "Path": "saves/B/backup-3.zip" }, { "Path": "saves/B/backup-2.zip" }]));
        assert_eq!(sky.newest["B"], "backup-3.zip");
        assert_eq!(online(&lib, &names, None, &l, &sky), [0, 1]);
        lib.games[1].chosen = true;
        assert_eq!(online(&lib, &names, None, &l, &sky), [0], "but not when the player chose otherwise here");
        assert_eq!(serde_json::from_str::<Backup>("\"Drive\"").unwrap(), Backup::Here, "what went online by itself now stays here");
    }
    #[test]
    fn the_newest_save_wins_and_two_different_ones_ask() {
        // here, the backup that was the same, the one in Drive this PC knew, what is there now
        for (what, want) in [(["", "", "", ""], Next::Nothing), (["a", "", "", ""], Next::Send), (["", "", "", "x"], Next::Take), (["a", "", "", "a"], Next::Same),
            (["a", "a", "a", "a"], Next::Nothing), (["a", "", "a", "a"], Next::Same), (["b", "a", "x", "x"], Next::Send), (["a", "a", "x", "x"], Next::Nothing), (["a", "a", "x", "y"], Next::Take),
            (["b", "a", "x", "y"], Next::Ask), (["a", "", "", "y"], Next::Ask), (["", "a", "x", "x"], Next::Nothing), (["", "", "x", "y"], Next::Nothing), (["a", "a", "x", ""], Next::Send)] {
            assert_eq!(next(what[0], what[1], what[2], what[3]), want, "{what:?}")
        }
        assert_eq!((stamp("backup-19700102T000001Z.zip"), stamp("backup-20261228T235733Z.zip"), stamp("x.zip")), (86401, data::time("2026-12-28T23:57:33Z").unwrap(), 0));
        let p = |home: &str, documents: &str| Places { home: home.into(), documents: documents.into(), ..Default::default() };
        assert!(moves(&p("C:\\Users\\a", "D:\\Docs"), &p("c:\\users\\A", "D:\\Docs")).is_empty());
        assert_eq!(moves(&p("C:\\Users\\a", "C:\\Users\\a\\Documents"), &p("C:\\Users\\b", "D:\\Docs")), [("C:/Users/a/Documents".to_string(), "D:/Docs".to_string()), ("C:/Users/a".into(), "C:/Users/b".into())]);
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
        run(Some(&[7]), &job).unwrap();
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
        for n in 0..7 { std::thread::sleep(Duration::from_millis(1100)); std::fs::write(&save, format!("later {n}")).unwrap(); run(Some(&[7]), &job).unwrap(); }
        let mine = list(7).unwrap().into_iter().find(|c| c.kept.is_some()).unwrap();
        assert_eq!(mine.kept.as_ref().unwrap().0, "Before the boss");
        restore(7, &mine).unwrap();
        assert_eq!(std::fs::read_to_string(&save).unwrap(), "before the boss");
        // online: only the newest is there, and a new one takes its place
        data::set_secret(TOKEN, "{}").unwrap(); // the throwaway folder has its own
        let set_to = |b: Backup| { let mut l = lib.clone(); l.games[0].backup = b; data::save(&data::dir().join("library.json"), &l).unwrap() };
        let in_cloud = sky.join("saves").join(name.replace(':', "_"));
        let zips = || in_cloud.read_dir().map_or(0, |d| d.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "zip")).count());
        run(Some(&[7]), &job).unwrap();
        assert!(!in_cloud.exists() && sky.join("library").read_dir().unwrap().count() == 1, "off until it is turned on");
        set_to(Backup::Online);
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&save, "level 2").unwrap();
        let l = run(Some(&[7]), &job).unwrap();
        assert!(l.each[&7].cloud == l.each[&7].at && zips() == 1, "{l:?}");
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&save, "level 3").unwrap();
        run(Some(&[7]), &job).unwrap();
        assert_eq!(zips(), 1, "replaced");
        assert!(!sky.join("before-restore").exists() && !sky.join("named").exists());
        assert!(sky.join("online").read_dir().unwrap().count() == 1 && news(&data::load(&data::dir().join("library.json"))).unwrap().is_empty(), "nothing to do now");
        // another PC, where the game lies elsewhere: it was never turned on there, and has no saves
        let other = data::dir().join("elsewhere");
        let (there, theirs) = (other.join("Army Men"), other.join("Army Men").join("GameState.dat"));
        let pc = |second: bool| {
            let mut l = lib.clone();
            l.games[0].backup = if second { Backup::Here } else { Backup::Online };
            if second { l.games[0].dir = there.clone(); l.folders = vec![other.clone()] }
            data::save(&data::dir().join("library.json"), &l).unwrap();
        };
        let (mine_at, theirs_at) = (data::dir().join("pc1"), data::dir().join("pc2"));
        // each PC has its own backups and notes
        let leave = |to: &Path| { std::fs::create_dir_all(to).unwrap(); std::fs::rename(folder(&s), to.join("backups")).unwrap(); std::fs::rename(note(), to.join("backup.json")).unwrap(); let _ = std::fs::remove_file(note().with_extension("bak")); };
        let enter = |from: &Path| { std::fs::rename(from.join("backups"), folder(&s)).unwrap(); std::fs::rename(from.join("backup.json"), note()).unwrap() };
        std::fs::create_dir_all(&there).unwrap();
        leave(&mine_at);
        std::fs::rename(save.parent().unwrap(), data::dir().join("away")).unwrap();
        pc(true);
        let l = sync().unwrap().expect("something new");
        assert_eq!((l.took.clone(), l.adopted.clone()), (vec![7], vec![7]));
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "level 3", "in the folder of this PC");
        assert!(!save.exists() && l.each[&7].in_drive());
        assert!(sync().is_ok_and(|x| x.is_none_or(|l| l.took.is_empty())) && zips() == 1);
        // played there, then the first PC opens
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&theirs, "level 4").unwrap();
        run(Some(&[7]), &job).unwrap();
        leave(&theirs_at);
        std::fs::rename(&there, data::dir().join("away2")).unwrap();
        std::fs::rename(data::dir().join("away"), save.parent().unwrap()).unwrap();
        enter(&mine_at);
        pc(false);
        assert_eq!(sync().unwrap().unwrap().took, [7]);
        assert_eq!(std::fs::read_to_string(&save).unwrap(), "level 4");
        assert!(sync().unwrap().is_none(), "and then there is nothing to do");
        // both were played: nothing is replaced until the player says so
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&save, "level 5 here").unwrap();
        run(Some(&[7]), &job).unwrap();
        leave(&mine_at);
        std::fs::rename(save.parent().unwrap(), data::dir().join("away")).unwrap();
        std::fs::rename(data::dir().join("away2"), &there).unwrap();
        enter(&theirs_at);
        pc(true);
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&theirs, "level 5 there").unwrap();
        let l = run(Some(&[7]), &job).unwrap();
        assert!(!l.each[&7].asked.is_empty() && l.took.is_empty() && std::fs::read_to_string(&theirs).unwrap() == "level 5 there", "{l:?}");
        choose(7, false, &job).unwrap();
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "level 5 here");
        let kept = list(7).unwrap().into_iter().find(|c| c.kept.as_ref().is_some_and(|k| k.0 == "From this PC")).unwrap();
        restore(7, &kept).unwrap();
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "level 5 there", "the other one is not lost");
        // once more, and now this PC's is the right one
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&theirs, "level 6 there").unwrap();
        run(Some(&[7]), &job).unwrap();
        leave(&theirs_at);
        std::fs::rename(&there, data::dir().join("away2")).unwrap();
        std::fs::rename(data::dir().join("away"), save.parent().unwrap()).unwrap();
        enter(&mine_at);
        pc(false);
        std::thread::sleep(Duration::from_millis(1100));
        std::fs::write(&save, "level 6 here").unwrap();
        run(Some(&[7]), &job).unwrap();
        choose(7, true, &job).unwrap();
        assert!(last().each[&7].in_drive() && last().each[&7].asked.is_empty() && std::fs::read_to_string(&save).unwrap() == "level 6 here");
        let kept = list(7).unwrap().into_iter().find(|c| c.kept.as_ref().is_some_and(|k| k.0 == "From Google Drive")).unwrap();
        restore(7, &kept).unwrap();
        assert_eq!(std::fs::read_to_string(&save).unwrap(), "level 6 there", "from the other PC's folder into this one's");
        let _ = std::fs::remove_dir_all(named(&s, name));
        // deleted with all its saves: the save, its backups here, the named ones, and in the cloud
        keep_named(7, "x").unwrap();
        run(Some(&[7]), &job).unwrap();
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
        run(Some(&[7]), &job).unwrap();
        std::fs::write(&save, "level 4").unwrap();
        restore(7, &list(7).unwrap()[0]).unwrap();
        assert_eq!(std::fs::read_to_string(&save).unwrap(), "level 3");
        restore(7, list(7).unwrap().iter().find(|c| c.undo).unwrap()).unwrap();
        assert_eq!(std::fs::read_to_string(&save).unwrap(), "level 4");
        drop_backups(7, false, true).unwrap();
        assert!(!in_cloud.exists() && last().each[&7].cloud == 0 && last().each[&7].at > 0 && !list(7).unwrap().is_empty());
        drop_backups(7, true, false).unwrap();
        assert!(list(7).unwrap().is_empty() && last().each[&7].at == 0 && save.exists(), "the real save stays");
        set_to(Backup::Never);
        run(Some(&[7]), &job).unwrap();
        assert!(list(7).unwrap().is_empty());
        sign_out().unwrap();
    }
}
