//! Which trailer of a game to show, and keeping it on the disk.
//! Steam streams them in small pieces. A kept one is the same pieces, handed to Windows' player by a tiny server on this PC.
use crate::{art, net::{self, Error}, progress::Job};
use serde_json::Value;
use std::{io::{BufRead, BufReader, Write}, net::TcpListener, path::{Path, PathBuf}, sync::OnceLock};

/// Gameplay first, trailers full of review quotes last.
fn score(name: &str) -> i32 {
    let n = name.to_lowercase();
    let has = |w: &[&str]| w.iter().any(|w| n.contains(w));
    (if has(&["gameplay"]) { 4 } else { 0 }) + (if has(&["launch", "release"]) { 2 } else { 0 }) + (if has(&["official", "announce"]) { 1 } else { 0 })
        - (if has(&["accolade", "review", "award", "praise"]) { 6 } else { 0 }) - (if has(&["update", "patch", "dlc", "expansion", "diary", "behind the", "anniversary", "season", "soundtrack"]) { 5 } else { 0 })
}
fn pick(item: &Value) -> Option<String> {
    let all: Vec<(i32, &str)> = item["trailers"]["highlights"].as_array()?.iter().filter_map(|t| {
        let path = t["adaptive_trailers"].as_array()?.iter().find(|a| a["encoding"] == "hls_h264")?["cdn_path"].as_str()?;
        Some((score(t["trailer_name"].as_str().unwrap_or("")), path))
    }).collect();
    let best = all.iter().map(|a| a.0).max()?;
    all.iter().find(|a| a.0 == best).map(|a| format!("https://video.akamai.steamstatic.com/store_trailers/{}", a.1))
}
/// The address of a game's trailer, from the disk or from Steam. Ok(None): it has none.
pub fn find(file: &Path, id: u32) -> Result<Option<String>, Error> {
    if let Ok(t) = std::fs::read_to_string(file) { return Ok((!t.is_empty()).then_some(t)) }
    let u = match art::store(id) { Ok(i) => pick(&i), Err(Error::Missing) => None, Err(e) => return Err(e) };
    let _ = std::fs::create_dir_all(file.parent().unwrap()).and_then(|_| std::fs::write(file, u.as_deref().unwrap_or("")));
    Ok(u)
}

pub fn kept(dir: &Path) -> bool { dir.join("trailer/main.m3u8").exists() }
/// Saves the sharpest version up to 1080 lines, and its sound.
pub fn keep(url: &str, dir: &Path, job: &Job) -> Result<(), String> {
    let (dir, base) = (dir.join("trailer"), url.rsplit_once('/').ok_or("bad address")?.0);
    let get = |p: &str| net::get(&format!("{base}/{p}"), "").map_err(|e| e.to_string());
    let text = |p: &str| get(p).and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()));
    let put = |p: &str, b: &[u8]| { let to = dir.join(safe(p).ok_or("bad address")?); std::fs::create_dir_all(to.parent().unwrap()).and_then(|_| std::fs::write(to, b)).map_err(|e| e.to_string()) };
    let main = text(url.rsplit('/').next().unwrap())?;
    let lines: Vec<&str> = main.lines().collect();
    let high = |l: &str| l.split("RESOLUTION=").nth(1).and_then(|r| r.split(['x', ',']).nth(1)).and_then(|h| h.parse::<u32>().ok()).unwrap_or(0);
    let i = (0..lines.len().saturating_sub(1)).filter(|&i| lines[i].starts_with("#EXT-X-STREAM-INF") && high(lines[i]) <= 1080).max_by_key(|&i| high(lines[i])).ok_or("no video in it")?;
    let sound = lines.iter().find(|l| l.starts_with("#EXT-X-MEDIA:TYPE=AUDIO"));
    let quoted = |l: &str| l.split("URI=\"").nth(1).and_then(|u| u.split('"').next()).map(String::from);
    let lists: Vec<(String, String)> = [Some(lines[i + 1].to_string()), sound.and_then(|l| quoted(l))].into_iter().flatten().map(|l| Ok((text(&l)?, l))).collect::<Result<Vec<_>, String>>()?.into_iter().map(|(t, l)| (l, t)).collect();
    let pieces: Vec<String> = lists.iter().flat_map(|x| x.1.lines()).filter_map(|l| if l.starts_with("#EXT-X-MAP") { quoted(l) } else { (!l.starts_with('#') && !l.is_empty()).then(|| l.to_string()) }).collect();
    // several at once: one after the other takes a minute
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
    let (next, here, bytes) = (AtomicUsize::new(0), AtomicU64::new(0), AtomicU64::new(0));
    let some = || -> Result<(), String> { while let Some(p) = pieces.get(next.fetch_add(1, Relaxed)) {
        let b = get(p)?;
        // Steam does not say how large all pieces are: the ones that are here tell
        let (n, sum) = (here.fetch_add(1, Relaxed) + 1, bytes.fetch_add(b.len() as u64, Relaxed) + b.len() as u64);
        job.bytes(sum, sum * pieces.len() as u64 / n, true);
        put(p, &b)?
    } Ok(()) };
    std::thread::scope(|s| (0..6).map(|_| s.spawn(some)).collect::<Vec<_>>().into_iter().try_for_each(|h| h.join().unwrap_or(Err("stopped".into()))))?;
    for (l, t) in &lists { put(l, t.as_bytes())? }
    // written last: it says that everything else is there
    put("main.m3u8", ["#EXTM3U", "#EXT-X-VERSION:7", "#EXT-X-INDEPENDENT-SEGMENTS", sound.unwrap_or(&""), lines[i], lines[i + 1], ""].join("\n").as_bytes())
}
/// Only plain names below the folder.
fn safe(p: &str) -> Option<PathBuf> { (!p.is_empty() && p.split('/').all(|x| !x.is_empty() && x != ".." && x != "." && x.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)))).then(|| PathBuf::from(p)) }

/// The address of a kept trailer: `art` is the folder all games' files are in, `id` the game.
pub fn address(art: PathBuf, id: u32) -> Option<String> {
    static PORT: OnceLock<Option<u16>> = OnceLock::new();
    let port = (*PORT.get_or_init(|| {
        let l = TcpListener::bind("127.0.0.1:0").ok()?;
        let port = l.local_addr().ok()?.port();
        std::thread::spawn(move || for c in l.incoming().flatten() { let art = art.clone(); std::thread::spawn(move || { let _ = answer(c, &art); }); });
        Some(port)
    }))?;
    Some(format!("http://127.0.0.1:{port}/{id}/trailer/main.m3u8"))
}
fn answer(mut c: std::net::TcpStream, art: &Path) -> std::io::Result<()> {
    c.set_read_timeout(Some(std::time::Duration::from_secs(20)))?;
    let mut r = BufReader::new(c.try_clone()?);
    loop {
        let (mut first, mut range) = (String::new(), None);
        if r.read_line(&mut first)? == 0 { return Ok(()) }
        loop {
            let mut l = String::new();
            if r.read_line(&mut l)? <= 2 { break }
            if let Some(x) = l.to_lowercase().strip_prefix("range: bytes=") { range = x.trim().split_once('-').map(|(a, b)| (a.parse::<usize>().unwrap_or(0), b.parse::<usize>().ok())) }
        }
        let path = first.split(' ').nth(1).unwrap_or("").trim_start_matches('/').split('?').next().unwrap_or("");
        // nothing but the pieces of trailers
        let b = safe(path).filter(|_| path.split('/').nth(1) == Some("trailer")).and_then(|p| std::fs::read(art.join(p)).ok());
        let Some(b) = b else { c.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")?; continue };
        let kind = if path.ends_with("m3u8") { "application/vnd.apple.mpegurl" } else { "video/mp4" };
        let (from, to) = range.map_or((0, b.len()), |(a, z)| (a.min(b.len()), z.map_or(b.len(), |z| (z + 1).min(b.len()))));
        let to = to.max(from);
        let head = if range.is_some() { format!("206 Partial Content\r\nContent-Range: bytes {from}-{}/{}", to.max(1) - 1, b.len()) } else { "200 OK".into() };
        write!(c, "HTTP/1.1 {head}\r\nContent-Type: {kind}\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\n\r\n", to - from)?;
        if !first.starts_with("HEAD") { c.write_all(&b[from..to])? }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gameplay_before_quotes() {
        let t = |n: &str| serde_json::json!({ "trailer_name": n, "adaptive_trailers": [{ "encoding": "dash_h264", "cdn_path": "x" }, { "encoding": "hls_h264", "cdn_path": format!("{}/m.m3u8", n.replace(' ', "")) }] });
        let v = |n: &[&str]| pick(&serde_json::json!({ "trailers": { "highlights": n.iter().map(|n| t(n)).collect::<Vec<_>>() } }));
        assert!(v(&["Accolades Trailer", "Story Trailer", "DLC Gameplay Reveal", "Official Gameplay Trailer"]).unwrap().ends_with("/OfficialGameplayTrailer/m.m3u8"));
        assert!(v(&["Accolades Trailer"]).is_some() && v(&[]).is_none() && pick(&Value::Null).is_none());
    }
    #[test]
    fn nothing_outside_the_folder() { assert!(safe("1/trailer/a-1.m4s").is_some()); for p in ["../a", "a/../b", "C:/a", "/a", "a\\b", "", "a//b"] { assert!(safe(p).is_none(), "{p}") } }
    /// `cargo test --release real_trailer -- --ignored --nocapture`
    #[test]
    #[ignore = "uses the internet"]
    fn real_trailer() {
        let d = std::env::temp_dir().join(format!("gameluncher-trailer-{}", std::process::id()));
        let u = find(&d.join("t.txt"), 413150).unwrap().unwrap();
        keep(&u, &d.join("7"), &Job::new("")).unwrap();
        assert!(kept(&d.join("7")));
        let a = address(d.clone(), 7).unwrap();
        let size: u64 = std::fs::read_dir(d.join("7/trailer")).unwrap().flatten().map(|e| e.metadata().unwrap().len()).sum();
        println!("{} MB\n{u}\n{a}\n{}", size >> 20, String::from_utf8(net::get(&a, "").unwrap()).unwrap());
        std::fs::remove_dir_all(d).unwrap();
    }
}
