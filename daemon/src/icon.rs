//! Tray icon drawn at runtime (no resource compiler needed): minimalist obsidian squircle with
//! a glowing geometric glass-prism "H" monogram.

use windows::Win32::Graphics::Gdi::{
    CreateBitmap, CreateDIBSection, DeleteObject, GetDC, ReleaseDC, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HBITMAP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, GetSystemMetrics, LoadIconW, HICON, ICONINFO, IDI_APPLICATION, SM_CXSMICON,
};

fn sdf_rrect(px: f32, py: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = px.abs() - (hx - r);
    let qy = py.abs() - (hy - r);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - r
}

pub fn make(enabled: bool) -> HICON {
    unsafe {
        let size = GetSystemMetrics(SM_CXSMICON).clamp(16, 64);
        let bi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size,
                biHeight: -size,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = GetDC(None);
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let color: HBITMAP = match CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
            Ok(b) => b,
            Err(_) => {
                ReleaseDC(None, dc);
                return LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
            }
        };
        ReleaseDC(None, dc);
        if bits.is_null() {
            let _ = DeleteObject(color);
            return LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        }
        let px = std::slice::from_raw_parts_mut(bits as *mut u32, (size * size) as usize);
        let s = size as f32;
        let c = (s - 1.0) * 0.5;
        let half = s * 0.46;
        let rad = s * 0.25;
        for y in 0..size {
            for x in 0..size {
                let fx = x as f32 - c;
                let fy = y as f32 - c;
                let d = sdf_rrect(fx, fy, half, half, rad);
                let cover = (0.5 - d).clamp(0.0, 1.0);
                if cover <= 0.001 {
                    px[(y * size + x) as usize] = 0;
                    continue;
                }
                let t = (y as f32) / s;
                // Dark obsidian glass base
                let (mut rr, mut gg, mut bb) = if enabled {
                    (28.0 + 18.0 * (1.0 - t), 34.0 + 24.0 * (1.0 - t), 56.0 + 36.0 * (1.0 - t))
                } else {
                    (42.0, 44.0, 50.0)
                };
                // Subtle top specular sheen
                if fy < 0.0 {
                    let sh = ((-fy / half) * 0.16).clamp(0.0, 0.16);
                    rr += 255.0 * sh;
                    gg += 255.0 * sh;
                    bb += 255.0 * sh;
                }
                // Crisp glass rim
                let rim = (1.0 - (d + 0.9).abs()).clamp(0.0, 1.0) * 0.35;
                rr += 255.0 * rim;
                gg += 255.0 * rim;
                bb += 255.0 * rim;

                // Geometric "H" monogram
                let nx = fx / s;
                let ny = fy / s;
                let in_left = (nx + 0.175).abs() < 0.085 && ny.abs() < 0.26;
                let in_right = (nx - 0.175).abs() < 0.085 && ny.abs() < 0.26;
                let in_bar = nx.abs() < 0.22 && ny.abs() < 0.075;
                if in_bar {
                    if enabled {
                        rr = 110.0;
                        gg = 178.0;
                        bb = 255.0;
                    } else {
                        rr = 155.0;
                        gg = 160.0;
                        bb = 170.0;
                    }
                } else if in_left || in_right {
                    rr = 242.0;
                    gg = 246.0;
                    bb = 255.0;
                }

                let a = cover * 0.98;
                let pa = (a * 255.0).min(255.0) as u32;
                let pr = (rr.min(255.0) * a) as u32;
                let pg = (gg.min(255.0) * a) as u32;
                let pb = (bb.min(255.0) * a) as u32;
                px[(y * size + x) as usize] = (pa << 24) | (pr.min(255) << 16) | (pg.min(255) << 8) | pb.min(255);
            }
        }
        let mask = CreateBitmap(size, size, 1, 1, None);
        let info = ICONINFO { fIcon: true.into(), xHotspot: 0, yHotspot: 0, hbmMask: mask, hbmColor: color };
        let icon = CreateIconIndirect(&info).unwrap_or_default();
        let _ = DeleteObject(color);
        let _ = DeleteObject(mask);
        if icon.is_invalid() {
            return LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        }
        icon
    }
}
