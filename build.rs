//! Puts the icon and the version into the exe. For a release (`release.ps1`) also the files it installs beside itself.
use std::{env::var, fs, path::Path};

fn main() {
    let (out, top) = (var("OUT_DIR").unwrap(), var("CARGO_MANIFEST_DIR").unwrap().replace('\\', "/"));
    println!("cargo:rerun-if-env-changed=GAMELUNCHER_PACK");
    let mut files = vec![];
    if var("GAMELUNCHER_PACK").is_ok() { for f in ["themes", "docs/theme-guide.txt", "docs/licenses.txt", "docs/google-id.html", "docs/google-id-start.png"] { println!("cargo:rerun-if-changed={f}"); add(Path::new(f), &mut files) } }
    let list: String = files.iter().map(|f| format!("({f:?}, include_bytes!(\"{top}/{f}\")),\n")).collect();
    fs::write(format!("{out}/files.rs"), format!("/// Everything the launcher needs beside itself. Empty while building it.\npub const FILES: &[(&str, &[u8])] = &[{list}];")).unwrap();

    let v = var("CARGO_PKG_VERSION").unwrap();
    let text: String = [("ProductName", "Gameluncher"), ("FileDescription", "Gameluncher"), ("ProductVersion", &v), ("FileVersion", &v)].iter().map(|(k, x)| format!("VALUE \"{k}\", \"{x}\"\n")).collect();
    let n = v.replace('.', ",");
    fs::write(format!("{out}/app.rc"), format!("1 ICON \"{top}/assets/icon.ico\"\n1 24 \"{top}/assets/app.manifest\"\n1 VERSIONINFO FILEVERSION {n},0 PRODUCTVERSION {n},0 {{ BLOCK \"StringFileInfo\" {{ BLOCK \"040904B0\" {{ {text} }} }} BLOCK \"VarFileInfo\" {{ VALUE \"Translation\", 0x409, 1200 }} }}")).unwrap();
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-changed=build.rs");
    embed_resource::compile(format!("{out}/app.rc"), embed_resource::NONE).manifest_required().unwrap();
}
fn add(p: &Path, files: &mut Vec<String>) {
    if p.is_dir() { let mut v: Vec<_> = fs::read_dir(p).unwrap().flatten().map(|e| e.path()).collect(); v.sort(); for x in v { add(&x, files) } } else { files.push(p.to_str().unwrap().replace('\\', "/")) }
}
