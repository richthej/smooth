//! Fetching documents and new versions of the program, and asking a service that wants to be sent something.
use std::ffi::c_void;
use windows::core::*;
use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::Networking::WinHttp::*;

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

/// What a request sends along.
struct Sent<'a> {
    /// Lines of the head, each ending in `\r\n`.
    head: &'a str,
    body: &'a [u8],
}

pub fn get(url: &str) -> Result<String> {
    fetch(url, LIMIT, |_| {}).map(|b| String::from_utf8_lossy(&b).into_owned())
}
/// The server has answered that there is no such thing.
pub fn missing(e: &Error) -> bool {
    e.code() == status(404)
}
fn status(code: u32) -> HRESULT {
    HRESULT(0x8019_0000u32 as i32 | code as i32)
}

/// Not more than about `limit` bytes. `so_far` hears how many there are.
pub fn fetch(url: &str, limit: usize, so_far: impl FnMut(usize)) -> Result<Vec<u8>> {
    match request(url, None, limit, so_far)? {
        (200, b) => Ok(b),
        (code, _) => Err(Error::new(status(code), format!("HTTP {code}"))),
    }
}
/// Send `json` with a key, and wait up to two minutes. The status and the text of the answer, also when it is a refusal.
pub fn post(url: &str, key: &str, head: &[(&str, &str)], json: &str) -> Result<(u32, String)> {
    // A line break would begin another line of the head.
    if [key].into_iter().chain(head.iter().flat_map(|h| [h.0, h.1])).any(|s| s.is_empty() || s.contains(|c: char| c.is_control())) {
        return Err(E_INVALIDARG.into());
    }
    let mut lines = format!("Content-Type: application/json\r\nAuthorization: Bearer {key}\r\n");
    head.iter().for_each(|(k, v)| lines.push_str(&format!("{k}: {v}\r\n")));
    let (code, body) = request(url, Some(Sent { head: &lines, body: json.as_bytes() }), LIMIT, |_| {})?;
    Ok((code, String::from_utf8_lossy(&body).into_owned()))
}

fn request(url: &str, sent: Option<Sent>, limit: usize, mut so_far: impl FnMut(usize)) -> Result<(u32, Vec<u8>)> {
    unsafe {
        let wide: Vec<u16> = url.encode_utf16().collect();
        // A length of 0 tells WinHTTP to look for a terminating NUL, which wide does not have.
        if wide.is_empty() {
            return Err(E_INVALIDARG.into());
        }
        let mut u = URL_COMPONENTS { dwStructSize: size_of::<URL_COMPONENTS>() as u32, dwHostNameLength: u32::MAX, dwUrlPathLength: u32::MAX, ..Default::default() };
        WinHttpCrackUrl(&wide, 0, &mut u)?;
        // Nothing the shell fetches has a reason to travel unencrypted.
        if u.nScheme != WINHTTP_INTERNET_SCHEME_HTTPS {
            return Err(E_INVALIDARG.into());
        }
        let host = HSTRING::from_wide(std::slice::from_raw_parts(u.lpszHostName.0, u.dwHostNameLength as usize));
        // SAFETY: the host pointer lies inside wide, which outlives this block.
        let after = u.lpszHostName.0.offset_from(wide.as_ptr()) as usize + u.dwHostNameLength as usize;
        let path = HSTRING::from_wide(&request_path(&wide[after..]));
        let agent = HSTRING::from(concat!("Smooth/", env!("CARGO_PKG_VERSION")));
        let s = Handle::new(WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        // Who is asked to think about something takes longer than who hands out a file.
        WinHttpSetTimeouts(s.0, 5000, 5000, 5000, if sent.is_some() { 120_000 } else { 10_000 })?;
        // No compression: with it, reading fails on some machines, and the documents are small.
        let c = Handle::new(WinHttpConnect(s.0, &host, u.nPort, 0))?;
        let r = Handle::new(WinHttpOpenRequest(c.0, if sent.is_some() { w!("POST") } else { w!("GET") }, &path, None, None, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        match &sent {
            Some(x) => {
                // A key goes to the address it is meant for, and nowhere that address points to.
                WinHttpSetOption(Some(r.0), WINHTTP_OPTION_REDIRECT_POLICY, Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_le_bytes()))?;
                let head: Vec<u16> = x.head.encode_utf16().collect();
                let n = x.body.len() as u32;
                WinHttpSendRequest(r.0, Some(&head), Some(x.body.as_ptr() as _), n, n, 0)?;
            }
            None => WinHttpSendRequest(r.0, None, None, 0, 0, 0)?,
        }
        WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut code as *mut _ as _), &mut n, std::ptr::null_mut())?;
        // The page that comes with an error is of no use, unless something was asked.
        if code != 200 && sent.is_none() {
            return Ok((code, vec![]));
        }
        let mut out = vec![];
        let mut b = [0u8; 16384];
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, b.as_mut_ptr() as _, b.len() as u32, &mut n)?;
            if n == 0 || out.len() > limit {
                break;
            }
            out.extend_from_slice(&b[..n as usize]);
            so_far(out.len());
        }
        Ok((code, out))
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
        assert!(post("http://example.com/a", "key", &[], "{}").is_err());
    }
    #[test]
    fn a_key_cannot_add_lines_to_the_head() {
        for (key, value) in [("", "1"), ("a\r\nX: y", "1"), ("a", "1\nX: y")] {
            assert_eq!(post("https://localhost:1/", key, &[("v", value)], "{}").unwrap_err().code(), E_INVALIDARG);
        }
    }
    /// Asks the real service, with a key that is none. `cargo test -- --ignored a_refusal`
    #[test]
    #[ignore = "needs the network"]
    fn a_refusal_comes_with_its_text() {
        use smooth_core::folders;
        let (code, text) = post(folders::URL, "not-a-key-but-long-enough", &[("anthropic-version", folders::VERSION)], &folders::request(&["Notepad"], &[], "English")).unwrap();
        assert_eq!(code, 401, "{text}");
        assert_eq!(folders::answer(code, &text, 1), Err(folders::Why::Key), "{text}");
    }
}
