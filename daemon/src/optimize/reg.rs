//! Small registry helpers for the optimizer: read, write and delete one value, enumerate a key's values, with the value kept
//! as [`Val`] so the undo journal can store and put back exactly what was there.

use crate::shared::wide;
use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteKeyValueW, RegDeleteTreeW, RegEnumValueW, RegGetValueW, RegOpenKeyExW, RegSetKeyValueW, HKEY,
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, REG_BINARY, REG_DWORD, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    RRF_NOEXPAND, RRF_RT_ANY,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Root {
    Hkcu,
    Hklm,
}

impl Root {
    pub fn hkey(self) -> HKEY {
        match self {
            Root::Hkcu => HKEY_CURRENT_USER,
            Root::Hklm => HKEY_LOCAL_MACHINE,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Root::Hkcu => "HKCU",
            Root::Hklm => "HKLM",
        }
    }
    pub fn parse(s: &str) -> Option<Root> {
        match s {
            "HKCU" => Some(Root::Hkcu),
            "HKLM" => Some(Root::Hklm),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Val {
    Dword(u32),
    Sz(String),
    ExpandSz(String),
    Bin(Vec<u8>),
}

impl Val {
    /// "dword:1", "sz:text", "esz:text", "bin:0203…" (the journal's text form).
    pub fn encode(&self) -> String {
        match self {
            Val::Dword(v) => format!("dword:{v}"),
            Val::Sz(s) => format!("sz:{s}"),
            Val::ExpandSz(s) => format!("esz:{s}"),
            Val::Bin(b) => format!("bin:{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>()),
        }
    }
    pub fn decode(s: &str) -> Option<Val> {
        let (k, v) = s.split_once(':')?;
        Some(match k {
            "dword" => Val::Dword(v.parse().ok()?),
            "sz" => Val::Sz(v.to_string()),
            "esz" => Val::ExpandSz(v.to_string()),
            "bin" => {
                if v.len() % 2 != 0 {
                    return None;
                }
                Val::Bin((0..v.len()).step_by(2).filter_map(|i| u8::from_str_radix(&v[i..i + 2], 16).ok()).collect())
            }
            _ => return None,
        })
    }
}

fn utf16_to_string(b: &[u8]) -> String {
    let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

/// One value, or None when it (or its key) does not exist.
pub fn get(root: Root, path: &str, name: &str) -> Option<Val> {
    let p = wide(path);
    let n = wide(name);
    unsafe {
        let mut ty = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        let r = RegGetValueW(root.hkey(), PCWSTR(p.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_ANY | RRF_NOEXPAND, Some(&mut ty), None, Some(&mut size));
        if r != ERROR_SUCCESS {
            return None;
        }
        let mut buf = vec![0u8; size as usize + 2];
        let mut size2 = buf.len() as u32;
        let r = RegGetValueW(
            root.hkey(),
            PCWSTR(p.as_ptr()),
            PCWSTR(n.as_ptr()),
            RRF_RT_ANY | RRF_NOEXPAND,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut core::ffi::c_void),
            Some(&mut size2),
        );
        if r != ERROR_SUCCESS {
            return None;
        }
        buf.truncate(size2 as usize);
        Some(match ty {
            REG_DWORD if buf.len() >= 4 => Val::Dword(u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]])),
            REG_SZ => Val::Sz(utf16_to_string(&buf)),
            REG_EXPAND_SZ => Val::ExpandSz(utf16_to_string(&buf)),
            _ => Val::Bin(buf),
        })
    }
}

pub fn get_dword(root: Root, path: &str, name: &str) -> Option<u32> {
    match get(root, path, name)? {
        Val::Dword(v) => Some(v),
        _ => None,
    }
}

/// Writes one value (creating the key). Err carries the Win32 code (5 = access denied).
pub fn set(root: Root, path: &str, name: &str, v: &Val) -> Result<(), u32> {
    let p = wide(path);
    let n = wide(name);
    let (ty, data): (REG_VALUE_TYPE, Vec<u8>) = match v {
        Val::Dword(d) => (REG_DWORD, d.to_le_bytes().to_vec()),
        Val::Sz(s) => (REG_SZ, wide(s).iter().flat_map(|c| c.to_le_bytes()).collect()),
        Val::ExpandSz(s) => (REG_EXPAND_SZ, wide(s).iter().flat_map(|c| c.to_le_bytes()).collect()),
        Val::Bin(b) => (REG_BINARY, b.clone()),
    };
    let r = unsafe {
        RegSetKeyValueW(root.hkey(), PCWSTR(p.as_ptr()), PCWSTR(n.as_ptr()), ty.0, Some(data.as_ptr() as *const core::ffi::c_void), data.len() as u32)
    };
    if r == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(r.0)
    }
}

/// Deletes one value; a value or key that is not there counts as done.
pub fn delete(root: Root, path: &str, name: &str) -> Result<(), u32> {
    let p = wide(path);
    let n = wide(name);
    let r = unsafe { RegDeleteKeyValueW(root.hkey(), PCWSTR(p.as_ptr()), PCWSTR(n.as_ptr())) };
    if r == ERROR_SUCCESS || r.0 == 2 || r.0 == 3 {
        Ok(())
    } else {
        Err(r.0)
    }
}

/// Deletes a key and everything under it (missing counts as done).
pub fn delete_tree(root: Root, path: &str) -> Result<(), u32> {
    let p = wide(path);
    let r = unsafe { RegDeleteTreeW(root.hkey(), PCWSTR(p.as_ptr())) };
    if r == ERROR_SUCCESS || r.0 == 2 || r.0 == 3 {
        Ok(())
    } else {
        Err(r.0)
    }
}

pub fn key_exists(root: Root, path: &str) -> bool {
    let p = wide(path);
    let mut h = HKEY::default();
    unsafe {
        let r = RegOpenKeyExW(root.hkey(), PCWSTR(p.as_ptr()), 0, KEY_READ | KEY_WOW64_64KEY, &mut h);
        if r == ERROR_SUCCESS {
            let _ = RegCloseKey(h);
            true
        } else {
            false
        }
    }
}

/// All values of a key as (name, value); an empty list when the key is missing.
pub fn values(root: Root, path: &str) -> Vec<(String, Val)> {
    let p = wide(path);
    let mut h = HKEY::default();
    let mut out = vec![];
    unsafe {
        if RegOpenKeyExW(root.hkey(), PCWSTR(p.as_ptr()), 0, KEY_READ | KEY_WOW64_64KEY, &mut h) != ERROR_SUCCESS {
            return out;
        }
        let mut i = 0u32;
        loop {
            let mut name = vec![0u16; 512];
            let mut nlen = name.len() as u32;
            let mut ty = 0u32;
            let mut data = vec![0u8; 8192];
            let mut dlen = data.len() as u32;
            let r = RegEnumValueW(
                h,
                i,
                windows::core::PWSTR(name.as_mut_ptr()),
                &mut nlen,
                None,
                Some(&mut ty),
                Some(data.as_mut_ptr()),
                Some(&mut dlen),
            );
            if r != ERROR_SUCCESS {
                break;
            }
            data.truncate(dlen as usize);
            let n = String::from_utf16_lossy(&name[..nlen as usize]);
            let v = match REG_VALUE_TYPE(ty) {
                REG_DWORD if data.len() >= 4 => Val::Dword(u32::from_le_bytes([data[0], data[1], data[2], data[3]])),
                REG_SZ => Val::Sz(utf16_to_string(&data)),
                REG_EXPAND_SZ => Val::ExpandSz(utf16_to_string(&data)),
                _ => Val::Bin(data),
            };
            out.push((n, v));
            i += 1;
        }
        let _ = RegCloseKey(h);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_round_trip_as_text() {
        for v in [Val::Dword(7), Val::Sz("a:b".into()), Val::ExpandSz("%x%".into()), Val::Bin(vec![2, 0, 0xff])] {
            assert_eq!(Val::decode(&v.encode()), Some(v));
        }
        assert_eq!(Val::decode("bin:0"), None);
    }
}
