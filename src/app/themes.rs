//! Themes: finding them, checking that they stay in their folder, loading, adding and removing.
use super::*;
use crate::shell;
use std::{collections::BTreeMap, path::Path};

pub struct Theme { pub info: Info, pub dir: PathBuf, /** came with the launcher */ pub ours: bool, /** why it does not work, or "" */ pub wrong: String }

/// Every folder with a theme in it: the launcher's own, then the player's.
pub fn all() -> BTreeMap<String, Theme> {
    let mut out = BTreeMap::new();
    for (at, ours) in [(root().join("themes"), true), (data::dir().join("themes"), false)] {
        for e in std::fs::read_dir(at).into_iter().flatten().flatten().filter(|e| e.path().join("theme.json").exists()) {
            let (name, dir) = (e.file_name().to_string_lossy().into_owned(), e.path());
            if name.starts_with('.') || out.contains_key(&name) { continue }
            let (info, wrong) = match info(&dir) { Ok(i) => (i, String::new()), Err(e) => (Info { name: name.clone(), ..Default::default() }, e) };
            out.insert(name, Theme { info, dir, ours, wrong });
        }
    }
    out
}
fn info(dir: &Path) -> Result<Info, String> { std::fs::read(dir.join("theme.json")).map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string())).map_err(|e| format!("theme.json: {e}")) }

/// A theme only decides how things look: its files must be its own, and it may not open anything.
fn check(dir: &Path) -> Result<(), String> {
    let (mut left, mut n) = (vec![dir.to_path_buf()], 0);
    while let Some(d) = left.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| e.to_string())?.flatten() {
            let (p, kind) = (e.path(), e.file_type().map_err(|e| e.to_string())?);
            let name = p.strip_prefix(dir).unwrap_or(&p).display().to_string();
            n += 1;
            if n > 500 { return Err("it has more than 500 files".into()) }
            if kind.is_symlink() { return Err(format!("{name} is a link to somewhere else")) }
            if kind.is_dir() { left.push(p); continue }
            let ext = p.extension().unwrap_or_default().to_string_lossy().to_lowercase();
            if !["slint", "json", "ttf", "otf", "ttc", "png", "jpg", "jpeg", "webp", "svg", "txt", "md"].contains(&ext.as_str()) { return Err(format!("{name} does not belong in a theme")) }
            if ext == "slint" { words(&std::fs::read_to_string(&p).map_err(|e| format!("{name}: {e}"))?).map_err(|e| format!("{name}: {e}"))? }
        }
    }
    Ok(())
}
fn words(text: &str) -> Result<(), String> {
    if text.replace('_', "-").contains("open-url") { return Err("a theme may not open addresses".into()) }
    // every text in quotes could be the address of a file
    let mut c = text.chars().peekable();
    while let Some(x) = c.next() {
        if x == '/' && c.peek() == Some(&'/') { for y in c.by_ref() { if y == '\n' { break } } continue }
        if x == '/' && c.peek() == Some(&'*') { let mut last = ' '; for y in c.by_ref() { if last == '*' && y == '/' { break } last = y } continue }
        if x != '"' { continue }
        let mut s = String::new();
        while let Some(y) = c.next() {
            match y {
                '"' => break,
                '\\' if c.peek() == Some(&'u') => { let code: String = c.by_ref().skip(2).take_while(|y| *y != '}').collect(); s.extend(u32::from_str_radix(&code, 16).ok().and_then(char::from_u32)) }
                '\\' => s.extend(c.next()),
                y => s.push(y),
            }
        }
        let outside = s.split(['/', '\\']).any(|p| p == "..") || s.starts_with(['/', '\\']) && s.len() > 1 || s.chars().nth(1) == Some(':') || s.contains(":/") || s.starts_with("data:");
        if outside { return Err(format!("\"{s}\" is outside the theme's folder")) }
    }
    Ok(())
}

pub fn load(dir: &Path) -> Result<Look, String> {
    check(dir)?;
    let info = info(dir)?;
    let mut c = Compiler::new();
    c.set_library_paths(HashMap::from([("launcher".into(), root().join("themes/shared"))]));
    c.set_edition((1, 19));
    let r = wait(c.build_from_path(dir.join("theme.slint")));
    let text = r.diagnostics().map(|d| d.to_string()).collect::<Vec<_>>().join("\n");
    if r.has_errors() { return Err(text) }
    if !text.is_empty() { data::log(&text) }
    // made ready for another thread, it leaves the compiler's own notes behind: 17 MB a theme
    let r = slint_interpreter::CompilationResult::from(r.into_send());
    Ok(Look { info, def: r.component("Theme").ok_or("theme.slint must export `Theme`")? })
}

/// Copies or unpacks a theme and puts it in place once it is known to work.
fn bring(p: &Path) -> Result<String, String> {
    let home = data::dir().join("themes");
    let tmp = home.join(".new");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let mut from = tmp.clone();
    if p.is_dir() {
        if !p.join("theme.json").exists() { return Err("there is no theme.json in it".into()) }
        check(p)?;
        copy(p, &tmp).map_err(|e| e.to_string())?
    } else {
        shell::tar(&["-xf".as_ref(), p.as_os_str(), "-C".as_ref(), tmp.as_os_str()])?;
        // a zip often holds one folder with everything in it
        if !tmp.join("theme.json").exists() { from = std::fs::read_dir(&tmp).into_iter().flatten().flatten().map(|e| e.path()).find(|d| d.join("theme.json").exists()).ok_or("there is no theme.json in it")? }
    }
    load(&from)?;
    let name: String = p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    if name.trim_matches('-').is_empty() || root().join("themes").join(&name).exists() { return Err(format!("a theme cannot be called \"{name}\"; rename the file")) }
    let (to, old) = (home.join(&name), home.join(format!(".old-{name}")));
    // a newer version of the same theme: the one before is kept beside it
    if to.exists() { let _ = std::fs::remove_dir_all(&old); std::fs::rename(&to, &old).map_err(|e| e.to_string())? }
    std::fs::rename(&from, &to).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(name)
}
pub fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)?.flatten() { if e.file_type()?.is_dir() { copy(&e.path(), &to.join(e.file_name()))? } else { std::fs::copy(e.path(), to.join(e.file_name()))?; } }
    Ok(())
}

impl App {
    /// Loads a theme unless it is loaded already. Each takes about 30 MB, so only the chosen ones stay.
    pub fn ready(&mut self, name: &str) -> bool {
        if self.looks.contains_key(name) { return true }
        let Some(t) = self.themes.get_mut(name) else { return false };
        match load(&t.dir) {
            Ok(l) => { t.wrong.clear(); self.looks.insert(name.into(), l); true }
            Err(e) => { data::log(&format!("theme {name} does not work, using Glow instead:\n{e}")); t.wrong = e; false }
        }
    }
    /// The themes that work in normal mode, or in full screen, the default one first.
    pub fn themes_for(&self, full: bool) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = self.themes.iter().filter(|(_, t)| t.wrong.is_empty() && if full { t.info.full.is_some() } else { t.info.normal.is_some() }).map(|(k, t)| (k.clone(), t.info.name.clone())).collect();
        v.sort_by_key(|x| (x.0 != if full { "slices" } else { "glow" }, x.0.clone()));
        v
    }
    pub fn add_theme(&mut self, p: PathBuf) {
        match bring(&p) {
            Ok(n) => { self.reload_themes(); let name = self.themes.get(&n).map_or(n, |t| t.info.name.clone()); self.say(&format!("{name} is added")) }
            Err(e) => { data::log(&format!("theme {}: {e}", p.display())); self.say(&format!("This theme does not work: {}", e.lines().next().unwrap_or(""))) }
        }
        self.dress_settings();
    }
    /// A theme of the player's own to change, starting as this one.
    pub fn copy_theme(&mut self, key: &str) {
        let (Some(t), home) = (self.themes.get(key), data::dir().join("themes")) else { return };
        let to = (1..).map(|n| home.join(if n == 1 { format!("my-{key}") } else { format!("my-{key}-{n}") })).find(|p| !p.exists()).unwrap();
        let named = || -> std::io::Result<()> {
            copy(&t.dir, &to)?;
            let mut v: serde_json::Value = serde_json::from_slice(&std::fs::read(to.join("theme.json"))?)?;
            (v["name"], v["maker"], v["version"]) = (format!("My {}", t.info.name).into(), "me".into(), "1".into());
            std::fs::write(to.join("theme.json"), serde_json::to_vec_pretty(&v)?)
        };
        match named() { Ok(()) => { shell::open(&to); self.reload_themes(); self.say("Change its files, then press Reload") } Err(e) => self.say(&format!("It could not be copied: {e}")) }
    }
    pub fn remove_theme(&mut self, name: &str) {
        let Some(t) = self.themes.get(name).filter(|t| !t.ours) else { return };
        if let Err(e) = std::fs::remove_dir_all(&t.dir) { return self.say(&format!("It could not be removed: {e}")) }
        let d = Settings::default();
        if self.s.theme_normal == name { self.s.theme_normal = d.theme_normal }
        if self.s.theme_full == name { self.s.theme_full = d.theme_full }
        self.reload_themes();
    }
    /// Reads every theme from the disk again and shows the current one anew.
    pub fn reload_themes(&mut self) {
        self.themes = all();
        self.looks.clear();
        // `look` makes a new window content only for another name
        self.theme.clear();
        self.mode(self.full);
    }
}

/// What "How to make one" puts in `to`: one file that tells an AI everything, and a small theme that works.
pub fn kit(to: &Path) -> std::io::Result<()> {
    let read = |p: &str| std::fs::read_to_string(root().join(p)).map(|s| s.replace("\r\n", "\n"));
    let guide = read("docs/theme-guide.txt")?;
    let mut all = format!("Make me a new theme for Gameluncher. Give me theme.json and theme.slint, complete.\nThe look I want: (write it here)\n\n{guide}");
    for f in ["app", "parts", "page"] { all += &format!("\n\n===== \"@launcher/{f}.slint\", ready to import =====\n{}", read(&format!("themes/shared/{f}.slint"))?) }
    let d = to.join("Plain");
    std::fs::create_dir_all(&d)?;
    std::fs::write(to.join("Give this to your AI.txt"), all)?;
    for f in ["theme.json", "theme.slint"] {
        let part = guide.split(&format!("----- {f} -----\n")).nth(1).and_then(|s| s.split("\n----- end -----").next());
        std::fs::write(d.join(f), part.ok_or(std::io::ErrorKind::InvalidData)?)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_theme_loads() { for (n, t) in all() { if let Err(e) = load(&t.dir) { panic!("{n}:\n{e}") } } }
    /// The starter is what people copy first, so it has to work.
    #[test]
    fn the_kits_starter_loads() {
        let d = std::env::temp_dir().join(format!("gameluncher-kit-{}", std::process::id()));
        kit(&d).unwrap();
        let r = load(&d.join("Plain")).map(|_| ());
        std::fs::remove_dir_all(&d).unwrap();
        assert_eq!(r, Ok(()));
    }
    #[test]
    fn themes_stay_in_their_folder() {
        for ok in ["import \"fonts/a.ttf\";", "import { App } from \"@launcher/app.slint\";", "text: \"Loading... 1:20\";", "// see https://slint.dev \"../x\"\ntext: \"a/b\";", "text: \"/\";"] { assert_eq!(words(ok), Ok(()), "{ok}") }
        for bad in ["@image-url(\"../a.png\")", "@image-url(\"C:/a.png\")", "@image-url(\"C:\\\\a.png\")", "@image-url(\"//server/a.png\")", "@image-url(\"https://x.y/a.png\")", "@image-url(\"\\u{2e}\\u{2e}/a.png\")", "Platform.open-url(\"x\")", "Platform.open_url(\"x\")", "/* \" */ @image-url(\"a/../../b.png\")"] { assert!(words(bad).is_err(), "{bad}") }
    }
}
