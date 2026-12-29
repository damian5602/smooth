//! Fetching documents, and new versions of the program.
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Networking::WinHttp::*;

pub mod assistant;
pub mod caldav;
pub mod cs2;
pub mod league;
pub mod printer;

struct Handle(*mut c_void);
impl Handle {
    fn new(p: *mut c_void) -> Result<Handle> {
        if p.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Handle(p))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

const LIMIT: usize = 8 << 20;

pub fn get(url: &str) -> Result<String> {
    fetch(url, LIMIT, |_| {}).map(|b| String::from_utf8_lossy(&b).into_owned())
}
/// The server has answered that there is no such thing.
pub fn missing(e: &Error) -> bool {
    e.code() == status(404)
}
pub fn denied(e: &Error) -> bool {
    e.code() == status(401) || e.code() == status(403)
}
fn status(code: u32) -> HRESULT {
    HRESULT(0x8019_0000u32 as i32 | code as i32)
}

/// Not more than about `limit` bytes. `so_far` hears how many there are.
pub fn fetch(url: &str, limit: usize, so_far: impl FnMut(usize)) -> Result<Vec<u8>> {
    request(url, limit, so_far, Request::Public)
}

struct DavRequest<'a> {
    method: PCWSTR,
    depth: u8,
    user: &'a str,
    password: &'a str,
    body: &'a str,
}

pub fn torrents(port: u16) -> Result<Vec<serde_json::Value>> {
    let url = format!("http://127.0.0.1:{port}/api/v2/torrents/info?limit=1000");
    let bytes = request(&url, 4 << 20, |_| {}, Request::Local)?;
    serde_json::from_slice(&bytes).map_err(|_| E_INVALIDARG.into())
}

enum Request<'a> {
    League,
    Local,
    Assistant(&'a str, Option<&'a str>),
    Auth(&'a str),
    Public,
    Dav(DavRequest<'a>),
    Printer(&'a str, Option<&'static str>),
    Camera,
}

fn request(url: &str, limit: usize, mut so_far: impl FnMut(usize), kind: Request) -> Result<Vec<u8>> {
    let device = matches!(kind, Request::Printer(..) | Request::Camera | Request::Local | Request::League | Request::Assistant(..) | Request::Auth(_));
    let camera = matches!(kind, Request::Camera);
    let motion = matches!(kind, Request::Printer(_, Some(_)));
    let started = std::time::Instant::now();
    unsafe {
        let wide: Vec<u16> = url.encode_utf16().collect();
        // A length of 0 tells WinHTTP to look for a terminating NUL, which wide does not have.
        if wide.is_empty() {
            return Err(E_INVALIDARG.into());
        }
        let mut u = URL_COMPONENTS { dwStructSize: size_of::<URL_COMPONENTS>() as u32, dwHostNameLength: u32::MAX, dwUrlPathLength: u32::MAX, ..Default::default() };
        WinHttpCrackUrl(&wide, if device { ICU_REJECT_USERPWD.0 } else { 0 }, &mut u)?;
        let secure = u.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;
        if !secure && !(device && u.nScheme == WINHTTP_INTERNET_SCHEME_HTTP) {
            return Err(E_INVALIDARG.into());
        }
        let host = HSTRING::from_wide(std::slice::from_raw_parts(u.lpszHostName.0, u.dwHostNameLength as usize));
        // SAFETY: the host pointer lies inside wide, which outlives this block.
        let after = u.lpszHostName.0.offset_from(wide.as_ptr()) as usize + u.dwHostNameLength as usize;
        let path = HSTRING::from_wide(&request_path(&wide[after..]));
        let agent = HSTRING::from(concat!("Smooth/", env!("CARGO_PKG_VERSION")));
        let s = Handle::new(WinHttpOpen(&agent, if device { WINHTTP_ACCESS_TYPE_NO_PROXY } else { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY }, None, None, 0))?;
        if device {
            WinHttpSetTimeouts(s.0, 1500, 1800, 2000, if motion { 120_000 } else { 2300 })?;
        } else {
            WinHttpSetTimeouts(s.0, 5000, 5000, 5000, 10000)?;
        }
        // No compression: with it, reading fails on some machines, and the documents are small.
        let c = Handle::new(WinHttpConnect(s.0, &host, u.nPort, 0))?;
        let method = match &kind {
            Request::Dav(q) => q.method,
            Request::Printer(_, Some(_)) | Request::Assistant(_, Some(_)) | Request::Auth(_) => w!("POST"),
            _ => w!("GET"),
        };
        let r = Handle::new(WinHttpOpenRequest(c.0, method, &path, None, None, std::ptr::null(), if secure { WINHTTP_FLAG_SECURE } else { Default::default() }))?;
        if device {
            WinHttpSetOption(Some(r.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()))?;
            if matches!(kind, Request::League) {
                if !matches!(url, league::PLAYER | league::PLAYERS) {
                    return Err(E_INVALIDARG.into());
                }
                // Riot serves a self-signed certificate only on this loopback connection.
                WinHttpSetOption(Some(r.0), WINHTTP_OPTION_SECURITY_FLAGS, Some(&(SECURITY_FLAG_IGNORE_UNKNOWN_CA | SECURITY_FLAG_IGNORE_CERT_CN_INVALID).to_ne_bytes()))?;
            }
            if let Request::Assistant(token, _) = &kind {
                let header = HSTRING::from(format!("Authorization: Bearer {token}\r\n"));
                WinHttpAddRequestHeaders(r.0, &header, WINHTTP_ADDREQ_FLAG_ADD)?;
            }
            if let Request::Printer(key, _) = &kind {
                if !key.is_empty() {
                    let header = HSTRING::from(format!("X-Api-Key: {key}\r\n"));
                    WinHttpAddRequestHeaders(r.0, &header, WINHTTP_ADDREQ_FLAG_ADD)?;
                }
            }
        }
        let expected = if let Request::Dav(q) = &kind {
            WinHttpSetOption(Some(r.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()))?;
            WinHttpSetCredentials(r.0, WINHTTP_AUTH_TARGET_SERVER, WINHTTP_AUTH_SCHEME_BASIC.0, &HSTRING::from(q.user), &HSTRING::from(q.password), std::ptr::null_mut())?;
            let headers = HSTRING::from(format!("Depth: {}\r\nContent-Type: application/xml; charset=utf-8\r\n", q.depth));
            let n = q.body.len() as u32;
            WinHttpSendRequest(r.0, Some(&headers), Some(q.body.as_ptr().cast()), n, n, 0)?;
            207
        } else if let Request::Auth(body) = kind {
            let n = body.len() as u32;
            WinHttpSendRequest(r.0, Some(&HSTRING::from("Content-Type: application/x-www-form-urlencoded\r\n")), Some(body.as_ptr().cast()), n, n, 0)?;
            200
        } else if let Request::Printer(_, Some(body)) | Request::Assistant(_, Some(body)) = kind {
            let n = body.len() as u32;
            WinHttpSendRequest(r.0, Some(&HSTRING::from("Content-Type: application/json\r\n")), Some(body.as_ptr().cast()), n, n, 0)?;
            200
        } else {
            WinHttpSendRequest(r.0, None, None, 0, 0, 0)?;
            200
        };
        WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut code as *mut _ as _), &mut n, std::ptr::null_mut())?;
        if code != expected && !(code == 204 && motion) {
            return Err(Error::new(status(code), format!("HTTP {code}")));
        }
        let mut out = vec![];
        let mut b = [0u8; 16384];
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, b.as_mut_ptr() as _, b.len() as u32, &mut n)?;
            if n == 0 || out.len() > limit {
                break;
            }
            if device && (out.len() + n as usize > limit || started.elapsed().as_secs() >= if motion { 125 } else { 6 }) {
                return Err(E_INVALIDARG.into());
            }
            let previous = out.len();
            out.extend_from_slice(&b[..n as usize]);
            if camera && out[previous.saturating_sub(1)..].windows(2).any(|p| p == [0xff, 0xd9]) {
                if let Some(frame) = printer::jpeg(&out) {
                    return Ok(frame.to_vec());
                }
            }
            so_far(out.len());
        }
        Ok(out)
    }
}

/// What follows the host in a URL, as the path of a request: `:port` is dropped, a missing path
/// becomes `/` (also before a query), and the `#fragment` is never sent.
fn request_path(rest: &[u16]) -> Vec<u16> {
    let rest = rest.strip_prefix(&[b':' as u16]).map_or(rest, |r| {
        let n = r.iter().take_while(|c| (b'0' as u16..=b'9' as u16).contains(c)).count();
        &r[n..]
    });
    let rest = &rest[..rest.iter().position(|c| *c == b'#' as u16).unwrap_or(rest.len())];
    let mut out = vec![];
    if rest.first() != Some(&(b'/' as u16)) {
        out.push(b'/' as u16);
    }
    out.extend_from_slice(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn path(s: &str) -> String {
        String::from_utf16(&request_path(&s.encode_utf16().collect::<Vec<_>>())).unwrap()
    }
    #[test]
    fn a_missing_path_is_the_root() {
        assert_eq!(path(""), "/");
        assert_eq!(path("?ics=1"), "/?ics=1");
        assert_eq!(path(":8443"), "/");
        assert_eq!(path(":8443?x=1#f"), "/?x=1");
    }
    #[test]
    fn paths_stay_and_fragments_go() {
        assert_eq!(path("/a/b?x=1#frag"), "/a/b?x=1");
        assert_eq!(path(":443/cal.ics#top"), "/cal.ics");
    }
    #[test]
    fn only_https_is_fetched() {
        assert!(fetch("http://example.com/a", 10, |_| {}).is_err());
        assert!(fetch("", 10, |_| {}).is_err());
    }
}
