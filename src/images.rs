use std::fs;
use std::path::PathBuf;
use std::time::Duration;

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
    for ext in ["jpg", "png", "webp", "gif", "img"] {
        let candidate = dir.join(format!("{hash}.{ext}"));
        if candidate.exists() {
            return Some(candidate);
        }
    }
    None
}

pub fn fetch_image_cached(url: &str) -> Option<PathBuf> {
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return None;
    }
    if let Some(existing) = cached_path_for(url) {
        return Some(existing);
    }

    let dir = cache_dir();
    fs::create_dir_all(&dir).ok()?;

    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("Omafeeds/0.1 (+https://omarchy.org)")
        .build()
        .ok()?;

    let resp = client.get(url).send().ok()?;
    if !resp.status().is_success() {
        return None;
    }

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();

    let ext = if content_type.contains("png") {
        "png"
    } else if content_type.contains("webp") {
        "webp"
    } else if content_type.contains("gif") {
        "gif"
    } else if content_type.contains("jpeg") || content_type.contains("jpg") {
        "jpg"
    } else if content_type.starts_with("image/") {
        "img"
    } else {
        return None;
    };

    let bytes = resp.bytes().ok()?;
    if bytes.is_empty() || bytes.len() > MAX_IMAGE_BYTES {
        return None;
    }

    let hash = url_hash(url);
    let final_path = dir.join(format!("{hash}.{ext}"));
    let tmp_path = dir.join(format!("{hash}.{ext}.tmp"));
    fs::write(&tmp_path, &bytes).ok()?;
    fs::rename(&tmp_path, &final_path).ok()?;
    Some(final_path)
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
