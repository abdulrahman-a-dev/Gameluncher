//! Game music: found and saved with yt-dlp (a separate program the player agrees to download), played by Windows, softly.
use crate::{data, net, progress::Job, scan::norm};
use std::{path::{Path, PathBuf}, process::Command, sync::mpsc::{RecvTimeoutError, Sender, channel}, time::Duration};
use windows::{Win32::{Media::MediaFoundation::*, System::Com::*}, core::*};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Song { pub id: String, pub seconds: u64, pub title: String, pub by: String, pub length: String, pub views: String }

// ---- yt-dlp

pub fn tool() -> PathBuf { data::dir().join("tools/yt-dlp.exe") }
/// Also used to get a newer one: YouTube changes, and an old yt-dlp stops working.
pub fn get_tool() -> std::result::Result<(), String> {
    let job = Job::new("yt-dlp");
    let b = net::get_told("https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe", "", &|n, of| job.bytes(n, of, false)).map_err(|e| e.to_string())?;
    if !b.starts_with(b"MZ") || b.len() < 5 << 20 { return Err("the download is not complete".into()) }
    let to = tool();
    std::fs::create_dir_all(to.parent().unwrap()).and_then(|_| std::fs::write(to.with_extension("new"), b)).and_then(|_| std::fs::rename(to.with_extension("new"), to)).map_err(|e| e.to_string())
}
fn ask(args: &[&str]) -> std::result::Result<Vec<u8>, String> { ask_told(args, &mut |_| {}) }
/// `told` hears every line as it comes.
fn ask_told(args: &[&str], told: &mut dyn FnMut(&str)) -> std::result::Result<Vec<u8>, String> {
    use std::{io::{BufRead, BufReader}, os::windows::process::CommandExt, process::Stdio};
    let mut c = Command::new(tool()).args(["--no-warnings", "--no-playlist", "--socket-timeout", "15"]).args(args).creation_flags(0x0800_0000).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let (mut lines, mut all) = (BufReader::new(c.stdout.take().unwrap()), vec![]);
    // errors are read beside, or a long one would stop it
    let mut err = c.stderr.take().unwrap();
    let err = std::thread::spawn(move || { let mut b = vec![]; let _ = std::io::Read::read_to_end(&mut err, &mut b); b });
    let mut l = vec![];
    while lines.read_until(b'\n', &mut l).is_ok_and(|n| n > 0) { told(&String::from_utf8_lossy(&l)); all.append(&mut l) }
    let o = std::process::Output { status: c.wait().map_err(|e| e.to_string())?, stdout: all, stderr: err.join().unwrap_or_default() };
    if o.status.success() { return Ok(o.stdout) }
    let e = String::from_utf8_lossy(&o.stderr);
    data::log(&format!("yt-dlp: {}", e.trim()));
    Err("YouTube did not answer".into())
}
pub fn search(words: &str) -> std::result::Result<Vec<Song>, String> { Ok(songs(&ask(&["--flat-playlist", "-J", &format!("ytsearch20:{words}")])?)) }
fn songs(json: &[u8]) -> Vec<Song> {
    let v: serde_json::Value = serde_json::from_slice(json).unwrap_or_default();
    v["entries"].as_array().into_iter().flatten().filter_map(|e| {
        let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
        // without a length it is a live stream or a channel
        let t = e["duration"].as_f64()? as u64;
        let id = s("id");
        id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_').then(|| Song {
            id, seconds: t, title: s("title"), by: if e["channel"].is_string() { s("channel") } else { s("uploader") },
            length: if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) },
            views: e["view_count"].as_u64().map_or(String::new(), short),
        })
    }).collect()
}
/// The first result that is surely about this game, and not hours long. For downloading without asking.
pub fn sure<'a>(name: &str, songs: &'a [Song]) -> Option<&'a Song> { songs.iter().find(|s| (60..7200).contains(&s.seconds) && norm(&s.title).contains(&norm(name))) }
fn short(n: u64) -> String {
    let f = |v: f64, w: &str| if v < 10. { format!("{}{w}", format!("{v:.1}").trim_end_matches(".0")) } else { format!("{v:.0}{w}") };
    match n { 0..=999 => n.to_string(), 1000..=999_999 => f(n as f64 / 1e3, "K"), 1_000_000..=999_999_999 => f(n as f64 / 1e6, "M"), _ => f(n as f64 / 1e9, "B") }
}
fn page(id: &str) -> String { format!("https://www.youtube.com/watch?v={id}") }
const SOUND: &str = "bestaudio[ext=m4a]/bestaudio";
/// Where the sound of a video can be played from, for a few hours.
pub fn stream(id: &str) -> std::result::Result<String, String> { String::from_utf8_lossy(&ask(&["-f", SOUND, "-g", &page(id)])?).lines().next().map(String::from).ok_or("YouTube has no sound for this one".into()) }
/// Saves it as the music in this folder, in place of the one before.
pub fn download(id: &str, dir: &Path, job: &Job) -> std::result::Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    ask_told(&["-f", SOUND, "--no-part", "--force-overwrites", "--newline", "--progress-template", "download:at %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.total_bytes_estimate)s", "-o", &dir.join("coming.%(ext)s").display().to_string(), &page(id)],
        &mut |l| if let Some((n, of, about)) = far(l) { job.bytes(n, of, about) })?;
    let new = std::fs::read_dir(dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).find(|p| p.file_stem().is_some_and(|s| s == "coming")).ok_or("nothing was saved")?;
    if let Some(old) = kept(dir) { let _ = std::fs::remove_file(old); }
    std::fs::rename(&new, new.with_file_name(format!("music.{}", new.extension().unwrap_or_default().to_string_lossy()))).map_err(|e| e.to_string())
}
/// "at 1024 4096 NA": how many bytes, of how many, and whether that is an estimate.
fn far(l: &str) -> Option<(u64, u64, bool)> {
    let v: Vec<Option<f64>> = l.trim().strip_prefix("at ")?.split(' ').map(|n| n.parse().ok()).collect();
    let (n, sure, about) = (v.first().copied()??, v.get(1).copied().flatten(), v.get(2).copied().flatten());
    Some((n as u64, sure.or(about).unwrap_or(0.) as u64, sure.is_none()))
}
pub fn kept(dir: &Path) -> Option<PathBuf> { ["m4a", "webm", "mp3", "opus", "ogg", "wav", "flac", "aac"].iter().map(|e| dir.join(format!("music.{e}"))).find(|p| p.exists()) }

// ---- playing

pub enum Ask { /** what, how loud; the same thing again only changes the loudness */ Play(String, f64), Stop }
#[implement(IMFMediaEngineNotify)]
struct Told(Box<dyn Fn() + Send + Sync>);
impl IMFMediaEngineNotify_Impl for Told_Impl {
    fn EventNotify(&self, event: u32, a: usize, b: u32) -> Result<()> {
        if event == MF_MEDIA_ENGINE_EVENT_PLAYING.0 as u32 { data::log("music plays") }
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 { data::log(&format!("music error {a}, {b:#x}")); (self.0)() } Ok(()) }
}
/// Plays one thing at a time. Everything fades: a new one in over the old one's end, a stop out.
pub fn player(failed: impl Fn() + Send + Sync + 'static) -> Sender<Ask> {
    let (tx, rx) = channel();
    std::thread::spawn(move || if let Err(e) = (|| -> Result<()> { unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
        let mut attrs = None;
        MFCreateAttributes(&mut attrs, 1)?;
        let attrs = attrs.unwrap();
        attrs.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &IMFMediaEngineNotify::from(Told(Box::new(failed))))?;
        let factory: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_ALL)?;
        let engine = factory.CreateInstance(MF_MEDIA_ENGINE_AUDIOONLY.0 as u32, &attrs)?;
        engine.SetLoop(true)?;
        // `next`: waits until the one before is silent
        let (mut now, mut want, mut on, mut next): (f64, f64, Option<String>, Option<(String, f64)>) = (0., 0., None, None);
        loop {
            let still = now == want && next.is_none();
            match if still { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { rx.recv_timeout(Duration::from_millis(20)) } {
                Ok(Ask::Play(what, v)) => if on.as_ref() == Some(&what) { (want, next) = (v, None) } else { (want, next) = (0., Some((what, v))) },
                Ok(Ask::Stop) => (want, next) = (0., None),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            // out in half a second, in over one and a half
            now = if now > want { (now - 0.04 * now.max(0.3)).max(want) } else { (now + 0.013 * want).min(want) };
            engine.SetVolume(now * now.sqrt())?;
            if now == 0. && want == 0. {
                if on.take().is_some() { engine.Pause()?; let _ = engine.SetSource(&BSTR::new()); }
                if let Some((what, v)) = next.take() { engine.SetSource(&BSTR::from(&what))?; engine.Load()?; engine.Play()?; (on, want) = (Some(what), v) }
            }
        }
    } })() { data::log(&format!("no music: {e}")) });
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_how_far_it_is() {
        assert_eq!([far("at 1024 4096 NA\r\n"), far("at 1024 NA 4096.5"), far("at 10 NA NA"), far("[youtube] abc")], [Some((1024, 4096, false)), Some((1024, 4096, true)), Some((10, 0, true)), None]);
    }
    #[test]
    fn reads_a_search() {
        let j = br#"{"entries":[{"id":"abc-_1","title":"Elden Ring OST","channel":"Zen","duration":12232.0,"view_count":3512},{"id":"x","title":"live","duration":null},{"id":"a b","title":"bad","duration":1.0},{"id":"q","title":"Theme","uploader":"Sam","duration":335.0,"view_count":15000000}]}"#;
        let s = songs(j);
        assert_eq!(s.len(), 2);
        assert_eq!(sure("Elden Ring", &s), None, "three hours are too long");
        assert_eq!(sure("Theme", &s), Some(&s[1]));
        assert_eq!((s[0].length.as_str(), s[0].views.as_str(), s[1].length.as_str(), s[1].views.as_str(), s[1].by.as_str()), ("3:23:52", "3.5K", "5:35", "15M", "Sam"));
    }
}
