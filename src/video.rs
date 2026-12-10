use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use scraper::{ElementRef, Html, Selector};
use url::Url;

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
            if ty.is_empty() || ty.starts_with("video/") || ty.contains("mpegurl") {
                if let Some(s) = source.value().attr("src") {
                    raw_src = Some(s.to_string());
                    break;
                }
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
    let mut args = vec![
        "--hwdec=auto-safe".into(),
        "--ontop".into(),
        "--autofit=640x360".into(),
        "--geometry=-24-24".into(),
        "--wayland-app-id=omafeeds-pip".into(),
        "--x11-name=omafeeds-pip".into(),
        "--force-window=immediate".into(),
        "--keep-open=no".into(),
        "--ytdl-format=bestvideo[height<=1080]+bestaudio/best[height<=1080]/best".into(),
    ];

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

struct ActivePlayback {
    id: u64,
    url: String,
    child: Child,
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
        let backends = detect_video_backends();
        self.play_with_backends(url, title, provider, &backends)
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
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
        {
            Ok(child) => {
                self.next_id = self.next_id.wrapping_add(1).max(1);
                let id = self.next_id;
                self.active = Some(ActivePlayback {
                    id,
                    url: url.to_string(),
                    child,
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
                let mut err_text = String::new();
                if let Some(mut stderr) = active.child.stderr.take() {
                    let _ = stderr.read_to_string(&mut err_text);
                }
                self.active = None;
                if status.success() {
                    PlaybackPoll::ExitedCleanly
                } else {
                    let summary = err_text
                        .lines()
                        .rev()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("mpv exited unexpectedly")
                        .trim()
                        .to_string();
                    PlaybackPoll::ExitedWithError(summary)
                }
            }
            Err(err) => {
                self.active = None;
                PlaybackPoll::ExitedWithError(err.to_string())
            }
        }
    }

    /// Stops and reaps the currently active PiP process, if any.
    pub fn stop(&mut self) -> bool {
        if let Some(mut active) = self.active.take() {
            let _ = active.child.kill();
            let _ = active.child.wait();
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
