#[derive(Clone, Copy, PartialEq, Eq)]
enum Backdrop {
    Solid,
    Acrylic,
    Mica,
}

#[cfg(windows)]
fn window_backdrop(cc: &eframe::CreationContext<'_>) -> Backdrop {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::{Graphics::Dwm::DwmExtendFrameIntoClientArea, UI::Controls::MARGINS};

    let Ok(handle) = cc.window_handle() else {
        return Backdrop::Solid;
    };
    let RawWindowHandle::Win32(win) = handle.as_raw() else {
        return Backdrop::Solid;
    };
    // Request the material behind the whole client area, not just the native title bar.
    let margins = MARGINS {
        cxLeftWidth: -1,
        cxRightWidth: -1,
        cyTopHeight: -1,
        cyBottomHeight: -1,
    };
    // SAFETY: the borrowed HWND is live on the window thread for this synchronous call.
    if unsafe { DwmExtendFrameIntoClientArea(win.hwnd.get() as _, &margins) } < 0 {
        return Backdrop::Solid;
    }
    if window_vibrancy::apply_acrylic(cc, Some((28, 32, 38, 16))).is_ok() {
        Backdrop::Acrylic
    } else if window_vibrancy::apply_mica(cc, Some(true)).is_ok() {
        Backdrop::Mica
    } else {
        Backdrop::Solid
    }
}

fn box_blur_rgba(buf: &mut [u8], w: usize, h: usize, radius: usize) {
    let mut tmp = vec![0u8; buf.len()];
    let r = radius as isize;
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 3];
            let mut count = 0u32;
            for dx in -r..=r {
                let sx = (x as isize + dx).clamp(0, w as isize - 1) as usize;
                let i = (y * w + sx) * 4;
                sum[0] += buf[i] as u32;
                sum[1] += buf[i + 1] as u32;
                sum[2] += buf[i + 2] as u32;
                count += 1;
            }
            let o = (y * w + x) * 4;
            tmp[o] = (sum[0] / count) as u8;
            tmp[o + 1] = (sum[1] / count) as u8;
            tmp[o + 2] = (sum[2] / count) as u8;
            tmp[o + 3] = 255;
        }
    }
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0u32; 3];
            let mut count = 0u32;
            for dy in -r..=r {
                let sy = (y as isize + dy).clamp(0, h as isize - 1) as usize;
                let i = (sy * w + x) * 4;
                sum[0] += tmp[i] as u32;
                sum[1] += tmp[i + 1] as u32;
                sum[2] += tmp[i + 2] as u32;
                count += 1;
            }
            let o = (y * w + x) * 4;
            buf[o] = (sum[0] / count) as u8;
            buf[o + 1] = (sum[1] / count) as u8;
            buf[o + 2] = (sum[2] / count) as u8;
            buf[o + 3] = 255;
        }
    }
}

fn fallback_ambient_gradient(w: usize, h: usize, light: bool) -> eframe::egui::ColorImage {
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let fy = y as f32 / (h.saturating_sub(1).max(1)) as f32;
        for x in 0..w {
            let fx = x as f32 / (w.saturating_sub(1).max(1)) as f32;
            // Soft diagonal warm-olive / slate-teal / ember ambient glow.
            let d1 = ((fx - 0.14).powi(2) + (fy - 0.18).powi(2)).sqrt();
            let d2 = ((fx - 0.84).powi(2) + (fy - 0.25).powi(2)).sqrt();
            let d3 = ((fx - 0.22).powi(2) + (fy - 0.85).powi(2)).sqrt();
            let g1 = (1. - d1 * 1.4).clamp(0., 1.).powi(2);
            let g2 = (1. - d2 * 1.35).clamp(0., 1.).powi(2);
            let g3 = (1. - d3 * 1.35).clamp(0., 1.).powi(2);
            let (r, g, b) = if light {
                (
                    196. + g1 * 28. + g2 * 14. + g3 * 18.,
                    206. + g1 * 26. + g2 * 22. + g3 * 12.,
                    212. + g1 * 12. + g2 * 26. + g3 * 18.,
                )
            } else {
                (
                    32. + g1 * 56. + g2 * 14. + g3 * 42.,
                    42. + g1 * 64. + g2 * 44. + g3 * 36.,
                    38. + g1 * 18. + g2 * 48. + g3 * 22.,
                )
            };
            let i = (y * w + x) * 4;
            rgba[i] = r.clamp(0., 255.) as u8;
            rgba[i + 1] = g.clamp(0., 255.) as u8;
            rgba[i + 2] = b.clamp(0., 255.) as u8;
            rgba[i + 3] = 255;
        }
    }
    eframe::egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba)
}

fn find_windows_wallpaper_bytes() -> Option<Vec<u8>> {
    let appdata = std::env::var_os("APPDATA")?;
    let themes = std::path::PathBuf::from(appdata)
        .join("Microsoft")
        .join("Windows")
        .join("Themes");
    let mut candidates = vec![themes.join("TranscodedWallpaper")];
    if let Ok(entries) = std::fs::read_dir(themes.join("CachedFiles")) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                candidates.push(p);
            }
        }
    }
    for path in candidates {
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.is_file() && meta.len() > 0 && meta.len() <= 25 * 1024 * 1024 {
            if let Ok(bytes) = std::fs::read(&path) {
                return Some(bytes);
            }
        }
    }
    None
}

pub fn load_wallpaper_gradient(light: bool) -> eframe::egui::ColorImage {
    const W: usize = 96;
    const H: usize = 54;
    if let Some(bytes) = find_windows_wallpaper_bytes() {
        let decoded = (|| -> anyhow::Result<Vec<u8>> {
            let mut reader =
                image::ImageReader::new(std::io::Cursor::new(&bytes)).with_guessed_format()?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(8192);
            limits.max_image_height = Some(8192);
            limits.max_alloc = Some(128 * 1024 * 1024);
            reader.limits(limits);
            let im = reader.decode()?;
            let small = im
                .resize_exact(W as u32, H as u32, image::imageops::FilterType::Triangle)
                .to_rgba8();
            let mut rgba = small.into_raw();
            for _ in 0..3 {
                box_blur_rgba(&mut rgba, W, H, 5);
            }
            Ok(rgba)
        })();
        if let Ok(rgba) = decoded {
            return eframe::egui::ColorImage::from_rgba_unmultiplied([W, H], &rgba);
        }
    }
    fallback_ambient_gradient(W, H, light)
}
