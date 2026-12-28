//! Hours from Playnite, copied once. Its files are only read. They are a LiteDB 4 database: pages of 4096 bytes with
//! one BSON document per game, long documents going on in extra pages.
use crate::data;
use std::{collections::HashMap, path::PathBuf};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Old { pub name: String, pub steam: Option<u32>, pub seconds: u64, pub played: i64, pub favorite: bool }

pub fn file() -> Option<PathBuf> {
    ["APPDATA", "LOCALAPPDATA"].iter().filter_map(std::env::var_os).map(|d| PathBuf::from(d).join("Playnite/library/games.db")).find(|p| p.exists())
}
pub fn games() -> Result<Vec<Old>, String> {
    let p = file().ok_or("Playnite is not on this PC")?;
    // Playnite keeps its library to itself while it runs
    std::fs::read(&p).map(|b| read(&b)).map_err(|e| if e.raw_os_error() == Some(32) { "close Playnite first, then try again".into() } else { e.to_string() })
}

/// Every time a game was played, by its name, from the add-on GameActivity.
pub fn plays() -> Vec<(String, Vec<(i64, u64)>)> {
    let Some(d) = file().and_then(|f| Some(f.parent()?.parent()?.join("ExtensionsData/afbb1a0d-04a1-4d0c-9afa-c6e42ca855b4/GameActivity"))) else { return vec![] };
    std::fs::read_dir(d).into_iter().flatten().flatten().filter_map(|e| one_game(&std::fs::read(e.path()).ok()?)).collect()
}
fn one_game(b: &[u8]) -> Option<(String, Vec<(i64, u64)>)> {
    let v: serde_json::Value = serde_json::from_slice(b.strip_prefix(b"\xef\xbb\xbf").unwrap_or(b)).ok()?;
    let v2 = v["Items"].as_array()?.iter().filter_map(|i| Some((data::time(i["DateSession"].as_str()?)?, i["ElapsedSeconds"].as_u64()?))).collect();
    Some((v["Name"].as_str()?.into(), v2))
}

fn u16_at(b: &[u8], i: usize) -> Option<usize> { Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize) }
fn u32_at(b: &[u8], i: usize) -> Option<u32> { Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?)) }

fn read(b: &[u8]) -> Vec<Old> {
    const SIZE: usize = 4096;
    let page = |n: u32| b.get(n as usize * SIZE..(n as usize + 1) * SIZE);
    let mut out = vec![];
    for n in 0..(b.len() / SIZE) as u32 {
        let Some(p) = page(n).filter(|p| p[4] == 4) else { continue };
        let (count, mut at) = (u16_at(p, 13).unwrap_or(0), 25);
        for _ in 0..count {
            let (Some(more), Some(len)) = (u32_at(p, at + 2), u16_at(p, at + 6)) else { break };
            let Some(first) = p.get(at + 8..at + 8 + len) else { break };
            at += 8 + len;
            let (mut doc, mut next) = (first.to_vec(), more);
            for _ in 0..4096 {
                let Some(e) = (next != u32::MAX).then(|| page(next)).flatten().filter(|e| e[4] == 5) else { break };
                doc.extend_from_slice(e.get(25..25 + u16_at(e, 13).unwrap_or(0)).unwrap_or_default());
                next = u32_at(e, 9).unwrap_or(u32::MAX);
            }
            if let Some(g) = game(&doc) { out.push(g) }
        }
    }
    out
}

enum V { Text(String), Int(i64), Date(i64), Bool(bool), Id(Vec<u8>) }
fn game(d: &[u8]) -> Option<Old> {
    let f = fields(d);
    let text = |k: &str| match f.get(k) { Some(V::Text(t)) => Some(t.clone()), _ => None };
    let steam = matches!(f.get("PluginId"), Some(V::Id(b)) if b[..] == STEAM);
    Some(Old {
        name: text("Name")?, steam: text("GameId").filter(|_| steam).and_then(|i| i.parse().ok()),
        seconds: match f.get("Playtime") { Some(V::Int(n)) => (*n).max(0) as u64, _ => 0 },
        played: match f.get("LastActivity") { Some(V::Date(t)) => *t, _ => 0 },
        favorite: matches!(f.get("Favorite"), Some(V::Bool(true))),
    })
}
/// Playnite's own number for Steam, cb91dfc9-b977-43bf-8e70-55f46e410fab, the way .NET writes it.
const STEAM: [u8; 16] = [0xc9, 0xdf, 0x91, 0xcb, 0x77, 0xb9, 0xbf, 0x43, 0x8e, 0x70, 0x55, 0xf4, 0x6e, 0x41, 0x0f, 0xab];

/// The simple values of a BSON document; lists and documents inside it are passed over.
fn fields(d: &[u8]) -> HashMap<String, V> {
    let (mut out, mut i) = (HashMap::new(), 4);
    let long = |i: usize| Some(i64::from_le_bytes(d.get(i..i + 8)?.try_into().ok()?));
    while let Some(&kind) = d.get(i).filter(|k| **k != 0) {
        let Some(end) = d[i + 1..].iter().position(|c| *c == 0) else { break };
        let key = String::from_utf8_lossy(&d[i + 1..i + 1 + end]).into_owned();
        i += end + 2;
        let size = u32_at(d, i).unwrap_or(0) as usize;
        let (v, len) = match kind {
            0x01 | 0x11 => (None, 8),
            0x02 => (d.get(i + 4..i + 3 + size).map(|t| V::Text(String::from_utf8_lossy(t).into_owned())), 4 + size),
            0x03 | 0x04 => (None, size),
            0x05 => (d.get(i + 5..i + 5 + size).map(|b| V::Id(b.to_vec())), 5 + size),
            0x07 => (None, 12),
            0x08 => (d.get(i).map(|b| V::Bool(*b != 0)), 1),
            0x09 => (long(i).map(|t| V::Date(t.div_euclid(1000))), 8),
            0x0A | 0xFF | 0x7F => (None, 0),
            0x10 => (Some(V::Int(size as i32 as i64)), 4),
            0x12 => (long(i).map(V::Int), 8),
            0x13 => (None, 16),
            _ => break,
        };
        i += len;
        if let Some(v) = v { out.insert(key, v); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_every_time_played() {
        let j = "\u{feff}{\"Name\":\"Mad Max\",\"Items\":[{\"DateSession\":\"1970-01-02T01:01:05.0674343Z\",\"ElapsedSeconds\":116},{\"DateSession\":\"\",\"ElapsedSeconds\":1}]}";
        assert_eq!(one_game(j.as_bytes()), Some(("Mad Max".into(), vec![(90065, 116)])));
        assert_eq!(one_game(b"{}"), None);
    }
    #[test]
    fn reads_a_game_over_two_pages() {
        let mut doc = vec![0u8; 4];
        doc.extend(b"\x02Name\0\x0b\0\0\0Elden Ring\0\x12Playtime\0\x10\x0e\0\0\0\0\0\0\x09LastActivity\0");
        doc.extend(5_000_000i64.to_le_bytes());
        doc.extend(b"\x08Favorite\0\x01\0");
        let (a, z) = doc.split_at(30);
        let mut db = vec![0u8; 4096 * 3];
        db[4096 + 4] = 4; db[4096 + 13] = 1;
        db[4096 + 27..4096 + 31].copy_from_slice(&2u32.to_le_bytes());
        db[4096 + 31] = a.len() as u8;
        db[4096 + 33..4096 + 33 + a.len()].copy_from_slice(a);
        db[8192 + 4] = 5; db[8192 + 13] = z.len() as u8;
        db[8192 + 9..8192 + 13].copy_from_slice(&u32::MAX.to_le_bytes());
        db[8192 + 25..8192 + 25 + z.len()].copy_from_slice(z);
        assert_eq!(read(&db), [Old { name: "Elden Ring".into(), steam: None, seconds: 3600, played: 5000, favorite: true }]);
        assert!(read(&db[..5000]).is_empty() && read(b"").is_empty());
    }
    /// `cargo test --release the_owners_hours -- --ignored --nocapture`
    #[test]
    #[ignore = "reads this PC's Playnite"]
    fn the_owners_hours() { let g = std::env::var("PLAYNITE_DB").map_or_else(|_| games().unwrap(), |p| read(&std::fs::read(p).unwrap())); println!("{} games", g.len()); for x in g.iter().filter(|g| g.seconds > 0) { println!("{x:?}") } }
}
