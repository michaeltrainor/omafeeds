use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use png::{ColorType, Decoder, Transformations};

use sha2::{Digest, Sha256};

const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;

pub fn cache_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("omafeeds")
        .join("images")
}

pub fn cached_path_for(url: &str) -> Option<PathBuf> {
    let dir = cache_dir();
    let hash = url_hash(url);
    for ext in ["jpg", "png", "webp", "gif", "ico", "svg", "img"] {
        let candidate = dir.join(format!("{hash}.{ext}"));
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

fn image_http_client() -> Option<reqwest::blocking::Client> {
    static CLIENT: OnceLock<Option<reqwest::blocking::Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(10))
                .connect_timeout(Duration::from_secs(5))
                .redirect(crate::feeds::safe_redirect_policy(5))
                .user_agent("Omafeeds/0.1 (+https://omarchy.org)")
                .build()
                .ok()
        })
        .clone()
}

fn looks_like_image_bytes(bytes: &[u8], ext: &str) -> bool {
    if bytes.len() < 4 {
        return false;
    }
    // PNG, JPEG, GIF, WebP, ICO, BMP, AVIF/HEIF
    let is_raster = bytes.starts_with(b"\x89PNG")
        || bytes.starts_with(&[0xFF, 0xD8, 0xFF])
        || bytes.starts_with(b"GIF8")
        || (bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP")
        || bytes.starts_with(&[0x00, 0x00, 0x01, 0x00])
        || bytes.starts_with(b"BM")
        || (bytes.len() >= 12 && &bytes[4..8] == b"ftyp");
    if is_raster {
        return true;
    }
    if ext == "svg" {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_ascii_lowercase();
        return head.contains("<svg");
    }
    false
}

/// Prunes the oldest cached images if `~/.cache/omafeeds/images` exceeds `max_bytes`.
pub fn prune_image_cache_if_needed(max_bytes: u64) -> usize {
    let dir = cache_dir();
    let Ok(entries) = fs::read_dir(&dir) else {
        return 0;
    };
    let mut files: Vec<(PathBuf, u64, std::time::SystemTime)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let size = meta.len();
        let modified = meta
            .modified()
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        total = total.saturating_add(size);
        files.push((path, size, modified));
    }
    if total <= max_bytes {
        return 0;
    }
    // Evict oldest files first until cache is back under 80% of budget.
    let target = (max_bytes * 4) / 5;
    files.sort_by_key(|(_, _, mtime)| *mtime);
    let mut removed = 0usize;
    for (path, size, _) in files {
        if total <= target {
            break;
        }
        if fs::remove_file(&path).is_ok() {
            total = total.saturating_sub(size);
            removed += 1;
        }
    }
    removed
}

pub fn fetch_image_cached(url: &str) -> Option<PathBuf> {
    use std::io::Read as _;

    let parsed = url::Url::parse(url.trim()).ok()?;
    if !crate::feeds::is_safe_public_url(&parsed) {
        return None;
    }
    if let Some(existing) = cached_path_for(url) {
        return Some(existing);
    }

    let dir = cache_dir();
    fs::create_dir_all(&dir).ok()?;

    let client = image_http_client()?;
    let mut resp = client.get(url).send().ok()?;
    if !resp.status().is_success() {
        return None;
    }

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();

    let path_ext = url
        .split(['?', '#'])
        .next()
        .unwrap_or(url)
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let ext = if content_type.contains("png") {
        "png"
    } else if content_type.contains("webp") {
        "webp"
    } else if content_type.contains("gif") {
        "gif"
    } else if content_type.contains("jpeg") || content_type.contains("jpg") {
        "jpg"
    } else if content_type.contains("svg") {
        "svg"
    } else if content_type.contains("icon") {
        "ico"
    } else if content_type.starts_with("image/") {
        "img"
    } else if content_type.is_empty()
        || content_type.contains("octet-stream")
        || content_type.contains("text/plain")
    {
        match path_ext.as_str() {
            "png" => "png",
            "webp" => "webp",
            "gif" => "gif",
            "jpg" | "jpeg" => "jpg",
            "svg" | "svgz" => "svg",
            "ico" => "ico",
            _ => return None,
        }
    } else {
        return None;
    };

    if let Some(len) = resp.content_length()
        && len as usize > MAX_IMAGE_BYTES
    {
        return None;
    }

    let mut bytes = Vec::new();
    (&mut resp)
        .take(MAX_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES || !looks_like_image_bytes(&bytes, ext) {
        return None;
    }

    let hash = url_hash(url);
    let final_path = dir.join(format!("{hash}.{ext}"));
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = dir.join(format!(".{hash}.{}.{nonce}.tmp", std::process::id()));
    fs::write(&tmp_path, &bytes).ok()?;
    fs::rename(&tmp_path, &final_path).ok()?;
    Some(final_path)
}

/// Whether the opaque pixels of a transparent logo are dark, light, or mixed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogoInk {
    Dark,
    Light,
    Mixed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransparentLogo {
    pub ink: LogoInk,
    pub width: u32,
    pub height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderLogo {
    pub path: PathBuf,
    pub ink: LogoInk,
    pub width: u32,
    pub height: u32,
}

/// A PNG the reading header can place on the page. Opaque images, including RGBA with no
/// transparent pixels, are rejected so a solid plate does not clash with the theme.
pub fn inspect_transparent_png(bytes: &[u8]) -> Option<TransparentLogo> {
    let mut decoder = Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(Transformations::normalize_to_color8() | Transformations::ALPHA);
    let mut reader = decoder.read_info().ok()?;
    let (width, height) = reader.info().size();
    if width < 16 || height < 16 || width > 1024 || height > 1024 {
        return None;
    }
    let buffer_size = reader.output_buffer_size()?;
    if buffer_size > 4 * 1024 * 1024 {
        return None;
    }
    let mut buffer = vec![0; buffer_size];
    let frame = reader.next_frame(&mut buffer).ok()?;
    let pixels = &buffer[..frame.buffer_size()];
    let samples = match frame.color_type {
        ColorType::Rgba => 4,
        ColorType::GrayscaleAlpha => 2,
        ColorType::Rgb | ColorType::Grayscale | ColorType::Indexed => return None,
    };
    if pixels.len() < samples || pixels.len() % samples != 0 {
        return None;
    }

    let mut transparent = 0u32;
    let mut opaque = 0u32;
    let mut luma_sum = 0f32;
    for pixel in pixels.chunks(samples) {
        let (red, green, blue, alpha) = if samples == 4 {
            (pixel[0], pixel[1], pixel[2], pixel[3])
        } else {
            (pixel[0], pixel[0], pixel[0], pixel[1])
        };
        if alpha < 16 {
            transparent += 1;
        } else {
            opaque += 1;
            luma_sum += (0.2126 * f32::from(red) + 0.7152 * f32::from(green) + 0.0722 * f32::from(blue))
                / 255.0;
        }
    }
    let total = transparent + opaque;
    if total == 0 || opaque < 8 {
        return None;
    }
    let ratio = transparent as f32 / total as f32;
    let width_px = width as usize;
    let height_px = height as usize;
    let corner_transparent = |x: usize, y: usize| {
        let index = (y * width_px + x) * samples;
        pixels.get(index + samples - 1).is_some_and(|alpha| *alpha < 16)
    };
    let clear_corners = u8::from(corner_transparent(0, 0))
        + u8::from(corner_transparent(width_px - 1, 0))
        + u8::from(corner_transparent(0, height_px - 1))
        + u8::from(corner_transparent(width_px - 1, height_px - 1));
    if ratio < 0.08 && clear_corners < 3 {
        return None;
    }
    let mean = luma_sum / opaque as f32;
    let ink = if mean < 0.32 {
        LogoInk::Dark
    } else if mean > 0.75 {
        LogoInk::Light
    } else {
        LogoInk::Mixed
    };
    Some(TransparentLogo {
        ink,
        width,
        height,
    })
}

fn cover_accent_cache() -> &'static Mutex<HashMap<PathBuf, Option<u32>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<u32>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Non-blocking cache lookup for UI `render()` paths. Never performs disk I/O or image decoding.
pub fn peek_cached_cover_accent_hex(path: &Path) -> Option<u32> {
    cover_accent_cache()
        .try_lock()
        .ok()
        .and_then(|guard| guard.get(path).copied().flatten())
}

/// Warms the in-memory cover-accent cache on a background thread.
pub fn warm_cover_accent_hex(path: &Path) -> Option<u32> {
    cached_cover_accent_hex(path)
}

/// Samples a vibrant, balanced dominant accent RGB hex (`0xRRGGBB`) from a cached cover image.
/// Results are cached in memory per file path (bounded at 512 entries).
pub fn cached_cover_accent_hex(path: &Path) -> Option<u32> {
    let cache = cover_accent_cache();
    if let Ok(guard) = cache.lock()
        && let Some(cached) = guard.get(path)
    {
        return *cached;
    }
    let sampled = sample_cover_accent_hex_from_file(path);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 512 {
            guard.clear();
        }
        guard.insert(path.to_path_buf(), sampled);
    }
    sampled
}

pub fn sample_cover_accent_hex_from_file(path: &Path) -> Option<u32> {
    let bytes = fs::read(path).ok()?;
    sample_cover_accent_hex(&bytes)
}

/// Extracts a dominant, non-muddy accent color from PNG/JPEG/WebP/GIF bytes using
/// saturation-weighted hue bucketing across a fast strided sample grid.
pub fn sample_cover_accent_hex(bytes: &[u8]) -> Option<u32> {
    let img = image::load_from_memory(bytes).ok()?.to_rgb8();
    let (w, h) = img.dimensions();
    if w < 4 || h < 4 {
        return None;
    }

    // 18 hue buckets (20 deg each): accumulate (weight, r_sum, g_sum, b_sum).
    let mut buckets = [(0.0f64, 0.0f64, 0.0f64, 0.0f64); 18];
    let step_x = (w / 32).max(1);
    let step_y = (h / 32).max(1);

    let mut fallback_w = 0.0f64;
    let mut fallback_r = 0.0f64;
    let mut fallback_g = 0.0f64;
    let mut fallback_b = 0.0f64;

    let mut y = 0;
    while y < h {
        let mut x = 0;
        while x < w {
            let px = img.get_pixel(x, y);
            let r = f64::from(px[0]) / 255.0;
            let g = f64::from(px[1]) / 255.0;
            let b = f64::from(px[2]) / 255.0;
            let max = r.max(g).max(b);
            let min = r.min(g).min(b);
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let delta = max - min;
            let sat = if max > 0.001 { delta / max } else { 0.0 };

            if luma > 0.10 && luma < 0.90 {
                fallback_w += 1.0;
                fallback_r += r;
                fallback_g += g;
                fallback_b += b;
            }

            if sat > 0.20 && luma > 0.14 && luma < 0.86 {
                let mut hue = if delta < 0.0001 {
                    0.0
                } else if (max - r).abs() < 0.0001 {
                    60.0 * (((g - b) / delta) % 6.0)
                } else if (max - g).abs() < 0.0001 {
                    60.0 * (((b - r) / delta) + 2.0)
                } else {
                    60.0 * (((r - g) / delta) + 4.0)
                };
                if hue < 0.0 {
                    hue += 360.0;
                }
                let idx = ((hue / 20.0).floor() as usize).min(17);
                // Favor mid-lightness saturated pixels over muddy shadows or blown-out highlights.
                let mid_luma = 1.0 - (luma - 0.5).abs() * 1.4;
                let weight = sat * sat * mid_luma.max(0.15);
                buckets[idx].0 += weight;
                buckets[idx].1 += r * weight;
                buckets[idx].2 += g * weight;
                buckets[idx].3 += b * weight;
            }
            x += step_x;
        }
        y += step_y;
    }

    let best = buckets
        .iter()
        .copied()
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .filter(|b| b.0 > 0.5);

    let (r, g, b) = if let Some((w_sum, r_sum, g_sum, b_sum)) = best {
        (r_sum / w_sum, g_sum / w_sum, b_sum / w_sum)
    } else if fallback_w > 0.0 {
        (
            fallback_r / fallback_w,
            fallback_g / fallback_w,
            fallback_b / fallback_w,
        )
    } else {
        return None;
    };

    let rb = (r.clamp(0.0, 1.0) * 255.0).round() as u32;
    let gb = (g.clamp(0.0, 1.0) * 255.0).round() as u32;
    let bb = (b.clamp(0.0, 1.0) * 255.0).round() as u32;
    Some((rb << 16) | (gb << 8) | bb)
}

fn url_hash(url: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(url.as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(24);
    for b in &digest[..12] {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

#[cfg(test)]
mod tests {
    use png::{BitDepth, ColorType, Encoder};

    use super::{LogoInk, inspect_transparent_png};

    fn encode(width: u32, height: u32, color: ColorType, pixels: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut encoder = Encoder::new(&mut out, width, height);
            encoder.set_color(color);
            encoder.set_depth(BitDepth::Eight);
            let mut writer = encoder.write_header().expect("png header");
            writer.write_image_data(pixels).expect("png data");
        }
        out
    }

    fn fill_rgba(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut pixels = Vec::with_capacity((width * height * 4) as usize);
        for _ in 0..width * height {
            pixels.extend_from_slice(&rgba);
        }
        pixels
    }

    fn paint(pixels: &mut [u8], width: u32, x: u32, y: u32, rgba: [u8; 4]) {
        let index = ((y * width + x) * 4) as usize;
        pixels[index..index + 4].copy_from_slice(&rgba);
    }

    #[test]
    fn transparent_png_reports_ink_and_opaque_png_is_rejected() {
        let width = 32;
        let height = 32;
        let mut dark = fill_rgba(width, height, [0, 0, 0, 0]);
        for y in 8..24 {
            for x in 8..24 {
                paint(&mut dark, width, x, y, [8, 8, 8, 255]);
            }
        }
        let logo = inspect_transparent_png(&encode(width, height, ColorType::Rgba, &dark))
            .expect("dark transparent logo");
        assert_eq!(logo.ink, LogoInk::Dark);
        assert_eq!((logo.width, logo.height), (32, 32));

        let mut light = fill_rgba(width, height, [0, 0, 0, 0]);
        for y in 8..24 {
            for x in 8..24 {
                paint(&mut light, width, x, y, [250, 250, 250, 255]);
            }
        }
        let logo = inspect_transparent_png(&encode(width, height, ColorType::Rgba, &light))
            .expect("light transparent logo");
        assert_eq!(logo.ink, LogoInk::Light);

        let opaque = fill_rgba(width, height, [20, 20, 20, 255]);
        assert!(inspect_transparent_png(&encode(width, height, ColorType::Rgba, &opaque)).is_none());

        let mut rgb = Vec::new();
        for _ in 0..width * height {
            rgb.extend_from_slice(&[20, 20, 20]);
        }
        assert!(inspect_transparent_png(&encode(width, height, ColorType::Rgb, &rgb)).is_none());

        // Two clear corners on an otherwise solid plate is not a header logo.
        let mut plate = fill_rgba(width, height, [10, 10, 10, 255]);
        paint(&mut plate, width, 0, 0, [10, 10, 10, 0]);
        paint(&mut plate, width, width - 1, 0, [10, 10, 10, 0]);
        assert!(inspect_transparent_png(&encode(width, height, ColorType::Rgba, &plate)).is_none());
    }
}
