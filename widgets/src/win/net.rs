//! Weather fetch over WinHTTP (system TLS, no extra crates) on a short-lived worker thread.
//! The result is handed back to the UI thread with PostMessage.

use crate::model::WeatherInfo;
use crate::weather;
use crate::wlog;
use std::collections::HashMap;
use std::sync::Mutex;
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::*;

use super::cfgio::wide;

pub static RESULTS: Mutex<Vec<(String, WeatherInfo)>> = Mutex::new(Vec::new());
static GEO_CACHE: Mutex<Option<HashMap<String, weather::Place>>> = Mutex::new(None);

pub fn https_get(host: &str, path: &str) -> Result<String, String> {
    http_get(host, path, true)
}

/// GET over WinHTTP; `secure` = HTTPS (port 443) else HTTP (port 80).
pub fn http_get(host: &str, path: &str, secure: bool) -> Result<String, String> {
    unsafe {
        let agent = wide("Danger OS-Widgets/0.5");
        let s = WinHttpOpen(PCWSTR(agent.as_ptr()), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0);
        let s = if s.is_null() {
            // WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY needs Windows 8.1+; fall back to the default.
            WinHttpOpen(PCWSTR(agent.as_ptr()), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, PCWSTR::null(), PCWSTR::null(), 0)
        } else {
            s
        };
        if s.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let _ = WinHttpSetTimeouts(s, 10000, 10000, 15000, 15000);
        let h = wide(host);
        let c = WinHttpConnect(s, PCWSTR(h.as_ptr()), if secure { INTERNET_DEFAULT_HTTPS_PORT } else { INTERNET_DEFAULT_HTTP_PORT }, 0);
        if c.is_null() {
            let _ = WinHttpCloseHandle(s);
            return Err("WinHttpConnect failed".into());
        }
        let verb = wide("GET");
        let p = wide(path);
        let r = WinHttpOpenRequest(c, PCWSTR(verb.as_ptr()), PCWSTR(p.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) });
        let close = || {
            let _ = WinHttpCloseHandle(c);
            let _ = WinHttpCloseHandle(s);
        };
        if r.is_null() {
            close();
            return Err("WinHttpOpenRequest failed".into());
        }
        let res = (|| -> Result<String, String> {
            WinHttpSendRequest(r, None, None, 0, 0, 0).map_err(|e| format!("send: {e}"))?;
            WinHttpReceiveResponse(r, std::ptr::null_mut()).map_err(|e| format!("receive: {e}"))?;
            let mut status = 0u32;
            let mut len = 4u32;
            let _ = WinHttpQueryHeaders(
                r,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some(&mut status as *mut u32 as *mut _),
                &mut len,
                std::ptr::null_mut(),
            );
            let mut body = Vec::new();
            loop {
                let mut avail = 0u32;
                WinHttpQueryDataAvailable(r, &mut avail).map_err(|e| format!("query: {e}"))?;
                if avail == 0 {
                    break;
                }
                let mut buf = vec![0u8; avail as usize];
                let mut read = 0u32;
                WinHttpReadData(r, buf.as_mut_ptr() as *mut _, avail, &mut read).map_err(|e| format!("read: {e}"))?;
                if read == 0 {
                    break;
                }
                body.extend_from_slice(&buf[..read as usize]);
                if body.len() > 1 << 20 {
                    return Err("response too large".into());
                }
            }
            if status != 0 && status != 200 {
                return Err(format!("HTTP {status}"));
            }
            String::from_utf8(body).map_err(|_| "bad utf-8".into())
        })();
        let _ = WinHttpCloseHandle(r);
        close();
        res
    }
}

static IP_PLACE: Mutex<Option<(weather::Place, std::time::Instant)>> = Mutex::new(None);

/// Where this PC is, by IP (cached for 6 h). Falls back to London when both services fail.
fn ip_place() -> (weather::Place, bool) {
    if let Some((p, t)) = IP_PLACE.lock().ok().and_then(|g| g.clone()) {
        if t.elapsed().as_secs() < 6 * 3600 {
            return (p, true);
        }
    }
    let r = https_get(weather::IPWHO_HOST, weather::IPWHO_PATH)
        .and_then(|j| weather::parse_ipwho(&j))
        .or_else(|e1| {
            http_get(weather::IPAPI_HOST, weather::IPAPI_PATH, false).and_then(|j| weather::parse_ipapi(&j)).map_err(|e2| format!("{e1}; {e2}"))
        });
    match r {
        Ok(p) => {
            crate::wlog_once!("ip_ok", "weather: located by IP: {}", p.name);
            if let Ok(mut g) = IP_PLACE.lock() {
                *g = Some((p.clone(), std::time::Instant::now()));
            }
            (p, true)
        }
        Err(e) => {
            wlog!("weather: IP location failed ({e}); using London");
            (weather::london(), false)
        }
    }
}

fn fetch(city: &str, imperial: bool) -> WeatherInfo {
    let auto = weather::is_auto(city);
    let place = if auto {
        ip_place().0
    } else {
        let key = city.trim().to_ascii_lowercase();
        let cached = GEO_CACHE.lock().ok().and_then(|g| g.as_ref().and_then(|m| m.get(&key).cloned()));
        match cached {
            Some(p) => p,
            None => match https_get(weather::GEO_HOST, &weather::geocode_path(city)).and_then(|j| weather::parse_geocode(&j, city)) {
                Ok(p) => {
                    if let Ok(mut g) = GEO_CACHE.lock() {
                        g.get_or_insert_with(HashMap::new).insert(key, p.clone());
                    }
                    p
                }
                Err(e) => return WeatherInfo { city: city.to_string(), error: e, ..Default::default() },
            },
        }
    };
    match https_get(weather::FC_HOST, &weather::forecast_path(&place, imperial)).and_then(|j| weather::parse_forecast(&j, &place, imperial)) {
        Ok(mut w) => {
            w.auto = auto;
            w
        }
        Err(e) => WeatherInfo { city: place.name, error: e, auto, ..Default::default() },
    }
}

/// Key used to match results to widgets.
pub fn key(city: &str, units: &str) -> String {
    format!("{}|{}", city.trim().to_ascii_lowercase(), units.trim().to_ascii_lowercase())
}

/// Starts a background fetch; posts `msg` to `hwnd` when done.
pub fn spawn(city: String, units: String, hwnd: isize, msg: u32) {
    std::thread::spawn(move || {
        let imperial = units.eq_ignore_ascii_case("imperial");
        let w = fetch(&city, imperial);
        if w.ok {
            crate::wlog_once!("weather_ok", "weather: first fetch ok for {} ({:.1}°{}, code {})", w.city, w.temp, w.unit, w.code);
        } else {
            wlog!("weather: fetch for '{}' failed: {}", city, w.error);
        }
        if let Ok(mut r) = RESULTS.lock() {
            r.push((key(&city, &units), w));
        }
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(
                windows::Win32::Foundation::HWND(hwnd as *mut _),
                msg,
                windows::Win32::Foundation::WPARAM(0),
                windows::Win32::Foundation::LPARAM(0),
            );
        }
    });
}
