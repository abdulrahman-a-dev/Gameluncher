//! Slint draws with Skia. Skia writes its programs for the graphics card as text while it draws, and Windows takes
//! 30 to 100 ms to turn each into something the card understands: a stutter the first time anything new is on screen.
//! So Skia's call to Windows ends up here instead. Every result is kept in a file and used again.
//! `programs.bin` comes with the launcher; what is not in it is made by Windows as usual and added to the one in the data folder.
use std::{collections::HashMap, ffi::{CStr, c_char, c_void}, hash::{DefaultHasher, Hash, Hasher}, io::Write, path::PathBuf, sync::{LazyLock, Mutex}};
use windows::{Win32::{Foundation::E_FAIL, Graphics::Direct3D::ID3DBlob, System::LibraryLoader::{GetProcAddress, LoadLibraryW}}, core::{HRESULT, Interface, PCSTR, s, w}};

type Blob = *mut c_void;
type Compile = unsafe extern "system" fn(*const u8, usize, *const c_char, *const c_void, *const c_void, *const c_char, *const c_char, u32, u32, *mut Blob, *mut Blob) -> HRESULT;
type Create = unsafe extern "system" fn(usize, *mut Blob) -> HRESULT;

static MADE: LazyLock<Mutex<HashMap<u64, Vec<u8>>>> = LazyLock::new(|| {
    let mut m = HashMap::new();
    for mut b in [include_bytes!("programs.bin").as_slice(), &std::fs::read(file()).unwrap_or_default()] {
        // each: its number, its size, itself. A half written one at the end is left out
        while let Some((head, rest)) = b.split_at_checked(12) {
            let (k, n) = (u64::from_le_bytes(head[..8].try_into().unwrap()), u32::from_le_bytes(head[8..].try_into().unwrap()) as usize);
            let Some((p, rest)) = rest.split_at_checked(n) else { break };
            m.insert(k, p.to_vec());
            b = rest;
        }
    }
    Mutex::new(m)
});
fn file() -> PathBuf { crate::data::dir().join("programs.bin") }
fn windows_own(name: PCSTR) -> Option<unsafe extern "system" fn() -> isize> { unsafe { GetProcAddress(LoadLibraryW(w!("d3dcompiler_47.dll")).ok()?, name) } }

/// Takes the place of the function with this name in Windows' d3dcompiler_47.dll.
#[unsafe(no_mangle)]
unsafe extern "system" fn D3DCompile(text: *const u8, len: usize, name: *const c_char, defines: *const c_void, include: *const c_void, entry: *const c_char, target: *const c_char, f1: u32, f2: u32, out: *mut Blob, errors: *mut Blob) -> HRESULT {
    unsafe {
        let mut h = DefaultHasher::new();
        (std::slice::from_raw_parts(text, len), CStr::from_ptr(entry), CStr::from_ptr(target), f1, f2).hash(&mut h);
        let key = h.finish();
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        if let (Some(p), Some(create)) = (made.get(&key), windows_own(s!("D3DCreateBlob"))) {
            let r = std::mem::transmute::<_, Create>(create)(p.len(), out);
            if r.is_ok() { std::ptr::copy_nonoverlapping(p.as_ptr(), ID3DBlob::from_raw_borrowed(&*out).unwrap().GetBufferPointer().cast(), p.len()) }
            return r;
        }
        let Some(compile) = windows_own(s!("D3DCompile")) else { return E_FAIL };
        let r = std::mem::transmute::<_, Compile>(compile)(text, len, name, defines, include, entry, target, f1, f2, out, errors);
        if r.is_ok() && let Some(b) = ID3DBlob::from_raw_borrowed(&*out) {
            let p = std::slice::from_raw_parts(b.GetBufferPointer().cast::<u8>(), b.GetBufferSize());
            let all = [&key.to_le_bytes()[..], &(p.len() as u32).to_le_bytes(), p].concat();
            let _ = std::fs::OpenOptions::new().create(true).append(true).open(file()).and_then(|mut f| f.write_all(&all));
            made.insert(key, p.to_vec());
        }
        r
    }
}
