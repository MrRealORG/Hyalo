//! Open-Meteo (no API key) URLs, JSON parsing and WMO weather-code mapping.

use crate::model::{Day, Hour, WeatherInfo};

pub const GEO_HOST: &str = "geocoding-api.open-meteo.com";
pub const FC_HOST: &str = "api.open-meteo.com";

pub fn url_encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.trim().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => o.push(b as char),
            b' ' => o.push_str("%20"),
            _ => o.push_str(&format!("%{:02X}", b)),
        }
    }
    o
}

/// "London" or "London, GB" -> search path. The country part (after a comma) filters results.
pub fn geocode_path(city: &str) -> String {
    let name = city.split(',').next().unwrap_or(city);
    format!("/v1/search?name={}&count=5&language=en&format=json", url_encode(name))
}

#[derive(Debug, Clone, PartialEq)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
}

pub fn parse_geocode(json: &str, city: &str) -> Result<Place, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("geocode json: {e}"))?;
    let res = v.get("results").and_then(|r| r.as_array()).ok_or("city not found")?;
    let want_cc = city.split(',').nth(1).map(|s| s.trim().to_ascii_lowercase());
    let pick = res
        .iter()
        .find(|r| match &want_cc {
            Some(cc) => {
                r.get("country_code").and_then(|c| c.as_str()).map(|c| c.to_ascii_lowercase()) == Some(cc.clone())
                    || r.get("country").and_then(|c| c.as_str()).map(|c| c.to_ascii_lowercase()) == Some(cc.clone())
            }
            None => true,
        })
        .or(res.first())
        .ok_or("city not found")?;
    Ok(Place {
        name: pick.get("name").and_then(|n| n.as_str()).unwrap_or(city).to_string(),
        lat: pick.get("latitude").and_then(|n| n.as_f64()).ok_or("no latitude")?,
        lon: pick.get("longitude").and_then(|n| n.as_f64()).ok_or("no longitude")?,
    })
}

/// All geocoding matches as (label, value for `city`), e.g. ("Paris, Île-de-France, FR", "Paris, FR").
pub fn parse_geocode_list(json: &str) -> Vec<(String, String)> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else { return Vec::new() };
    let Some(res) = v.get("results").and_then(|r| r.as_array()) else { return Vec::new() };
    res.iter()
        .filter_map(|r| {
            let name = r.get("name")?.as_str()?;
            let cc = r.get("country_code").and_then(|c| c.as_str()).unwrap_or("");
            let admin = r.get("admin1").and_then(|c| c.as_str()).unwrap_or("");
            let label = if admin.is_empty() { format!("{name}, {cc}") } else { format!("{name}, {admin}, {cc}") };
            Some((label, if cc.is_empty() { name.to_string() } else { format!("{name}, {cc}") }))
        })
        .collect()
}

pub fn forecast_path(p: &Place, imperial: bool) -> String {
    format!(
        "/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,apparent_temperature,weather_code,is_day&hourly=temperature_2m,weather_code,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min&timezone=auto&forecast_days=6{}",
        p.lat,
        p.lon,
        if imperial { "&temperature_unit=fahrenheit" } else { "" }
    )
}

fn arr<'a>(v: &'a serde_json::Value, block: &str, k: &str) -> Vec<&'a serde_json::Value> {
    v.get(block).and_then(|b| b.get(k)).and_then(|a| a.as_array()).map(|a| a.iter().collect()).unwrap_or_default()
}

pub fn parse_forecast(json: &str, place: &Place, imperial: bool) -> Result<WeatherInfo, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("forecast json: {e}"))?;
    let cur = v.get("current").ok_or("no current block")?;
    let daily = v.get("daily").ok_or("no daily block")?;
    let first = |k: &str| daily.get(k).and_then(|a| a.as_array()).and_then(|a| a.first()).and_then(|x| x.as_f64());
    let f = |x: Option<&&serde_json::Value>| x.and_then(|x| x.as_f64());
    // Hourly strip: from the current hour (location time) onwards, 12 entries.
    let now_t = cur.get("time").and_then(|t| t.as_str()).unwrap_or("");
    let now_h = now_t.get(..13).unwrap_or(""); // "2026-12-03T14"
    let times = arr(&v, "hourly", "time");
    let temps = arr(&v, "hourly", "temperature_2m");
    let codes = arr(&v, "hourly", "weather_code");
    let days = arr(&v, "hourly", "is_day");
    let start = times.iter().position(|t| t.as_str().map(|s| s.get(..13).unwrap_or("") >= now_h).unwrap_or(false)).unwrap_or(0);
    let mut hourly = Vec::new();
    for i in start..times.len().min(start + 12) {
        let hour = times[i].as_str().and_then(|s| s.get(11..13)).and_then(|h| h.parse().ok()).unwrap_or(0);
        hourly.push(Hour {
            hour,
            temp: f(temps.get(i)).unwrap_or(f64::NAN) as f32,
            code: f(codes.get(i)).unwrap_or(0.0) as u32,
            is_day: f(days.get(i)).unwrap_or(1.0) > 0.5,
        });
    }
    let dt = arr(&v, "daily", "time");
    let dc = arr(&v, "daily", "weather_code");
    let dhi = arr(&v, "daily", "temperature_2m_max");
    let dlo = arr(&v, "daily", "temperature_2m_min");
    let mut dailyv = Vec::new();
    for i in 0..dt.len().min(7) {
        let wd = dt[i].as_str().and_then(crate::cal::parse_datetime).map(|(y, m, d, _, _)| crate::cal::weekday(y, m, d)).unwrap_or(0);
        dailyv.push(Day {
            weekday: wd,
            hi: f(dhi.get(i)).unwrap_or(f64::NAN) as f32,
            lo: f(dlo.get(i)).unwrap_or(f64::NAN) as f32,
            code: f(dc.get(i)).unwrap_or(0.0) as u32,
        });
    }
    let temp = cur.get("temperature_2m").and_then(|x| x.as_f64()).ok_or("no temperature")? as f32;
    Ok(WeatherInfo {
        ok: true,
        city: place.name.clone(),
        temp,
        feels: cur.get("apparent_temperature").and_then(|x| x.as_f64()).map(|x| x as f32).unwrap_or(temp),
        code: cur.get("weather_code").and_then(|x| x.as_f64()).unwrap_or(0.0) as u32,
        is_day: cur.get("is_day").and_then(|x| x.as_f64()).unwrap_or(1.0) > 0.5,
        high: first("temperature_2m_max").unwrap_or(f64::NAN) as f32,
        low: first("temperature_2m_min").unwrap_or(f64::NAN) as f32,
        unit: if imperial { 'F' } else { 'C' },
        error: String::new(),
        hourly,
        daily: dailyv,
        auto: false,
        lat: place.lat,
        lon: place.lon,
    })
}

// --- IP location (weather city = "auto") ----------------------------------------------------
// Primary: https://ipwho.is/ (HTTPS, no key). Fallback: http://ip-api.com/json (HTTP only on
// the free tier). When both fail the engine uses London.

pub const IPWHO_HOST: &str = "ipwho.is";
pub const IPWHO_PATH: &str = "/?fields=success,city,latitude,longitude,country_code";
pub const IPAPI_HOST: &str = "ip-api.com";
pub const IPAPI_PATH: &str = "/json/?fields=status,city,lat,lon,countryCode";

pub fn london() -> Place {
    Place { name: "London".into(), lat: 51.5085, lon: -0.1257 }
}

pub fn parse_ipwho(json: &str) -> Result<Place, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("ipwho json: {e}"))?;
    if v.get("success").and_then(|s| s.as_bool()) != Some(true) {
        return Err("ipwho: lookup failed".into());
    }
    Ok(Place {
        name: v.get("city").and_then(|c| c.as_str()).filter(|s| !s.is_empty()).ok_or("ipwho: no city")?.to_string(),
        lat: v.get("latitude").and_then(|n| n.as_f64()).ok_or("ipwho: no latitude")?,
        lon: v.get("longitude").and_then(|n| n.as_f64()).ok_or("ipwho: no longitude")?,
    })
}

pub fn parse_ipapi(json: &str) -> Result<Place, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("ip-api json: {e}"))?;
    if v.get("status").and_then(|s| s.as_str()) != Some("success") {
        return Err("ip-api: lookup failed".into());
    }
    Ok(Place {
        name: v.get("city").and_then(|c| c.as_str()).filter(|s| !s.is_empty()).ok_or("ip-api: no city")?.to_string(),
        lat: v.get("lat").and_then(|n| n.as_f64()).ok_or("ip-api: no lat")?,
        lon: v.get("lon").and_then(|n| n.as_f64()).ok_or("ip-api: no lon")?,
    })
}

pub fn is_auto(city: &str) -> bool {
    let c = city.trim();
    c.is_empty() || c.eq_ignore_ascii_case("auto")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sky {
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Storm,
}

pub fn sky(code: u32) -> Sky {
    match code {
        0 | 1 => Sky::Clear,
        2 => Sky::PartlyCloudy,
        3 => Sky::Cloudy,
        45 | 48 => Sky::Fog,
        51..=57 => Sky::Drizzle,
        61..=67 | 80..=82 => Sky::Rain,
        71..=77 | 85 | 86 => Sky::Snow,
        95..=99 => Sky::Storm,
        _ => Sky::Cloudy,
    }
}

pub fn describe(code: u32) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mainly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 | 48 => "Fog",
        51 | 53 | 55 => "Drizzle",
        56 | 57 => "Freezing drizzle",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        66 | 67 => "Freezing rain",
        71 => "Light snow",
        73 => "Snow",
        75 => "Heavy snow",
        77 => "Snow grains",
        80..=82 => "Showers",
        85 | 86 => "Snow showers",
        95 => "Thunderstorm",
        96 | 99 => "Thunderstorm, hail",
        _ => "—",
    }
}
