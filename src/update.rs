//! Newer versions, from the releases of the repository named in Cargo.toml. Without one there, the launcher never looks.
use crate::{data, net, setup};
use std::path::PathBuf;
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

#[derive(Clone, Debug, PartialEq, Default)]
pub struct New { pub version: String, url: String, sha256: String }

fn repo() -> Option<&'static str> { env!("CARGO_PKG_REPOSITORY").strip_prefix("https://github.com/").map(|r| r.trim_end_matches('/')) }
pub fn possible() -> bool { repo().is_some() }

pub fn look() -> Result<Option<New>, String> {
    let Some(r) = repo() else { return Ok(None) };
    // no release yet is no error
    match net::json(&format!("https://api.github.com/repos/{r}/releases/latest"), "") { Ok(v) => read(&v, env!("CARGO_PKG_VERSION")), Err(net::Error::Missing) => Ok(None), Err(e) => Err(e.to_string()) }
}
fn number(v: &str) -> Vec<u32> { v.trim_start_matches('v').split(['.', '-']).map_while(|n| n.parse().ok()).collect() }
fn read(v: &serde_json::Value, mine: &str) -> Result<Option<New>, String> {
    let tag = v["tag_name"].as_str().ok_or("GitHub gave no version")?;
    if number(tag) <= number(mine) { return Ok(None) }
    let file = v["assets"].as_array().into_iter().flatten().find(|a| a["name"] == setup::NAME).ok_or(format!("version {tag} has no {}", setup::NAME))?;
    let (url, sum) = (file["browser_download_url"].as_str().unwrap_or(""), file["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).unwrap_or(""));
    if !url.starts_with("https://github.com/") || sum.len() != 64 { return Err(format!("version {tag} cannot be checked, so it is not used")) }
    Ok(Some(New { version: tag.trim_start_matches('v').into(), url: url.into(), sha256: sum.to_lowercase() }))
}
pub fn sha256(b: &[u8]) -> String {
    let mut out = [0u8; 32];
    if unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, b, &mut out) }.is_err() { return String::new() }
    out.iter().map(|x| format!("{x:02x}")).collect()
}
/// Downloads it and makes sure that it is complete and the file GitHub describes.
pub fn fetch(n: &New) -> Result<PathBuf, String> {
    let job = crate::progress::Job::new("New version");
    let b = net::get_told(&n.url, "", &|n, of| job.bytes(n, of, false)).map_err(|e| e.to_string())?;
    if !b.starts_with(b"MZ") || sha256(&b) != n.sha256 { return Err("the download is damaged".into()) }
    let p = data::dir().join("update").join(setup::NAME);
    std::fs::create_dir_all(p.parent().unwrap()).and_then(|_| std::fs::write(&p, b)).map_err(|e| e.to_string())?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_newer_and_checkable_versions() {
        let v = |tag: &str, name: &str, sum: &str| serde_json::json!({ "tag_name": tag, "assets": [{ "name": "other.zip" }, { "name": name, "browser_download_url": "https://github.com/a/b/releases/download/x/y.exe", "digest": format!("sha256:{sum}") }] });
        let sum = "AB".repeat(32);
        assert_eq!(read(&v("v0.10.0", setup::NAME, &sum), "0.9.3").unwrap().map(|n| (n.version, n.sha256)), Some(("0.10.0".into(), "ab".repeat(32))));
        for same in ["v0.9.3", "0.9.2", "v0.9"] { assert_eq!(read(&v(same, setup::NAME, &sum), "0.9.3"), Ok(None), "{same}") }
        assert!(read(&v("v1.0.0", "wrong.exe", &sum), "0.9.3").is_err());
        assert!(read(&v("v1.0.0", setup::NAME, ""), "0.9.3").is_err(), "without a checksum it is not used");
        assert_eq!(sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
    /// A real release of another program: is GitHub's answer still written like this?
    #[test]
    #[ignore = "uses the internet"]
    fn github_answers() {
        let v = net::json("https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest", "").unwrap();
        let a = &v["assets"][0];
        // and does downloading one work, with the check at the end?
        let exe = v["assets"].as_array().unwrap().iter().find(|a| a["name"] == "yt-dlp.exe").unwrap();
        let mut n = New { version: "1".into(), url: exe["browser_download_url"].as_str().unwrap().into(), sha256: exe["digest"].as_str().unwrap()[7..].into() };
        assert_eq!(std::fs::metadata(fetch(&n).unwrap()).unwrap().len(), exe["size"].as_u64().unwrap());
        n.sha256 = "0".repeat(64);
        assert!(fetch(&n).is_err(), "a file that is not the described one is never started");
        assert!(!number(v["tag_name"].as_str().unwrap()).is_empty() && a["digest"].as_str().unwrap().starts_with("sha256:") && a["browser_download_url"].as_str().unwrap().starts_with("https://github.com/"));
    }
}
