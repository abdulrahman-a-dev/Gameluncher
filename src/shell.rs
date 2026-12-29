//! What Windows does for the launcher beside its window: starting with Windows, the tray icon, the taskbar's list of games, sounds and zip files.
use crate::{app, data};
use std::{path::{Path, PathBuf}, sync::{LazyLock, Mutex}};
use windows::{Win32::{Foundation::*, Media::Audio::*, System::{Com::{StructuredStorage::PROPVARIANT, *}, LibraryLoader::GetModuleHandleW, Registry::*, Threading::*}, UI::{Shell::{Common::*, PropertiesSystem::*, *}, WindowsAndMessaging::*}}, core::{BOOL, HSTRING, Interface, PCWSTR, w}};

/// Shows a folder or file in Windows' own programs.
/// Explorer shows Documents instead when a path has a "/" in it.
fn native(p: &Path) -> std::path::PathBuf { p.components().collect() }
#[test]
fn explorer_gets_backslashes() { assert_eq!(native(Path::new(r"C:\a\docs/x.txt")).to_str(), Some(r"C:\a\docs\x.txt")) }

pub fn open(p: &Path) { if let Err(e) = std::process::Command::new("explorer.exe").arg(native(p)).spawn() { data::log(&format!("{} was not opened: {e}", p.display())) } }

/// A program or an address, as a double click would.
pub fn start(what: &str, args: &str) -> Result<(), String> { execute(what.as_ref(), args, false) }
/// Waits until it has ended. Windows asks first if it needs to be administrator.
pub fn run_and_wait(what: &Path, args: &str) -> Result<(), String> { execute(what.as_os_str(), args, true) }
fn execute(what: &std::ffi::OsStr, args: &str, wait: bool) -> Result<(), String> {
    let (what, args) = (HSTRING::from(what), HSTRING::from(args));
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut i = SHELLEXECUTEINFOW { cbSize: size_of::<SHELLEXECUTEINFOW>() as u32, fMask: SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS, lpFile: PCWSTR(what.as_ptr()), lpParameters: PCWSTR(args.as_ptr()), nShow: SW_SHOWNORMAL.0, ..Default::default() };
        ShellExecuteExW(&mut i).map_err(|e| e.message())?;
        if !i.hProcess.is_invalid() { if wait { WaitForSingleObject(i.hProcess, 600_000); } let _ = CloseHandle(i.hProcess); }
    }
    Ok(())
}

/// Is Windows set to show no animations?
pub fn calm() -> bool {
    let mut on = BOOL(1);
    unsafe { let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some((&raw mut on).cast()), Default::default()); }
    !on.as_bool()
}

// ---- starting with Windows
const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
pub fn starts_with_windows() -> bool { unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("Gameluncher"), RRF_RT_REG_SZ, None, None, None).is_ok() } }
pub fn start_with_windows(on: bool) -> windows::core::Result<()> {
    unsafe {
        if !on { return RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Gameluncher")).ok() }
        let line = HSTRING::from(format!("\"{}\" --at-start", std::env::current_exe()?.display()));
        RegSetKeyValueW(HKEY_CURRENT_USER, RUN, w!("Gameluncher"), REG_SZ.0, Some(line.as_ptr().cast()), (line.len() as u32 + 1) * 2).ok()
    }
}

/// Starts the launcher anew once this one has ended.
pub fn again() -> ! {
    if let Ok(me) = std::env::current_exe() { let _ = std::process::Command::new(me).args(["--after", &std::process::id().to_string()]).spawn(); }
    std::process::exit(0)
}
pub fn wait_for(id: u32) { unsafe { if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, id) { WaitForSingleObject(h, 15000); let _ = CloseHandle(h); } } }

/// Windows' own `tar`, which also reads and writes zip files. It refuses to unpack anything outside the folder it is given.
pub fn tar(args: &[&std::ffi::OsStr]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let exe = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or("C:\\Windows".into())).join("System32\\tar.exe");
    let o = std::process::Command::new(exe).args(args).creation_flags(CREATE_NO_WINDOW.0).output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(()) } else { Err(String::from_utf8_lossy(&o.stderr).lines().next().unwrap_or("it cannot be read").into()) }
}

// ---- small sounds for moving and opening, made here: 16 bit, one channel, 44100 a second
static SOUNDS: LazyLock<[Vec<u8>; 2]> = LazyLock::new(|| [wav(0.035, 1500., 1100.), wav(0.14, 520., 780.)]);
fn wav(long: f32, from: f32, to: f32) -> Vec<u8> {
    let n = (long * 44100.) as usize;
    let mut turn = 0f32;
    let sound: Vec<u8> = (0..n).flat_map(|i| {
        let t = i as f32 / n as f32;
        turn += (from + (to - from) * t) / 44100. * std::f32::consts::TAU;
        ((turn.sin() * (t * 20.).min(1.) * (1. - t).powi(2) * 2200.) as i16).to_le_bytes()
    }).collect();
    let mut b = b"RIFF".to_vec();
    b.extend((36 + sound.len() as u32).to_le_bytes());
    b.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    b.extend(44100u32.to_le_bytes());
    b.extend(88200u32.to_le_bytes());
    b.extend(b"\x02\0\x10\0data");
    b.extend((sound.len() as u32).to_le_bytes());
    b.extend(sound);
    b
}
/// 0: moved, 1: opened.
pub fn sound(n: usize) { unsafe { let _ = PlaySoundW(PCWSTR(SOUNDS[n].as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT); } }

// ---- the taskbar's list
/// The last games, startable from a right click on the taskbar button.
pub fn jump_list(games: Vec<(u32, String, Option<PathBuf>)>) {
    if games.is_empty() { return } // Windows takes no empty list
    std::thread::spawn(move || if let Err(e) = unsafe { jumps(&games) } { data::log(&format!("the taskbar's list: {e}")) });
}
unsafe fn jumps(games: &[(u32, String, Option<PathBuf>)]) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let me = HSTRING::from(std::env::current_exe()?.as_path());
        let list: ICustomDestinationList = CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        let mut room = 0;
        let _gone: IObjectArray = list.BeginList(&mut room)?;
        let all: IObjectCollection = CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        for (id, name, exe) in games.iter().take(room.max(5) as usize) {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.SetPath(&me)?;
            l.SetArguments(&HSTRING::from(format!("--play {id}")))?;
            l.SetIconLocation(&exe.as_ref().map_or(me.clone(), |e| HSTRING::from(e.as_path())), 0)?;
            let p: IPropertyStore = l.cast()?;
            p.SetValue(&windows::Win32::Storage::EnhancedStorage::PKEY_Title, &PROPVARIANT::from(name.as_str()))?;
            p.Commit()?;
            all.AddObject(&l)?;
        }
        list.AddUserTasks(&all.cast::<IObjectArray>()?)?;
        list.CommitList()
    }
}

/// For the uninstaller.
pub fn no_jump_list() { unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); if let Ok(l) = CoCreateInstance::<_, ICustomDestinationList>(&DestinationList, None, CLSCTX_INPROC_SERVER) { let _ = l.DeleteList(None); } } }

// ---- the tray icon, on a thread of its own
static TRAY: Mutex<Option<u32>> = Mutex::new(None);
const CLICK: u32 = WM_APP + 1;
pub fn tray(on: bool) {
    let mut t = TRAY.lock().unwrap();
    if on == t.is_some() { return }
    if let Some(id) = t.take() { unsafe { let _ = PostThreadMessageW(id, WM_QUIT, WPARAM(0), LPARAM(0)); } return }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let _ = tx.send(GetCurrentThreadId());
        if let Err(e) = tray_loop() { data::log(&format!("no tray icon: {e}")) }
    });
    *t = rx.recv().ok();
}
/// The launcher's own icon, 1 in the exe.
pub fn icon() -> HICON { unsafe { GetModuleHandleW(None).and_then(|m| LoadIconW(Some(m.into()), PCWSTR(1 as _))).or_else(|_| LoadIconW(None, IDI_APPLICATION)).unwrap_or_default() } }
/// The icon in the title bar and on the taskbar, each drawn for its own size.
pub fn window_icon(win: isize) {
    unsafe {
        let Ok(me) = GetModuleHandleW(None) else { return };
        for (kind, w, h) in [(ICON_BIG, SM_CXICON, SM_CYICON), (ICON_SMALL, SM_CXSMICON, SM_CYSMICON)] {
            if let Ok(i) = LoadImageW(Some(me.into()), PCWSTR(1 as _), IMAGE_ICON, GetSystemMetrics(w), GetSystemMetrics(h), LR_SHARED) { SendMessageW(HWND(win as _), WM_SETICON, Some(WPARAM(kind as usize)), Some(LPARAM(i.0 as isize))); }
        }
    }
}
unsafe fn tray_loop() -> windows::core::Result<()> {
    unsafe {
        let me = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(tray_window), hInstance: me.into(), lpszClassName: w!("Gameluncher tray"), ..Default::default() });
        let win = CreateWindowExW(Default::default(), w!("Gameluncher tray"), w!("Gameluncher"), Default::default(), 0, 0, 0, 0, None, None, Some(me.into()), None)?;
        let mut n = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: win, uID: 1, uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE, uCallbackMessage: CLICK, hIcon: icon(), ..Default::default() };
        for (a, b) in n.szTip.iter_mut().zip("Gameluncher".encode_utf16()) { *a = b }
        let _ = Shell_NotifyIconW(NIM_ADD, &n);
        // Windows' taskbar started anew, without our icon
        let anew = RegisterWindowMessageW(w!("TaskbarCreated"));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() { if m.message == anew { let _ = Shell_NotifyIconW(NIM_ADD, &n); } DispatchMessageW(&m); }
        let _ = Shell_NotifyIconW(NIM_DELETE, &n);
        DestroyWindow(win)
    }
}
unsafe extern "system" fn tray_window(win: HWND, m: u32, a: WPARAM, b: LPARAM) -> LRESULT {
    unsafe {
        if m != CLICK { return DefWindowProcW(win, m, a, b) }
        match b.0 as u32 {
            WM_LBUTTONUP => app::come_forward(),
            WM_RBUTTONUP => if let Ok(menu) = CreatePopupMenu() {
                let _ = AppendMenuW(menu, MF_STRING, 1, w!("Open"));
                let _ = AppendMenuW(menu, MF_STRING, 2, w!("Quit"));
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let _ = SetForegroundWindow(win); // without it the menu stays when clicked beside
                match TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, win, None).0 { 1 => app::come_forward(), 2 => { let _ = slint::quit_event_loop(); } _ => {} }
                let _ = DestroyMenu(menu);
            },
            _ => {}
        }
        LRESULT(0)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sounds_are_whole_files() {
        for s in super::SOUNDS.iter() {
            assert_eq!((&s[..4], &s[8..16], s.len()), (b"RIFF".as_slice(), b"WAVEfmt ".as_slice(), 44 + u32::from_le_bytes(s[40..44].try_into().unwrap()) as usize));
        }
    }
}
