//! The launcher is its own installer: started as `Gameluncher-Setup.exe`, or anywhere without its files beside it,
//! it offers to put itself in place, for this user only and without administrator rights.
use crate::{art, data, shell};
use std::{fs, path::{Path, PathBuf}};
use windows::{Win32::{System::{Com::*, Registry::*}, UI::{Shell::*, WindowsAndMessaging::*}}, core::{HSTRING, Interface, PCWSTR, w}};
include!(concat!(env!("OUT_DIR"), "/files.rs"));

const KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Gameluncher");
pub const NAME: &str = "Gameluncher-Setup.exe";
fn known(var: &str) -> PathBuf { std::env::var_os(var).unwrap_or_default().into() }
fn home() -> PathBuf { known("LOCALAPPDATA").join("Programs\\Gameluncher") }
fn exe() -> PathBuf { home().join("gameluncher.exe") }
fn shortcut() -> PathBuf { known("APPDATA").join("Microsoft\\Windows\\Start Menu\\Programs\\Gameluncher.lnk") }

/// Is this the installer rather than the launcher?
pub fn needed(files_here: bool) -> bool {
    let me = std::env::current_exe().unwrap_or_default();
    !FILES.is_empty() && (!files_here || me.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().contains("setup")))
}
fn ask(text: &str, kind: MESSAGEBOX_STYLE) -> bool { matches!(unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Gameluncher"), kind) }, IDOK | IDYES) }
pub fn tell(text: &str) { ask(text, MB_OK | MB_ICONINFORMATION); }

pub fn install(quiet: bool) {
    if !quiet && !ask(&format!("Install Gameluncher {}?\n\nIt goes into {}, for you only. No administrator rights are needed, and a library that is already there stays as it is.", env!("CARGO_PKG_VERSION"), home().display()), MB_OKCANCEL | MB_ICONQUESTION) { return }
    data::ask_to_leave();
    let r = std::env::current_exe().and_then(|me| put(&home(), FILES, &me)).map_err(|e| e.to_string()).and_then(|_| unsafe { enter() }.map_err(|e| e.message()));
    match r {
        Ok(()) => { let _ = std::process::Command::new(exe()).args(quiet.then_some("--updated")).spawn(); }
        // an update closed the launcher: the old one, still there, comes back
        Err(e) => { tell(&format!("Gameluncher could not be installed: {e}")); if quiet && exe().exists() { let _ = std::process::Command::new(exe()).spawn(); } }
    }
}
/// Everything is written beside the old version first, then takes its place.
fn put(home: &Path, files: &[(&str, &[u8])], me: &Path) -> std::io::Result<()> {
    let new = home.join("new");
    let _ = fs::remove_dir_all(&new);
    for (name, b) in files {
        let p = new.join(name);
        fs::create_dir_all(p.parent().unwrap())?;
        fs::write(p, b)?;
    }
    fs::write(new.join("gameluncher.exe"), fs::read(me)?)?;
    old_ones(home);
    // Windows lets a running program be renamed, but not replaced: a game's watcher may still be counting
    let to = home.join("gameluncher.exe");
    let aside = home.join(format!("gameluncher.old-{}.exe", std::process::id()));
    if to.exists() { fs::rename(&to, &aside)? }
    if let Err(e) = fs::rename(new.join("gameluncher.exe"), &to) { let _ = fs::rename(&aside, &to); return Err(e) }
    for d in ["themes", "docs"] {
        if home.join(d).exists() { fs::remove_dir_all(home.join(d))? }
        if new.join(d).exists() { fs::rename(new.join(d), home.join(d))? }
    }
    let _ = fs::remove_dir_all(new);
    old_ones(home);
    Ok(())
}
/// After an update: the downloaded installer, and the version before, go as soon as both have ended.
pub fn tidy() {
    let d = data::dir().join("update");
    for _ in 0..30 {
        old_ones(&home());
        if !d.exists() || fs::remove_dir_all(&d).is_ok() { return }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
}
fn old_ones(home: &Path) { for e in fs::read_dir(home).into_iter().flatten().flatten() { if e.file_name().to_string_lossy().starts_with("gameluncher.old-") { let _ = fs::remove_file(e.path()); } } }

/// The Start menu, and Windows' list of installed apps.
unsafe fn enter() -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let exe = exe();
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe.as_path()))?;
        l.SetWorkingDirectory(&HSTRING::from(home().as_path()))?;
        l.SetDescription(w!("Your games"))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(shortcut().as_path()), true)?;
        let set = |name: PCWSTR, v: String| { let v = HSTRING::from(v); RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name, REG_SZ.0, Some(v.as_ptr().cast()), (v.len() as u32 + 1) * 2).ok() };
        let show = exe.display();
        set(w!("DisplayName"), "Gameluncher".into())?;
        set(w!("DisplayVersion"), env!("CARGO_PKG_VERSION").into())?;
        set(w!("Publisher"), "Gameluncher".into())?;
        set(w!("DisplayIcon"), format!("{show},0"))?;
        set(w!("InstallLocation"), home().display().to_string())?;
        set(w!("UninstallString"), format!("\"{show}\" --uninstall"))?;
        set(w!("QuietUninstallString"), format!("\"{show}\" --uninstall --quiet"))?;
        let size = FILES.iter().map(|f| f.1.len()).sum::<usize>() as u32 / 1024 + fs::metadata(&exe).map_or(0, |m| m.len() / 1024) as u32;
        for (name, v) in [(w!("EstimatedSize"), size), (w!("NoModify"), 1), (w!("NoRepair"), 1)] { RegSetKeyValueW(HKEY_CURRENT_USER, KEY, name, REG_DWORD.0, Some((&raw const v).cast()), 4).ok()? }
        Ok(())
    }
}

/// Only ever touches the installed copy, never the folder a copy under construction runs from.
pub fn remove(quiet: bool) {
    if !std::env::current_exe().is_ok_and(|me| me.as_os_str().eq_ignore_ascii_case(exe().as_os_str())) { return tell("Only an installed launcher can be removed.") }
    if !quiet && !ask("Remove Gameluncher from this PC?\n\nYour games stay where they are.", MB_OKCANCEL | MB_ICONQUESTION) { return }
    let library = !quiet && ask(&format!("Delete your library too?\n\nThat is the list of games, your hours, settings, pictures, music and themes in {}. It cannot be undone.\n\nWith No, everything is as before when you install the launcher again.", data::dir().display()), MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2);
    data::ask_to_leave();
    if shell::starts_with_windows() { let _ = shell::start_with_windows(false); }
    shell::no_jump_list();
    let _ = fs::remove_file(shortcut());
    unsafe { let _ = RegDeleteTreeW(HKEY_CURRENT_USER, KEY); }
    if library { let _ = (art::set_grid_key(""), crate::backup::sign_out(), data::set_secret(crate::backup::OWN, "")); data::erase(data::dir()) }
    let home = home();
    for d in ["themes", "docs", "new"] { let _ = fs::remove_dir_all(home.join(d)); }
    old_ones(&home);
    if !quiet { tell("Gameluncher is removed.") }
    // a program cannot delete itself: Windows' own command line does it a moment later, and the folder only if nothing else is in it
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("cmd.exe").raw_arg(format!("/d /c ping -n 3 127.0.0.1 >nul & del /q \"{}\" & rd \"{}\"", exe().display(), home.display())).current_dir(std::env::temp_dir()).creation_flags(0x0800_0000).spawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_new_version_takes_the_place_of_the_old() {
        let d = std::env::temp_dir().join(format!("gameluncher-setup-{}", std::process::id()));
        let read = |p: &str| fs::read_to_string(d.join("home").join(p)).unwrap_or_default();
        fs::create_dir_all(&d).unwrap();
        let me = d.join("setup.exe");
        fs::write(&me, "one").unwrap();
        put(&d.join("home"), &[("themes/glow/a.txt", b"old"), ("themes/gone/b.txt", b"x"), ("docs/c.txt", b"c")], &me).unwrap();
        assert_eq!((read("gameluncher.exe"), read("themes/glow/a.txt"), read("docs/c.txt")), ("one".into(), "old".into(), "c".into()));
        fs::write(&me, "two").unwrap();
        fs::write(d.join("home/mine.txt"), "mine").unwrap();
        put(&d.join("home"), &[("themes/glow/a.txt", b"new"), ("docs/c.txt", b"c")], &me).unwrap();
        assert_eq!((read("gameluncher.exe"), read("themes/glow/a.txt"), read("themes/gone/b.txt"), read("mine.txt")), ("two".into(), "new".into(), "".into(), "mine".into()));
        assert_eq!(fs::read_dir(d.join("home")).unwrap().count(), 4, "nothing of the change is left");
        fs::remove_dir_all(d).unwrap();
    }
}
