//! Starting a game, and the tiny watcher that stays while it runs: no window, no graphics, asleep nearly all the time.
//! Each time played is one small file in `sessions`, so nothing is lost when the power goes, and the launcher
//! and the watcher never write the same file.
use crate::{data, library::{Game, Library}};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering::{Relaxed, SeqCst}}, time::{Duration, Instant}};
use windows::{Win32::{Foundation::*, Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow}, System::{Com::*, Diagnostics::ToolHelp::*, Threading::*}, UI::{Shell::*, WindowsAndMessaging::*}}, core::{HSTRING, PCWSTR, PWSTR}};

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Session { pub game: u32, pub began: i64, pub seconds: u64, pub done: bool, pub watcher: u32, /** its window, once there is one */ pub window: i64, /** that is gone, but its programs still end */ pub closing: bool, /** why it did not start */ pub problem: String }

fn folder() -> PathBuf { data::dir().join("sessions") }

/// `gameluncher --watch ID`: starts the game, counts the time, and brings the launcher back.
pub fn watch(id: u32, come_back: bool) {
    let lib: Library = data::load(&data::dir().join("library.json"));
    let Some(g) = lib.games.iter().find(|g| g.id == id) else { return };
    let mut s = Session { game: id, began: data::now(), watcher: std::process::id(), ..Default::default() };
    let _ = std::fs::create_dir_all(folder());
    let file = folder().join(format!("{}-{id}.json", s.began));
    let back = || if come_back && let Ok(me) = std::env::current_exe() { let _ = std::process::Command::new(me).arg("--back").spawn(); };
    let save = |s: &Session| { if let Err(e) = data::save(&file, s) { data::log(&format!("could not save the time played: {e}")) } };
    save(&s);
    // a folder that holds many games says nothing about which one runs: then only the program itself counts
    let shared = g.dir.parent().is_none() || lib.folders.contains(&g.dir) || g.dir.as_os_str().is_empty();
    let ours = |p: &Path| if shared { g.exe.as_deref().is_some_and(|e| same(e, p)) } else { inside(p, &g.dir) };
    match start(g) {
        Err(e) => s.problem = e,
        Ok(()) => follow(&ours, &mut s, &save, &back),
    }
    lowest(false);
    s.done = true;
    save(&s);
    if !come_back { crate::backup::quiet(Some(id)) }
    if !s.closing { back() }
}

/// From the first program of the game to its last one. The player sees windows, not programs: the game is open when its window is there,
/// and over when that is gone, although some games need long after that to end, or leave a crash reporter behind.
fn follow(ours: &dyn Fn(&Path) -> bool, s: &mut Session, save: &dyn Fn(&Session), back: &dyn Fn()) {
    let secs = |t: Instant| t.elapsed().as_secs_f32();
    let (from, mut tick, mut saved, mut looked) = (Instant::now(), Instant::now(), Instant::now(), Instant::now());
    let (mut ran, mut played, mut small, mut gone): (bool, f64, Option<Instant>, Option<Instant>) = (false, 0., None, None);
    // the game's window, since when, and the programs that ran beside it
    let (mut now, mut was): (Option<Shown>, Option<(bool, Instant, Vec<u32>)>) = (None, None);
    let mut ids = running(ours);
    loop {
        // a PC that slept in between did not play
        if now.is_some() || was.is_none() && !ids.is_empty() { played += tick.elapsed().as_secs_f64().min(5.) }
        tick = Instant::now();
        s.seconds = played.round() as u64;
        if saved.elapsed() > Duration::from_secs(60) { saved = Instant::now(); save(s) }
        if !now.as_ref().is_some_and(|w| w.there()) {
            if now.take().is_some() || !ids.is_empty() || secs(looked) > 0.4 { ids = running(ours); looked = Instant::now() }
            ran |= !ids.is_empty();
            let w = shown(&ids);
            // a picture while loading is not the game yet. Some launchers have no title bar either: after a while they count
            if w.as_ref().is_some_and(|w| !w.real) { small.get_or_insert_with(Instant::now); } else { small = None }
            now = w.filter(|w| w.real || small.is_some_and(|t| secs(t) > 4.));
            if let Some(w) = &now {
                let first = was.is_none();
                (gone, was) = (None, Some((w.covers, Instant::now(), ids.clone())));
                (s.window, s.closing) = (w.at as i64, false);
                save(s);
                if first { lowest(true); unsafe { let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX); } }
            } else if let Some((covers, since, beside)) = &was {
                let t = *gone.get_or_insert_with(Instant::now);
                // a small window that was there only for a moment can be a launcher that starts the game next
                if ids.is_empty() { if s.closing || secs(t) > if *covers || (t - *since).as_secs() > 30 { 0.6 } else { 4. } { break } }
                // only what ran beside the window is left: the game is ending. A new program beside a small window may still open one
                else if s.closing { if secs(t) > 60. { break } }
                else if secs(t) > 1.5 && (*covers || ids.iter().all(|i| beside.contains(i))) || secs(t) > 15. { s.closing = true; save(s); lowest(false); back() }
            } else if ids.is_empty() {
                // a program that hands over to the next one leaves a gap
                if ran { if secs(*gone.get_or_insert_with(Instant::now)) > 8. { break } }
                else if secs(from) > 60. { s.problem = "nothing started within a minute".into(); break }
            } else { gone = None }
        }
        std::thread::sleep(Duration::from_millis(if was.is_none() && secs(from) > 120. { 2000 } else if now.is_some() { 300 } else { 150 }));
    }
}

/// A window of the game. `real`: it has a title bar or covers the screen.
struct Shown { at: usize, real: bool, covers: bool }
impl Shown { fn there(&self) -> bool { let h = HWND(self.at as _); unsafe { IsWindow(Some(h)).as_bool() && IsWindowVisible(h).as_bool() } } }
fn shown(ids: &[u32]) -> Option<Shown> {
    struct Look<'a> { ids: &'a [u32], best: Option<Shown> }
    unsafe extern "system" fn one(h: HWND, l: LPARAM) -> windows::core::BOOL {
        unsafe {
            let (look, mut id, mut r) = (&mut *(l.0 as *mut Look), 0, RECT::default());
            GetWindowThreadProcessId(h, Some(&mut id));
            if !look.ids.contains(&id) || !IsWindowVisible(h).as_bool() || GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 { return true.into() }
            let _ = GetWindowRect(h, &mut r);
            let (w, t, mut m) = (r.right - r.left, r.bottom - r.top, MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() });
            let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
            let covers = w >= m.rcMonitor.right - m.rcMonitor.left && t >= m.rcMonitor.bottom - m.rcMonitor.top;
            let real = covers || IsIconic(h).as_bool() || GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0 && w >= 320 && t >= 200;
            if real || w >= 200 && t >= 100 && look.best.is_none() { look.best = Some(Shown { at: h.0 as usize, real, covers }) }
            (!real).into()
        }
    }
    let mut look = Look { ids, best: None };
    if !ids.is_empty() { unsafe { let _ = EnumWindows(Some(one), LPARAM(&raw mut look as isize)); } }
    look.best
}

/// How far a game is that was started at `from`.
#[derive(Debug, PartialEq)]
pub enum Opening { Waiting, Open(i64), Over }
pub fn opening(id: u32, from: i64) -> Opening {
    let (over, _) = sessions();
    if over.iter().any(|(_, s)| s.game == id && s.began >= from) { return Opening::Over }
    match all().find(|(_, s)| s.game == id && s.began >= from) { Some((_, s)) if s.window != 0 => Opening::Open(s.window), _ => Opening::Waiting }
}
/// The game whose window is gone while its programs still end.
pub fn closing() -> Option<u32> { let on = sessions().1; all().find(|(_, s)| s.closing && on.contains(&s.game)).map(|(_, s)| s.game) }
/// Gives the keyboard to the game, if the launcher has it.
pub fn to_front(window: i64) {
    unsafe {
        let mut id = 0;
        GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut id));
        if id == GetCurrentProcessId() { let _ = SetForegroundWindow(HWND(window as _)); }
    }
}

fn same(a: &Path, b: &Path) -> bool { a.as_os_str().eq_ignore_ascii_case(b.as_os_str()) }
fn inside(p: &Path, dir: &Path) -> bool {
    let mut p = p.components();
    dir.components().all(|d| p.next().is_some_and(|c| c.as_os_str().eq_ignore_ascii_case(d.as_os_str()))) && p.next().is_some()
}

/// Every running program that belongs to the game.
fn running(ours: &dyn Fn(&Path) -> bool) -> Vec<u32> {
    let (mut out, me) = (vec![], std::process::id());
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return out };
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(all, &mut e).is_ok();
        while more {
            if e.th32ProcessID != me && path_of(e.th32ProcessID).is_some_and(|p| ours(&p)) { out.push(e.th32ProcessID) }
            more = Process32NextW(all, &mut e).is_ok();
        }
        let _ = CloseHandle(all);
    }
    out
}
fn path_of(id: u32) -> Option<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, id).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(&b[..n as usize])))
    }
}
/// Is a program from this folder running?
pub fn busy(dir: &Path) -> bool { !running(&|p| inside(p, dir)).is_empty() }
/// Play was pressed: the game is about to run.
pub static STARTING: AtomicBool = AtomicBool::new(false);
/// Any game of the library runs, or is about to, also one that was not started from here. Looks once through all programs.
pub fn any(lib: &Library) -> bool {
    if STARTING.load(SeqCst) || !sessions().1.is_empty() { return true }
    let own: Vec<&Path> = lib.games.iter().map(|g| g.dir.as_path()).filter(|d| d.parent().is_some() && !lib.folders.iter().any(|f| f == d)).collect();
    !running(&|p| own.iter().any(|d| inside(p, d))).is_empty()
}

/// The launcher stays open behind a running game: everything it does for itself waits.
static QUIET: AtomicBool = AtomicBool::new(false);
pub fn is_quiet() -> bool { QUIET.load(Relaxed) }
/// Work in the background calls this before each piece.
pub fn rest() { while is_quiet() { std::thread::sleep(Duration::from_secs(2)) } }
/// Behind a game Windows gives the launcher only what nobody else wants, on the slow and saving cores.
pub fn quiet(on: bool) { if QUIET.swap(on, Relaxed) != on { lowest(on) } }
fn lowest(on: bool) {
    unsafe {
        let me = GetCurrentProcess();
        let _ = SetPriorityClass(me, if on { IDLE_PRIORITY_CLASS } else { NORMAL_PRIORITY_CLASS });
        let save = PROCESS_POWER_THROTTLING_STATE { Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION, ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED, StateMask: if on { PROCESS_POWER_THROTTLING_EXECUTION_SPEED } else { 0 } };
        let _ = SetProcessInformation(me, ProcessPowerThrottling, (&raw const save).cast(), size_of_val(&save) as u32);
    }
}
fn start(g: &Game) -> Result<(), String> {
    let (what, args, dir) = match &g.exe {
        Some(e) => {
            if !e.exists() { return Err("its file is gone".into()) }
            (HSTRING::from(e.as_path()), HSTRING::from(g.args.as_str()), HSTRING::from(g.start_in.as_deref().or(e.parent()).unwrap_or(Path::new(""))))
        }
        None => (HSTRING::from(format!("steam://rungameid/{}", g.steam.ok_or("it has no file to start")?)), HSTRING::new(), HSTRING::new()),
    };
    let verb = HSTRING::from("runas");
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut i = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI, lpVerb: if g.admin { PCWSTR(verb.as_ptr()) } else { PCWSTR::null() },
            lpFile: PCWSTR(what.as_ptr()), lpParameters: PCWSTR(args.as_ptr()), lpDirectory: PCWSTR(dir.as_ptr()), nShow: SW_SHOWNORMAL.0, ..Default::default()
        };
        ShellExecuteExW(&mut i).map_err(|e| if e.code() == ERROR_CANCELLED.to_hresult() { "Windows was told not to allow it".into() } else { e.message() })
    }
}

/// Starts a watcher for a game, on its own: it goes on when the launcher closes.
pub fn send_watcher(id: u32) -> std::io::Result<()> {
    unsafe { let _ = AllowSetForegroundWindow(ASFW_ANY); } // the game may come to the front although it was not the launcher itself that started it
    std::process::Command::new(std::env::current_exe()?).args(["--watch", &id.to_string()]).spawn().map(|_| ())
}

fn all() -> impl Iterator<Item = (PathBuf, Session)> {
    std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")).map(|p| { let s = data::load(&p); (p, s) }).filter(|(_, s): &(_, Session)| s.game != 0)
}
/// The times played since last asked, and the games that are running now. Finished ones are taken off the disk by `forget`.
pub fn sessions() -> (Vec<(PathBuf, Session)>, HashSet<u32>) {
    let (mut over, mut on) = (vec![], HashSet::new());
    let me = std::env::current_exe().unwrap_or_default();
    for (p, s) in all() {
        // a watcher that is gone without finishing: the PC was switched off. What it had counted stays
        if s.done || !path_of(s.watcher).is_some_and(|w| same(&w, &me)) { over.push((p, s)) } else { on.insert(s.game); }
    }
    over.sort_by_key(|x| x.1.began);
    (over, on)
}
pub fn forget(p: &Path) { for e in ["json", "bak", "new"] { let _ = std::fs::remove_file(p.with_extension(e)); } }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_games_own_folder_counts() {
        let d = Path::new("D:\\Games\\Mad Max");
        assert!(inside(Path::new("d:\\games\\MAD MAX\\bin\\a.exe"), d));
        assert!(!inside(Path::new("D:\\Games\\Mad Max 2\\a.exe"), d));
        assert!(!inside(d, d));
    }
}
