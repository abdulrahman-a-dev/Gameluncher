//! What Steam's store page says about a game, turned into our own headings, text, points and pictures. Its page code never runs.
use crate::net;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct About { pub short: String, pub by: String, pub date: String, pub kinds: String, pub parts: Vec<Part> }
/// `kind`: "h" heading, "p" text, "l" point, "i" picture, "v" video. `text` is its words or its address.
#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Part { pub kind: String, pub text: String, /** what a video shows until it plays */ pub poster: String, pub wide: f32, pub high: f32 }

/// From the disk, else from Steam. None: Steam has nothing, or cannot be reached.
pub fn load(file: &Path, id: u32) -> Option<About> {
    if let Ok(b) = std::fs::read(file) && let Ok(a) = serde_json::from_slice(&b) { return Some(a) }
    let v = match net::json(&format!("https://store.steampowered.com/api/appdetails?l=english&appids={id}"), "") { Ok(v) => v, Err(e) => { crate::data::log(&format!("description of {id}: {e}")); return None } };
    let d = &v[id.to_string()]["data"];
    if d.is_null() { return None }
    let list = |v: &serde_json::Value, k: Option<&str>| v.as_array().into_iter().flatten().filter_map(|x| k.map_or(x, |k| &x[k]).as_str()).collect::<Vec<_>>().join(", ");
    let a = About {
        short: plain(d["short_description"].as_str().unwrap_or("")), by: list(&d["developers"], None), date: d["release_date"]["date"].as_str().unwrap_or("").into(),
        kinds: list(&d["genres"], Some("description")), parts: parts(d["about_the_game"].as_str().or(d["detailed_description"].as_str()).unwrap_or("")),
    };
    let _ = std::fs::create_dir_all(file.parent()?).and_then(|_| std::fs::write(file, serde_json::to_vec(&a)?));
    Some(a)
}

/// Text without tags, with the signs that HTML writes as names.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out += &rest[..i];
        rest = &rest[i..];
        let end = rest.char_indices().take(12).find(|c| c.1 == ';').map(|c| c.0);
        let c = end.and_then(|e| match &rest[1..e] {
            "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''), "nbsp" => Some(' '), "trade" => Some('™'), "reg" => Some('®'), "copy" => Some('©'),
            "ndash" => Some('–'), "mdash" => Some('—'), "hellip" => Some('…'), "bull" => Some('•'), "rsquo" => Some('’'), "lsquo" => Some('‘'), "ldquo" => Some('“'), "rdquo" => Some('”'),
            n => n.strip_prefix("#x").map_or_else(|| n.strip_prefix('#').and_then(|d| d.parse().ok()), |h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32),
        });
        match (c, end) { (Some(c), Some(e)) => { out.push(c); rest = &rest[e + 1..] } _ => { out.push('&'); rest = &rest[1..] } }
    }
    out += rest;
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Cuts the page's HTML into pieces.
pub fn parts(html: &str) -> Vec<Part> {
    let mut out: Vec<Part> = vec![];
    let mut video = Part::default();
    let (mut kind, mut text, mut rest) = ("p", String::new(), html);
    let flush = |kind: &str, text: &mut String, out: &mut Vec<Part>| { let t = plain(&std::mem::take(text)).split('\u{1}').map(str::trim).collect::<Vec<_>>().join("\n").trim().to_string(); if !t.is_empty() { out.push(Part { kind: kind.into(), text: t, ..Default::default() }) } };
    while let Some(i) = rest.find('<') {
        text += &rest[..i];
        let Some(e) = rest[i..].find('>') else { rest = ""; break };
        let tag = &rest[i + 1..i + e];
        rest = &rest[i + e + 1..];
        let name = tag.trim_start_matches('/').split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("").to_lowercase();
        let closing = tag.starts_with('/');
        let attr = |n: &str| { let from = tag.find(&format!("{n}=\""))? + n.len() + 2; Some(plain(&tag[from..from + tag[from..].find('"')?])) };
        // with or without quotes
        let long = |n: &str| tag.split(&format!(" {n}=")).nth(1).and_then(|v| v.trim_start_matches('"').split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()).unwrap_or(0.);
        match name.as_str() {
            "h1" | "h2" | "h3" | "h4" | "li" => { flush(kind, &mut text, &mut out); kind = if closing { "p" } else if name == "li" { "l" } else { "h" } }
            // one line break is a new line (marked until the spaces are tidied), two are a new paragraph
            "br" if !text.trim_end().ends_with('\u{1}') => text.push('\u{1}'),
            "br" | "p" | "div" | "ul" | "ol" => flush(kind, &mut text, &mut out),
            "img" => { flush(kind, &mut text, &mut out); if let Some(u) = attr("src") { out.push(Part { kind: "i".into(), text: u, wide: long("width"), high: long("height"), ..Default::default() }) } }
            // MP4 rather than the others: every Windows plays it
            "source" => if let Some(u) = attr("src") && (video.text.is_empty() || tag.contains("mp4")) { video.text = u },
            "video" if closing => { let v = std::mem::take(&mut video); if !v.text.is_empty() { out.push(v) } }
            "video" => { flush(kind, &mut text, &mut out); video = Part { kind: "v".into(), text: attr("src").unwrap_or_default(), poster: attr("poster").unwrap_or_default(), wide: long("width"), high: long("height") } }
            "script" | "style" if !closing => { if let Some(e) = rest.find(&format!("</{name}")) { rest = &rest[e..] } }
            _ => {}
        }
    }
    text += rest;
    flush(kind, &mut text, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_page_becomes_pieces() {
        let h = r#"One line<br>and the next<br /> <br>Hello&nbsp;&amp; <b>welcome</b><br><br><h2 class="bb_tag">• A &quot;World&quot;</h2><ul class="x"><li>One</li><li>Two&#39;s</li></ul>
            <img src="https://a/b.avif?t=1" width=616 /><video autoplay poster="https://a/p.avif" width=780 height="320" ><source src="https://a/v.webm" type="video/webm; codecs=vp9"><source src="https://a/v.mp4" type="video/mp4"></video><script>alert("<p>no</p>")</script>End & done"#;
        let all = parts(h);
        assert_eq!((all[5].wide, all[5].high, all[6].wide, all[6].high, all[6].poster.as_str()), (616., 0., 780., 320., "https://a/p.avif"));
        let got: Vec<(String, String)> = all.into_iter().map(|p| (p.kind, p.text)).collect();
        let want = [("p", "One line\nand the next"), ("p", "Hello & welcome"), ("h", "• A \"World\""), ("l", "One"), ("l", "Two's"), ("i", "https://a/b.avif?t=1"), ("v", "https://a/v.mp4"), ("p", "End & done")];
        assert_eq!(got, want.map(|(a, b)| (a.to_string(), b.to_string())));
        assert!(parts("<b broken").is_empty());
    }
}
