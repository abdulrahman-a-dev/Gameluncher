//! Starting a game, and the tiny watcher that stays while it runs: no window, no graphics, asleep nearly all the time.
//! Each time played is one small file in `sessions`, so nothing is lost when the power goes, and the launcher
//! and the watcher never write the same file.
use crate::{data, library::{Game, Library}};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::{Path, PathBuf}, sync::atomic::{AtomicBool, Ordering::{Relaxed, SeqCst}}, time::{Duration, Instant}};
use windows::{Win32::{Foundation::*, System::{Com::*, Diagnostics::ToolHelp::*, Threading::*}, UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL}}, core::{HSTRING, PCWSTR, PWSTR}};

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Session { pub game: u32, pub began: i64, pub seconds: u64, pub done: bool, pub watcher: u32, /** why it did not start */ pub problem: String }

fn folder() -> PathBuf { data::dir().join("sessions") }

/// `gameluncher --watch ID`: starts the game, counts the time, and brings the launcher back.
pub fn watch(id: u32, come_back: bool) {
    let lib: Library = data::load(&data::dir().join("library.json"));
    let Some(g) = lib.games.iter().find(|g| g.id == id) else { return };
    let mut s = Session { game: id, began: data::now(), watcher: std::process::id(), ..Default::default() };
    let _ = std::fs::create_dir_all(folder());
    let file = folder().join(format!("{}-{id}.json", s.began));
    let save = |s: &Session| { if let Err(e) = data::save(&file, s) { data::log(&format!("could not save the time played: {e}")) } };
    save(&s);
    // a folder that holds many games says nothing about which one runs: then only the program itself counts
    let shared = g.dir.parent().is_none() || lib.folders.contains(&g.dir) || g.dir.as_os_str().is_empty();
    let ours = |p: &Path| if shared { g.exe.as_deref().is_some_and(|e| same(e, p)) } else { inside(p, &g.dir) };
    match start(g) {
        Err(e) => s.problem = e,
        Ok(()) => {
            let from = Instant::now();
            let mut on = running(&ours);
            while on.is_empty() && from.elapsed() < Duration::from_secs(60) { std::thread::sleep(Duration::from_millis(500)); on = running(&ours) }
            if on.is_empty() { s.problem = "nothing started within a minute".into() }
            lowest(true);
            unsafe { let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX); }
            let mut last = Instant::now();
            while !on.is_empty() {
                wait(&on);
                // a PC that slept in between did not play
                s.seconds += last.elapsed().as_secs_f64().round().min(65.) as u64;
                last = Instant::now();
                save(&s);
                on = running(&ours);
                // a program that hands over to the next one leaves a gap
                for _ in 0..8 { if !on.is_empty() { break } std::thread::sleep(Duration::from_secs(1)); on = running(&ours) }
            }
        }
    }
    lowest(false);
    s.done = true;
    save(&s);
    if !come_back { crate::backup::quiet(Some(id)) }
    if come_back && let Ok(me) = std::env::current_exe() { let _ = std::process::Command::new(me).spawn(); }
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
/// Sleeps until one of them ends, at most a minute.
fn wait(ids: &[u32]) {
    unsafe {
        let h: Vec<HANDLE> = ids.iter().take(60).filter_map(|&i| OpenProcess(PROCESS_SYNCHRONIZE, false, i).ok()).collect();
        // Windows does not let us wait for some protected games: look again in a moment
        if h.is_empty() { std::thread::sleep(Duration::from_secs(3)) } else { WaitForMultipleObjects(&h, false, 60_000); }
        for h in h { let _ = CloseHandle(h); }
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
pub fn send_watcher(id: u32) -> std::io::Result<()> { std::process::Command::new(std::env::current_exe()?).args(["--watch", &id.to_string()]).spawn().map(|_| ()) }

/// The times played since last asked, and the games that are running now. Finished ones are taken off the disk by `forget`.
pub fn sessions() -> (Vec<(PathBuf, Session)>, HashSet<u32>) {
    let (mut over, mut on) = (vec![], HashSet::new());
    let me = std::env::current_exe().unwrap_or_default();
    for p in std::fs::read_dir(folder()).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "json")) {
        let s: Session = data::load(&p);
        if s.game == 0 { continue }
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
