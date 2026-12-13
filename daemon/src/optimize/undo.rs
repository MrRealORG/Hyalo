//! The undo journal: before the optimizer changes anything (a registry value, the power plan, a visual-effects switch, a
//! scheduled task) it writes down what was there, so "Undo Boost" / "Undo all" / switching a tweak back off puts exactly that
//! back. Kept in %APPDATA%\DangerOS\optimize-undo.txt, one change per line, tab-separated.
//!
//! Line: `group \t kind \t fields…`. Kinds: `reg ROOT path name old` (old is `-` when the value did not exist),
//! `power guid`, `spi action old`, `anim old`, `task path old(0/1)`.

use super::reg::{self, Root, Val};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Reg { root: Root, path: String, name: String, old: Option<Val> },
    Power { guid: String },
    Spi { action: u32, old: u32 },
    Anim { old: i32 },
    Task { path: String, old_enabled: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub group: String,
    pub change: Change,
}

fn esc(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\t', "\\t").replace('\n', "\\n")
}

fn unesc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

impl Entry {
    pub fn to_line(&self) -> String {
        let g = esc(&self.group);
        match &self.change {
            Change::Reg { root, path, name, old } => {
                let o = old.as_ref().map(|v| v.encode()).unwrap_or_else(|| "-".into());
                format!("{g}\treg\t{}\t{}\t{}\t{}", root.name(), esc(path), esc(name), esc(&o))
            }
            Change::Power { guid } => format!("{g}\tpower\t{guid}"),
            Change::Spi { action, old } => format!("{g}\tspi\t{action}\t{old}"),
            Change::Anim { old } => format!("{g}\tanim\t{old}"),
            Change::Task { path, old_enabled } => format!("{g}\ttask\t{}\t{}", esc(path), u8::from(*old_enabled)),
        }
    }

    pub fn parse(line: &str) -> Option<Entry> {
        let f: Vec<&str> = line.split('\t').collect();
        let group = unesc(f.first()?);
        let change = match *f.get(1)? {
            "reg" => {
                let old = unesc(f.get(5)?);
                Change::Reg {
                    root: Root::parse(f.get(2)?)?,
                    path: unesc(f.get(3)?),
                    name: unesc(f.get(4)?),
                    old: if old == "-" { None } else { Some(Val::decode(&old)?) },
                }
            }
            "power" => Change::Power { guid: f.get(2)?.to_string() },
            "spi" => Change::Spi { action: f.get(2)?.parse().ok()?, old: f.get(3)?.parse().ok()? },
            "anim" => Change::Anim { old: f.get(2)?.parse().ok()? },
            "task" => Change::Task { path: unesc(f.get(2)?), old_enabled: *f.get(3)? == "1" },
            _ => return None,
        };
        Some(Entry { group, change })
    }

    /// Same target (so a second change to it in the same group keeps the first, original value).
    fn same_target(&self, o: &Entry) -> bool {
        if self.group != o.group {
            return false;
        }
        match (&self.change, &o.change) {
            (Change::Reg { root: a, path: b, name: c, .. }, Change::Reg { root: x, path: y, name: z, .. }) => {
                a == x && b.eq_ignore_ascii_case(y) && c.eq_ignore_ascii_case(z)
            }
            (Change::Power { .. }, Change::Power { .. }) => true,
            (Change::Spi { action: a, .. }, Change::Spi { action: b, .. }) => a == b,
            (Change::Anim { .. }, Change::Anim { .. }) => true,
            (Change::Task { path: a, .. }, Change::Task { path: b, .. }) => a.eq_ignore_ascii_case(b),
            _ => false,
        }
    }
}

pub fn path() -> PathBuf {
    crate::config::dir().join("optimize-undo.txt")
}

pub fn load() -> Vec<Entry> {
    std::fs::read_to_string(path()).map(|s| parse_all(&s)).unwrap_or_default()
}

pub fn parse_all(s: &str) -> Vec<Entry> {
    s.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')).filter_map(Entry::parse).collect()
}

pub fn save(entries: &[Entry]) {
    let mut s = String::from("# Danger OS Optimize: what was there before each change (used by Undo). Safe to delete when empty.\n");
    for e in entries {
        s.push_str(&e.to_line());
        s.push('\n');
    }
    let _ = std::fs::create_dir_all(crate::config::dir());
    let _ = std::fs::write(path(), s);
}

/// Adds `e` unless the same target is already recorded in that group (the first, original value wins).
pub fn push(list: &mut Vec<Entry>, e: Entry) {
    if !list.iter().any(|x| x.same_target(&e)) {
        list.push(e);
    }
}

/// Records the current value of a registry value under `group` (before it is changed).
pub fn record_reg(group: &str, root: Root, path: &str, name: &str) {
    let mut j = load();
    push(&mut j, Entry { group: group.into(), change: Change::Reg { root, path: path.into(), name: name.into(), old: reg::get(root, path, name) } });
    save(&j);
}

pub fn record(group: &str, change: Change) {
    let mut j = load();
    push(&mut j, Entry { group: group.into(), change });
    save(&j);
}

pub fn has_group(group: &str) -> bool {
    load().iter().any(|e| e.group == group)
}

pub fn count() -> usize {
    load().len()
}

/// Takes the entries of `group` (all groups when None) out of the journal, newest first, ready to be put back.
pub fn take(group: Option<&str>) -> Vec<Entry> {
    let j = load();
    let (mut taken, keep): (Vec<Entry>, Vec<Entry>) = j.into_iter().partition(|e| group.map_or(true, |g| e.group == g));
    taken.reverse();
    save(&keep);
    taken
}

/// Puts entries back into the journal (when restoring them failed).
pub fn put_back(mut entries: Vec<Entry>) {
    if entries.is_empty() {
        return;
    }
    entries.reverse();
    let mut j = load();
    for e in entries {
        push(&mut j, e);
    }
    save(&j);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_round_trip() {
        let es = vec![
            Entry { group: "boost".into(), change: Change::Reg { root: Root::Hkcu, path: "Software\\A\tB".into(), name: "".into(), old: None } },
            Entry { group: "tweak:x".into(), change: Change::Reg { root: Root::Hklm, path: "P".into(), name: "N".into(), old: Some(Val::Bin(vec![3, 0])) } },
            Entry { group: "boost".into(), change: Change::Power { guid: "381b4222-f694-41f0-9685-ff5bb260df2e".into() } },
            Entry { group: "visual".into(), change: Change::Spi { action: 0x1043, old: 1 } },
            Entry { group: "visual".into(), change: Change::Anim { old: 1 } },
            Entry { group: "task".into(), change: Change::Task { path: "\\Vendor\\Updater".into(), old_enabled: true } },
        ];
        for e in &es {
            assert_eq!(Entry::parse(&e.to_line()).as_ref(), Some(e), "{}", e.to_line());
        }
    }

    #[test]
    fn first_value_wins_per_group() {
        let mut j = vec![];
        let a = Entry { group: "g".into(), change: Change::Spi { action: 1, old: 1 } };
        let b = Entry { group: "g".into(), change: Change::Spi { action: 1, old: 0 } };
        let c = Entry { group: "h".into(), change: Change::Spi { action: 1, old: 0 } };
        push(&mut j, a.clone());
        push(&mut j, b);
        push(&mut j, c.clone());
        assert_eq!(j, vec![a, c]);
    }
}
