//! Sample configuration/data for the widget gallery (Windows) and the preview PNGs.
//! The gallery shows live data where the engine has it and these samples otherwise.

use crate::model::*;


pub fn description(k: Kind) -> &'static str {
    match k {
        Kind::Clock => "iOS, Pixel, Flip, Analog or Minimal. 12/24 h, seconds.",
        Kind::Date => "Today's date, week strip and year progress.",
        Kind::Calendar => "Today's date, the month and what's up next.",
        Kind::Weather => "Conditions and forecast on a sky that follows the weather.",
        Kind::SysStats => "CPU, memory and disk as activity rings.",
        Kind::SysGraph => "Live CPU, memory and network charts, Stocks style.",
        Kind::Media => "Now playing from any app, with album art and controls.",
        Kind::Battery => "Charge level, time left and power source.",
        Kind::Network => "Live download and upload speed.",
        Kind::Todo => "A checklist you tick off right on the desktop.",
        Kind::Countdown => "Days until a date that matters.",
        Kind::Timer => "Pomodoro focus timer or a plain timer.",
        Kind::WorldClock => "Clocks for the cities you care about, day and night.",
        Kind::Photo => "Featured photos from a folder you choose.",
        Kind::Quote => "A new quote every day, offline.",
        Kind::Launcher => "Your apps, with their real icons.",
        Kind::Disks => "Free space on every drive.",
        Kind::Toggles => "Dark mode, Night light and sound.",
        Kind::Notes => "A note or a coloured sticky. Double-click to edit.",
        Kind::ScreenTime => "Today's time per app, from the active window only.",
        Kind::Calculator => "A pocket calculator. Click the keys.",
        Kind::Clipboard => "Your last 5 copied texts. Opt-in, memory only.",
        Kind::Moon => "Tonight's moon phase and the next full moon.",
        Kind::Sun => "Sunrise, sunset and daylight where you are.",
        Kind::Uptime => "How long since this PC last restarted.",
        Kind::Search => "Opens Windows Search, plus quick folders.",
        Kind::RecycleBin => "What's in the bin, and an Empty button.",
        Kind::Sliders => "Volume and display brightness sliders.",
        Kind::Palette => "Your wallpaper's colours. Click one to copy it.",
    }
}

pub fn default_zones() -> Vec<Zone> {
    [("London", "GMT Standard Time"), ("New York", "Eastern Standard Time"), ("Tokyo", "Tokyo Standard Time"), ("Sydney", "AUS Eastern Standard Time")]
        .iter()
        .map(|(n, t)| Zone { name: n.to_string(), tz: t.to_string() })
        .collect()
}

pub fn cfg(kind: Kind, size: Size) -> WidgetCfg {
    let mut c = WidgetCfg { kind: kind.name().into(), size, ..Default::default() };
    match kind {
        Kind::Todo => {
            c.todos = vec![
                TodoItem { text: "Reply to Sam".into(), done: true },
                TodoItem { text: "Book dentist".into(), done: false },
                TodoItem { text: "Groceries".into(), done: false },
                TodoItem { text: "Back up photos".into(), done: false },
                TodoItem { text: "Water the plants".into(), done: true },
                TodoItem { text: "Plan weekend".into(), done: false },
            ]
        }
        Kind::Countdown => {
            c.text = "Christmas".into();
            c.target = "2026-12-25".into();
        }
        Kind::WorldClock => c.zones = default_zones(),
        Kind::Launcher => {
            c.items = ["Explorer", "Edge", "Terminal", "Settings", "Notepad", "Photos", "Spotify", "Calculator"]
                .iter()
                .map(|n| LaunchItem { name: n.to_string(), path: format!("{}.exe", n.to_ascii_lowercase()) })
                .collect()
        }
        Kind::Notes => c.text = "Weekend\nCall Mum on Sunday. Pick up the dry cleaning and book the table for Saturday night.".into(),
        Kind::Calendar => {
            c.events = vec![
                Event { when: "2026-12-03 20:00".into(), title: "Dinner with Sam".into() },
                Event { when: "2026-12-04 09:30".into(), title: "Design review".into() },
                Event { when: "2026-12-04 13:00".into(), title: "Dentist".into() },
                Event { when: "2026-12-06".into(), title: "Mum's birthday".into() },
            ]
        }
        Kind::Clock => c.style = "ios".into(),
        Kind::Clipboard => c.capture = true,
        _ => {}
    }
    c
}

/// Plausible data for previews (a December evening near London).
pub fn data(now: LocalTime) -> Data {
    let cpu_hist: Vec<f32> = (0..HIST).map(|i| (0.10 + 0.07 * ((i as f32) * 0.55).sin() + 0.05 * ((i as f32) * 1.7).cos()).max(0.02)).collect();
    let ram_hist: Vec<f32> = (0..HIST).map(|i| 0.46 + 0.02 * ((i as f32) * 0.2).sin()).collect();
    let down: Vec<f32> = (0..HIST).map(|i| (2.2e6 + 1.6e6 * ((i as f32) * 0.45).sin() + 0.9e6 * ((i as f32) * 1.3).cos()).max(1e5) as f32).collect();
    let up: Vec<f32> = (0..HIST).map(|i| (0.35e6 + 0.25e6 * ((i as f32) * 0.7).cos()).max(2e4) as f32).collect();
    let hours = [(19, 8.0, 2, false), (20, 7.6, 3, false), (21, 7.1, 3, false), (22, 6.8, 61, false), (23, 6.5, 61, false), (0, 6.1, 3, false)];
    Data {
        now,
        stats: Stats {
            cpu: 0.12,
            ram: 0.47,
            disk: 0.58,
            ram_used_gb: 7.5,
            ram_total_gb: 16.0,
            disk_free_gb: 198.0,
            uptime_h: 5.0,
            cpu_hist,
            ram_hist,
        },
        media: MediaInfo {
            available: true,
            has_session: true,
            title: "Midnight City".into(),
            artist: "M83".into(),
            album: "Hurry Up, We're Dreaming".into(),
            playing: true,
            app: "Spotify".into(),
            art_id: 1,
            has_art: true,
            pos_s: 94.0,
            dur_s: 243.0,
        },
        weather: WeatherInfo {
            ok: true,
            city: "London".into(),
            temp: 8.4,
            feels: 6.0,
            high: 10.0,
            low: 4.0,
            code: 2,
            is_day: false,
            unit: 'C',
            error: String::new(),
            hourly: hours.iter().map(|&(h, t, c, d)| Hour { hour: h, temp: t, code: c, is_day: d }).collect(),
            daily: vec![
                Day { weekday: now.weekday, hi: 10.0, lo: 4.0, code: 2 },
                Day { weekday: (now.weekday + 1) % 7, hi: 9.0, lo: 3.0, code: 61 },
                Day { weekday: (now.weekday + 2) % 7, hi: 7.0, lo: 1.0, code: 3 },
                Day { weekday: (now.weekday + 3) % 7, hi: 6.0, lo: -1.0, code: 0 },
                Day { weekday: (now.weekday + 4) % 7, hi: 8.0, lo: 2.0, code: 80 },
            ],
            auto: true,
            lat: 51.5074,
            lon: -0.1278,
        },
        battery: Battery { present: true, pct: 0.78, charging: false, plugged: false, mins_left: Some(192), saver: false },
        net: NetInfo { ok: true, down_bps: 3.1e6, up_bps: 0.42e6, down_hist: down, up_hist: up, session_down: 1_240_000_000, session_up: 231_000_000, name: "Wi-Fi".into() },
        disks: vec![
            Disk { letter: "C:".into(), label: "Windows".into(), total_gb: 476.0, free_gb: 198.0 },
            Disk { letter: "D:".into(), label: "Data".into(), total_gb: 931.0, free_gb: 402.0 },
            Disk { letter: "E:".into(), label: "Backup".into(), total_gb: 1863.0, free_gb: 121.0 },
        ],
        volume: Volume { ok: true, level: 0.62, muted: false },
        dark_mode: true,
        zones: zones_at(now),
        timer: TimerState { running: true, remaining_s: 17 * 60 + 42, total_s: 25 * 60, on_break: false, done: 2 },
        photo: false,
        photo_caption: String::new(),
        icons: vec![true; 8],
        edit_mode: false,
        hover: None,
        lift: 0.0,
        screentime: ScreenTime {
            total_s: 4 * 3600 + 12 * 60,
            apps: vec![
                AppUse { name: "msedge.exe".into(), secs: 5520 },
                AppUse { name: "Code.exe".into(), secs: 4380 },
                AppUse { name: "Spotify.exe".into(), secs: 2460 },
                AppUse { name: "explorer.exe".into(), secs: 1260 },
                AppUse { name: "Discord.exe".into(), secs: 1080 },
            ],
            hours: (0..24).map(|h: u32| match h { 9..=12 => 2400 + (h * 137 % 900), 13 => 1200, 14..=17 => 2700 - (h * 91 % 700), 18 => 900, 19 => 600, _ => 0 }).collect(),
        },
        clipboard: vec![
            "https://open-meteo.com/en/docs".into(),
            "Meeting moved to 3:30 — same room".into(),
            "DangerOS-Widgets.exe --gallery".into(),
            "#0A84FF".into(),
            "Thanks, see you Thursday!".into(),
        ],
        recycle: Recycle { ok: true, items: 23, bytes: 418_000_000 },
        brightness: Some(0.7),
        palette: vec![0x3A2A6E, 0xF08A64, 0x8C4E8A, 0x0B1030, 0xFFD6A0],
        calc: {
            let mut k = crate::calc::Calc::default();
            for ch in "128*3=".chars() {
                k.press(ch);
            }
            k
        },
        place: Some((51.5074, -0.1278, "London".into())),
        utc_offset_min: 0,
    }
}

/// World clock sample relative to a London local time (December: GMT, EST, JST, AEDT).
pub fn zones_at(now: LocalTime) -> Vec<ZoneTime> {
    let base = now.hour as i32 * 60 + now.minute as i32;
    [("London", 0, "GMT"), ("New York", -300, "EST"), ("Tokyo", 540, "JST"), ("Sydney", 660, "AEDT")]
        .iter()
        .map(|&(n, off, ab)| {
            let t = base + off;
            ZoneTime { name: n.into(), hour: (t.rem_euclid(1440) / 60) as u32, minute: (t.rem_euclid(60)) as u32, diff_min: off, day_delta: t.div_euclid(1440), abbrev: ab.into() }
        })
        .collect()
}
