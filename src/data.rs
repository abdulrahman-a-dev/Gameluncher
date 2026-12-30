//! The data folder: files saved safely, the log, and "only one copy runs".
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{collections::BTreeMap, fs, io::{self, Write}, path::{Path, PathBuf}, sync::{Mutex, OnceLock}};
use windows::{Win32::{Foundation::*, System::{SystemInformation::{GetLocalTime, GetSystemTime}, Threading::*}, UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow}}, core::HSTRING};

/// `%APPDATA%\Gameluncher`, or the folder in GAMELUNCHER_DATA (tests, a portable copy).
pub fn dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let d = std::env::var_os("GAMELUNCHER_DATA").map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Gameluncher"));
        let _ = fs::create_dir_all(&d);
        d
    })
}

/// Every default equals the mockup. A setting is added here by the step that uses it; old files keep loading.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    pub theme_normal: String,
    pub theme_full: String,
    pub trailer_volume: f64,
    pub muted: bool,
    pub window: Option<Place>,
    pub full: bool,
    pub selected: String,
    pub sort: crate::library::Sort,
    /// 0 Light, 1 Spill, 2 Combined
    pub edge: u8,
    /// a sheet of light crosses the selected cover
    pub shine: bool,
    /// What the launcher does while a game runs: 0 close, 1 minimize, 2 stay
    pub while_playing: u8,
    pub trailers: bool,
    /// Where trailers, music and small sounds are on: 0 everywhere, 1 only in a window, 2 only in full screen
    pub trailers_only: u8,
    pub music_only: u8,
    pub clicks_only: u8,
    /// Seconds on a game before its trailer starts.
    pub trailer_delay: f64,
    /// Save each trailer that was watched, instead of streaming it again.
    pub keep_trailers: bool,
    pub music: bool,
    pub music_volume: f64,
    /// Full screen: music, and the trailer, of the game that is only rested on.
    pub hover_music: bool,
    pub hover_trailer: bool,
    /// One hue for every game, or -1: from each cover.
    pub accent: i32,
    /// Width of a cover in the grid, and in the full screen row.
    pub cover: f64,
    pub row: f64,
    pub names: bool,
    pub hours: bool,
    /// By theme: the part of the window its game page was dragged to.
    pub panels: BTreeMap<String, f64>,
    /// Glow's background: blur in px, and how dark the layer over it is.
    pub blur: f64,
    pub dark: f64,
    /// Size of the whole interface, on top of what Windows is set to.
    pub size: f64,
    pub speed: f64,
    /// None: like Windows.
    pub calm: Option<bool>,
    pub orbit: bool,
    /// 0 soft, 1 like the mockup, 2 quick
    pub camera: u8,
    /// Small sounds for moving and opening.
    pub clicks: bool,
    pub look_at_start: bool,
    /// Background, cover, logo: SteamGridDB before Steam.
    pub grid_first: [bool; 3],
    /// Only the keys and buttons that were changed: action to name.
    pub keys: BTreeMap<String, String>,
    pub pads: BTreeMap<String, String>,
    /// Button pictures: 0 the ones of the controller in use, 1 Xbox, 2 PlayStation
    pub icons: u8,
    pub repeat_after: f64,
    pub repeat_every: f64,
    pub rumble: bool,
    /// 0 like last time, 1 window, 2 full screen
    pub starts: u8,
    pub pad_full: bool,
    pub tray: bool,
    /// Look for a newer launcher at every start.
    pub updates: bool,
    /// Back up saves and the library after every game and at the end; None: in our own folder.
    pub backup: bool,
    pub backup_to: Option<PathBuf>,
    /// Small covers and backgrounds are made sharp by themselves.
    pub sharpen: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self { theme_normal: "glow".into(), theme_full: "slices".into(), trailer_volume: 0.6, muted: true, window: None, full: false, selected: String::new(), sort: Default::default(), edge: 0, shine: false, while_playing: 0, trailers: true, trailers_only: 0, music_only: 0, clicks_only: 0, trailer_delay: 1., keep_trailers: false, music: true, music_volume: 0.3, hover_music: true, hover_trailer: false,
            accent: -1, cover: 172., row: 210., names: true, hours: true, panels: BTreeMap::new(), blur: 50., dark: 0.72, size: 1., speed: 1., calm: None, orbit: true, camera: 1, clicks: false, look_at_start: true, grid_first: [false; 3],
            keys: BTreeMap::new(), pads: BTreeMap::new(), icons: 0, repeat_after: 0.38, repeat_every: 0.09, rumble: false, starts: 0, pad_full: false, tray: false, updates: true, backup: false, backup_to: None, sharpen: false }
    }
}
impl Settings {
    pub fn trailers_in(&self, full: bool) -> bool { self.trailers && here(self.trailers_only, full) }
    pub fn music_in(&self, full: bool) -> bool { self.music && here(self.music_only, full) }
    pub fn clicks_in(&self, full: bool) -> bool { self.clicks && here(self.clicks_only, full) }
}
fn here(only: u8, full: bool) -> bool { only == 0 || (only == 2) == full }
/// Where the window was, in physical pixels, when it was neither maximized nor full screen.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(default)]
pub struct Place { pub x: i32, pub y: i32, pub w: u32, pub h: u32, pub max: bool }

/// Written completely beside the old file first, and the old one stays as `.bak`: a crash or power cut never loses both.
pub fn save(path: &Path, v: &impl Serialize) -> io::Result<()> {
    let (new, old) = (path.with_extension("new"), path.with_extension("bak"));
    let mut f = fs::File::create(&new)?;
    f.write_all(&serde_json::to_vec_pretty(v)?)?;
    f.sync_all()?;
    drop(f);
    if path.exists() { fs::rename(path, old)? }
    fs::rename(new, path)
}
/// The file, else its backup, else the defaults.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    for p in [path.to_path_buf(), path.with_extension("bak")] {
        match fs::read(&p).map(|b| serde_json::from_slice(&b)) {
            Ok(Ok(v)) => return v,
            Ok(Err(e)) => log(&format!("{} is damaged: {e}", p.display())),
            Err(_) => {}
        }
    }
    T::default()
}

/// "2026-12-28"
pub fn today() -> String { let t = unsafe { GetLocalTime() }; format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay) }
/// Seconds since 1970.
pub fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }
/// Which day that was here: two times with a midnight between them differ by one.
pub fn day(t: i64) -> i64 { (t + shift()).div_euclid(86400) }
/// "14:03" here.
pub fn clock(t: i64) -> String { let m = (t + shift()).rem_euclid(86400) / 60; format!("{}:{:02}", m / 60, m % 60) }
/// "2026-10-16T12:47:32.06Z" in seconds since 1970.
pub fn time(t: &str) -> Option<i64> {
    let n = |a: usize, z: usize| t.get(a..z)?.parse::<i64>().ok();
    Some(crate::stats::day_of(n(0, 4)?, n(5, 7)?, n(8, 10)?) * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?)
}
/// A throwaway data folder has its own: a test must never touch what the player saved.
pub fn kept_as(name: &str) -> String { if std::env::var_os("GAMELUNCHER_DATA").is_some() { format!("{name} ({})", dir().display()) } else { name.into() } }
/// What the player trusts us with, kept by Windows itself, never in our files.
pub fn secret(name: &str) -> Option<String> {
    use windows::Win32::Security::Credentials::*;
    let name = &kept_as(name);
    unsafe {
        let mut c = std::ptr::null_mut();
        CredReadW(&HSTRING::from(name), CRED_TYPE_GENERIC, None, &mut c).ok()?;
        let s = String::from_utf8_lossy(std::slice::from_raw_parts((*c).CredentialBlob, (*c).CredentialBlobSize as usize)).into_owned();
        CredFree(c.cast());
        (!s.is_empty()).then_some(s)
    }
}
/// Empty: forget it.
pub fn set_secret(name: &str, s: &str) -> Result<(), String> {
    use windows::{Win32::Security::Credentials::*, core::PWSTR};
    let name = &kept_as(name);
    let (mut n, mut b) = (name.encode_utf16().chain([0]).collect::<Vec<u16>>(), s.trim().as_bytes().to_vec());
    unsafe {
        if b.is_empty() { return CredDeleteW(&HSTRING::from(name), CRED_TYPE_GENERIC, None).map_err(|e| e.message()) }
        CredWriteW(&CREDENTIALW { Type: CRED_TYPE_GENERIC, TargetName: PWSTR(n.as_mut_ptr()), CredentialBlobSize: b.len() as u32, CredentialBlob: b.as_mut_ptr(), Persist: CRED_PERSIST_LOCAL_MACHINE, ..Default::default() }, 0).map_err(|e| e.message())
    }
}
fn shift() -> i64 {
    static SHIFT: OnceLock<i64> = OnceLock::new();
    // shortcut: today's distance to UTC also for old dates, an hour off across summer time
    *SHIFT.get_or_init(|| unsafe {
        let (l, u) = (GetLocalTime(), GetSystemTime());
        let m = (l.wHour as i64 * 60 + l.wMinute as i64) - (u.wHour as i64 * 60 + u.wMinute as i64) + if l.wDay == u.wDay { 0 } else if l.wDay == u.wDay + 1 || l.wDay == 1 && u.wDay > 2 { 1440 } else { -1440 };
        (m + 7).div_euclid(15) * 900
    })
}

/// The launcher crashed the last time it ran; its log is in `log.old.txt`.
pub static CRASHED: OnceLock<bool> = OnceLock::new();
static LOG: Mutex<Option<fs::File>> = Mutex::new(None);
/// Starts a new log, keeps the last one, and writes crashes into it.
pub fn start_log() {
    let p = dir().join("log.txt");
    let old = dir().join("log.old.txt");
    let _ = fs::rename(&p, &old);
    let _ = CRASHED.set(fs::read(&old).is_ok_and(|b| b.windows(7).any(|w| w == b"CRASH: ")));
    *LOG.lock().unwrap() = fs::File::create(p).ok();
    log(concat!("Gameluncher ", env!("CARGO_PKG_VERSION")));
    std::panic::set_hook(Box::new(|p| log(&format!("CRASH: {p}\n{}", std::backtrace::Backtrace::force_capture()))));
}
pub fn log(s: &str) {
    let t = unsafe { GetLocalTime() };
    let line = format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} {s}\n", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
    eprint!("{line}");
    // a crash while logging must not hide the first crash
    if let Ok(mut f) = LOG.try_lock() && let Some(f) = f.as_mut() { let _ = f.write_all(line.as_bytes()); }
}

fn signal(what: &str) -> HSTRING { HSTRING::from(format!("Local\\Gameluncher{what} {}", dir().display().to_string().to_lowercase().replace('\\', "/"))) }
/// Asks a running launcher to save and end, and waits until it has. For the installer.
pub fn ask_to_leave() {
    unsafe {
        for _ in 0..80 {
            let Ok(e) = OpenEventW(EVENT_MODIFY_STATE, false, &signal(" leave")) else { return };
            let _ = SetEvent(e);
            let _ = CloseHandle(e);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}
/// Deletes what the launcher made in this folder, and the folder itself only if nothing else is in it.
pub fn erase(dir: &Path) {
    for d in ["art", "cache", "sessions", "themes", "tools", "restore", "replaced", "update"] { let _ = fs::remove_dir_all(dir.join(d)); }
    for f in ["library", "settings"] { for e in ["json", "bak", "new"] { let _ = fs::remove_file(dir.join(f).with_extension(e)); } }
    for f in ["programs.bin", "log.txt", "log.old.txt"] { let _ = fs::remove_file(dir.join(f)); }
    let _ = fs::remove_dir(dir);
}

/// True for the first copy, which then calls `again` each time someone starts another, and `leave` when the installer needs it gone. Other copies get false.
pub fn only_copy(again: impl Fn() + Send + 'static, leave: impl Fn() + Send + 'static) -> bool {
    let name = signal("");
    unsafe {
        let Ok(e) = CreateEventW(None, false, false, &name) else { return true };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = AllowSetForegroundWindow(ASFW_ANY); // lets the first copy come to the front
            let _ = SetEvent(e);
            return false;
        }
        let two = [e, CreateEventW(None, false, false, &signal(" leave")).unwrap_or(e)].map(|h| h.0 as usize);
        std::thread::spawn(move || loop { match WaitForMultipleObjects(&two.map(|h| HANDLE(h as _)), false, INFINITE).0 { 0 => again(), 1 => leave(), _ => break } });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sounds_are_on_where_they_are_wanted() {
        // a file from before there was a choice
        let mut s: Settings = serde_json::from_str(r#"{"music":true,"trailers":false}"#).unwrap();
        assert_eq!([s.music_in(false), s.music_in(true), s.trailers_in(false), s.trailers_in(true)], [true, true, false, false]);
        (s.music_only, s.clicks, s.clicks_only) = (1, true, 2);
        assert_eq!([s.music_in(false), s.music_in(true), s.clicks_in(false), s.clicks_in(true)], [true, false, false, true]);
    }
    #[test]
    fn settings_survive_damage() {
        let d = std::env::temp_dir().join(format!("gameluncher-test-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let p = d.join("settings.json");
        assert_eq!(load::<Settings>(&p), Settings::default());

        let first = Settings { full: true, selected: "elden".into(), ..Default::default() };
        save(&p, &first).unwrap();
        save(&p, &Settings { muted: false, ..first.clone() }).unwrap();
        assert!(!load::<Settings>(&p).muted);

        fs::write(&p, "{\"full\": tr").unwrap(); // half a file
        assert_eq!(load::<Settings>(&p), first);
        fs::remove_file(&p).unwrap(); // crashed between the two renames
        assert_eq!(load::<Settings>(&p), first);

        fs::write(&p, "{\"full\": true, \"from_a_newer_version\": 1}").unwrap();
        assert_eq!(load::<Settings>(&p), Settings { full: true, ..Default::default() });
        fs::remove_dir_all(d).unwrap();
    }
}
