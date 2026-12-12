//! Small calendar helpers (Gregorian), English names.

pub const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];
pub const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

pub fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

pub fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => if is_leap(y) { 29 } else { 28 },
    }
}

/// 0 = Sunday (Sakamoto).
pub fn weekday(y: i32, m: u32, d: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    ((y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + d as i32).rem_euclid(7)) as u32
}

/// ISO-8601 week number.
pub fn iso_week(y: i32, m: u32, d: u32) -> u32 {
    let doy = (1..m).map(|mm| days_in_month(y, mm)).sum::<u32>() + d;
    let wd = (weekday(y, m, d) + 6) % 7 + 1; // Mon=1..Sun=7
    let w = (doy as i32 - wd as i32 + 10) / 7;
    if w < 1 {
        return iso_week(y - 1, 12, 28); // Dec 28 is always in the last ISO week
    }
    if w == 53 {
        let jan1 = weekday(y + 1, 1, 1);
        // If next year's Jan 1 is Mon-Thu, this is week 1 of next year.
        if (1..=4).contains(&jan1) {
            return 1;
        }
    }
    w as u32
}

/// Days since 1970-01-01 (proleptic Gregorian, Howard Hinnant's algorithm).
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y as i64 - 1 } else { y as i64 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = m as i64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// Inverse of `days_from_civil`: (year, month, day).
pub fn civil_from_days(z: i64) -> (i32, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    ((if m <= 2 { y + 1 } else { y }) as i32, m, d)
}

/// "YYYY-MM-DD" or "YYYY-MM-DD HH:MM" (also with a 'T') -> (y, m, d, h, min).
pub fn parse_datetime(s: &str) -> Option<(i32, u32, u32, u32, u32)> {
    let s = s.trim();
    let (date, time) = match s.find(|c| c == ' ' || c == 'T') {
        Some(i) => (&s[..i], s[i + 1..].trim()),
        None => (s, ""),
    };
    let mut it = date.split('-');
    let y: i32 = it.next()?.trim().parse().ok()?;
    let m: u32 = it.next()?.trim().parse().ok()?;
    let d: u32 = it.next()?.trim().parse().ok()?;
    if !(1..=12).contains(&m) || d == 0 || d > days_in_month(y, m) {
        return None;
    }
    let (h, mi) = if time.is_empty() {
        (0, 0)
    } else {
        let mut t = time.split(':');
        (t.next()?.trim().parse().ok()?, t.next().unwrap_or("0").trim().parse().ok()?)
    };
    if h > 23 || mi > 59 {
        return None;
    }
    Some((y, m, d, h, mi))
}
