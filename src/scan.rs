//! Finds games in ordinary folders and works out which exe starts them. Only reads. When unsure it says so.
use std::{collections::HashMap, fs, path::{Path, PathBuf}};

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub dir: PathBuf,
    /// Best first. When not `ready`, the player chooses.
    pub exes: Vec<PathBuf>,
    pub ready: bool,
    pub steam: Option<u32>,
    /// From a shortcut: what it passes to the game.
    pub args: String,
}

/// Programs that never are the game.
const HELPERS: [&str; 31] = ["unins", "setup", "redist", "vcredist", "dxwebsetup", "dotnet", "physx", "crash", "crs", "prereq", "quicksfv", "rapidcrc",
    "createdump", "languagechanger", "notificationhelper", "steamshim", "cefsharp", "subprocess", "webhelper", "gamebrowser", "patcher", "activation", "checker",
    "utility", "wdapp", "console", "benchmark", "dedicatedserver", "installer", "updater", "report"];
/// Folders with other people's tools in them.
const TOOLS: [&str; 7] = ["jre", "jre64", "jdk", "melonloader", "bepinex", "thirdparty", "redist"];

struct Exe { path: String, unity: bool }
impl Exe {
    fn parts(&self) -> Vec<&str> { self.path.split('\\').collect() }
    fn stem(&self) -> &str { let n = self.path.rsplit('\\').next().unwrap(); n.rsplit_once('.').map_or(n, |x| x.0) }
    fn folder(&self) -> &str { self.path.rsplit_once('\\').map_or("", |x| x.0) }
    fn depth(&self) -> i32 { self.path.matches('\\').count() as i32 }
    fn shipping(&self) -> bool { self.stem().to_lowercase().ends_with("-shipping") }
    fn helper(&self) -> bool {
        let (n, p) = (norm(self.stem()), self.parts());
        n.is_empty() || HELPERS.iter().any(|h| n.contains(h))
            || p[..p.len() - 1].iter().any(|d| { let d = d.to_lowercase(); d.ends_with("_data") || TOOLS.contains(&d.as_str()) })
    }
}

/// Only what counts when comparing names: letters and digits, without accents.
pub fn norm(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).map(|c| match c { 'à'..='å' => 'a', 'è'..='ë' => 'e', 'ì'..='ï' => 'i', 'ò'..='ö' | 'ø' | 'ō' => 'o', 'ù'..='ü' | 'ū' => 'u', 'ñ' => 'n', 'ç' => 'c', c => c }).collect()
}

/// How well a file name fits a game name, 0 to 10. "GoWR" fits "God of War Ragnarok" by its initials.
fn fits(stem: &str, name: &str) -> i32 {
    let (a, b) = (norm(stem), norm(name));
    let initials: String = name.split(|c: char| !c.is_alphanumeric()).filter_map(|w| w.chars().next()).flat_map(char::to_lowercase).collect();
    if a == b { 10 } else if a.len() >= 3 && b.contains(&a) || b.len() >= 3 && a.contains(&b) || a.len() >= 2 && a == initials { 8 } else { 0 }
}

/// Where a name ends: sites and people that pack games, and words about the copy instead of the game. None is a word that names of games use.
const JUNK: [&str; 24] = ["ankergames", "incl", "repack", "early", "kryoto", "steamrip", "steamunlocked", "fitgirl", "dodi", "elamigos", "igggames", "igg", "ovagames", "gamesdrive", "onlinefix", "repacks", "gogunlocked", "gog", "skidrow", "tenoke", "razor1911", "multi", "x64", "win64"];
const GROUPS: [&str; 10] = ["RUNE", "CODEX", "PLAZA", "EMPRESS", "RELOADED", "CPY", "FLT", "HOODLUM", "DARKSiDERS", "P2P"];
/// The same name without its last word, then without the last two. Numbers stay: "Slime Rancher" is another game than "Slime Rancher 2".
/// A name with ":" never was a folder, so nothing foreign is at its end: "Army Men: Sarge's Heroes" is not "Army Men".
pub fn shorter(name: &str) -> Vec<String> {
    if name.contains(':') { return vec![] }
    let w: Vec<&str> = name.split_whitespace().collect();
    let number = |w: &str| w.chars().any(|c| c.is_ascii_digit()) || w.chars().all(|c| "IVX".contains(c));
    (1..=2).take_while(|&n| w.len() >= n + 2 && !number(w[w.len() - n])).map(|n| w[..w.len() - n].join(" ").trim_end_matches([' ', '-', ':', ',']).to_string()).collect()
}
/// For comparing games: the name without its edition, "Horizon Forbidden West Complete Edition" is "horizonforbiddenwest".
pub fn same_name(a: &str, b: &str) -> bool {
    let bare = |s: &str| { let mut n = norm(s); while let Some(m) = ["edition", "complete", "deluxe", "definitive", "ultimate", "gameoftheyear", "goty"].iter().find_map(|e| n.strip_suffix(e).filter(|m| !m.is_empty())) { n = m.into() } n };
    bare(a) == bare(b)
}

/// "CrossCode.v1.4.2.1.Incl.ALL.DLC" is "CrossCode", "Elden-Ring-AnkerGames" is "Elden Ring".
pub fn clean_name(folder: &str) -> String {
    let mut s: String = folder.chars().filter(|c| !"™®©".contains(*c)).collect();
    // "Some.Game-RUNE": only in this form and in capitals, because these are also words in names of games
    if !s.contains(' ') && let Some((a, z)) = s.rsplit_once('-') && GROUPS.contains(&z) { s = a.into() }
    if !s.contains(' ') { s = s.replace(['.', '-', '_'], " ") }
    let mut out: Vec<&str> = vec![];
    let words: Vec<&str> = s.split_whitespace().collect();
    for (i, w) in words.iter().copied().enumerate() {
        let l = w.to_lowercase();
        let number = |w: Option<&&str>| w.is_some_and(|w| w.starts_with(|c: char| c.is_ascii_digit()));
        let version = l.strip_prefix('v').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())) || l.matches('.').count() >= 2 && l.starts_with(|c: char| c.is_ascii_digit());
        if !out.is_empty() && (version || JUNK.contains(&l.trim_matches(|c: char| !c.is_alphanumeric())) || l == "build" && number(words.get(i + 1)) || l.starts_with(['(', '['])) { break }
        out.push(w);
    }
    out.join(" ").trim_end_matches([' ', '-']).to_string()
}

/// The games in one folder, from the paths of its exes: (name, exes best first, sure).
fn judge(folder: &str, all: Vec<Exe>) -> Vec<(String, Vec<String>, bool)> {
    let name = clean_name(folder);
    let mut c: Vec<Exe> = all.into_iter().filter(|e| !e.helper()).collect();
    // Unreal: a small exe starts the big one in <project>\Binaries\Win64 below it
    let small: Vec<String> = c.iter().filter(|e| !e.shipping()).map(|e| e.folder().to_string()).collect();
    c.retain(|e| { let p = e.parts(); !e.shipping() || p.len() < 4 || !small.contains(&p[..p.len() - 4].join("\\")) });
    // the 32-bit twin of a 64-bit game
    let is32 = |e: &Exe| e.parts().iter().any(|p| ["win32", "x86"].contains(&p.to_lowercase().as_str()));
    let good: Vec<String> = c.iter().filter(|e| !is32(e)).map(|e| norm(e.stem())).collect();
    c.retain(|e| !is32(e) || !good.contains(&norm(e.stem())));

    // several complete games in one folder: every Unity game has its own "<name>_Data"
    let homes: Vec<String> = { let mut h: Vec<String> = c.iter().filter(|e| e.unity).map(|e| e.folder().to_string()).collect(); h.dedup(); h };
    if homes.len() > 1 {
        return homes.iter().flat_map(|h| {
            let mine = c.iter().filter(|e| e.unity && e.folder() == h).map(|e| Exe { path: e.path.clone(), unity: true }).collect();
            let title = if h.is_empty() { folder } else { h.split('\\').next().unwrap() };
            let mut r = judge_one(&clean_name(title), mine);
            r.0 = clean_name(title);
            Some(r)
        }).collect();
    }
    if c.is_empty() { vec![] } else { vec![judge_one(&name, c)] }
}

fn judge_one(name: &str, c: Vec<Exe>) -> (String, Vec<String>, bool) {
    let score = |e: &Exe| {
        let p = e.parts();
        fits(e.stem(), name).max(p[..p.len() - 1].iter().map(|d| fits(e.stem(), d) - 1).max().unwrap_or(0)) - e.depth()
    };
    let guard = |e: &Exe| norm(e.stem()) == "startprotectedgame";
    let launcher = |e: &Exe| norm(e.stem()).contains("launcher");
    // launchers and mod loaders stay on the list to choose from, but do not count while there is a real game exe
    let (mut main, mut extra): (Vec<Exe>, Vec<Exe>) = c.into_iter().partition(|e| !launcher(e));
    if main.is_empty() { std::mem::swap(&mut main, &mut extra) }
    main.sort_by_key(|e| (guard(e), -score(e), e.path.clone()));
    let tops: Vec<&str> = main.iter().map(|e| e.parts()[0]).collect();
    let scattered = main.iter().all(|e| e.depth() > 0) && tops.iter().any(|t| *t != tops[0]);
    let sure = main.len() == 1 || !main.iter().any(guard) && !scattered && score(&main[0]) - score(&main[1]) >= 3;
    // a folder of a company, not of a game
    let title = if fits(main[0].stem(), name) == 0 && scattered { clean_name(tops[0]) } else { name.to_string() };
    (title, main.into_iter().chain(extra).map(|e| e.path).collect(), sure)
}

/// All games in one of the player's game folders.
pub fn scan(root: &Path) -> Vec<Found> { merge_copies(folders(root).iter().flat_map(|d| scan_one(d)).collect()) }
fn folders(root: &Path) -> Vec<PathBuf> {
    fs::read_dir(root).into_iter().flatten().flatten().filter(|d| d.file_type().is_ok_and(|t| t.is_dir())).map(|d| d.path()).collect()
}
/// The game, or the few games, in a folder that belongs to it.
pub fn scan_one(dir: &Path) -> Vec<Found> {
    let (mut exes, mut ids) = (vec![], vec![]);
    walk(dir, dir, 0, &mut exes, &mut ids);
    let games = judge(&dir.file_name().unwrap_or_default().to_string_lossy(), exes);
    let several = games.len() > 1;
    games.into_iter().map(|(name, paths, ready)| {
        let exes: Vec<PathBuf> = paths.iter().map(|p| dir.join(p)).collect();
        let home = if several { exes[0].parent().unwrap().to_path_buf() } else { dir.to_path_buf() };
        // the id that lies deepest inside this game's own folder, and not in another game's
        let steam = ids.iter().filter(|(p, _)| p.starts_with(&home) && (!several || home != dir || p.parent() == Some(&*home))).map(|x| x.1).next();
        Found { name, dir: home, exes, ready, steam, args: String::new() }
    }).collect()
}

/// What the player dropped on the window.
#[derive(Debug, PartialEq)]
pub enum Dropped { Games(Vec<Found>), Folder(PathBuf), Nothing }
pub fn dropped(p: &Path) -> Dropped {
    if p.is_dir() {
        let has_exe = fs::read_dir(p).into_iter().flatten().flatten().any(|f| f.path().extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")));
        // a folder with several games below it is a game folder, unless its own exe says it is one game
        if !has_exe && scan(p).len() > 1 { return Dropped::Folder(p.into()) }
        return Dropped::Games(scan_one(p));
    }
    let stem = p.file_stem().unwrap_or_default().to_string_lossy();
    let title = || clean_name(stem.trim_end_matches(" - Shortcut"));
    match p.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
        Some("exe") => Dropped::Games(vec![one_exe(p)]),
        Some("lnk") => match shortcut(p) {
            Some((exe, args)) if exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) => Dropped::Games(vec![Found { name: title(), args, ..one_exe(&exe) }]),
            Some((dir, _)) if dir.is_dir() => dropped(&dir),
            _ => Dropped::Nothing,
        },
        // Steam puts these on the desktop
        Some("url") => match fs::read(p).ok().and_then(|t| steam_link(&String::from_utf8_lossy(&t))) {
            Some(id) => Dropped::Games(vec![Found { name: title(), dir: PathBuf::new(), exes: vec![], ready: true, steam: Some(id), args: String::new() }]),
            None => Dropped::Nothing,
        },
        _ => Dropped::Nothing,
    }
}
fn steam_link(text: &str) -> Option<u32> { text.lines().find_map(|l| l.trim().strip_prefix("URL=steam://rungameid/")?.parse().ok()) }

/// One exe the player pointed at: the folder above it that fits its name tells what the game is called.
fn one_exe(exe: &Path) -> Found {
    let stem = exe.file_stem().unwrap_or_default().to_string_lossy();
    let stem = stem.split("-Win").next().unwrap();
    let parent = exe.parent().unwrap_or(exe);
    let home = parent.ancestors().take(6).find(|d| d.file_name().is_some_and(|n| {
        let n = clean_name(&n.to_string_lossy());
        !["game", "games", "bin", "binaries", "win64"].contains(&norm(&n).as_str()) && fits(stem, &n) > 0
    }));
    let mut ids = vec![];
    if let Some(h) = home { walk(h, h, 0, &mut vec![], &mut ids) }
    Found {
        name: home.and_then(|h| h.file_name()).map_or_else(|| clean_name(stem), |n| clean_name(&n.to_string_lossy())),
        dir: home.unwrap_or(parent).into(), exes: vec![exe.into()], ready: true, steam: ids.first().map(|x| x.1), args: String::new(),
    }
}

/// Where a Windows shortcut leads, and what it passes along.
pub fn shortcut(p: &Path) -> Option<(PathBuf, String)> {
    use windows::{Win32::{System::Com::*, UI::Shell::{IShellLinkW, ShellLink}}, core::{HSTRING, Interface}};
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>().ok()?.Load(&HSTRING::from(p), STGM_READ).ok()?;
        let text = |b: &[u16]| HSTRING::from_wide(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())]);
        let (mut path, mut args) = ([0u16; 1024], [0u16; 1024]);
        link.GetPath(&mut path, std::ptr::null_mut(), 0).ok()?;
        let _ = link.GetArguments(&mut args);
        (path[0] != 0).then(|| (PathBuf::from(text(&path).to_os_string()), text(&args).to_string_lossy()))
    }
}

/// Folders on this PC that look like they hold games, to suggest the first time.
pub fn likely_folders() -> Vec<PathBuf> {
    ('C'..='Z').flat_map(|d| ["Games", "GOG Games", "Epic Games", "Program Files\\Epic Games", "Program Files (x86)\\GOG Galaxy\\Games"].map(|n| PathBuf::from(format!("{d}:\\{n}")))).filter(|p| p.is_dir()).collect()
}
/// Everything: the player's folders and what Steam has installed.
pub fn everything(roots: &[PathBuf]) -> Vec<Found> {
    let steam = steam_games();
    let mut all = merge_copies(roots.iter().flat_map(|r| scan(r)).collect());
    all.retain(|f| !steam.iter().any(|s| f.dir.starts_with(&s.dir)));
    all.extend(steam);
    all
}

/// The same game in two places is one game, and the player chooses the copy.
pub fn merge_copies(all: Vec<Found>) -> Vec<Found> {
    let (mut out, mut at): (Vec<Found>, HashMap<String, usize>) = (vec![], HashMap::new());
    for f in all {
        match at.get(&norm(&f.name)) {
            Some(&i) => { let o = &mut out[i]; o.exes.extend(f.exes); o.ready = false; o.steam = o.steam.or(f.steam) }
            None => { at.insert(norm(&f.name), out.len()); out.push(f) }
        }
    }
    out.sort_by_key(|f| (f.ready, f.name.to_lowercase())); // the ones to answer come first
    out
}

/// Every value with this key in one of Steam's own text files.
fn vdf(text: &str, key: &str) -> Vec<String> {
    text.lines().filter_map(|l| {
        let p: Vec<&str> = l.trim().splitn(4, '"').collect(); // "", key, spaces, value"
        (p.len() == 4 && p[1].eq_ignore_ascii_case(key)).then(|| p[3].trim_end_matches('"').replace("\\\\", "\\"))
    }).collect()
}
/// Where Steam keeps games: its own folder first.
pub fn steam_libraries() -> Vec<String> {
    use windows::{Win32::System::Registry::*, core::{HSTRING, w}};
    let mut buf = [0u16; 520];
    let mut size = size_of_val(&buf) as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Valve\\Steam"), w!("SteamPath"), RRF_RT_REG_SZ, None, Some(buf.as_mut_ptr().cast()), Some(&mut size)) };
    if r.is_err() { return vec![] }
    let steam = PathBuf::from(HSTRING::from_wide(&buf[..(size as usize / 2).saturating_sub(1)]).to_os_string());
    let mut libs = vdf(&fs::read_to_string(steam.join("steamapps/libraryfolders.vdf")).unwrap_or_default(), "path");
    if libs.is_empty() { libs.push(steam.display().to_string()) }
    libs
}
/// Games installed by Steam. They are started through Steam, so there is no exe to choose.
pub fn steam_games() -> Vec<Found> {
    let mut out = vec![];
    for apps in steam_libraries().iter().map(|l| Path::new(l).join("steamapps")) {
        for f in fs::read_dir(&apps).into_iter().flatten().flatten().filter(|f| f.file_name().to_string_lossy().starts_with("appmanifest_")) {
            let t = fs::read_to_string(f.path()).unwrap_or_default();
            let one = |k| vdf(&t, k).into_iter().next();
            let (Some(id), Some(name), Some(d)) = (one("appid").and_then(|i| i.parse().ok()), one("name"), one("installdir")) else { continue };
            // not games: the shared files of Steam, Wallpaper Engine, Proton and the Linux runtimes
            if [228980, 431960].contains(&id) || name.starts_with("Proton") || name.starts_with("Steam Linux Runtime") || name.starts_with("Steamworks") { continue }
            out.push(Found { name, dir: apps.join("common").join(d), exes: vec![], ready: true, steam: Some(id), args: String::new() });
        }
    }
    out
}

fn walk(root: &Path, dir: &Path, depth: u32, exes: &mut Vec<Exe>, ids: &mut Vec<(PathBuf, u32)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let (p, name, Ok(t)) = (e.path(), e.file_name().to_string_lossy().into_owned(), e.file_type()) else { continue };
        let low = name.to_lowercase();
        if t.is_dir() { if depth < 7 { walk(root, &p, depth + 1, exes, ids) } }
        else if low.ends_with(".exe") {
            let unity = p.with_file_name(format!("{}_Data", &name[..name.len() - 4])).is_dir();
            if let Ok(r) = p.strip_prefix(root) { exes.push(Exe { path: r.to_string_lossy().into_owned(), unity }) }
        }
        else if let Some(id) = steam_id(&low, &p).filter(|&id| id != 480) { ids.push((p, id)) } // 480 is Valve's example
    }
}
fn steam_id(low: &str, p: &Path) -> Option<u32> {
    let text = || fs::read(p).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    match low {
        "steam_appid.txt" => text()?.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok(),
        "steam_emu.ini" => text()?.lines().find_map(|l| { let (k, v) = l.split_once('=')?; if k.trim().eq_ignore_ascii_case("appid") { v.trim().parse().ok() } else { None } }),
        _ => low.strip_prefix("appmanifest_")?.strip_suffix(".acf")?.parse().ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The owner's folders as they were on 2026-12-28. `*` marks a Unity game (it has a "_Data" folder).
    const REAL: &[(&str, &str, &str, bool)] = &[
        // folder, exes, expected "name: exe", sure
        ("Queen's Domain - Kryoto", "QueensDomain.exe|QueensDomain\\Binaries\\Win64\\QueensDomain-Win64-Shipping.exe", "Queen's Domain: QueensDomain.exe", true),
        ("ROUTINE", "Routine.exe|Routine\\Binaries\\Win64\\Routine-Win64-Shipping.exe", "ROUTINE: Routine.exe", true),
        ("Big Walk", "*Big Walk.exe|UnityCrashHandler64.exe", "Big Walk: Big Walk.exe", true),
        ("Bloodthief", "bloodthief.console.exe|bloodthief.exe", "Bloodthief: bloodthief.exe", true),
        ("BOOST VECTOR EX", "*BVEX\\BVEX.exe", "BOOST VECTOR EX: BVEX\\BVEX.exe", true),
        ("Core Keeper v1.2.1.3", "*Core Keeper\\CoreKeeper.exe|Core Keeper\\CoreKeeper_Data\\StreamingAssets\\Patcher\\Windows\\Core Keeper Patcher.exe", "Core Keeper: Core Keeper\\CoreKeeper.exe", true),
        ("CrossCode.v1.4.2.1.Incl.ALL.DLC", "CrossCode.exe|unins000.exe", "CrossCode: CrossCode.exe", true),
        ("Deltarune-AnkerGames", "DELTARUNE\\DELTARUNE.exe|DELTARUNE\\Redist\\vc_redist.x64.exe", "Deltarune: DELTARUNE\\DELTARUNE.exe", true),
        ("Elden-Ring-AnkerGames", "ELDEN RING\\Game\\ersc_launcher.exe|ELDEN RING\\Game\\start_protected_game.exe|ELDEN RING\\Game\\eldenring.exe", "Elden Ring: ELDEN RING\\Game\\eldenring.exe", false),
        ("Factorio", "bin\\Win32\\factorio.exe|bin\\x64\\factorio.exe", "Factorio: bin\\x64\\factorio.exe", true),
        ("God of War Ragnarok", "GoWR.exe", "God of War Ragnarok: GoWR.exe", true),
        ("Mad Max", "AVAMain.exe|EALauncher.exe|language.changer.exe|Core\\ActivationUI.exe", "Mad Max: AVAMain.exe", true),
        ("Minecraft mods", "", "", true),
        ("OneShot-AnkerGames", "OneShot\\_______.exe|OneShot\\oneshot.exe", "OneShot: OneShot\\oneshot.exe", true),
        ("Palworld", "wdapp.exe|Pal\\Binaries\\WinGDK\\Palworld-WinGDK-Shipping.exe", "Palworld: Pal\\Binaries\\WinGDK\\Palworld-WinGDK-Shipping.exe", true),
        ("Pathogenic", "GodotWorkshopUtility.exe|pathogenic.exe", "Pathogenic: pathogenic.exe", true),
        ("Riot Games", "League of Legends\\League of Legends\\LeagueClient.exe|League of Legends\\League of Legends\\LeagueClientUx.exe|2XKO\\Live\\Lion.exe|2XKO\\Live\\Lion\\Binaries\\Win64\\Lion-Win64-Shipping.exe|2XKO\\Live\\OfflineLauncher.exe|League of Legends\\League of Legends\\Game\\League of Legends.exe|League of Legends\\Teamfight Tactics\\Live\\TFTClient.exe", "League of Legends: League of Legends\\League of Legends\\Game\\League of Legends.exe", false),
        ("Severed Steel", "SeveredSteel.exe|ThankYouVeryCool\\Binaries\\Win64\\ThankYouVeryCool-Win64-Shipping.exe", "Severed Steel: SeveredSteel.exe", true),
        ("Slime Rancher 2 v1.0.2", "*Slime Rancher 2\\SlimeRancher2.exe|Slime Rancher 2\\MelonLoader\\net35\\MonoMod.exe", "Slime Rancher 2: Slime Rancher 2\\SlimeRancher2.exe", true),
        ("Stardew Valley v1.6.15 (2)", "Stardew Valley\\Stardew Valley.exe", "Stardew Valley: Stardew Valley\\Stardew Valley.exe", true),
        ("The.Messenger.v2.0.2.4", "*TheMessenger.exe|*The.Wandering.Village.Early.Access\\Windows64\\WanderingVillage.exe", "The Messenger: TheMessenger.exe|The Wandering Village: The.Wandering.Village.Early.Access\\Windows64\\WanderingVillage.exe", true),
        ("Baldur's Gate 3", "Launcher.exe|bin\\bg3.exe|bin\\bg3_dx11.exe|Launcher\\runtimes\\win-x64\\native\\CefSharp.BrowserSubprocess.exe|Launcher\\DriverVersionChecker.exe|Launcher\\LariLauncher.exe|Launcher\\LayersChecker.exe", "Baldur's Gate 3: bin\\bg3.exe", false),
        ("Persona 3 Reload", "P3R\\Binaries\\Win64\\P3R.exe", "Persona 3 Reload: P3R\\Binaries\\Win64\\P3R.exe", true),
        ("Petit Planet Game", "*PetitPlanet.exe|PetitPlanet_Data\\Plugins\\x86_64\\ZFGameBrowser.exe", "Petit Planet Game: PetitPlanet.exe", true),
        ("Project-Zomboid-AnkerGames", "Project Zomboid\\ProjectZomboid64.exe|Project Zomboid\\jre64\\bin\\java.exe|Project Zomboid\\jre64\\bin\\javaw.exe", "Project Zomboid: Project Zomboid\\ProjectZomboid64.exe", true),
        ("Recomp Library", "", "", true),
        ("Stellar Blade™", "SB.exe|SB\\Binaries\\Win64\\SB-Win64-Shipping.exe", "Stellar Blade: SB.exe", true),
    ];

    #[test]
    fn junk_ends_a_name() {
        for (folder, want) in [("Some-Game-SteamRIP.com", "Some Game"), ("Hades II [FitGirl Repack]", "Hades II"), ("Some.Game-RUNE", "Some Game"), ("Rune Factory 5", "Rune Factory 5"), ("Magic Rune", "Magic Rune"), ("Dead Cells (v3.5 DLC)", "Dead Cells"), ("Cities.Build.18", "Cities"), ("Build a Boat", "Build a Boat"), ("We Build Cities", "We Build Cities"), ("Early", "Early")] {
            assert_eq!(clean_name(folder), want, "{folder}");
        }
    }
    #[test]
    fn a_shorter_name_is_still_the_game() {
        assert_eq!(shorter("Petit Planet Game"), ["Petit Planet"]);
        assert_eq!(shorter("Mad Max Best Copy"), ["Mad Max Best", "Mad Max"]);
        for n in ["Army Men: Sarge's Heroes", "Slime Rancher 2", "Hades II", "Factorio", "Big Walk"] { assert!(shorter(n).is_empty(), "{n}") }
        assert!(same_name("Horizon Forbidden West", "Horizon Forbidden West Complete Edition") && same_name("God of War Ragnarok", "God of War Ragnarök"));
        assert!(!same_name("Slime Rancher", "Slime Rancher 2") && !same_name("Hollow Knight", "Hollow Knight: Silksong") && !same_name("Edition", ""));
    }
    #[test]
    fn the_owners_games() {
        let mut wrong = vec![];
        for (folder, exes, want, sure) in REAL {
            let c = exes.split('|').filter(|x| !x.is_empty()).map(|x| Exe { path: x.trim_start_matches('*').into(), unity: x.starts_with('*') }).collect();
            let got = judge(folder, c);
            let text = got.iter().map(|g| format!("{}: {}", g.0, g.1[0])).collect::<Vec<_>>().join("|");
            if text != *want || got.iter().any(|g| g.2 != *sure) { wrong.push(format!("{folder}\n   got  {text} {:?}\n   want {want} {sure}", got.iter().map(|g| g.2).collect::<Vec<_>>())) }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }
    #[test]
    fn engine_files_are_no_choice() {
        let c = ["2XKO\\Live\\Lion.exe", "2XKO\\Live\\Lion\\Binaries\\Win64\\Lion-Win64-Shipping.exe"].map(|p| Exe { path: p.into(), unity: false });
        assert_eq!(judge("2XKO", c.into())[0].1, ["2XKO\\Live\\Lion.exe"]);
    }
    #[test]
    fn steam_files_are_read() {
        let t = "\"AppState\"\n{\n\t\"appid\"\t\t\"620\"\n\t\"name\"\t\t\"Portal 2\"\n\t\"installdir\"\t\t\"Portal 2\"\n}";
        assert_eq!((vdf(t, "appid"), vdf(t, "name")), (vec!["620".into()], vec!["Portal 2".to_string()]));
        assert_eq!(vdf("\"path\"\t\"D:\\\\Steam\"", "path"), ["D:\\Steam"]);
    }
    #[test]
    fn two_copies_are_one_game() {
        let f = |d: &str| Found { name: "Stardew Valley".into(), dir: d.into(), exes: vec![format!("{d}\\Stardew Valley.exe").into()], ready: true, steam: None, args: String::new() };
        let m = merge_copies(vec![f("D:"), f("F:")]);
        assert!(m.len() == 1 && m[0].exes.len() == 2 && !m[0].ready);
    }
    #[test]
    fn dropped_files() {
        let d = std::env::temp_dir().join(format!("gameluncher-drop-{}", std::process::id()));
        let game = d.join("Elden-Ring-AnkerGames\\ELDEN RING\\Game");
        fs::create_dir_all(&game).unwrap();
        fs::create_dir_all(d.join("CrossCode.v1.4")).unwrap();
        for f in [game.join("eldenring.exe"), d.join("CrossCode.v1.4\\CrossCode.exe")] { fs::write(f, "").unwrap() }
        fs::write(game.join("steam_appid.txt"), "1245620").unwrap();
        fs::write(d.join("Portal 2.url"), "[InternetShortcut]\r\nURL=steam://rungameid/620\r\n").unwrap();
        let Dropped::Games(g) = dropped(&game.join("eldenring.exe")) else { panic!() };
        assert_eq!((g[0].name.as_str(), g[0].steam, g[0].ready), ("ELDEN RING", Some(1245620), true));
        let Dropped::Games(g) = dropped(&d.join("Portal 2.url")) else { panic!() };
        assert_eq!((g[0].name.as_str(), g[0].steam), ("Portal 2", Some(620)));
        let Dropped::Games(g) = dropped(&d.join("CrossCode.v1.4")) else { panic!() };
        assert_eq!((g.len(), g[0].name.as_str()), (1, "CrossCode"));
        assert_eq!(dropped(&d), Dropped::Folder(d.clone()));
        fs::write(d.join("notes.txt"), "").unwrap();
        assert_eq!(dropped(&d.join("notes.txt")), Dropped::Nothing);
        fs::remove_dir_all(d).unwrap();
    }
    /// `cargo test --release real_folders -- --ignored --nocapture`
    #[test]
    #[ignore = "needs the owner's game folders"]
    fn real_folders() {
        let t = std::time::Instant::now();
        let all = merge_copies(["C:\\Games", "D:\\Games", "F:\\Games"].iter().flat_map(|r| scan(Path::new(r))).collect());
        for f in &all { println!("{} {:<26} {:<8} {}", if f.ready { "ready   " } else { "NOT SURE" }, f.name, f.steam.map_or("-".into(), |i| i.to_string()), f.exes.iter().take(if f.ready { 1 } else { 9 }).map(|e| e.display().to_string()).collect::<Vec<_>>().join("\n                                              ")) }
        for f in steam_games() { println!("steam    {:<26} {:?} {}", f.name, f.steam, f.dir.display()) }
        println!("{} games in {:.2} s", all.len(), t.elapsed().as_secs_f32());
    }
}
