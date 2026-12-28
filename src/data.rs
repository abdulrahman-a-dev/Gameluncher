//! The data folder: files saved safely, the log, and "only one copy runs".
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{fs, io::{self, Write}, path::{Path, PathBuf}, sync::{Mutex, OnceLock}};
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
    /// Seconds on a game before its trailer starts.
    pub trailer_delay: f64,
    /// Save each trailer that was watched, instead of streaming it again.
    pub keep_trailers: bool,
    pub music: bool,
    pub music_volume: f64,
}
impl Default for Settings {
    fn default() -> Self {
        Self { theme_normal: "glow".into(), theme_full: "slices".into(), trailer_volume: 0.6, muted: true, window: None, full: false, selected: String::new(), sort: Default::default(), edge: 0, shine: false, while_playing: 0, trailers: true, trailer_delay: 1., keep_trailers: false, music: true, music_volume: 0.3 }
    }
}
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

/// Seconds since 1970.
pub fn now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) }
/// Which day that was here: two times with a midnight between them differ by one.
pub fn day(t: i64) -> i64 {
    static SHIFT: OnceLock<i64> = OnceLock::new();
    // shortcut: today's distance to UTC also for old dates, an hour off across summer time
    let shift = SHIFT.get_or_init(|| unsafe {
        let (l, u) = (GetLocalTime(), GetSystemTime());
        let m = (l.wHour as i64 * 60 + l.wMinute as i64) - (u.wHour as i64 * 60 + u.wMinute as i64) + if l.wDay == u.wDay { 0 } else if l.wDay == u.wDay + 1 || l.wDay == 1 && u.wDay > 2 { 1440 } else { -1440 };
        (m + 7).div_euclid(15) * 900
    });
    (t + shift).div_euclid(86400)
}

static LOG: Mutex<Option<fs::File>> = Mutex::new(None);
/// Starts a new log, keeps the last one, and writes crashes into it.
pub fn start_log() {
    let p = dir().join("log.txt");
    let _ = fs::rename(&p, dir().join("log.old.txt"));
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

/// True for the first copy, which then calls `again` each time someone starts another. Other copies get false.
pub fn only_copy(again: impl Fn() + Send + 'static) -> bool {
    let name = HSTRING::from(format!("Local\\Gameluncher {}", dir().display().to_string().to_lowercase().replace('\\', "/")));
    unsafe {
        let Ok(e) = CreateEventW(None, false, false, &name) else { return true };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = AllowSetForegroundWindow(ASFW_ANY); // lets the first copy come to the front
            let _ = SetEvent(e);
            return false;
        }
        let e = e.0 as usize;
        std::thread::spawn(move || while WaitForSingleObject(HANDLE(e as _), INFINITE) == WAIT_OBJECT_0 { again() });
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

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
