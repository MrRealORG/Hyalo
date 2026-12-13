//! Windows settings the optimizer can switch, each one a documented, user-facing Windows setting stored in the registry
//! (the same values Windows Settings writes), plus visual effects, power plans and hibernation. Every switch records the
//! old value in the undo journal before writing. Nothing here touches Defender, the firewall, UAC, Windows Update or any
//! service.

use super::reg::{self, Root, Val};
use super::undo::{self, Change};
use danger_ui::optimize::{Plan, TweakRow};
use windows::core::GUID;
use windows::Win32::Foundation::{BOOL, HLOCAL, LocalFree};
use windows::Win32::System::Power::{
    PowerDuplicateScheme, PowerEnumerate, PowerGetActiveScheme, PowerReadFriendlyName, PowerSetActiveScheme, ACCESS_SCHEME,
};
use windows::Win32::System::Registry::HKEY;
use windows::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, ANIMATIONINFO, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SYSTEM_PARAMETERS_INFO_ACTION,
};

pub const ULTIMATE_TEMPLATE: &str = "e9a42b02-d5df-448d-aa00-03f14749eb61";
pub const HIGH_PERFORMANCE: &str = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";

const CDM: &str = r"Software\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";
const CLASSIC_CLSID: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}";
const CLASSIC_KEY: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}\InprocServer32";

#[derive(Clone, Copy)]
enum Os {
    Any,
    Win10,
    Win11,
    /// Windows 10 2004 (build 19041) or newer.
    From19041,
}

impl Os {
    fn applies(self, build: u32) -> bool {
        match self {
            Os::Any => true,
            Os::Win10 => build < 22000,
            Os::Win11 => build >= 22000,
            Os::From19041 => build >= 19041,
        }
    }
}

/// One registry value of a tweak: (path, name, value when on, value when off; None = the value is removed).
type Value = (&'static str, &'static str, Option<Val>, Option<Val>);

struct Def {
    key: &'static str,
    group: &'static str,
    title: &'static str,
    desc: &'static str,
    root: Root,
    os: Os,
    /// State when the first value is missing.
    default_on: bool,
    restart: bool,
    values: fn() -> Vec<Value>,
}

fn d(v: u32) -> Option<Val> {
    Some(Val::Dword(v))
}

fn defs() -> Vec<Def> {
    vec![
        Def {
            key: "game_mode",
            group: "tweaks",
            title: "Game Mode",
            desc: "Windows gives the game you play priority and holds back background work.",
            root: Root::Hkcu,
            os: Os::Any,
            default_on: true,
            restart: false,
            values: || vec![(r"Software\Microsoft\GameBar", "AutoGameModeEnabled", d(1), d(0))],
        },
        Def {
            key: "hags",
            group: "tweaks",
            title: "Hardware-accelerated GPU scheduling",
            desc: "Lets the graphics card manage its own memory: lower latency on supported GPUs.",
            root: Root::Hklm,
            os: Os::From19041,
            default_on: false,
            restart: true,
            values: || vec![(r"SYSTEM\CurrentControlSet\Control\GraphicsDrivers", "HwSchMode", d(2), d(1))],
        },
        Def {
            key: "startup_delay",
            group: "tweaks",
            title: "Start startup apps without delay",
            desc: "Windows normally waits a few seconds after sign-in before it starts your startup apps.",
            root: Root::Hkcu,
            os: Os::Any,
            default_on: false,
            restart: false,
            values: || vec![(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Serialize", "StartupDelayInMSec", d(0), None)],
        },
        Def {
            key: "menu_delay",
            group: "tweaks",
            title: "Faster menus",
            desc: "Submenus open after 100 ms instead of 400 ms. Applies after you sign in again.",
            root: Root::Hkcu,
            os: Os::Any,
            default_on: false,
            restart: false,
            values: || vec![(r"Control Panel\Desktop", "MenuShowDelay", Some(Val::Sz("100".into())), Some(Val::Sz("400".into())))],
        },
        Def {
            key: "background_apps",
            group: "tweaks",
            title: "Let apps run in the background",
            desc: "Store apps can keep running to get notifications and updates. Off saves memory and battery.",
            root: Root::Hkcu,
            os: Os::Win10,
            default_on: true,
            restart: false,
            values: || {
                vec![
                    (r"Software\Microsoft\Windows\CurrentVersion\BackgroundAccessApplications", "GlobalUserDisabled", d(0), d(1)),
                    (r"Software\Microsoft\Windows\CurrentVersion\Search", "BackgroundAppGlobalToggle", d(1), d(0)),
                ]
            },
        },
        Def {
            key: "classic_menu",
            group: "tweaks",
            title: "Classic right-click menu",
            desc: "The full Windows 10 context menu without \"Show more options\". Restart Explorer to see it.",
            root: Root::Hkcu,
            os: Os::Win11,
            default_on: false,
            restart: false,
            values: || vec![(CLASSIC_KEY, "", Some(Val::Sz(String::new())), None)],
        },
        // privacy: the switches of Settings > Privacy & security > General and Personalization > Start
        Def {
            key: "ad_id",
            group: "privacy",
            title: "Advertising ID",
            desc: "Lets apps show you ads based on your app activity.",
            root: Root::Hkcu,
            os: Os::Any,
            default_on: true,
            restart: false,
            values: || vec![(r"Software\Microsoft\Windows\CurrentVersion\AdvertisingInfo", "Enabled", d(1), d(0))],
        },
        Def {
            key: "tips",
            group: "privacy",
            title: "Tips and suggestions",
            desc: "Windows' tips, tricks and suggestions as you use it.",
            root: Root::Hkcu,
            os: Os::Any,
            default_on: true,
            restart: false,
            values: || vec![(CDM, "SubscribedContent-338389Enabled", d(1), d(0)), (CDM, "SoftLandingEnabled", d(1), d(0))],
        },
        Def {
            key: "start_sugg10",
            group: "privacy",
            title: "Suggestions in Start",
            desc: "App suggestions shown in the Start menu.",
            root: Root::Hkcu,
            os: Os::Win10,
            default_on: true,
            restart: false,
            values: || vec![(CDM, "SystemPaneSuggestionsEnabled", d(1), d(0)), (CDM, "SubscribedContent-338388Enabled", d(1), d(0))],
        },
        Def {
            key: "start_sugg11",
            group: "privacy",
            title: "Recommendations in Start",
            desc: "Tips, shortcuts, new apps and more in Start's Recommended area.",
            root: Root::Hkcu,
            os: Os::Win11,
            default_on: true,
            restart: false,
            values: || vec![(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "Start_IrisRecommendations", d(1), d(0))],
        },
        Def {
            key: "settings_sugg",
            group: "privacy",
            title: "Suggested content in Settings",
            desc: "Suggestions Windows shows inside the Settings app.",
            root: Root::Hkcu,
            os: Os::Any,
            default_on: true,
            restart: false,
            values: || {
                vec![
                    (CDM, "SubscribedContent-338393Enabled", d(1), d(0)),
                    (CDM, "SubscribedContent-353694Enabled", d(1), d(0)),
                    (CDM, "SubscribedContent-353696Enabled", d(1), d(0)),
                ]
            },
        },
        Def {
            key: "lock_tips",
            group: "privacy",
            title: "Fun facts and tips on the lock screen",
            desc: "Text Windows puts on the lock screen picture.",
            root: Root::Hkcu,
            os: Os::Any,
            default_on: true,
            restart: false,
            values: || vec![(CDM, "RotatingLockScreenOverlayEnabled", d(1), d(0)), (CDM, "SubscribedContent-338387Enabled", d(1), d(0))],
        },
        Def {
            key: "tailored",
            group: "privacy",
            title: "Tailored experiences",
            desc: "Lets Microsoft use your diagnostic data for personalised tips and ads.",
            root: Root::Hkcu,
            os: Os::Any,
            default_on: true,
            restart: false,
            values: || vec![(r"Software\Microsoft\Windows\CurrentVersion\Privacy", "TailoredExperiencesWithDiagnosticDataEnabled", d(1), d(0))],
        },
    ]
}

fn state(def: &Def) -> Option<bool> {
    let vals = (def.values)();
    let (path, name, on, _) = vals.first()?;
    if def.key == "classic_menu" {
        return Some(reg::key_exists(def.root, path));
    }
    match reg::get(def.root, path, name) {
        None => Some(def.default_on),
        Some(v) => Some(on.as_ref() == Some(&v)),
    }
}

/// The tweaks that apply to this Windows, with their current state.
pub fn list(build: u32) -> Vec<TweakRow> {
    defs()
        .iter()
        .filter(|d| d.os.applies(build))
        .map(|d| TweakRow {
            key: d.key.into(),
            group: d.group.into(),
            title: d.title.into(),
            desc: d.desc.into(),
            on: state(d),
            admin: d.root == Root::Hklm,
            restart: d.restart,
        })
        .collect()
}

/// Writes a tweak's values for `on` under journal `group` (HKLM through the elevated helper).
fn write(def: &Def, on: bool, group: &str) -> Result<(), String> {
    let mut elevated = vec![];
    for (path, name, on_v, off_v) in (def.values)() {
        let v = if on { on_v } else { off_v };
        undo::record_reg(group, def.root, path, name);
        match def.root {
            Root::Hkcu => {
                let r = match &v {
                    Some(v) => reg::set(def.root, path, name, v),
                    None if def.key == "classic_menu" => reg::delete_tree(def.root, CLASSIC_CLSID),
                    None => reg::delete(def.root, path, name),
                };
                r.map_err(|e| format!("{}: could not change it (error {e})", def.title))?;
            }
            Root::Hklm => elevated.push(super::elevated::Op::Set(def.root, path.into(), name.into(), v)),
        }
    }
    super::elevated::apply(&elevated)
}

/// Switches a tweak. Switching it back to how it was before puts the recorded values back.
pub fn set(key: &str, on: bool, build: u32) -> Result<(), String> {
    let all = defs();
    let def = all.iter().find(|d| d.key == key && d.os.applies(build)).ok_or("unknown setting")?;
    let group = format!("tweak:{key}");
    if undo::has_group(&group) {
        super::restore(undo::take(Some(&group)))?;
        if state(def) == Some(on) {
            return Ok(());
        }
    }
    write(def, on, &group)
}

/// Used by Boost: Game Mode on, recorded under `group`.
pub fn set_in_group(key: &str, on: bool, build: u32, group: &str) -> Result<(), String> {
    let all = defs();
    let def = all.iter().find(|d| d.key == key && d.os.applies(build)).ok_or("unknown setting")?;
    if state(def) == Some(on) {
        return Ok(());
    }
    write(def, on, group)
}

// ---------------------------------------------------------------------------------------------
// Visual effects
// ---------------------------------------------------------------------------------------------

/// (get, set) pairs of on/off visual effects that "lean visuals" turns off. Font smoothing and full-window dragging stay.
const SPI_PAIRS: [(u32, u32); 9] = [
    (0x1042, 0x1043), // client area animation
    (0x1002, 0x1003), // menu animation
    (0x1012, 0x1013), // menu fade
    (0x1004, 0x1005), // combo box animation
    (0x1006, 0x1007), // list box smooth scrolling
    (0x1016, 0x1017), // tooltip animation
    (0x1014, 0x1015), // selection fade
    (0x101A, 0x101B), // cursor shadow
    (0x1024, 0x1025), // drop shadow under windows
];

fn spi_get_bool(action: u32) -> Option<bool> {
    let mut b = BOOL(0);
    unsafe { SystemParametersInfoW(SYSTEM_PARAMETERS_INFO_ACTION(action), 0, Some(&mut b as *mut BOOL as *mut core::ffi::c_void), Default::default()).ok()? };
    Some(b.as_bool())
}

pub fn spi_set_bool(action: u32, v: bool) {
    unsafe {
        let _ = SystemParametersInfoW(SYSTEM_PARAMETERS_INFO_ACTION(action), 0, Some(v as usize as *mut core::ffi::c_void), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE);
    }
}

fn min_animate() -> Option<i32> {
    let mut ai = ANIMATIONINFO { cbSize: std::mem::size_of::<ANIMATIONINFO>() as u32, iMinAnimate: 0 };
    unsafe { SystemParametersInfoW(SYSTEM_PARAMETERS_INFO_ACTION(0x0048), ai.cbSize, Some(&mut ai as *mut _ as *mut core::ffi::c_void), Default::default()).ok()? };
    Some(ai.iMinAnimate)
}

pub fn set_min_animate(v: i32) {
    let mut ai = ANIMATIONINFO { cbSize: std::mem::size_of::<ANIMATIONINFO>() as u32, iMinAnimate: v };
    unsafe {
        let _ = SystemParametersInfoW(SYSTEM_PARAMETERS_INFO_ACTION(0x0049), ai.cbSize, Some(&mut ai as *mut _ as *mut core::ffi::c_void), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE);
    }
}

pub fn visual_lean() -> bool {
    undo::has_group("visual") || undo::load().iter().any(|e| e.group == "boost" && matches!(e.change, Change::Spi { .. }))
}

/// Applies the lean visual preset under `group` (its old values recorded first).
pub fn apply_lean(group: &str) {
    for (get, set) in SPI_PAIRS {
        if let Some(old) = spi_get_bool(get) {
            undo::record(group, Change::Spi { action: set, old: u32::from(old) });
            if old {
                spi_set_bool(set, false);
            }
        }
    }
    if let Some(old) = min_animate() {
        undo::record(group, Change::Anim { old });
        set_min_animate(0);
    }
    for (path, name, v) in [
        (r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "TaskbarAnimations", 0u32),
        (r"Software\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects", "VisualFXSetting", 3u32),
    ] {
        undo::record_reg(group, Root::Hkcu, path, name);
        let _ = reg::set(Root::Hkcu, path, name, &Val::Dword(v));
    }
}

// ---------------------------------------------------------------------------------------------
// Power plans
// ---------------------------------------------------------------------------------------------

pub fn guid_str(g: &GUID) -> String {
    format!(
        "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        g.data1, g.data2, g.data3, g.data4[0], g.data4[1], g.data4[2], g.data4[3], g.data4[4], g.data4[5], g.data4[6], g.data4[7]
    )
}

pub fn parse_guid(s: &str) -> Option<GUID> {
    let hex: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 32 {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128)
}

pub fn active_plan() -> Option<String> {
    unsafe {
        let mut p: *mut GUID = std::ptr::null_mut();
        if PowerGetActiveScheme(HKEY::default(), &mut p).is_err() || p.is_null() {
            return None;
        }
        let s = guid_str(&*p);
        let _ = LocalFree(HLOCAL(p as *mut core::ffi::c_void));
        Some(s)
    }
}

fn plan_name(g: &GUID) -> String {
    unsafe {
        let mut size = 0u32;
        let _ = PowerReadFriendlyName(HKEY::default(), Some(g), None, None, None, &mut size);
        if size == 0 {
            return guid_str(g);
        }
        let mut buf = vec![0u8; size as usize];
        if PowerReadFriendlyName(HKEY::default(), Some(g), None, None, Some(buf.as_mut_ptr()), &mut size).is_err() {
            return guid_str(g);
        }
        let w: Vec<u16> = buf.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
        String::from_utf16_lossy(&w[..n])
    }
}

pub fn plans() -> Vec<Plan> {
    let active = active_plan().unwrap_or_default();
    let mut out = vec![];
    for i in 0..32u32 {
        let mut g = GUID::zeroed();
        let mut size = std::mem::size_of::<GUID>() as u32;
        let r = unsafe { PowerEnumerate(HKEY::default(), None, None, ACCESS_SCHEME, i, Some(&mut g as *mut GUID as *mut u8), &mut size) };
        if r.is_err() {
            break;
        }
        let s = guid_str(&g);
        out.push(Plan { name: plan_name(&g), active: s == active, guid: s });
    }
    out
}

pub fn set_plan(guid: &str, group: Option<&str>) -> Result<(), String> {
    let g = parse_guid(guid).ok_or("bad plan id")?;
    if let (Some(grp), Some(cur)) = (group, active_plan()) {
        undo::record(grp, Change::Power { guid: cur });
    }
    let r = unsafe { PowerSetActiveScheme(HKEY::default(), Some(&g)) };
    if r.is_err() {
        return Err(format!("the power plan could not be switched (error {})", r.0));
    }
    Ok(())
}

/// Adds Windows' hidden Ultimate Performance plan (a copy of its template), asking for admin rights if needed.
pub fn add_ultimate() -> Result<(), String> {
    let t = parse_guid(ULTIMATE_TEMPLATE).ok_or("bad template")?;
    unsafe {
        let mut p: *mut GUID = std::ptr::null_mut();
        if PowerDuplicateScheme(HKEY::default(), &t, &mut p).is_ok() {
            if !p.is_null() {
                let _ = LocalFree(HLOCAL(p as *mut core::ffi::c_void));
            }
            return Ok(());
        }
    }
    super::elevated::apply(&[super::elevated::Op::UltimatePlan])
}

/// Ultimate Performance if it exists, else High performance, else None.
pub fn fastest_plan() -> Option<Plan> {
    let ps = plans();
    ps.iter()
        .find(|p| p.name.to_ascii_lowercase().contains("ultimate"))
        .or_else(|| ps.iter().find(|p| p.guid == HIGH_PERFORMANCE))
        .or_else(|| ps.iter().find(|p| p.name.to_ascii_lowercase().contains("high performance")))
        .cloned()
}

// ---------------------------------------------------------------------------------------------
// Hibernation
// ---------------------------------------------------------------------------------------------

pub fn hibernation() -> Option<(bool, u64)> {
    let on = reg::get_dword(Root::Hklm, r"SYSTEM\CurrentControlSet\Control\Power", "HibernateEnabled").map(|v| v != 0);
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let size = std::fs::metadata(format!("{drive}\\hiberfil.sys")).map(|m| m.len()).unwrap_or(0);
    Some((on.unwrap_or(size > 0), size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guids_round_trip() {
        let g = parse_guid(HIGH_PERFORMANCE).unwrap();
        assert_eq!(guid_str(&g), HIGH_PERFORMANCE);
        assert!(parse_guid("xyz").is_none());
    }

    #[test]
    fn os_filters() {
        assert!(Os::Win10.applies(19045) && !Os::Win10.applies(22631));
        assert!(Os::Win11.applies(22631) && !Os::Win11.applies(19045));
        assert!(Os::From19041.applies(19041) && !Os::From19041.applies(18363));
        let keys10: Vec<String> = list(19045).into_iter().map(|t| t.key).collect();
        assert!(keys10.contains(&"background_apps".to_string()) && !keys10.contains(&"classic_menu".to_string()));
    }
}
