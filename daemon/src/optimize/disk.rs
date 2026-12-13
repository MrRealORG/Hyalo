//! Disk space: the largest folders (two levels down) and files under a folder, and duplicate files (same size, then same
//! content). Duplicates go to the Recycle Bin, never deleted outright, so a mistake is one Restore away. Read-only otherwise.

use danger_ui::optimize::DupGroup;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use windows::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};

pub struct DiskReport {
    pub total: u64,
    pub dirs: Vec<(String, u64)>,
    pub files: Vec<(String, u64)>,
}

/// Walks `root` (links and junctions are not followed). Folder sizes are kept for the first two levels.
pub fn analyze(root: &Path, max_entries: u64) -> DiskReport {
    let mut sizes: HashMap<PathBuf, u64> = HashMap::new();
    let mut files: Vec<(u64, PathBuf)> = vec![];
    let mut total = 0u64;
    let mut seen = 0u64;
    let mut stack: Vec<(PathBuf, Option<PathBuf>, Option<PathBuf>)> = vec![(root.to_path_buf(), None, None)];
    while let Some((dir, l1, l2)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > max_entries {
                break;
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            let p = e.path();
            if ft.is_dir() {
                let (a, b) = match (&l1, &l2) {
                    (None, _) => (Some(p.clone()), None),
                    (Some(a), None) => (Some(a.clone()), Some(p.clone())),
                    (Some(a), Some(b)) => (Some(a.clone()), Some(b.clone())),
                };
                stack.push((p, a, b));
            } else if let Ok(m) = e.metadata() {
                let s = m.len();
                total += s;
                if let Some(a) = &l1 {
                    *sizes.entry(a.clone()).or_insert(0) += s;
                }
                if let Some(b) = &l2 {
                    *sizes.entry(b.clone()).or_insert(0) += s;
                }
                if files.len() < 25 || s > files.last().map(|f| f.0).unwrap_or(0) {
                    files.push((s, p));
                    files.sort_by(|a, b| b.0.cmp(&a.0));
                    files.truncate(25);
                }
            }
        }
    }
    let mut dirs: Vec<(String, u64)> = sizes.into_iter().map(|(p, s)| (p.to_string_lossy().into_owned(), s)).collect();
    dirs.sort_by(|a, b| b.1.cmp(&a.1));
    dirs.truncate(25);
    DiskReport { total, dirs, files: files.into_iter().map(|(s, p)| (p.to_string_lossy().into_owned(), s)).collect() }
}

fn fnv(h: &mut u64, b: &[u8]) {
    for x in b {
        *h ^= *x as u64;
        *h = h.wrapping_mul(0x100_0000_01b3);
    }
}

/// Hash of the first `limit` bytes (whole file when None).
fn hash(p: &Path, limit: Option<u64>) -> Option<u64> {
    let f = std::fs::File::open(p).ok()?;
    let mut r = std::io::BufReader::with_capacity(1 << 16, f);
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut buf = vec![0u8; 1 << 16];
    let mut left = limit.unwrap_or(u64::MAX);
    while left > 0 {
        let want = (buf.len() as u64).min(left) as usize;
        let n = r.read(&mut buf[..want]).ok()?;
        if n == 0 {
            break;
        }
        fnv(&mut h, &buf[..n]);
        left -= n as u64;
    }
    Some(h)
}

/// Duplicate files of at least `min_size` bytes under `root`: same size, same first 64 KB, then same content. The copy with
/// the shortest path comes first (the one kept).
pub fn duplicates(root: &Path, min_size: u64, max_entries: u64) -> Vec<DupGroup> {
    let mut by_size: HashMap<u64, Vec<PathBuf>> = HashMap::new();
    let mut seen = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            seen += 1;
            if seen > max_entries {
                break;
            }
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                stack.push(e.path());
            } else if let Ok(m) = e.metadata() {
                if m.len() >= min_size {
                    by_size.entry(m.len()).or_default().push(e.path());
                }
            }
        }
    }
    let mut groups = vec![];
    for (size, paths) in by_size.into_iter().filter(|(_, v)| v.len() > 1) {
        let mut by_head: HashMap<u64, Vec<PathBuf>> = HashMap::new();
        for p in paths {
            if let Some(h) = hash(&p, Some(64 * 1024)) {
                by_head.entry(h).or_default().push(p);
            }
        }
        for (_, ps) in by_head.into_iter().filter(|(_, v)| v.len() > 1) {
            let mut by_full: HashMap<u64, Vec<PathBuf>> = HashMap::new();
            for p in ps {
                let h = if size <= 64 * 1024 { hash(&p, Some(64 * 1024)) } else { hash(&p, None) };
                if let Some(h) = h {
                    by_full.entry(h).or_default().push(p);
                }
            }
            for (_, mut same) in by_full.into_iter().filter(|(_, v)| v.len() > 1) {
                same.sort_by_key(|p| (p.as_os_str().len(), p.clone()));
                groups.push(DupGroup { size, files: same.iter().map(|p| p.to_string_lossy().into_owned()).collect() });
            }
        }
    }
    groups.sort_by(|a, b| (b.size * (b.files.len() as u64 - 1)).cmp(&(a.size * (a.files.len() as u64 - 1))));
    groups.truncate(50);
    groups
}

/// Sends files to the Recycle Bin (undoable from there).
pub fn recycle(paths: &[String]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    // double-NUL-terminated list
    let mut from: Vec<u16> = vec![];
    for p in paths {
        from.extend(p.encode_utf16());
        from.push(0);
    }
    from.push(0);
    let mut op = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: windows::core::PCWSTR(from.as_ptr()),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI).0 as u16,
        ..Default::default()
    };
    let r = unsafe { SHFileOperationW(&mut op) };
    if r == 0 && !op.fAnyOperationsAborted.as_bool() {
        Ok(())
    } else {
        Err(format!("some files could not be moved to the Recycle Bin (code {r})"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_duplicates_and_sizes() {
        let d = std::env::temp_dir().join(format!("dangeros-disk-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("a/deep")).unwrap();
        std::fs::create_dir_all(d.join("b")).unwrap();
        let big = vec![7u8; 200_000];
        std::fs::write(d.join("a/deep/x.bin"), &big).unwrap();
        std::fs::write(d.join("b/x.bin"), &big).unwrap();
        let mut other = big.clone();
        other[150_000] = 1;
        std::fs::write(d.join("b/y.bin"), &other).unwrap();
        let g = duplicates(&d, 1000, 1_000_000);
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].files.len(), 2);
        assert!(g[0].files[0].ends_with("x.bin") && g[0].files[0].contains("b"));
        let r = analyze(&d, 1_000_000);
        assert_eq!(r.total, 600_000);
        assert_eq!(r.dirs[0].1, 400_000);
        let _ = std::fs::remove_dir_all(&d);
    }
}
