//! Fetching a file over the web with Windows' own HTTP: no cookies, no referrer, nothing about the person asking.
use windows::Win32::Networking::WinHttp::*;
use windows::core::{PCWSTR, w};

struct Handle(*mut core::ffi::c_void);
impl Drop for Handle { fn drop(&mut self) { if !self.0.is_null() { unsafe { WinHttpCloseHandle(self.0).ok(); } } } }
impl Handle { fn new(h: *mut core::ffi::c_void) -> Result<Self, String> { if h.is_null() { Err(failed()) } else { Ok(Handle(h)) } } }
fn failed() -> String {
    let e = windows::core::Error::from_win32();
    match (e.code().0 as u32) & 0xffff { 12007 | 12029 | 12002 | 12030 => "Couldn’t reach the server. Check the connection and try again.".into(), 12175 => "The server’s certificate isn’t trusted.".into(), n => format!("The download failed ({n}).") }
}
fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }

/// Whether an address belongs to the public web, not to this PC or the network around it.
pub fn public(url: &url::Url) -> bool {
    use std::net::IpAddr;
    let host = match url.host() {
        Some(url::Host::Domain(d)) => { let d = d.trim_end_matches('.').to_ascii_lowercase(); return d.contains('.') && !d.ends_with(".localhost") && !d.ends_with(".local") && !d.ends_with(".internal") }
        Some(url::Host::Ipv4(a)) => IpAddr::V4(a),
        Some(url::Host::Ipv6(a)) => IpAddr::V6(a),
        None => return false,
    };
    match host {
        IpAddr::V4(a) => !(a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || a.is_multicast()),
        IpAddr::V6(a) => a.to_ipv4_mapped().is_none() && !(a.is_loopback() || a.is_unspecified() || a.is_multicast() || (a.segments()[0] & 0xfe00) == 0xfc00 || (a.segments()[0] & 0xffc0) == 0xfe80),
    }
}

/// Gets a file, or `part` of it (first byte and length). Stops past `most` bytes, or when `tick`,
/// told how much has come so far, answers false.
pub fn get(address: &str, part: Option<(u64, u64)>, most: u64, tick: &mut dyn FnMut(u64) -> bool) -> Result<Vec<u8>, String> {
    let url = url::Url::parse(address).map_err(|_| "That isn’t a web address.".to_owned())?;
    if !matches!(url.scheme(), "http" | "https") || !public(&url) { return Err("That address isn’t on the web.".into()) }
    let host = wide(url.host_str().unwrap_or_default());
    let path = wide(&match url.query() { Some(q) => format!("{}?{q}", url.path()), None => url.path().to_owned() });
    let port = url.port_or_known_default().unwrap_or(443);
    unsafe {
        let session = Handle::new(WinHttpOpen(w!("Mozilla/5.0 (Windows NT 10.0; Win64; x64)"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(session.0, 8_000, 8_000, 15_000, 20_000).ok();
        let connection = Handle::new(WinHttpConnect(session.0, PCWSTR(host.as_ptr()), port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(connection.0, w!("GET"), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), if url.scheme() == "https" { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) }))?;
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&(WINHTTP_DISABLE_COOKIES).to_ne_bytes())).ok();
        let head = part.map(|(from, len)| format!("Range: bytes={from}-{}", from + len - 1).encode_utf16().collect::<Vec<u16>>());
        WinHttpSendRequest(request.0, head.as_deref(), None, 0, 0, 0).map_err(|_| failed())?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|_| failed())?;
        let (mut status, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(request.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut status as *mut _ as *mut _), &mut size, std::ptr::null_mut()).map_err(|_| failed())?;
        if status != 200 && status != 206 { return Err(format!("The server answered {status}.")) }
        // A server that ignores the range sends everything; the part asked for is cut out as it comes.
        let (skip, want) = match part { Some((from, len)) if status == 200 => (from, len), Some((_, len)) => (0, len), None => (0, u64::MAX) };
        let (mut out, mut seen, mut buf) = (Vec::new(), 0u64, vec![0u8; 64 * 1024]);
        loop {
            let mut n = 0u32;
            WinHttpReadData(request.0, buf.as_mut_ptr() as *mut _, buf.len() as u32, &mut n).map_err(|_| failed())?;
            if n == 0 { break }
            let from = skip.saturating_sub(seen).min(n as u64) as usize;
            seen += n as u64;
            let left = want.saturating_sub(out.len() as u64) as usize;
            out.extend_from_slice(&buf[from..(n as usize).min(from.saturating_add(left))]);
            if out.len() as u64 > most { return Err("That file is too large.".into()) }
            if !tick(out.len() as u64) { return Err("Stopped.".into()) }
            if out.len() as u64 >= want { break }
        }
        if want != u64::MAX && (out.len() as u64) < want { return Err("The download was cut short. Try again.".into()) }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_web_counts_as_public() {
        let p = |s: &str| public(&url::Url::parse(s).unwrap());
        assert!(p("https://img-s-msn-com.akamaized.net/a.jpg") && p("http://93.184.216.34/"));
        for bad in ["http://localhost/", "http://127.0.0.1:8080/", "http://192.168.1.1/", "http://10.0.0.2/", "http://169.254.169.254/latest", "http://[::1]/", "http://[::ffff:127.0.0.1]/", "http://[fd00::1]/", "http://printer/", "http://nas.local/"] { assert!(!p(bad), "{bad}") }
        assert!(get("file:///C:/Windows/win.ini", None, 10, &mut |_| true).is_err());
    }
}
