//! Pictures for games: found on Steam and SteamGridDB, kept in their original size in one folder per game.
use crate::{data, gfx, library::Game, net::{self, Error}, scan::{self, norm}};
use image::RgbaImage;
use serde_json::Value;
use std::{fs, io::Cursor, path::{Path, PathBuf}};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Back, Cover, Logo, Icon }
impl Kind { pub fn name(self) -> &'static str { match self { Self::Back => "back", Self::Cover => "cover", Self::Logo => "logo", Self::Icon => "icon" } }
    pub fn name_to_read(self) -> &'static str { match self { Self::Back => "background", k => k.name() } } }

/// One picture that could be used.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice { pub label: String, pub url: String }

/// Where a game's pictures are. The measured run uses the mockup's, by Steam id.
#[derive(Clone)]
pub struct Files { dir: PathBuf, sample: Option<u32> }
impl Files {
    pub fn of(g: &Game) -> Self { Self { dir: data::dir().join(format!("art/{}", g.id)), sample: None } }
    pub fn sample(steam: u32, mockup: PathBuf) -> Self { Self { dir: mockup, sample: Some(steam) } }
    pub fn path(&self, k: Kind) -> Option<PathBuf> {
        if let Some(id) = self.sample { return Some(self.dir.join(match k { Kind::Back => format!("{id}_h.jpg"), Kind::Cover => format!("{id}_c.jpg"), Kind::Logo => format!("{id}_l.png"), Kind::Icon => format!("{id}_i.png") })) }
        ["jpg", "png", "webp"].iter().map(|e| self.dir.join(format!("{}.{e}", k.name()))).find(|p| p.exists())
    }
    pub fn dir(&self) -> &Path { &self.dir }
    /// Pictures made from the originals, kept so they are made once.
    pub fn made(&self, name: &str) -> PathBuf {
        match self.sample { Some(id) => data::dir().join(format!("cache/{id}_{name}")), None => self.dir.join(format!("made/{name}")) }
    }
    pub fn open(&self, k: Kind) -> Option<RgbaImage> { gfx::open(&self.path(k)?) }
    /// The cover, else the game's icon on a color of its own, else only the color.
    pub fn cover(&self, name: &str) -> RgbaImage {
        self.open(Kind::Cover).unwrap_or_else(|| match self.open(Kind::Icon) { Some(i) => gfx::icon_cover(&i), None => gfx::plain(name) })
    }
    /// The picture as it was before it was made sharper.
    pub fn before(&self, k: Kind) -> Option<PathBuf> { ["jpg", "png", "webp"].iter().map(|e| self.dir.join(format!("before-{}.{e}", k.name()))).find(|p| p.exists()) }
    /// Width and height, without reading the whole picture.
    pub fn size_of(p: &Path) -> Option<(u32, u32)> { image::ImageReader::open(p).ok()?.with_guessed_format().ok()?.into_dimensions().ok() }
    /// Smaller than it is shown on a screen this high.
    pub fn small(&self, k: Kind, screen: u32) -> bool {
        self.before(k).is_none() && self.path(k).and_then(|p| Self::size_of(&p)).is_some_and(|(_, h)| match k { Kind::Cover => h < 900, Kind::Back => h < screen * 8 / 10, _ => false })
    }
    /// Draws the missing detail with Real-ESRGAN, on the graphics card. The picture there was is kept.
    pub fn sharpen(&self, k: Kind) -> Result<(), String> {
        // one at a time: two would fight for the graphics card
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE.lock();
        let from = self.path(k).ok_or("there is no picture")?;
        let (old, out) = (fs::read(&from).map_err(|e| e.to_string())?, self.dir.join("sharper.png"));
        let o = crate::tools::SHARPENER.run().args(["-n", "realesrgan-x4plus", "-s", "4", "-i"]).arg(&from).arg("-o").arg(&out).output().map_err(|e| e.to_string())?;
        let p = gfx::open(&out);
        let _ = fs::remove_file(&out);
        let p = p.ok_or_else(|| { data::log(&format!("Real-ESRGAN: {}", String::from_utf8_lossy(&o.stderr).trim())); "the graphics card did not manage it".to_string() })?;
        // four times is more than any screen needs
        let (w, h) = match k { Kind::Cover => (1200, 1800), Kind::Back => (3840, 2160), _ => (1600, 1600) };
        let (p, mut b) = (gfx::inside(&p, w, h), Cursor::new(vec![]));
        if k == Kind::Logo { p.write_to(&mut b, image::ImageFormat::Png) } else { image::codecs::jpeg::JpegEncoder::new_with_quality(&mut b, 93).encode_image(&image::DynamicImage::from(p).into_rgb8()) }.map_err(|e| e.to_string())?;
        self.put(k, b.get_ref())?;
        fs::write(self.dir.join(format!("before-{}.{}", k.name(), from.extension().unwrap_or_default().to_string_lossy())), old).map_err(|e| e.to_string())
    }
    /// Puts a picture in place, in its original form. Files that are not pictures are refused.
    pub fn put(&self, k: Kind, bytes: &[u8]) -> Result<(), String> {
        let f = image::guess_format(bytes).map_err(|_| "this is not a picture")?;
        let ext = match f { image::ImageFormat::Jpeg => "jpg", image::ImageFormat::Png => "png", image::ImageFormat::WebP => "webp", _ => return Err("only JPG, PNG and WebP pictures work".into()) };
        size(bytes).ok_or("this picture is damaged")?;
        let to = self.dir.join(format!("{}.{ext}", k.name()));
        fs::create_dir_all(&self.dir).and_then(|_| fs::write(to.with_extension("new"), bytes)).map_err(|e| e.to_string())?;
        while let Some(old) = self.path(k) { fs::remove_file(old).map_err(|e| e.to_string())? }
        while let Some(old) = self.before(k) { fs::remove_file(old).map_err(|e| e.to_string())? }
        let _ = fs::remove_dir_all(self.dir.join("made"));
        fs::rename(to.with_extension("new"), to).map_err(|e| e.to_string())
    }
}
pub fn size(bytes: &[u8]) -> Option<(u32, u32)> { image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok() }

// ---- Steam

/// Games on Steam with this name in it: (id, name).
pub fn search(name: &str) -> Result<Vec<(u32, String)>, Error> {
    let v = net::json(&format!("https://store.steampowered.com/api/storesearch/?cc=us&l=en&term={}", net::escape(name)), "")?;
    Ok(v["items"].as_array().into_iter().flatten().filter_map(|i| Some((i["id"].as_u64()? as u32, i["name"].as_str()?.to_string()))).collect())
}
/// The one game with exactly this name. Never a guess: no match and several matches both give None.
pub fn exact(name: &str, found: &[(u32, String)]) -> Option<u32> {
    // "OneShot" before "One Shot"
    let spelled: Vec<u32> = found.iter().filter(|f| f.1.to_lowercase() == name.to_lowercase()).map(|f| f.0).collect();
    let same: Vec<u32> = found.iter().filter(|f| norm(&f.1) == norm(name)).map(|f| f.0).collect();
    [spelled, same].iter().find(|l| !l.is_empty()).filter(|l| l.len() == 1).map(|l| l[0])
}

/// Everything Steam's store knows about the pictures and trailers of a game.
pub fn store(id: u32) -> Result<Value, Error> {
    let q = serde_json::json!({ "ids": [{ "appid": id }], "context": { "language": "english", "country_code": "US" },
        "data_request": { "include_assets": true, "include_trailers": true, "include_screenshots": true } });
    let mut v = net::json(&format!("https://api.steampowered.com/IStoreBrowseService/GetItems/v1/?input_json={}", net::escape(&q.to_string())), "")?;
    let item = v["response"]["store_items"][0].take();
    if item["success"] != 1 { return Err(Error::Missing) }
    Ok(item)
}
/// The pictures of one kind in a store answer, best first.
pub fn on_steam(id: u32, item: &Value, k: Kind) -> Vec<Choice> {
    const AT: &str = "https://shared.akamai.steamstatic.com/store_item_assets/";
    let a = &item["assets"];
    let form = a["asset_url_format"].as_str().map_or(format!("steam/apps/{id}/${{FILENAME}}"), String::from);
    let file = |label: &str, name: &str| Choice { label: label.into(), url: format!("{AT}{}", form.replace("${FILENAME}", name)) };
    let asset = |label: &str, key: &str| a[key].as_str().map(|n| file(label, n));
    let mut out: Vec<Choice> = match k {
        Kind::Cover => vec![asset("Steam cover", "library_capsule_2x").or(asset("Steam cover", "library_capsule")).unwrap_or_else(|| file("Steam cover", "library_600x900_2x.jpg"))],
        Kind::Back => asset("Steam background", "library_hero_2x").or(asset("Steam background", "library_hero")).into_iter().collect(),
        Kind::Logo => vec![file("Steam logo", "logo_2x.png"), file("Steam logo, small", "logo.png")],
        Kind::Icon => vec![],
    };
    if k == Kind::Back {
        let shots = item["screenshots"]["all_ages_screenshots"].as_array().into_iter().chain(item["screenshots"]["mature_content_screenshots"].as_array()).flatten();
        out.extend(shots.filter_map(|s| s["filename"].as_str()).map(|f| Choice { label: "Screenshot".into(), url: format!("{AT}{f}") }));
    }
    out
}

// ---- SteamGridDB, only with the player's own key

pub fn on_grid(key: &str, steam: Option<u32>, name: &str, k: Kind) -> Result<Vec<Choice>, Error> {
    const AT: &str = "https://www.steamgriddb.com/api/v2";
    let head = format!("Authorization: Bearer {key}");
    let of = match steam {
        Some(id) => format!("steam/{id}"),
        None => {
            let v = net::json(&format!("{AT}/search/autocomplete/{}", net::escape(name)), &head)?;
            match v["data"].as_array().into_iter().flatten().find(|g| g["name"].as_str().is_some_and(|n| norm(n) == norm(name))) { Some(g) => format!("game/{}", g["id"]), None => return Ok(vec![]) }
        }
    };
    let what = match k { Kind::Cover => "grids", Kind::Back => "heroes", Kind::Logo => "logos", Kind::Icon => "icons" };
    let extra = if k == Kind::Cover { "?dimensions=600x900,660x930&types=static" } else if k == Kind::Icon { "" } else { "?types=static" };
    let v = net::json(&format!("{AT}/{what}/{of}{extra}"), &head)?;
    let mut all: Vec<(u64, Choice)> = v["data"].as_array().into_iter().flatten().filter(|p| !p["nsfw"].as_bool().unwrap_or(false))
        .filter_map(|p| Some((p["width"].as_u64()? * p["height"].as_u64()?, Choice { label: "SteamGridDB".into(), url: p["url"].as_str()?.into() }))).collect();
    all.sort_by_key(|p| std::cmp::Reverse(p.0));
    Ok(all.into_iter().take(24).map(|p| p.1).collect())
}

/// The player's SteamGridDB key.
pub fn grid_key() -> Option<String> { data::secret("Gameluncher SteamGridDB") }
pub fn set_grid_key(key: &str) -> Result<(), String> { data::set_secret("Gameluncher SteamGridDB", key) }
/// Does SteamGridDB take this key?
pub fn try_grid_key(key: &str) -> Result<(), Error> { net::json("https://www.steamgriddb.com/api/v2/search/autocomplete/portal", &format!("Authorization: Bearer {}", key.trim())).map(|_| ()) }

// ---- everything for one game

#[derive(Default, Debug)]
pub struct Fetched { pub steam: Option<u32>, /** what was saved, and from where */ pub got: Vec<(&'static str, String)>, /** something could not be reached: try again another time */ pub again: bool }

/// Finds and saves what a game does not have yet. `grid_first`: SteamGridDB before Steam, for background, cover and logo.
/// `again`: also what it has, except the player's own pictures; the old one stays until the new one is there.
pub fn fetch(g: &Game, key: Option<&str>, grid_first: [bool; 3], again: bool) -> Fetched {
    let (files, mut out) = (Files::of(g), Fetched { steam: g.steam, ..Default::default() });
    let mut check = |r: Result<Vec<u8>, Error>| match r { Ok(b) => Some(b), Err(Error::Missing) => None, Err(e) => { data::log(&format!("pictures for {}: {e}", g.name)); out.again = true; None } };

    if files.path(Kind::Icon).is_none() {
        let exe = g.exe.clone().or_else(|| scan::scan_one(&g.dir).into_iter().next()?.exes.into_iter().next());
        if let Some(i) = exe.and_then(|e| exe_icon(&e)) {
            let mut b = Cursor::new(vec![]);
            if i.write_to(&mut b, image::ImageFormat::Png).is_ok() && files.put(Kind::Icon, b.get_ref()).is_ok() { out.got.push(("icon", String::new())) }
        }
    }
    let mut item = out.steam.map_or(Err(Error::Missing), store);
    // no id, or one Steam does not know: cracked copies carry made-up ones
    if item == Err(Error::Missing) {
        // what is not found may still end with something that does not belong to the name
        for n in [g.name.clone()].into_iter().chain(scan::shorter(&g.name)) {
            match search(&n) { Ok(f) => out.steam = exact(&n, &f), Err(e) => { check(Err(e)); break } }
            if out.steam.is_some() { break }
        }
        if let Some(id) = out.steam { item = store(id) }
    }
    let item = item.unwrap_or_else(|e| { check(Err(e)); Value::Null });
    for (k, grid_first) in [Kind::Back, Kind::Cover, Kind::Logo].into_iter().zip(grid_first) {
        if files.path(k).is_some() && (!again || g.from.get(k.name()).is_none_or(|u| u.is_empty())) { continue }
        let mut list = match out.steam { Some(id) if !item.is_null() => on_steam(id, &item, k), _ => vec![] };
        if k == Kind::Back { list.truncate(2) } // one screenshot is enough to stand in
        if let Some(key) = key {
            let grid = on_grid(key, out.steam, &g.name, k).unwrap_or_default().into_iter().take(1);
            if grid_first { list.splice(0..0, grid); } else { list.extend(grid) }
        }
        // the first good one; a small picture only when nothing better comes
        let enough = match k { Kind::Cover => 600, Kind::Back => 1920, _ => 600 };
        let mut best: Option<(u32, Vec<u8>, String)> = None;
        for c in &list {
            let Some(b) = check(net::get(&c.url, "")) else { continue };
            let Some((w, _)) = size(&b) else { continue };
            if best.as_ref().is_none_or(|x| w > x.0) { best = Some((w, b, c.url.clone())) }
            if best.as_ref().is_some_and(|x| x.0 >= enough) { break }
        }
        if let Some((_, b, url)) = best { match files.put(k, &b) { Ok(()) => out.got.push((k.name(), url)), Err(e) => data::log(&format!("{} for {}: {e}", k.name(), g.name)) } }
    }
    out
}

/// The biggest icon inside a program.
/// shortcut: Windows enlarges it when the program has no 256 px one
pub fn exe_icon(exe: &Path) -> Option<RgbaImage> {
    use windows::{Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::*}, core::HSTRING};
    let mut path = [0u16; 260];
    let name = HSTRING::from(exe);
    if name.len() >= 260 { return None }
    path[..name.len()].copy_from_slice(&name);
    unsafe {
        let mut icon = [HICON::default()];
        if PrivateExtractIconsW(&path, 0, 256, 256, Some(&mut icon), None, 0) == 0 || icon[0].is_invalid() { return None }
        let mut info = ICONINFO::default();
        let ok = GetIconInfo(icon[0], &mut info).is_ok();
        let mut head = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: 256, biHeight: -256, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; 256 * 256 * 4];
        let dc = GetDC(None);
        let lines = if ok { GetDIBits(dc, info.hbmColor, 0, 256, Some(px.as_mut_ptr().cast()), &mut head, DIB_RGB_COLORS) } else { 0 };
        ReleaseDC(None, dc);
        let _ = (DeleteObject(info.hbmColor.into()), DeleteObject(info.hbmMask.into()), DestroyIcon(icon[0]));
        if lines == 0 { return None }
        for p in px.chunks_exact_mut(4) { p.swap(0, 2) }
        if px.iter().skip(3).step_by(4).all(|a| *a == 0) { px.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255) } // very old icons have no alpha
        RgbaImage::from_raw(256, 256, px)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_an_exact_name_counts() {
        let f = [(5628110, "OneShot: The Pancake Episode".to_string()), (420530, "OneShot".into()), (571210, "OneShot OST".into())];
        assert_eq!(exact("OneShot", &f), Some(420530));
        assert_eq!(exact("OneShot", &[(1498690, "One Shot".into()), f[1].clone()]), Some(420530));
        assert_eq!(exact("Oneshot Pancake", &f), None);
        assert_eq!(exact("OneShot", &[f[1].clone(), (1, "ONESHOT".into())]), None);
        assert_eq!(exact("God of War Ragnarok", &[(2322010, "God of War Ragnarök".into())]), Some(2322010));
    }
    #[test]
    fn steam_addresses() {
        let item = serde_json::json!({ "assets": { "asset_url_format": "steam/apps/620/${FILENAME}?t=1", "library_hero_2x": "abc/library_hero_2x.jpg" }, "screenshots": { "all_ages_screenshots": [{ "filename": "steam/apps/620/ss_1.jpg?t=1" }] } });
        let b = on_steam(620, &item, Kind::Back);
        assert_eq!(b[0].url, "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/620/abc/library_hero_2x.jpg?t=1");
        assert_eq!((b.len(), b[1].label.as_str()), (2, "Screenshot"));
        assert_eq!(on_steam(620, &Value::Null, Kind::Cover)[0].url, "https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/620/library_600x900_2x.jpg");
    }
    #[test]
    fn pictures_replace_each_other() {
        let f = Files { dir: std::env::temp_dir().join(format!("gameluncher-art-{}", std::process::id())), sample: None };
        let make = |t| { let mut b = Cursor::new(vec![]); image::RgbImage::new(4, 6).write_to(&mut b, t).unwrap(); b.into_inner() };
        f.put(Kind::Cover, &make(image::ImageFormat::Png)).unwrap();
        assert!(f.path(Kind::Cover).unwrap().ends_with("cover.png"));
        f.put(Kind::Cover, &make(image::ImageFormat::Jpeg)).unwrap();
        assert!(f.path(Kind::Cover).unwrap().ends_with("cover.jpg"));
        assert!(f.put(Kind::Cover, b"<html>").is_err() && f.path(Kind::Cover).is_some(), "a bad file leaves the old picture");
        fs::remove_dir_all(&f.dir).unwrap();
    }
    /// With Real-ESRGAN in the `tools` of a throwaway data folder.
    #[test]
    #[ignore = "needs Real-ESRGAN and a graphics card"]
    fn a_small_picture_gets_sharp_and_back() {
        let f = Files { dir: std::env::temp_dir().join(format!("gameluncher-sharp-{}", std::process::id())), sample: None };
        let small = { let mut b = Cursor::new(vec![]); image::RgbImage::from_fn(200, 300, |x, y| image::Rgb([x as u8, y as u8, 90])).write_to(&mut b, image::ImageFormat::Png).unwrap(); b.into_inner() };
        f.put(Kind::Cover, &small).unwrap();
        assert!(f.small(Kind::Cover, 1080));
        f.sharpen(Kind::Cover).unwrap();
        assert_eq!(size(&fs::read(f.path(Kind::Cover).unwrap()).unwrap()), Some((800, 1200)));
        assert!(!f.small(Kind::Cover, 1080), "not a second time");
        f.put(Kind::Cover, &fs::read(f.before(Kind::Cover).unwrap()).unwrap()).unwrap();
        assert!(fs::read(f.path(Kind::Cover).unwrap()).unwrap() == small && f.before(Kind::Cover).is_none());
        fs::remove_dir_all(&f.dir).unwrap();
    }
    /// `cargo test --release real_art -- --ignored --nocapture`
    #[test]
    #[ignore = "uses the internet"]
    fn real_art() {
        for (id, name) in [(None, "OneShot"), (None, "Big Walk"), (Some(1245620), "Elden Ring"), (None, "No Such Game Anywhere 9")] {
            let g = Game { id: 900000 + id.unwrap_or(0) % 1000 + name.len() as u32, name: name.into(), steam: id, ..Default::default() };
            let (t, r) = (std::time::Instant::now(), fetch(&g, None, [false; 3], false));
            println!("{name}: {r:?} in {:.1} s", t.elapsed().as_secs_f32());
            for k in [Kind::Cover, Kind::Back, Kind::Logo] { println!("   {k:?} {:?}", Files::of(&g).path(k).and_then(|p| size(&fs::read(p).unwrap()))) }
            let _ = fs::remove_dir_all(Files::of(&g).dir);
        }
    }
}
