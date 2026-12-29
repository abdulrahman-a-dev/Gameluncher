//! Game music: found and saved with yt-dlp (a separate program the player agrees to download), played by Windows, softly.
use crate::{data, net, progress::Job, scan::norm};
use std::{path::{Path, PathBuf}, process::Command, sync::{Mutex, mpsc::{RecvTimeoutError, Sender, channel}}, time::{Duration, Instant}};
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
    // questions in quick succession are what YouTube shuts the door for, so they are spaced out
    if args != ["--version"] {
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = *last { std::thread::sleep(Duration::from_secs(5).saturating_sub(t.elapsed())) }
        *last = Some(Instant::now());
    }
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
    Err(if asks_to_wait(&e) { BUSY } else { "YouTube did not answer" }.into())
}
/// What YouTube says when it has been asked too much. It opens again by itself after a while.
pub const BUSY: &str = "YouTube is asking us to wait";
fn asks_to_wait(said: &str) -> bool { said.contains("not a bot") || said.contains("HTTP Error 429") }
/// Asks, and when YouTube says to wait, waits and asks again, twice at most. `wanted`: is anyone still waiting for it?
pub fn patiently<T>(ask: impl Fn() -> std::result::Result<T, String>, wanted: impl Fn() -> bool, waiting: impl Fn()) -> std::result::Result<T, String> {
    for _ in 0..2 {
        match ask() { Err(e) if e == BUSY && wanted() => {} r => return r }
        waiting();
        for _ in 0..45 { if !wanted() { return Err(BUSY.into()) } std::thread::sleep(Duration::from_secs(1)) }
    }
    ask()
}
/// Is there a newer yt-dlp than the one here? Only then is it worth offering.
pub fn newer() -> bool {
    let mine = ask(&["--version"]).map(|v| String::from_utf8_lossy(&v).trim().to_string()).unwrap_or_default();
    let there = net::json("https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest", "").ok().and_then(|v| v["tag_name"].as_str().map(String::from));
    there.is_some_and(|t| !mine.is_empty() && t > mine)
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
/// Where songs are kept that were only listened to, so that listening again or choosing one asks YouTube nothing.
pub fn tried() -> PathBuf { data::dir().join("cache/songs") }
fn ext(p: &Path) -> String { p.extension().unwrap_or_default().to_string_lossy().into_owned() }
/// The sound of a video as a file on this PC, fetched once. A week old ones go.
pub fn fetch(id: &str, job: &Job) -> std::result::Result<PathBuf, String> {
    let dir = tried();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let here = || std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).find(|p| p.file_stem().is_some_and(|s| s == id) && ext(p) != "loud");
    if let Some(p) = here() { return Ok(p) }
    for old in std::fs::read_dir(&dir).into_iter().flatten().flatten().filter(|e| e.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|a| a.as_secs() > 7 * 86400))) { let _ = std::fs::remove_file(old.path()); }
    let part = format!("{id}-coming");
    ask_told(&["-f", SOUND, "--no-part", "--force-overwrites", "--newline", "--progress-template", "download:at %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.total_bytes_estimate)s", "-o", &dir.join(format!("{part}.%(ext)s")).display().to_string(), &page(id)],
        &mut |l| if let Some((n, of, about)) = far(l) { job.bytes(n, of, about) })?;
    let new = std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path()).find(|p| p.file_stem().is_some_and(|s| s == part.as_str())).ok_or("nothing was saved")?;
    std::fs::rename(&new, dir.join(format!("{id}.{}", ext(&new)))).map_err(|e| e.to_string())?;
    here().ok_or("nothing was saved".into())
}
/// Saves it as the music in this folder, in place of the one before.
pub fn download(id: &str, dir: &Path, job: &Job) -> std::result::Result<(), String> {
    let from = fetch(id, job)?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let new = dir.join(format!("coming.{}", ext(&from)));
    std::fs::copy(&from, &new).map_err(|e| e.to_string())?;
    if let Some(old) = kept(dir) { let _ = std::fs::remove_file(old); }
    let _ = std::fs::remove_file(dir.join("music.loud"));
    std::fs::rename(&new, dir.join(format!("music.{}", ext(&from)))).map_err(|e| e.to_string())
}
/// "at 1024 4096 NA": how many bytes, of how many, and whether that is an estimate.
fn far(l: &str) -> Option<(u64, u64, bool)> {
    let v: Vec<Option<f64>> = l.trim().strip_prefix("at ")?.split(' ').map(|n| n.parse().ok()).collect();
    let (n, sure, about) = (v.first().copied()??, v.get(1).copied().flatten(), v.get(2).copied().flatten());
    Some((n as u64, sure.or(about).unwrap_or(0.) as u64, sure.is_none()))
}
pub fn kept(dir: &Path) -> Option<PathBuf> { ["m4a", "webm", "mp3", "opus", "ogg", "wav", "flac", "aac"].iter().map(|e| dir.join(format!("music.{e}"))).find(|p| p.exists()) }

// ---- as loud as each other

/// How loud all songs are made, in dB below the loudest a file can be. Low enough that most only have to be turned down.
const EVEN: f64 = -22.;
/// By how much this song is turned down so that it is as loud as the others, 0 to 1. Worked out once and written beside it.
/// Windows can only turn down, so a song that is quieter than the rest stays a little quieter.
fn even(file: &str) -> f64 {
    let note = Path::new(file).with_extension("loud");
    if let Some(v) = std::fs::read_to_string(&note).ok().and_then(|t| t.parse().ok()) { return v }
    match loudness(file) {
        Ok(db) => { let v = 10f64.powf((EVEN - db) / 20.).min(1.); let _ = std::fs::write(note, v.to_string()); v }
        Err(e) => { data::log(&format!("loudness of {file}: {e}")); 1. }
    }
}
/// The average level of the parts that are not silence, over the first four minutes.
fn loudness(file: &str) -> Result<f64> { unsafe {
    let r = MFCreateSourceReaderFromURL(&HSTRING::from(file), None)?;
    let stream = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
    let want = MFCreateMediaType()?;
    want.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
    want.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_Float)?;
    r.SetCurrentMediaType(stream, None, &want)?;
    let got = r.GetCurrentMediaType(stream)?;
    let block = (got.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)? * got.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?) as usize * 2 / 5;
    let (mut sum, mut blocks, mut part, mut n, mut seen) = (0f64, 0u32, 0f64, 0usize, 0usize);
    loop {
        let (mut flags, mut sample) = (0u32, None);
        r.ReadSample(stream, 0, None, Some(&mut flags), None, Some(&mut sample))?;
        if let Some(s) = sample {
            let b = s.ConvertToContiguousBuffer()?;
            let (mut at, mut len) = (std::ptr::null_mut(), 0u32);
            b.Lock(&mut at, None, Some(&mut len))?;
            for x in std::slice::from_raw_parts(at as *const f32, len as usize / 4) {
                part += (*x as f64) * (*x as f64);
                n += 1;
                if n == block { let m = part / n as f64; if m > 1e-5 { sum += m; blocks += 1 } (part, n, seen) = (0., 0, seen + 1) }
            }
            b.Unlock()?;
        }
        if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 || seen >= 600 { break }
    }
    Ok(if blocks == 0 { EVEN } else { 10. * (sum / blocks as f64).log10() })
} }

// ---- playing

pub enum Ask { /** what, how loud; the same thing again only changes the loudness */ Play(String, f64), Stop,
    /** to this part of it, 0 to 1 */ Seek(f64), Pause(bool) }
#[implement(IMFMediaEngineNotify)]
struct Told(Box<dyn Fn() + Send + Sync>);
impl IMFMediaEngineNotify_Impl for Told_Impl {
    fn EventNotify(&self, event: u32, a: usize, b: u32) -> Result<()> {
        if event == MF_MEDIA_ENGINE_EVENT_PLAYING.0 as u32 { data::log("music plays") }
        if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 { data::log(&format!("music error {a}, {b:#x}")); (self.0)() } Ok(()) }
}
/// Plays one thing at a time. Everything fades: a new one in over the old one's end, a stop out.
/// `at` hears where in the song it is and how long that is, in seconds, several times a second.
pub fn player(failed: impl Fn() + Send + Sync + 'static, at: impl Fn(f64, f64) + Send + 'static) -> Sender<Ask> {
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
        let (mut level, mut paused, mut said) = (1., false, Instant::now());
        loop {
            let still = now == want && next.is_none();
            let got = if still && (on.is_none() || paused) { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) } else { rx.recv_timeout(Duration::from_millis(if still { 200 } else { 20 })) };
            match got {
                Ok(Ask::Play(what, v)) => if on.as_ref() == Some(&what) { (want, next) = (v, None) } else { (want, next) = (0., Some((what, v))) },
                Ok(Ask::Stop) => (want, next) = (0., None),
                Ok(Ask::Seek(part)) => { let long = engine.GetDuration(); if long.is_finite() && long > 0. { engine.SetCurrentTime(part.clamp(0., 0.999) * long)?; said -= Duration::from_secs(1) } }
                Ok(Ask::Pause(p)) => if on.is_some() { paused = p; if p { engine.Pause()? } else { engine.Play()? } },
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
            // out in half a second, in over one and a half. A paused one has nothing to fade
            if paused && want == 0. { now = 0. }
            now = if now > want { (now - 0.04 * now.max(0.3)).max(want) } else { (now + 0.013 * want).min(want) };
            engine.SetVolume(now * now.sqrt() * level)?;
            if on.is_some() && said.elapsed() >= Duration::from_millis(200) {
                said = Instant::now();
                let (t, long) = (engine.GetCurrentTime(), engine.GetDuration());
                if long.is_finite() && long > 0. { at(t, long) }
            }
            if now == 0. && want == 0. {
                if on.take().is_some() { engine.Pause()?; let _ = engine.SetSource(&BSTR::new()); paused = false; }
                if let Some((what, v)) = next.take() { level = even(&what); engine.SetSource(&BSTR::from(&what))?; engine.Load()?; engine.Play()?; (on, want) = (Some(what), v) }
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
    /// A loud and a quiet tone, written as sound files.
    #[test]
    fn songs_are_made_equally_loud() {
        let tone = |name: &str, size: f64| {
            let p = std::env::temp_dir().join(format!("gameluncher-{name}-{}.wav", std::process::id()));
            let data: Vec<u8> = (0..16000 * 2).flat_map(|i| (((i as f64 * 0.17).sin() * size * 32767.) as i16).to_le_bytes()).collect();
            let mut w: Vec<u8> = b"RIFF".to_vec();
            w.extend((36 + data.len() as u32).to_le_bytes()); w.extend(b"WAVEfmt "); w.extend(16u32.to_le_bytes());
            for v in [1u16, 1] { w.extend(v.to_le_bytes()) }
            for v in [16000u32, 32000] { w.extend(v.to_le_bytes()) }
            for v in [2u16, 16] { w.extend(v.to_le_bytes()) }
            w.extend(b"data"); w.extend((data.len() as u32).to_le_bytes()); w.extend(data);
            std::fs::write(&p, w).unwrap();
            p
        };
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap(); MFStartup(MF_VERSION, MFSTARTUP_FULL).unwrap(); }
        let (loud, soft) = (tone("loud", 0.8), tone("soft", 0.05));
        let (a, b) = (even(&loud.display().to_string()), even(&soft.display().to_string()));
        // 0.8 is 5 dB under full, so it comes down by 17; 0.05 is already under
        assert!((a - 0.14).abs() < 0.01 && b == 1., "{a} {b}");
        assert!(loud.with_extension("loud").exists());
        for p in [loud, soft] { let _ = std::fs::remove_file(p.with_extension("loud")); let _ = std::fs::remove_file(p); }
    }
    #[test]
    fn knows_when_youtube_says_to_wait() {
        assert!(asks_to_wait("ERROR: [youtube] x: Sign in to confirm you\u{2019}re not a bot.") && !asks_to_wait("ERROR: Video unavailable"));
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
