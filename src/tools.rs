//! Free programs of others that do one thing well. Each is downloaded from its own page the first time it is needed, after a click that says so,
//! always in the same version, and only used if it is exactly the file that was tested.
use crate::{data, net, progress::Job, shell, update};
use std::path::PathBuf;

pub struct Tool { pub name: &'static str, folder: &'static str, exe: &'static str, url: &'static str, sha256: &'static str, pub mb: u32 }
pub const LUDUSAVI: Tool = Tool { name: "Ludusavi", folder: "ludusavi-0.32.2", exe: "ludusavi.exe", mb: 16, url: "https://github.com/mtkennerly/ludusavi/releases/download/v0.32.2/ludusavi-v0.32.2-win64.zip", sha256: "75bcbfa61330b3b4b730e4bacaa67a226a7ae5416d890e45490ea597fcf4ba54" };
pub const RCLONE: Tool = Tool { name: "rclone", folder: "rclone-1.76.1", exe: "rclone-v1.76.1-windows-amd64/rclone.exe", mb: 30, url: "https://github.com/rclone/rclone/releases/download/v1.76.1/rclone-v1.76.1-windows-amd64.zip", sha256: "dd427474e0cdb8bf1461c742340c893f153ec7bede92e5c1c80659248ec1dfa8" };
pub const SHARPENER: Tool = Tool { name: "Real-ESRGAN", folder: "realesrgan-0.2.5", exe: "realesrgan-ncnn-vulkan.exe", mb: 43, url: "https://github.com/xinntao/Real-ESRGAN/releases/download/v0.2.5.0/realesrgan-ncnn-vulkan-20220424-windows.zip", sha256: "abc02804e17982a3be33675e4d471e91ea374e65b70167abc09e31acb412802d" };

impl Tool {
    fn dir(&self) -> PathBuf { data::dir().join("tools").join(self.folder) }
    pub fn exe(&self) -> PathBuf { self.dir().join(self.exe) }
    pub fn here(&self) -> bool { self.exe().exists() }
    pub fn get(&self) -> Result<(), String> {
        if self.here() { return Ok(()) }
        let job = Job::new(self.name);
        let failed = |e: String| format!("{} could not be downloaded: {e}", self.name);
        let b = net::get_told(self.url, "", &|n, of| job.bytes(n, of, false)).map_err(|e| failed(e.to_string()))?;
        if update::sha256(&b) != self.sha256 { return Err(failed("the file is not the one that was tested".into())) }
        job.now("Unpacking");
        // unpacked beside, so half a tool is never taken for a whole one
        let (zip, new) = (self.dir().with_extension("zip"), self.dir().with_extension("new"));
        let _ = std::fs::remove_dir_all(&new);
        let r = std::fs::create_dir_all(&new).and_then(|_| std::fs::write(&zip, b)).map_err(|e| e.to_string())
            .and_then(|_| shell::tar(&["-xf".as_ref(), zip.as_os_str(), "-C".as_ref(), new.as_os_str()]))
            .and_then(|_| { let _ = std::fs::remove_dir_all(self.dir()); std::fs::rename(&new, self.dir()).map_err(|e| e.to_string()) });
        let _ = std::fs::remove_file(zip);
        r.map_err(failed)
    }
    pub fn run(&self) -> std::process::Command {
        use std::os::windows::process::CommandExt;
        let mut c = std::process::Command::new(self.exe());
        // no window, and games and the launcher come first
        c.creation_flags(0x0800_0000 | 0x0000_4000);
        c
    }
}
