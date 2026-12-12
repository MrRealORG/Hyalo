//! Sunrise / sunset (NOAA solar position, accurate to about a minute) and the moon phase
//! (mean synodic month from a known new moon, accurate to a few hours). Pure maths, no
//! network: the location comes from the weather lookup.

use std::f64::consts::PI;

/// Days since 1970-01-01 for a civil date.
fn days(y: i32, m: u32, d: u32) -> f64 {
    crate::cal::days_from_civil(y, m.max(1), d.max(1)) as f64
}

/// Sunrise and sunset in minutes after local midnight (UTC offset in minutes) for the date,
/// or None for polar day / night. Also returns solar noon.
pub fn sun_times(y: i32, m: u32, d: u32, lat: f64, lon: f64, utc_offset_min: i32) -> Option<(f64, f64, f64)> {
    // Julian day at 12:00 UTC
    let jd = days(y, m, d) + 2440587.5 + 0.5;
    let n = jd - 2451545.0 + 0.0008;
    let j_star = n - lon / 360.0;
    let mm = (357.5291 + 0.98560028 * j_star).rem_euclid(360.0);
    let mr = mm.to_radians();
    let c = 1.9148 * mr.sin() + 0.0200 * (2.0 * mr).sin() + 0.0003 * (3.0 * mr).sin();
    let lambda = (mm + c + 180.0 + 102.9372).rem_euclid(360.0).to_radians();
    let j_transit = 2451545.0 + j_star + 0.0053 * mr.sin() - 0.0069 * (2.0 * lambda).sin();
    let decl = (lambda.sin() * 23.4397f64.to_radians().sin()).asin();
    let phi = lat.to_radians();
    let cos_w = ((-0.833f64).to_radians().sin() - phi.sin() * decl.sin()) / (phi.cos() * decl.cos());
    if !(-1.0..=1.0).contains(&cos_w) {
        return None;
    }
    let w = cos_w.acos().to_degrees();
    let rise = j_transit - w / 360.0;
    let set = j_transit + w / 360.0;
    // Julian day -> minutes after local midnight of the requested date
    let local = |j: f64| -> f64 {
        let unix_days = j - 2440587.5;
        let mins = (unix_days - days(y, m, d)) * 1440.0 + utc_offset_min as f64;
        mins
    };
    Some((local(rise), local(set), local(j_transit)))
}

/// Mean synodic month in days.
pub const SYNODIC: f64 = 29.530588853;

/// Moon age in days (0 = new moon) at a local date/time.
pub fn moon_age(y: i32, m: u32, d: u32, hour: u32, minute: u32, utc_offset_min: i32) -> f64 {
    // Reference new moon: 2000-01-06 18:14 UTC
    let t = days(y, m, d) + (hour as f64 * 60.0 + minute as f64 - utc_offset_min as f64) / 1440.0;
    let ref_t = days(2000, 1, 6) + (18.0 * 60.0 + 14.0) / 1440.0;
    (t - ref_t).rem_euclid(SYNODIC)
}

/// Illuminated fraction 0..1 for a moon age.
pub fn illumination(age: f64) -> f64 {
    (1.0 - (2.0 * PI * age / SYNODIC).cos()) / 2.0
}

pub fn phase_name(age: f64) -> &'static str {
    let p = age / SYNODIC;
    match p {
        p if p < 0.0169 || p >= 0.9831 => "New Moon",
        p if p < 0.2331 => "Waxing Crescent",
        p if p < 0.2669 => "First Quarter",
        p if p < 0.4831 => "Waxing Gibbous",
        p if p < 0.5169 => "Full Moon",
        p if p < 0.7331 => "Waning Gibbous",
        p if p < 0.7669 => "Last Quarter",
        _ => "Waning Crescent",
    }
}

/// Days until the next full (target 0.5) or new (target 0.0) moon from `age`.
pub fn days_until(age: f64, target_frac: f64) -> f64 {
    (target_frac * SYNODIC - age).rem_euclid(SYNODIC)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn london_sun() {
        // London, 21 June 2026: sunrise ~04:43 BST, sunset ~21:21 BST
        let (r, s, _) = sun_times(2026, 6, 21, 51.5074, -0.1278, 60).unwrap();
        assert!((r - (4.0 * 60.0 + 43.0)).abs() < 4.0, "rise {r}");
        assert!((s - (21.0 * 60.0 + 21.0)).abs() < 4.0, "set {s}");
        // 3 December 2026 (GMT): ~07:49 / ~15:53
        let (r, s, _) = sun_times(2026, 12, 3, 51.5074, -0.1278, 0).unwrap();
        assert!((r - (7.0 * 60.0 + 49.0)).abs() < 5.0, "rise {r}");
        assert!((s - (15.0 * 60.0 + 53.0)).abs() < 5.0, "set {s}");
        // Tromso in December: polar night
        assert!(sun_times(2026, 12, 21, 69.65, 18.96, 60).is_none());
    }
    #[test]
    fn moon() {
        // Full moon 2026-12-24 01:28 UTC; new moon 2026-12-09 00:52 UTC
        let a = moon_age(2026, 12, 24, 1, 28, 0);
        assert!((a - SYNODIC / 2.0).abs() < 0.6, "age {a}");
        let a = moon_age(2026, 12, 9, 1, 0, 0);
        assert!(a < 0.6 || a > SYNODIC - 0.6, "age {a}");
        assert_eq!(phase_name(SYNODIC / 2.0), "Full Moon");
        assert!(illumination(SYNODIC / 2.0) > 0.99);
    }
}
