use std::collections::VecDeque;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use gpui::RenderImage;
use image::{Frame, RgbaImage};
use scraper::{ElementRef, Html, Selector};
use smallvec::smallvec;
use url::Url;

use crate::config::PipCorner;
use crate::models::{ContentBlock, VideoProvider};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedVideo {
    pub url: String,
    pub thumbnail_url: Option<String>,
    pub title: Option<String>,
    pub provider: VideoProvider,
}

impl DetectedVideo {
    pub fn into_block(self) -> ContentBlock {
        ContentBlock::Video {
            url: self.url,
            thumbnail_url: self.thumbnail_url,
            title: self.title,
            provider: self.provider,
        }
    }
}

/// Detects YouTube, Vimeo, PeerTube, or direct video URLs and normalizes them
/// to a canonical watch/playback URL with an optional synthesized thumbnail.
pub fn detect_video_url(
    raw_url: &str,
    title: Option<String>,
    explicit_thumb: Option<String>,
) -> Option<DetectedVideo> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host = parsed.host_str()?.to_ascii_lowercase();
    let title = clean_opt(title);
    let explicit_thumb = clean_opt(explicit_thumb).filter(|u| is_http_url(u));

    if let Some(id) = extract_youtube_video_id(&parsed, &host) {
        let thumbnail_url =
            explicit_thumb.or_else(|| Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg")));
        return Some(DetectedVideo {
            url: format!("https://www.youtube.com/watch?v={id}"),
            thumbnail_url,
            title,
            provider: VideoProvider::YouTube,
        });
    }

    if let Some(id) = extract_vimeo_video_id(&parsed, &host) {
        return Some(DetectedVideo {
            url: format!("https://vimeo.com/{id}"),
            thumbnail_url: explicit_thumb,
            title,
            provider: VideoProvider::Vimeo,
        });
    }

    if let Some(canonical) = extract_peertube_watch_url(&parsed, &host) {
        return Some(DetectedVideo {
            url: canonical,
            thumbnail_url: explicit_thumb,
            title,
            provider: VideoProvider::PeerTube,
        });
    }

    if is_direct_video_url(&parsed) {
        return Some(DetectedVideo {
            url: parsed.to_string(),
            thumbnail_url: explicit_thumb,
            title,
            provider: VideoProvider::Direct,
        });
    }

    None
}

/// Returns the default high-quality YouTube thumbnail URL if `raw_url` is a YouTube video.
pub fn youtube_thumbnail_for_url(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let id = extract_youtube_video_id(&parsed, &host)?;
    Some(format!("https://i.ytimg.com/vi/{id}/hqdefault.jpg"))
}

fn extract_youtube_video_id(parsed: &Url, host: &str) -> Option<String> {
    let is_youtu_be = host == "youtu.be" || host == "www.youtu.be";
    let is_youtube = matches!(
        host,
        "youtube.com"
            | "www.youtube.com"
            | "m.youtube.com"
            | "music.youtube.com"
            | "youtube-nocookie.com"
            | "www.youtube-nocookie.com"
    );

    if is_youtu_be {
        let seg = parsed.path_segments()?.next()?;
        return is_valid_youtube_video_id(seg).then(|| seg.to_string());
    }

    if !is_youtube {
        return None;
    }

    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();

    if segments.first().copied() == Some("watch") {
        for (k, v) in parsed.query_pairs() {
            if k == "v" && is_valid_youtube_video_id(&v) {
                return Some(v.into_owned());
            }
        }
        return None;
    }

    if segments.len() >= 2 && matches!(segments[0], "embed" | "v" | "shorts" | "live") {
        let id = segments[1];
        if is_valid_youtube_video_id(id) {
            return Some(id.to_string());
        }
    }

    None
}

fn is_valid_youtube_video_id(id: &str) -> bool {
    (8..=16).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn extract_vimeo_video_id(parsed: &Url, host: &str) -> Option<String> {
    if !matches!(host, "vimeo.com" | "www.vimeo.com" | "player.vimeo.com") {
        return None;
    }
    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();

    if segments.is_empty() {
        return None;
    }

    if host == "player.vimeo.com" {
        if segments.len() >= 2 && segments[0] == "video" && is_vimeo_id(segments[1]) {
            return Some(segments[1].to_string());
        }
        return None;
    }

    // vimeo.com/{id}
    if segments.len() == 1 && is_vimeo_id(segments[0]) {
        return Some(segments[0].to_string());
    }
    // vimeo.com/video/{id}
    if segments.len() >= 2 && segments[0] == "video" && is_vimeo_id(segments[1]) {
        return Some(segments[1].to_string());
    }
    // vimeo.com/channels/{name}/{id}
    if segments.len() >= 3 && segments[0] == "channels" && is_vimeo_id(segments[2]) {
        return Some(segments[2].to_string());
    }
    // vimeo.com/groups/{name}/videos/{id}
    if segments.len() >= 4
        && segments[0] == "groups"
        && segments[2] == "videos"
        && is_vimeo_id(segments[3])
    {
        return Some(segments[3].to_string());
    }
    // vimeo.com/album/{id}/video/{video_id}
    if segments.len() >= 4
        && segments[0] == "album"
        && segments[2] == "video"
        && is_vimeo_id(segments[3])
    {
        return Some(segments[3].to_string());
    }

    None
}

fn is_vimeo_id(s: &str) -> bool {
    (5..=14).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn extract_peertube_watch_url(parsed: &Url, host: &str) -> Option<String> {
    // Avoid misclassifying YouTube/Vimeo paths as PeerTube.
    if host.contains("youtube.com") || host.contains("youtu.be") || host.contains("vimeo.com") {
        return None;
    }
    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();

    let origin = match parsed.port() {
        Some(port) => format!("{}://{}:{}", parsed.scheme(), host, port),
        None => format!("{}://{}", parsed.scheme(), host),
    };

    if segments.len() >= 3
        && segments[0] == "videos"
        && matches!(segments[1], "embed" | "watch")
        && is_peertube_id(segments[2])
    {
        return Some(format!("{origin}/videos/watch/{}", segments[2]));
    }

    if segments.len() == 2 && segments[0] == "w" && is_peertube_id(segments[1]) {
        return Some(format!("{origin}/w/{}", segments[1]));
    }

    None
}

fn is_peertube_id(s: &str) -> bool {
    (16..=40).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_direct_video_url(parsed: &Url) -> bool {
    let path = parsed.path().to_ascii_lowercase();
    [".mp4", ".webm", ".mkv", ".mov", ".m4v", ".ogv", ".m3u8"]
        .iter()
        .any(|ext| path.ends_with(ext))
}

// --- YouTube Channel & Playlist RSS Autodiscovery ---

/// Converts direct YouTube channel or playlist URLs into their official Atom feed URL.
pub fn youtube_feed_url_from_url(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if !matches!(host.as_str(), "youtube.com" | "www.youtube.com" | "m.youtube.com") {
        return None;
    }

    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();

    if segments.len() >= 2
        && segments[0] == "channel"
        && is_valid_youtube_channel_id(segments[1])
    {
        return Some(format!(
            "https://www.youtube.com/feeds/videos.xml?channel_id={}",
            segments[1]
        ));
    }

    if segments.first().copied() == Some("playlist") {
        for (k, v) in parsed.query_pairs() {
            if k == "list"
                && !v.is_empty()
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Some(format!(
                    "https://www.youtube.com/feeds/videos.xml?playlist_id={v}"
                ));
            }
        }
    }

    None
}

/// Extracts a YouTube channel RSS feed URL from fetched YouTube page HTML
/// (handles `/@handle`, `/c/...`, `/user/...`, and video watch pages).
pub fn extract_youtube_feed_url_from_html(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);

    if let Ok(sel) = Selector::parse("link[rel=\"canonical\"][href]") {
        for el in doc.select(&sel) {
            if let Some(href) = el.value().attr("href")
                && let Some(feed_url) = youtube_feed_url_from_url(href)
            {
                return Some(feed_url);
            }
        }
    }

    if let Ok(sel) =
        Selector::parse("meta[itemprop=\"channelId\"][content], meta[itemprop=\"identifier\"][content]")
    {
        for el in doc.select(&sel) {
            if let Some(id) = el.value().attr("content")
                && is_valid_youtube_channel_id(id)
            {
                return Some(format!(
                    "https://www.youtube.com/feeds/videos.xml?channel_id={id}"
                ));
            }
        }
    }

    for marker in [
        "\"channelId\":\"",
        "\"externalId\":\"",
        "\"browseId\":\"",
    ] {
        let mut rest = html;
        while let Some(pos) = rest.find(marker) {
            let after = &rest[pos + marker.len()..];
            if let Some(end) = after.find('"') {
                let candidate = &after[..end];
                if candidate.len() == 24 && is_valid_youtube_channel_id(candidate) {
                    return Some(format!(
                        "https://www.youtube.com/feeds/videos.xml?channel_id={candidate}"
                    ));
                }
            }
            rest = after;
        }
    }

    None
}

fn is_valid_youtube_channel_id(id: &str) -> bool {
    id.starts_with("UC")
        && (10..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

// --- RSS/Atom & HTML Element Extraction Helpers ---

/// Extracts a feed-level video from `<media:content>` or `<enclosure type="video/*">`
/// as a synthetic `<video>` tag to prepend to `content_html` (avoiding DB schema changes).
pub fn extract_entry_video_tag(
    entry: &feed_rs::model::Entry,
    existing_html: &str,
    article_url: &str,
) -> Option<String> {
    let article_canonical = detect_video_url(article_url, None, None).map(|v| v.url);

    let mut found_url: Option<String> = None;
    let mut found_thumb: Option<String> = None;
    let mut found_title: Option<String> = None;

    for media in &entry.media {
        let media_thumb = media
            .thumbnails
            .first()
            .map(|t| t.image.uri.clone())
            .filter(|u| is_http_url(u));
        let media_title = media.title.as_ref().map(|t| t.content.clone());

        for content in &media.content {
            let Some(url) = content.url.as_ref() else {
                continue;
            };
            let url_str = url.as_str();
            let is_video_mime = content
                .content_type
                .as_ref()
                .map(|ct| ct.ty().as_str() == "video")
                .unwrap_or(false);
            let is_detected = detect_video_url(url_str, None, None).is_some();

            if is_video_mime || is_detected {
                found_url = Some(url_str.to_string());
                found_thumb = media_thumb.clone();
                found_title = media_title.clone();
                break;
            }
        }
        if found_url.is_some() {
            break;
        }
    }

    if found_url.is_none() {
        for link in &entry.links {
            if link.rel.as_deref() == Some("enclosure")
                && link
                    .media_type
                    .as_deref()
                    .map(|m| m.to_ascii_lowercase().starts_with("video/"))
                    .unwrap_or(false)
                && is_http_url(&link.href)
            {
                found_url = Some(link.href.clone());
                found_title = link.title.clone();
                break;
            }
        }
    }

    let raw_video_url = found_url?;
    let canonical = detect_video_url(&raw_video_url, None, None)
        .map(|v| v.url)
        .unwrap_or_else(|| raw_video_url.clone());

    // Skip if already covered by the article URL or already embedded in HTML.
    if article_canonical.as_deref() == Some(canonical.as_str())
        || existing_html.contains(&raw_video_url)
        || existing_html.contains(&canonical)
    {
        return None;
    }

    let mut tag = format!(r#"<video src="{}""#, escape_html_attr(&raw_video_url));
    if let Some(poster) = found_thumb {
        tag.push_str(&format!(r#" poster="{}""#, escape_html_attr(&poster)));
    }
    if let Some(title) = clean_opt(found_title) {
        tag.push_str(&format!(r#" title="{}""#, escape_html_attr(&title)));
    }
    tag.push_str("></video>");
    Some(tag)
}

pub fn extract_iframe_video(el: ElementRef<'_>, base: Option<&Url>) -> Option<ContentBlock> {
    let raw_src = el
        .value()
        .attr("src")
        .or_else(|| el.value().attr("data-src"))
        .or_else(|| el.value().attr("data-lazy-src"))?;
    let resolved = resolve_url(raw_src, base)?;
    let title = el.value().attr("title").map(str::to_string);
    let detected = detect_video_url(&resolved, title, None)?;
    Some(detected.into_block())
}

pub fn extract_html5_video(el: ElementRef<'_>, base: Option<&Url>) -> Option<ContentBlock> {
    let mut raw_src = el
        .value()
        .attr("src")
        .or_else(|| el.value().attr("data-src"))
        .map(str::to_string);

    if raw_src.is_none()
        && let Ok(src_sel) = Selector::parse("source[src]")
    {
        for source in el.select(&src_sel) {
            let ty = source.value().attr("type").unwrap_or("").to_ascii_lowercase();
            if (ty.is_empty() || ty.starts_with("video/") || ty.contains("mpegurl"))
                && let Some(s) = source.value().attr("src")
            {
                raw_src = Some(s.to_string());
                break;
            }
        }
    }

    let resolved = resolve_url(&raw_src?, base)?;
    if !is_http_url(&resolved) {
        return None;
    }
    let poster = el
        .value()
        .attr("poster")
        .and_then(|p| resolve_url(p, base))
        .filter(|u| is_http_url(u));
    let title = el
        .value()
        .attr("title")
        .or_else(|| el.value().attr("aria-label"))
        .map(str::to_string);

    if let Some(detected) = detect_video_url(&resolved, title.clone(), poster.clone()) {
        return Some(detected.into_block());
    }

    Some(ContentBlock::Video {
        url: resolved,
        thumbnail_url: poster,
        title: clean_opt(title),
        provider: VideoProvider::Direct,
    })
}

/// Extracts a video block from an `<a href="...">` pointing to YouTube, Vimeo, or PeerTube.
/// Returns `(video_block, wrapped_img_src)` so callers can suppress a duplicate image block.
pub fn extract_link_video(
    el: ElementRef<'_>,
    base: Option<&Url>,
) -> Option<(ContentBlock, Option<String>)> {
    let href = el.value().attr("href")?;
    let resolved = resolve_url(href, base)?;

    let mut wrapped_img_url = None;
    let mut wrapped_img_alt = None;
    if let Ok(img_sel) = Selector::parse("img[src]")
        && let Some(img_el) = el.select(&img_sel).next()
    {
        if let Some(src) = img_el.value().attr("src")
            && !src.starts_with("data:")
        {
            wrapped_img_url = resolve_url(src, base).filter(|u| is_http_url(u));
        }
        wrapped_img_alt = img_el.value().attr("alt").map(str::to_string);
    }

    let link_text: String = el
        .text()
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let title = if !link_text.is_empty() && !link_text.starts_with("http://") && !link_text.starts_with("https://") {
        Some(link_text)
    } else {
        el.value()
            .attr("title")
            .map(str::to_string)
            .or(wrapped_img_alt)
    };

    let detected = detect_video_url(&resolved, title, wrapped_img_url.clone())?;
    // Only promote hosted video links (YouTube/Vimeo/PeerTube) from <a> tags, or explicit video files.
    Some((detected.into_block(), wrapped_img_url))
}

pub fn append_unique_video(out: &mut Vec<ContentBlock>, block: ContentBlock) {
    let ContentBlock::Video { ref url, .. } = block else {
        return;
    };
    let already_present = out
        .iter()
        .any(|b| matches!(b, ContentBlock::Video { url: existing, .. } if existing == url));
    if !already_present {
        out.push(block);
    }
}

pub fn prepend_article_url_video_if_needed(
    blocks: &mut Vec<ContentBlock>,
    article_url: Option<&str>,
) {
    let Some(url) = article_url else {
        return;
    };
    let Some(detected) = detect_video_url(url, None, None) else {
        return;
    };
    let already_present = blocks
        .iter()
        .any(|b| matches!(b, ContentBlock::Video { url: existing, .. } if existing == &detected.url));
    if !already_present {
        blocks.insert(0, detected.into_block());
    }
}

fn resolve_url(raw: &str, base: Option<&Url>) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("//") {
        return Some(format!("https://{rest}"));
    }
    match base {
        Some(b) => b.join(trimmed).map(|u| u.to_string()).ok(),
        None => Some(trimmed.to_string()),
    }
}

fn is_http_url(u: &str) -> bool {
    u.starts_with("http://") || u.starts_with("https://")
}

fn clean_opt(s: Option<String>) -> Option<String> {
    s.map(|v| v.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|v| !v.is_empty())
}

fn escape_html_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

// --- Native Hardware-Accelerated Floating PiP Player (mpv + yt-dlp) ---

#[derive(Debug, Clone)]
pub struct VideoBackends {
    pub mpv: Option<PathBuf>,
    pub yt_dlp: Option<PathBuf>,
}

pub fn detect_video_backends() -> VideoBackends {
    VideoBackends {
        mpv: find_binary_on_path("mpv"),
        yt_dlp: find_binary_on_path("yt-dlp"),
    }
}

pub fn find_binary_on_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Builds the `mpv` CLI arguments for hardware-accelerated floating PiP playback.
pub fn build_mpv_pip_args(
    url: &str,
    title: Option<&str>,
    yt_dlp_path: Option<&Path>,
) -> Vec<String> {
    build_mpv_pip_args_with_options(url, title, yt_dlp_path, PipCorner::BottomRight, None)
}

/// Builds `mpv` CLI arguments with corner geometry and an optional resume timestamp (seconds).
pub fn build_mpv_pip_args_with_options(
    url: &str,
    title: Option<&str>,
    yt_dlp_path: Option<&Path>,
    corner: PipCorner,
    start_secs: Option<f64>,
) -> Vec<String> {
    // Avoid `--force-window=immediate` and disable Wayland colorspace hints:
    // on Hyprland + mpv 0.42+ (`vo=gpu-next`), opening a blank window before
    // the stream initializes triggers `wp_color_manager_v1: CM Surface already exists`
    // and drops the Wayland display connection before the first frame renders.
    let mut args = vec![
        "--hwdec=auto-safe".into(),
        "--ontop".into(),
        "--autofit=640x360".into(),
        format!("--geometry={}", corner.mpv_geometry()),
        "--wayland-app-id=omafeeds-pip".into(),
        "--x11-name=omafeeds-pip".into(),
        "--target-colorspace-hint=no".into(),
        "--keep-open=no".into(),
        "--ytdl-format=bestvideo[height<=1080]+bestaudio/best[height<=1080]/best".into(),
    ];

    if let Some(secs) = start_secs.filter(|s| s.is_finite() && *s > 1.0) {
        args.push(format!("--start={secs:.1}"));
    }

    if let Some(ytdl) = yt_dlp_path {
        args.push(format!("--script-opts=ytdl_hook-ytdl_path={}", ytdl.display()));
    }

    if let Some(t) = title.map(str::trim).filter(|t| !t.is_empty()) {
        args.push(format!("--force-media-title={t}"));
        args.push(format!("--title=Omafeeds PiP — {t}"));
    } else {
        args.push("--title=Omafeeds PiP".into());
    }

    args.push("--".into());
    args.push(url.to_string());
    args
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LaunchOutcome {
    Launched { playback_id: u64, url: String },
    FallbackToBrowser { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlaybackPoll {
    Running,
    ExitedCleanly,
    ExitedWithError(String),
    NotActive,
}

const MAX_CAPTURED_PLAYER_LINES: usize = 48;

struct ActivePlayback {
    id: u64,
    url: String,
    child: Child,
    output_lines: Arc<Mutex<VecDeque<String>>>,
    stdout_thread: Option<thread::JoinHandle<()>>,
    stderr_thread: Option<thread::JoinHandle<()>>,
}

fn spawn_output_drain<R: std::io::Read + Send + 'static>(
    reader: R,
    sink: Arc<Mutex<VecDeque<String>>>,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut buf = BufReader::new(reader);
        let mut line = String::new();
        while let Ok(n) = buf.read_line(&mut line) {
            if n == 0 {
                break;
            }
            for part in line.split('\r') {
                let trimmed = part.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(mut guard) = sink.lock() {
                    if guard.len() >= MAX_CAPTURED_PLAYER_LINES {
                        guard.pop_front();
                    }
                    guard.push_back(trimmed.to_string());
                }
            }
            line.clear();
        }
    })
}

fn detect_fatal_player_error(lines: &VecDeque<String>) -> Option<String> {
    const FATAL_MARKERS: &[&str] = &[
        "CM Surface already exists",
        "VK_ERROR_SURFACE_LOST",
        "Error occurred on the display fd",
        "Error opening/initializing the VO window",
        "Error opening/initializing the selected video_out",
        "Could not initialize video chain",
        "youtube-dl failed",
        "Failed to open ",
    ];
    for line in lines.iter().rev() {
        if FATAL_MARKERS.iter().any(|marker| line.contains(marker)) {
            return Some(line.clone());
        }
    }
    None
}

/// Manages a single active floating PiP `mpv` process with zombie-free reaping.
#[derive(Default)]
pub struct VideoPlayer {
    next_id: u64,
    active: Option<ActivePlayback>,
}

impl VideoPlayer {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active_url(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.url.as_str())
    }

    /// Launches `url` in a floating PiP `mpv` window using detected system backends.
    pub fn play(
        &mut self,
        url: &str,
        title: Option<&str>,
        provider: VideoProvider,
    ) -> LaunchOutcome {
        self.play_in_corner(url, title, provider, PipCorner::BottomRight, None)
    }

    pub fn play_in_corner(
        &mut self,
        url: &str,
        title: Option<&str>,
        provider: VideoProvider,
        corner: PipCorner,
        start_secs: Option<f64>,
    ) -> LaunchOutcome {
        let backends = detect_video_backends();
        let Some(mpv_path) = backends.mpv.as_deref() else {
            return LaunchOutcome::FallbackToBrowser {
                reason: "mpv not found — opened video in browser (install mpv + yt-dlp for floating PiP)".into(),
            };
        };

        let needs_ytdl = !matches!(provider, VideoProvider::Direct);
        if needs_ytdl && backends.yt_dlp.is_none() {
            return LaunchOutcome::FallbackToBrowser {
                reason: "yt-dlp not found — opened video in browser (install yt-dlp for floating PiP)".into(),
            };
        }

        let args = build_mpv_pip_args_with_options(
            url,
            title,
            backends.yt_dlp.as_deref(),
            corner,
            start_secs,
        );
        self.spawn_command(mpv_path, &args, url)
    }

    /// Launches `url` using explicitly provided backend paths (also used by unit tests).
    pub fn play_with_backends(
        &mut self,
        url: &str,
        title: Option<&str>,
        provider: VideoProvider,
        backends: &VideoBackends,
    ) -> LaunchOutcome {
        let Some(mpv_path) = backends.mpv.as_deref() else {
            return LaunchOutcome::FallbackToBrowser {
                reason: "mpv not found — opened video in browser (install mpv + yt-dlp for floating PiP)".into(),
            };
        };

        let needs_ytdl = !matches!(provider, VideoProvider::Direct);
        if needs_ytdl && backends.yt_dlp.is_none() {
            return LaunchOutcome::FallbackToBrowser {
                reason: "yt-dlp not found — opened video in browser (install yt-dlp for floating PiP)".into(),
            };
        }

        let args = build_mpv_pip_args(url, title, backends.yt_dlp.as_deref());
        self.spawn_command(mpv_path, &args, url)
    }

    /// Spawns a player process directly, cleanly terminating any prior playback first.
    pub fn spawn_command(&mut self, bin: &Path, args: &[String], url: &str) -> LaunchOutcome {
        self.stop();

        match Command::new(bin)
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(mut child) => {
                let output_lines = Arc::new(Mutex::new(VecDeque::with_capacity(
                    MAX_CAPTURED_PLAYER_LINES,
                )));
                let stdout_thread = child
                    .stdout
                    .take()
                    .map(|out| spawn_output_drain(out, output_lines.clone()));
                let stderr_thread = child
                    .stderr
                    .take()
                    .map(|err| spawn_output_drain(err, output_lines.clone()));

                self.next_id = self.next_id.wrapping_add(1).max(1);
                let id = self.next_id;
                self.active = Some(ActivePlayback {
                    id,
                    url: url.to_string(),
                    child,
                    output_lines,
                    stdout_thread,
                    stderr_thread,
                });
                LaunchOutcome::Launched {
                    playback_id: id,
                    url: url.to_string(),
                }
            }
            Err(err) => LaunchOutcome::FallbackToBrowser {
                reason: format!("Could not launch {}: {err} — opened video in browser", bin.display()),
            },
        }
    }

    /// Non-blocking poll for whether `playback_id` is still running; reaps the child when done.
    pub fn poll_status(&mut self, playback_id: u64) -> PlaybackPoll {
        let Some(active) = self.active.as_mut() else {
            return PlaybackPoll::NotActive;
        };
        if active.id != playback_id {
            return PlaybackPoll::NotActive;
        }

        match active.child.try_wait() {
            Ok(None) => PlaybackPoll::Running,
            Ok(Some(status)) => {
                if let Some(handle) = active.stdout_thread.take() {
                    let _ = handle.join();
                }
                if let Some(handle) = active.stderr_thread.take() {
                    let _ = handle.join();
                }
                let lines = active
                    .output_lines
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                self.active = None;
                if status.success() {
                    if let Some(fatal) = detect_fatal_player_error(&lines) {
                        PlaybackPoll::ExitedWithError(fatal)
                    } else {
                        PlaybackPoll::ExitedCleanly
                    }
                } else {
                    let summary = detect_fatal_player_error(&lines)
                        .or_else(|| lines.iter().next_back().cloned())
                        .unwrap_or_else(|| "mpv exited unexpectedly".into());
                    PlaybackPoll::ExitedWithError(summary)
                }
            }
            Err(err) => {
                self.active = None;
                PlaybackPoll::ExitedWithError(err.to_string())
            }
        }
    }

    /// Stops and reaps the currently active PiP process synchronously (used on Drop/tests).
    pub fn stop(&mut self) -> bool {
        if let Some(mut active) = self.active.take() {
            let _ = active.child.kill();
            let _ = active.child.wait();
            if let Some(handle) = active.stdout_thread.take() {
                let _ = handle.join();
            }
            if let Some(handle) = active.stderr_thread.take() {
                let _ = handle.join();
            }
            true
        } else {
            false
        }
    }

    /// Stops the currently active PiP process without blocking the UI thread on pipe/process teardown.
    pub fn stop_detached(&mut self) -> bool {
        if let Some(mut active) = self.active.take() {
            let _ = active.child.kill();
            let _ = thread::Builder::new()
                .name("omafeeds-mpv-reap".into())
                .spawn(move || {
                    let _ = active.child.wait();
                    if let Some(handle) = active.stdout_thread.take() {
                        let _ = handle.join();
                    }
                    if let Some(handle) = active.stderr_thread.take() {
                        let _ = handle.join();
                    }
                });
            true
        } else {
            false
        }
    }
}

impl Drop for VideoPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

// --- In-App Embedded Corner Video Player (libmpv.so.2 SW render -> GPUI RenderImage) ---

const MPV_FORMAT_FLAG: c_int = 3;
const MPV_FORMAT_DOUBLE: c_int = 5;
const MPV_EVENT_NONE: c_int = 0;
const MPV_EVENT_SHUTDOWN: c_int = 1;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;
const MPV_END_FILE_REASON_EOF: c_int = 0;
const MPV_END_FILE_REASON_ERROR: c_int = 4;
const MPV_END_FILE_REASON_REDIRECT: c_int = 5;

const MPV_RENDER_PARAM_INVALID: c_int = 0;
const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
const MPV_RENDER_PARAM_SW_SIZE: c_int = 17;
const MPV_RENDER_PARAM_SW_FORMAT: c_int = 18;
const MPV_RENDER_PARAM_SW_STRIDE: c_int = 19;
const MPV_RENDER_PARAM_SW_POINTER: c_int = 20;
const MPV_RENDER_UPDATE_FRAME: u64 = 1 << 0;

#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn setlocale(category: c_int, locale: *const c_char) -> *const c_char;
}

/// Must be called once at process startup (before spawning threads) so `libmpv`'s
/// `mpv_create()` never rejects a comma-decimal `LC_NUMERIC` locale.
pub fn ensure_c_numeric_locale() {
    #[cfg(target_os = "linux")]
    {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            // Linux glibc LC_NUMERIC == 1; required by libmpv before mpv_create().
            const LC_NUMERIC: c_int = 1;
            unsafe {
                setlocale(LC_NUMERIC, c"C".as_ptr());
            }
        });
    }
}

#[repr(C)]
struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
}

#[repr(C)]
struct MpvRenderParam {
    param_type: c_int,
    data: *mut c_void,
}

type FnMpvCreate = unsafe extern "C" fn() -> *mut c_void;
type FnMpvSetOptionString = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type FnMpvInitialize = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnMpvCommand = unsafe extern "C" fn(*mut c_void, *const *const c_char) -> c_int;
type FnMpvSetPropertyString =
    unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int;
type FnMpvGetProperty =
    unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *mut c_void) -> c_int;
type FnMpvWaitEvent = unsafe extern "C" fn(*mut c_void, f64) -> *mut MpvEvent;
type FnMpvTerminateDestroy = unsafe extern "C" fn(*mut c_void);
type FnMpvErrorString = unsafe extern "C" fn(c_int) -> *const c_char;
type FnMpvRenderContextCreate =
    unsafe extern "C" fn(*mut *mut c_void, *mut c_void, *mut MpvRenderParam) -> c_int;
type FnMpvRenderContextSetUpdateCb =
    unsafe extern "C" fn(*mut c_void, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void);
type FnMpvRenderContextUpdate = unsafe extern "C" fn(*mut c_void) -> u64;
type FnMpvRenderContextRender = unsafe extern "C" fn(*mut c_void, *mut MpvRenderParam) -> c_int;
type FnMpvRenderContextFree = unsafe extern "C" fn(*mut c_void);

unsafe extern "C" fn mpv_sw_update_cb(ctx: *mut c_void) {
    if !ctx.is_null() {
        let flag = unsafe { &*(ctx as *const AtomicBool) };
        flag.store(true, Ordering::Release);
    }
}

static LIBMPV: std::sync::OnceLock<Result<libloading::Library, String>> =
    std::sync::OnceLock::new();

pub fn has_embedded_libmpv() -> bool {
    load_libmpv().is_ok()
}

fn load_libmpv() -> Result<&'static libloading::Library, String> {
    LIBMPV
        .get_or_init(|| {
            for candidate in ["libmpv.so.2", "libmpv.so", "/usr/lib/libmpv.so.2"] {
                if let Ok(lib) = unsafe { libloading::Library::new(candidate) } {
                    return Ok(lib);
                }
            }
            Err("libmpv.so.2 not found".into())
        })
        .as_ref()
        .map_err(Clone::clone)
}

#[derive(Debug, Clone)]
pub enum EmbeddedVideoCommand {
    TogglePause,
    ToggleMute,
    SeekRelative(f64),
    SeekAbsolute(f64),
    Resize(u32, u32),
    Stop,
}

#[derive(Debug, Clone, Default)]
pub struct EmbeddedVideoSnapshot {
    pub frame: Option<Arc<RenderImage>>,
    pub frame_seq: u64,
    pub loading: bool,
    pub paused: bool,
    pub muted: bool,
    pub position_secs: f64,
    pub duration_secs: f64,
    pub ended: bool,
    pub error: Option<String>,
}

pub struct EmbeddedVideoSession {
    pub id: u64,
    pub url: String,
    pub title: String,
    pub provider: VideoProvider,
    cmd_tx: mpsc::Sender<EmbeddedVideoCommand>,
    shared: Arc<Mutex<EmbeddedVideoSnapshot>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl EmbeddedVideoSession {
    #[allow(clippy::too_many_arguments)]
    pub fn start(
        id: u64,
        url: String,
        title: String,
        provider: VideoProvider,
        width: u32,
        height: u32,
        yt_dlp_path: Option<PathBuf>,
        start_secs: Option<f64>,
    ) -> Result<Self, String> {
        // Verify libmpv is loadable (cached process-wide via OnceLock) before spawning worker.
        let _ = load_libmpv()?;

        let (cmd_tx, cmd_rx) = mpsc::channel::<EmbeddedVideoCommand>();
        let shared = Arc::new(Mutex::new(EmbeddedVideoSnapshot {
            loading: true,
            ..Default::default()
        }));

        let shared_worker = shared.clone();
        let url_worker = url.clone();
        let handle = thread::Builder::new()
            .name("omafeeds-libmpv".into())
            .spawn(move || {
                run_embedded_mpv_loop(
                    &url_worker,
                    width,
                    height,
                    yt_dlp_path.as_deref(),
                    start_secs,
                    cmd_rx,
                    shared_worker,
                );
            })
            .map_err(|e| format!("failed to spawn video worker: {e}"))?;

        Ok(Self {
            id,
            url,
            title,
            provider,
            cmd_tx,
            shared,
            thread: Some(handle),
        })
    }

    pub fn send(&self, cmd: EmbeddedVideoCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn snapshot(&self) -> EmbeddedVideoSnapshot {
        self.shared
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn stop(&mut self) {
        let _ = self.cmd_tx.send(EmbeddedVideoCommand::Stop);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }

    /// Requests stop and reaps the libmpv worker thread asynchronously so the UI thread never stalls.
    pub fn stop_detached(mut self) {
        let _ = self.cmd_tx.send(EmbeddedVideoCommand::Stop);
        if let Some(handle) = self.thread.take() {
            let _ = thread::Builder::new()
                .name("omafeeds-libmpv-reap".into())
                .spawn(move || {
                    let _ = handle.join();
                });
        }
    }
}

impl Drop for EmbeddedVideoSession {
    fn drop(&mut self) {
        self.stop();
    }
}

fn mpv_set_opt(
    set_opt: FnMpvSetOptionString,
    ctx: *mut c_void,
    name: &str,
    value: &str,
) {
    if let (Ok(k), Ok(v)) = (CString::new(name), CString::new(value)) {
        unsafe {
            set_opt(ctx, k.as_ptr(), v.as_ptr());
        }
    }
}

fn mpv_run_cmd(cmd_fn: FnMpvCommand, ctx: *mut c_void, parts: &[&str]) -> c_int {
    let cstrings: Vec<CString> = parts
        .iter()
        .filter_map(|p| CString::new(*p).ok())
        .collect();
    if cstrings.len() != parts.len() {
        return -1;
    }
    let mut ptrs: Vec<*const c_char> = cstrings.iter().map(|s| s.as_ptr()).collect();
    ptrs.push(std::ptr::null());
    unsafe { cmd_fn(ctx, ptrs.as_ptr()) }
}

fn mpv_get_double(get_prop: FnMpvGetProperty, ctx: *mut c_void, name: &str) -> Option<f64> {
    let key = CString::new(name).ok()?;
    let mut val: f64 = 0.0;
    let rc = unsafe {
        get_prop(
            ctx,
            key.as_ptr(),
            MPV_FORMAT_DOUBLE,
            (&mut val as *mut f64).cast::<c_void>(),
        )
    };
    (rc >= 0 && val.is_finite()).then_some(val)
}

fn mpv_get_flag(get_prop: FnMpvGetProperty, ctx: *mut c_void, name: &str) -> Option<bool> {
    let key = CString::new(name).ok()?;
    let mut val: c_int = 0;
    let rc = unsafe {
        get_prop(
            ctx,
            key.as_ptr(),
            MPV_FORMAT_FLAG,
            (&mut val as *mut c_int).cast::<c_void>(),
        )
    };
    (rc >= 0).then_some(val != 0)
}

struct MpvCleanupGuard {
    mpv: *mut c_void,
    render_ctx: *mut c_void,
    needs_render_ptr: *mut AtomicBool,
    set_update_cb: FnMpvRenderContextSetUpdateCb,
    render_free: FnMpvRenderContextFree,
    terminate: FnMpvTerminateDestroy,
}

impl Drop for MpvCleanupGuard {
    fn drop(&mut self) {
        unsafe {
            if !self.render_ctx.is_null() {
                (self.set_update_cb)(self.render_ctx, None, std::ptr::null_mut());
                (self.render_free)(self.render_ctx);
            }
            if !self.mpv.is_null() {
                (self.terminate)(self.mpv);
            }
            if !self.needs_render_ptr.is_null() {
                drop(Box::from_raw(self.needs_render_ptr));
            }
        }
    }
}

fn run_embedded_mpv_loop(
    url: &str,
    init_w: u32,
    init_h: u32,
    yt_dlp_path: Option<&Path>,
    start_secs: Option<f64>,
    cmd_rx: mpsc::Receiver<EmbeddedVideoCommand>,
    shared: Arc<Mutex<EmbeddedVideoSnapshot>>,
) {
    let set_error = |msg: String| {
        if let Ok(mut guard) = shared.lock() {
            guard.loading = false;
            guard.ended = true;
            guard.error = Some(msg);
        }
    };

    let lib = match load_libmpv() {
        Ok(l) => l,
        Err(e) => {
            set_error(e);
            return;
        }
    };

    let (
        mpv_create,
        mpv_set_option_string,
        mpv_initialize,
        mpv_command,
        mpv_set_property_string,
        mpv_get_property,
        mpv_wait_event,
        mpv_terminate_destroy,
        mpv_error_string,
        mpv_render_context_create,
        mpv_render_context_set_update_cb,
        mpv_render_context_update,
        mpv_render_context_render,
        mpv_render_context_free,
    ) = unsafe {
        let Ok(c1) = lib.get::<FnMpvCreate>(b"mpv_create\0") else {
            set_error("missing mpv_create symbol".into());
            return;
        };
        let Ok(c2) = lib.get::<FnMpvSetOptionString>(b"mpv_set_option_string\0") else {
            set_error("missing mpv_set_option_string symbol".into());
            return;
        };
        let Ok(c3) = lib.get::<FnMpvInitialize>(b"mpv_initialize\0") else {
            set_error("missing mpv_initialize symbol".into());
            return;
        };
        let Ok(c4) = lib.get::<FnMpvCommand>(b"mpv_command\0") else {
            set_error("missing mpv_command symbol".into());
            return;
        };
        let Ok(c5) = lib.get::<FnMpvSetPropertyString>(b"mpv_set_property_string\0") else {
            set_error("missing mpv_set_property_string symbol".into());
            return;
        };
        let Ok(c6) = lib.get::<FnMpvGetProperty>(b"mpv_get_property\0") else {
            set_error("missing mpv_get_property symbol".into());
            return;
        };
        let Ok(c7) = lib.get::<FnMpvWaitEvent>(b"mpv_wait_event\0") else {
            set_error("missing mpv_wait_event symbol".into());
            return;
        };
        let Ok(c8) = lib.get::<FnMpvTerminateDestroy>(b"mpv_terminate_destroy\0") else {
            set_error("missing mpv_terminate_destroy symbol".into());
            return;
        };
        let Ok(c9) = lib.get::<FnMpvErrorString>(b"mpv_error_string\0") else {
            set_error("missing mpv_error_string symbol".into());
            return;
        };
        let Ok(c10) = lib.get::<FnMpvRenderContextCreate>(b"mpv_render_context_create\0") else {
            set_error("missing mpv_render_context_create symbol".into());
            return;
        };
        let Ok(c11) = lib.get::<FnMpvRenderContextSetUpdateCb>(
            b"mpv_render_context_set_update_callback\0",
        ) else {
            set_error("missing mpv_render_context_set_update_callback symbol".into());
            return;
        };
        let Ok(c12) = lib.get::<FnMpvRenderContextUpdate>(b"mpv_render_context_update\0") else {
            set_error("missing mpv_render_context_update symbol".into());
            return;
        };
        let Ok(c13) = lib.get::<FnMpvRenderContextRender>(b"mpv_render_context_render\0") else {
            set_error("missing mpv_render_context_render symbol".into());
            return;
        };
        let Ok(c14) = lib.get::<FnMpvRenderContextFree>(b"mpv_render_context_free\0") else {
            set_error("missing mpv_render_context_free symbol".into());
            return;
        };
        (
            *c1, *c2, *c3, *c4, *c5, *c6, *c7, *c8, *c9, *c10, *c11, *c12, *c13, *c14,
        )
    };

    let mpv = unsafe { mpv_create() };
    if mpv.is_null() {
        set_error("mpv_create failed".into());
        return;
    }

    mpv_set_opt(mpv_set_option_string, mpv, "vo", "libmpv");
    mpv_set_opt(mpv_set_option_string, mpv, "hwdec", "no");
    mpv_set_opt(mpv_set_option_string, mpv, "ytdl", "yes");
    mpv_set_opt(
        mpv_set_option_string,
        mpv,
        "ytdl-format",
        "bestvideo[height<=720]+bestaudio/best[height<=720]/best",
    );
    if let Some(ytdl) = yt_dlp_path {
        let opt = format!("ytdl_hook-ytdl_path={}", ytdl.display());
        mpv_set_opt(mpv_set_option_string, mpv, "script-opts", &opt);
    }
    mpv_set_opt(mpv_set_option_string, mpv, "keep-open", "no");
    mpv_set_opt(mpv_set_option_string, mpv, "terminal", "no");
    mpv_set_opt(mpv_set_option_string, mpv, "osc", "no");
    mpv_set_opt(mpv_set_option_string, mpv, "osd-level", "0");
    mpv_set_opt(mpv_set_option_string, mpv, "audio-display", "no");
    mpv_set_opt(mpv_set_option_string, mpv, "video-sync", "audio");
    if let Some(pos) = start_secs.filter(|s| s.is_finite() && *s > 1.0) {
        let s = format!("{pos:.2}");
        mpv_set_opt(mpv_set_option_string, mpv, "start", &s);
    }

    let mut cleanup = MpvCleanupGuard {
        mpv,
        render_ctx: std::ptr::null_mut(),
        needs_render_ptr: std::ptr::null_mut(),
        set_update_cb: mpv_render_context_set_update_cb,
        render_free: mpv_render_context_free,
        terminate: mpv_terminate_destroy,
    };

    let rc = unsafe { mpv_initialize(mpv) };
    if rc < 0 {
        let err = unsafe { CStr::from_ptr(mpv_error_string(rc)).to_string_lossy().into_owned() };
        set_error(format!("mpv_initialize failed: {err}"));
        return;
    }

    let api_type = CString::new("sw").unwrap();
    let mut create_params = [
        MpvRenderParam {
            param_type: MPV_RENDER_PARAM_API_TYPE,
            data: api_type.as_ptr() as *mut c_void,
        },
        MpvRenderParam {
            param_type: MPV_RENDER_PARAM_INVALID,
            data: std::ptr::null_mut(),
        },
    ];
    let mut render_ctx: *mut c_void = std::ptr::null_mut();
    let rc = unsafe { mpv_render_context_create(&mut render_ctx, mpv, create_params.as_mut_ptr()) };
    if rc < 0 || render_ctx.is_null() {
        let err = unsafe { CStr::from_ptr(mpv_error_string(rc)).to_string_lossy().into_owned() };
        set_error(format!("mpv software render context failed: {err}"));
        return;
    }
    cleanup.render_ctx = render_ctx;

    let needs_render = Box::new(AtomicBool::new(false));
    let needs_render_ptr = Box::into_raw(needs_render);
    cleanup.needs_render_ptr = needs_render_ptr;
    unsafe {
        mpv_render_context_set_update_cb(
            render_ctx,
            Some(mpv_sw_update_cb),
            needs_render_ptr.cast::<c_void>(),
        );
    }

    let _ = mpv_run_cmd(mpv_command, mpv, &["loadfile", url]);

    let mut cur_w = (init_w.max(160) / 16) * 16;
    let mut cur_h = (init_h.max(90) / 2) * 2;
    let sw_format = CString::new("bgr0").unwrap();
    let mut last_prop_poll = Instant::now();
    let mut last_render = Instant::now() - Duration::from_millis(50);
    let mut frame_seq: u64 = 0;
    let mut stop_requested = false;
    let mut file_loaded = false;
    let mut force_redraw = false;

    while !stop_requested {
        let mut sync_props_now = false;
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                EmbeddedVideoCommand::TogglePause => {
                    let _ = mpv_run_cmd(mpv_command, mpv, &["cycle", "pause"]);
                    sync_props_now = true;
                }
                EmbeddedVideoCommand::ToggleMute => {
                    let _ = mpv_run_cmd(mpv_command, mpv, &["cycle", "mute"]);
                    sync_props_now = true;
                }
                EmbeddedVideoCommand::SeekRelative(delta) => {
                    let s = format!("{delta:.1}");
                    let _ = mpv_run_cmd(mpv_command, mpv, &["seek", &s, "relative"]);
                    sync_props_now = true;
                    force_redraw = true;
                }
                EmbeddedVideoCommand::SeekAbsolute(pos) => {
                    let s = format!("{:.1}", pos.max(0.0));
                    let _ = mpv_run_cmd(mpv_command, mpv, &["seek", &s, "absolute"]);
                    sync_props_now = true;
                    force_redraw = true;
                }
                EmbeddedVideoCommand::Resize(w, h) => {
                    cur_w = (w.max(160) / 16) * 16;
                    cur_h = (h.max(90) / 2) * 2;
                    force_redraw = true;
                    unsafe { (*needs_render_ptr).store(true, Ordering::Release) };
                }
                EmbeddedVideoCommand::Stop => {
                    stop_requested = true;
                }
            }
        }
        if stop_requested {
            break;
        }

        // Drain mpv events (12ms wait keeps CPU low while remaining responsive).
        let mut timeout = 0.012;
        loop {
            let ev_ptr = unsafe { mpv_wait_event(mpv, timeout) };
            timeout = 0.0;
            if ev_ptr.is_null() {
                break;
            }
            let ev = unsafe { &*ev_ptr };
            match ev.event_id {
                MPV_EVENT_NONE => break,
                MPV_EVENT_SHUTDOWN => {
                    stop_requested = true;
                    break;
                }
                MPV_EVENT_FILE_LOADED => {
                    file_loaded = true;
                    sync_props_now = true;
                    if let Ok(mut guard) = shared.lock() {
                        guard.loading = false;
                    }
                }
                MPV_EVENT_END_FILE => {
                    if !ev.data.is_null() {
                        let end = unsafe { &*(ev.data as *const MpvEventEndFile) };
                        // ytdl_hook / HLS playlists emit REDIRECT (5) before loading the resolved stream.
                        if end.reason == MPV_END_FILE_REASON_REDIRECT {
                            continue;
                        }
                        let err_msg = if end.reason == MPV_END_FILE_REASON_ERROR && end.error < 0 {
                            let s = unsafe {
                                CStr::from_ptr(mpv_error_string(end.error))
                                    .to_string_lossy()
                                    .into_owned()
                            };
                            Some(s)
                        } else if !file_loaded && end.reason != MPV_END_FILE_REASON_EOF {
                            Some("stream failed to load".into())
                        } else {
                            None
                        };
                        if let Ok(mut guard) = shared.lock() {
                            guard.loading = false;
                            guard.ended = true;
                            if err_msg.is_some() {
                                guard.error = err_msg;
                            }
                        }
                    } else if let Ok(mut guard) = shared.lock() {
                        guard.loading = false;
                        guard.ended = true;
                    }
                    stop_requested = true;
                    break;
                }
                _ => {}
            }
        }
        if stop_requested {
            break;
        }

        // Render software frame when mpv signals a new frame (capped around ~30fps for low CPU).
        // Check elapsed throttle BEFORE clearing `needs_render` so frames/resizes are never dropped.
        let render_due = force_redraw || last_render.elapsed() >= Duration::from_millis(30);
        if render_due
            && (force_redraw || unsafe { (*needs_render_ptr).swap(false, Ordering::AcqRel) })
        {
            let flags = unsafe { mpv_render_context_update(render_ctx) };
            let should_draw = (flags & MPV_RENDER_UPDATE_FRAME) != 0 || (force_redraw && file_loaded);
            if should_draw {
                force_redraw = false;
                let mut size_arr: [c_int; 2] = [cur_w as c_int, cur_h as c_int];
                let mut stride: usize = (cur_w as usize) * 4;
                let mut block_for_target: c_int = 0;
                let mut buf = vec![0u8; stride * (cur_h as usize)];
                let mut params = [
                    MpvRenderParam {
                        param_type: MPV_RENDER_PARAM_SW_SIZE,
                        data: size_arr.as_mut_ptr().cast::<c_void>(),
                    },
                    MpvRenderParam {
                        param_type: MPV_RENDER_PARAM_SW_FORMAT,
                        data: sw_format.as_ptr() as *mut c_void,
                    },
                    MpvRenderParam {
                        param_type: MPV_RENDER_PARAM_SW_STRIDE,
                        data: (&mut stride as *mut usize).cast::<c_void>(),
                    },
                    MpvRenderParam {
                        param_type: MPV_RENDER_PARAM_SW_POINTER,
                        data: buf.as_mut_ptr().cast::<c_void>(),
                    },
                    MpvRenderParam {
                        param_type: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                        data: (&mut block_for_target as *mut c_int).cast::<c_void>(),
                    },
                    MpvRenderParam {
                        param_type: MPV_RENDER_PARAM_INVALID,
                        data: std::ptr::null_mut(),
                    },
                ];
                let render_rc = unsafe { mpv_render_context_render(render_ctx, params.as_mut_ptr()) };
                if render_rc >= 0 {
                    for chunk in buf.as_chunks_mut::<4>().0 {
                        chunk[3] = 255;
                    }
                    if let Some(rgba) = RgbaImage::from_raw(cur_w, cur_h, buf) {
                        let img = Arc::new(RenderImage::new(smallvec![Frame::new(rgba)]));
                        frame_seq = frame_seq.wrapping_add(1);
                        if let Ok(mut guard) = shared.lock() {
                            guard.frame = Some(img);
                            guard.frame_seq = frame_seq;
                            guard.loading = false;
                        }
                        last_render = Instant::now();
                    }
                }
            }
        }

        if sync_props_now || last_prop_poll.elapsed() >= Duration::from_millis(220) {
            let pos = mpv_get_double(mpv_get_property, mpv, "time-pos");
            let dur = mpv_get_double(mpv_get_property, mpv, "duration");
            let paused = mpv_get_flag(mpv_get_property, mpv, "pause");
            let muted = mpv_get_flag(mpv_get_property, mpv, "mute");
            if let Ok(mut guard) = shared.lock() {
                if let Some(p) = pos {
                    guard.position_secs = p.max(0.0);
                }
                if let Some(d) = dur {
                    guard.duration_secs = d.max(0.0);
                }
                if let Some(p) = paused {
                    guard.paused = p;
                }
                if let Some(m) = muted {
                    guard.muted = m;
                }
            }
            last_prop_poll = Instant::now();
        }
    }

    // Silence unused helper warning if we don't set properties via string.
    let _ = mpv_set_property_string;
    drop(cleanup);
}
