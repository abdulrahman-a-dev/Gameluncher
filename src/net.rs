//! Downloads, with what Windows already has for it (its proxy settings and certificates come for free).
use windows::{Win32::Networking::WinInet::*, core::{HSTRING, w}};

#[derive(Debug, Clone, PartialEq)]
pub enum Error { /** the server says there is no such thing */ Missing, /** offline, too slow, or the server is in trouble: worth another try */ Failed(String) }
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { match self { Self::Missing => f.write_str("not there"), Self::Failed(e) => f.write_str(e) } }
}

struct Handle(*mut core::ffi::c_void);
impl Drop for Handle { fn drop(&mut self) { unsafe { let _ = InternetCloseHandle(self.0); } } }

/// `headers`: "Name: value" lines, or empty.
pub fn get(url: &str, headers: &str) -> Result<Vec<u8>, Error> { get_told(url, headers, &|_, _| {}) }
/// `told`: hears how many bytes are here, of how many. 0: the server did not say.
pub fn get_told(url: &str, headers: &str, told: &dyn Fn(u64, u64)) -> Result<Vec<u8>, Error> {
    let failed = || Error::Failed(windows::core::Error::from_thread().message());
    unsafe {
        let net = Handle(InternetOpenW(w!("Mozilla/5.0"), INTERNET_OPEN_TYPE_PRECONFIG.0, None, None, 0));
        if net.0.is_null() { return Err(failed()) }
        for o in [INTERNET_OPTION_CONNECT_TIMEOUT, INTERNET_OPTION_RECEIVE_TIMEOUT] { let _ = InternetSetOptionW(Some(net.0), o, Some((&raw const TIMEOUT).cast()), 4); }
        let head = HSTRING::from(headers);
        let page = Handle(InternetOpenUrlW(net.0, &HSTRING::from(url), (!headers.is_empty()).then_some(&*head), INTERNET_FLAG_NO_UI | INTERNET_FLAG_NO_COOKIES | INTERNET_FLAG_NO_CACHE_WRITE | INTERNET_FLAG_RELOAD, None));
        if page.0.is_null() { return Err(failed()) }
        let (mut code, mut size) = (0u32, 4u32);
        HttpQueryInfoW(page.0, HTTP_QUERY_STATUS_CODE | HTTP_QUERY_FLAG_NUMBER, Some((&raw mut code).cast()), &mut size, None).map_err(|_| failed())?;
        match code { 200..=299 => {} 404 | 403 | 410 => return Err(Error::Missing), _ => return Err(Error::Failed(format!("the server answered {code}"))) }
        let (mut total, mut size) = (0u32, 4u32);
        let _ = HttpQueryInfoW(page.0, HTTP_QUERY_CONTENT_LENGTH | HTTP_QUERY_FLAG_NUMBER, Some((&raw mut total).cast()), &mut size, None);
        let (mut all, mut buf, mut n) = (vec![], vec![0u8; 65536], 0u32);
        loop {
            InternetReadFile(page.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n).map_err(|_| failed())?;
            if n == 0 { return Ok(all) }
            all.extend_from_slice(&buf[..n as usize]);
            told(all.len() as u64, total as u64);
        }
    }
}
static TIMEOUT: u32 = 15000;

pub fn json(url: &str, headers: &str) -> Result<serde_json::Value, Error> {
    serde_json::from_slice(&get(url, headers)?).map_err(|e| Error::Failed(format!("unreadable answer: {e}")))
}
/// For the part of an address after `?` or between slashes.
pub fn escape(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
