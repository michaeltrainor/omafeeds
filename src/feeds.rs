use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use scraper::{ElementRef, Html, Node, Selector};
use url::Url;

use crate::images::inspect_transparent_png;
use crate::models::{ContentBlock, truncate_clean};
use crate::video::{
    append_unique_video, extract_entry_video_tag, extract_html5_video, extract_iframe_video,
    extract_link_video, extract_youtube_feed_url_from_html, prepend_article_url_video_if_needed,
    youtube_feed_url_from_url, youtube_thumbnail_for_url,
};

#[derive(Debug, Clone)]
pub struct ParsedArticle {
    pub guid: String,
    pub title: String,
    pub url: String,
    pub author: Option<String>,
    pub summary: String,
    pub content_html: String,
    pub content_text: String,
    pub image_url: Option<String>,
    pub published_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct FetchedFeed {
    pub title: String,
    pub url: String,
    pub site_url: String,
    pub description: String,
    pub icon_url: Option<String>,
    pub articles: Vec<ParsedArticle>,
}

/// Feed and discovery responses larger than this are rejected instead of buffered whole.
pub const MAX_RESPONSE_BYTES: usize = 5 * 1024 * 1024;

fn read_limited_body(resp: reqwest::blocking::Response, what: &str) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut resp = resp;
    let mut reader = (&mut resp).take(MAX_RESPONSE_BYTES as u64 + 1);
    let mut buf = Vec::new();
    reader
        .read_to_end(&mut buf)
        .with_context(|| format!("reading response body from {what}"))?;
    if buf.len() > MAX_RESPONSE_BYTES {
        return Err(anyhow!(
            "response exceeded {MAX_RESPONSE_BYTES} bytes from {what}"
        ));
    }
    Ok(buf)
}

/// Blocks loopback, RFC1918, link-local, metadata, and local-domain URLs so untrusted
/// RSS feeds or HTML redirects cannot trigger SSRF requests against local services.
pub fn is_safe_public_url(url: &Url) -> bool {
    if !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let Some(host) = url.host() else {
        return false;
    };
    match host {
        url::Host::Domain(domain) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if lower.is_empty()
                || lower == "localhost"
                || lower.ends_with(".localhost")
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
            {
                return false;
            }
            true
        }
        url::Host::Ipv4(ip) => {
            !(ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_broadcast()
                || ip.is_unspecified()
                || ip.is_multicast()
                || (ip.octets()[0] == 100 && (ip.octets()[1] & 0b1100_0000) == 64))
        }
        url::Host::Ipv6(ip) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return !(v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_broadcast()
                    || v4.is_unspecified());
            }
            let seg0 = ip.segments()[0];
            let is_unique_local = (seg0 & 0xfe00) == 0xfc00;
            let is_link_local = (seg0 & 0xffc0) == 0xfe80;
            !(ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_multicast()
                || is_unique_local
                || is_link_local)
        }
    }
}

pub(crate) fn safe_redirect_policy(max_hops: usize) -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= max_hops {
            attempt.error("too many redirects")
        } else if !is_safe_public_url(attempt.url()) {
            attempt.error("blocked redirect to private or local address")
        } else {
            attempt.follow()
        }
    })
}

pub fn http_client() -> Result<reqwest::blocking::Client> {
    static CLIENT: std::sync::OnceLock<Result<reqwest::blocking::Client, String>> =
        std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(12))
                .connect_timeout(Duration::from_secs(6))
                .redirect(safe_redirect_policy(6))
                .user_agent("Omafeeds/0.1 (+https://omarchy.org; RSS/Atom Reader)")
                .build()
                .map_err(|e| format!("creating HTTP client: {e}"))
        })
        .clone()
        .map_err(|e| anyhow!(e))
}

fn fast_http_client() -> Option<reqwest::blocking::Client> {
    static CLIENT: std::sync::OnceLock<Option<reqwest::blocking::Client>> =
        std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(4))
                .connect_timeout(Duration::from_secs(3))
                .redirect(safe_redirect_policy(4))
                .user_agent("Omafeeds/0.1 (+https://omarchy.org; RSS/Atom Reader)")
                .build()
                .ok()
        })
        .clone()
}

/// An HTTP icon the reader can draw. Anything else falls back to the site initial.
pub fn usable_site_icon_url(icon_url: Option<&str>) -> Option<&str> {
    let url = icon_url?.trim();
    if url.starts_with("https://") || url.starts_with("http://") {
        Some(url)
    } else {
        None
    }
}

/// First letter of a site name, used when no logo is stored yet.
pub fn site_initial(title: &str) -> String {
    title
        .chars()
        .find(|ch| ch.is_alphanumeric())
        .map(|ch| ch.to_uppercase().to_string())
        .unwrap_or_else(|| "•".into())
}

/// Stable palette slot so one site keeps the same mark color.
pub fn site_mark_slot(title: &str, slots: usize) -> usize {
    if slots == 0 {
        return 0;
    }
    let mut hash: u32 = 2_166_136_261;
    for byte in title.trim().bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    (hash as usize) % slots
}

/// Picks the best site icon declared in a page's `<link rel>` tags.
pub fn choose_site_icon_from_html(html: &str, base_url: &str) -> Option<String> {
    let base = Url::parse(base_url).ok()?;
    let document = Html::parse_document(html);
    let selector = Selector::parse("link[href]").ok()?;
    let mut best_score = 0i32;
    let mut best: Option<String> = None;
    for element in document.select(&selector) {
        let rel = element.attr("rel").unwrap_or("").to_ascii_lowercase();
        if !rel.split_whitespace().any(|token| token.contains("icon")) {
            continue;
        }
        let href = element.attr("href").unwrap_or("").trim();
        if href.is_empty() || href.starts_with("data:") {
            continue;
        }
        let Ok(absolute) = base.join(href) else {
            continue;
        };
        if absolute.scheme() != "http" && absolute.scheme() != "https" {
            continue;
        }
        let score = icon_link_score(
            &rel,
            element.attr("type").unwrap_or(""),
            absolute.as_str(),
            element.attr("sizes").unwrap_or(""),
        );
        if score > best_score {
            best_score = score;
            best = Some(absolute.to_string());
        }
    }
    best
}

fn icon_link_score(rel: &str, mime: &str, url: &str, sizes: &str) -> i32 {
    let mime = mime.to_ascii_lowercase();
    let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    let mut score = 10;
    if rel.contains("apple-touch-icon") {
        score += 40;
    } else if rel.split_whitespace().any(|token| token == "icon") {
        score += 30;
    }
    if mime.contains("png") || path.ends_with(".png") {
        score += 30;
    } else if mime.contains("webp") || path.ends_with(".webp") {
        score += 24;
    } else if mime.contains("jpeg") || path.ends_with(".jpg") || path.ends_with(".jpeg") {
        score += 22;
    } else if mime.contains("gif") || path.ends_with(".gif") {
        score += 18;
    } else if mime.contains("svg") || path.ends_with(".svg") {
        score += 8;
    } else if mime.contains("icon") || path.ends_with(".ico") {
        score += 4;
    }
    if rel.contains("mask-icon") {
        score -= 20;
    }
    if let Some(px) = sizes
        .split(['x', 'X'])
        .next()
        .and_then(|value| value.trim().parse::<i32>().ok())
        && (16..=256).contains(&px)
    {
        score += px.min(128) / 16;
    }
    score
}

/// PNG icon URLs from a page, best header-logo candidate first. Apple touch icons are last
/// because they are usually opaque squares.
pub fn png_logo_candidates(html: &str, base_url: &str) -> Vec<String> {
    let Ok(base) = Url::parse(base_url) else {
        return Vec::new();
    };
    let document = Html::parse_document(html);
    let Ok(selector) = Selector::parse("link[href]") else {
        return Vec::new();
    };
    let mut ranked: Vec<(i32, String)> = Vec::new();
    for element in document.select(&selector) {
        let rel = element.attr("rel").unwrap_or("").to_ascii_lowercase();
        if !rel.split_whitespace().any(|token| token.contains("icon")) {
            continue;
        }
        let href = element.attr("href").unwrap_or("").trim();
        if href.is_empty() || href.starts_with("data:") {
            continue;
        }
        let Ok(absolute) = base.join(href) else {
            continue;
        };
        if absolute.scheme() != "http" && absolute.scheme() != "https" {
            continue;
        }
        let mime = element.attr("type").unwrap_or("").to_ascii_lowercase();
        let path = absolute
            .path()
            .rsplit('/')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let looks_png = mime.contains("png") || path.ends_with(".png");
        if !looks_png || rel.contains("mask-icon") {
            continue;
        }
        let mut score = 20;
        if rel.split_whitespace().any(|token| token == "icon") {
            score += 30;
        }
        if rel.contains("apple-touch-icon") {
            score -= 25;
        }
        if let Some(px) = element
            .attr("sizes")
            .unwrap_or("")
            .split(['x', 'X'])
            .next()
            .and_then(|value| value.trim().parse::<i32>().ok())
            && (32..=512).contains(&px)
        {
            score += 8;
        }
        let url = absolute.to_string();
        if ranked.iter().any(|(_, existing)| existing == &url) {
            continue;
        }
        ranked.push((score, url));
    }
    ranked.sort_by_key(|a| std::cmp::Reverse(a.0));
    ranked.into_iter().map(|(_, url)| url).take(4).collect()
}

fn fetch_image_bytes(url: &str) -> Option<Vec<u8>> {
    let parsed = Url::parse(url).ok()?;
    if !is_safe_public_url(&parsed) {
        return None;
    }
    let client = fast_http_client()?;
    let resp = client.get(url).send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if content_type.contains("jpeg") || content_type.contains("gif") || content_type.contains("svg") {
        return None;
    }
    let bytes = read_limited_body(resp, url).ok()?;
    if bytes.len() > 1024 * 1024 {
        return None;
    }
    Some(bytes)
}

fn origin_url_for(page_url: &str) -> Option<String> {
    let url = Url::parse(page_url.trim()).ok()?;
    if !is_safe_public_url(&url) {
        return None;
    }
    let host = url.host_str()?;
    match url.port() {
        Some(port) => Some(format!("{}://{host}:{port}/", url.scheme())),
        None => Some(format!("{}://{host}/", url.scheme())),
    }
}

fn page_html(page_url: &str) -> Option<(String, String)> {
    let origin = origin_url_for(page_url)?;
    let client = fast_http_client()?;
    let resp = client.get(&origin).send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let final_url = resp.url().to_string();
    let bytes = read_limited_body(resp, &final_url).ok()?;
    Some((String::from_utf8_lossy(&bytes).into_owned(), final_url))
}

/// Picks a transparent PNG logo for one source. `known_icon` is checked first.
pub fn discover_transparent_logo(page_url: &str, known_icon: Option<&str>) -> Option<String> {
    let mut candidates = Vec::new();
    if let Some(icon) = usable_site_icon_url(known_icon) {
        let path = icon.split(['?', '#']).next().unwrap_or(icon).to_ascii_lowercase();
        if !path.ends_with(".jpg")
            && !path.ends_with(".jpeg")
            && !path.ends_with(".gif")
            && !path.ends_with(".svg")
            && !path.ends_with(".ico")
        {
            candidates.push(icon.to_string());
        }
    }
    if let Some((html, final_url)) = page_html(page_url) {
        for url in png_logo_candidates(&html, &final_url) {
            if !candidates.iter().any(|existing| existing == &url) {
                candidates.push(url);
            }
        }
    }
    let mut best: Option<(String, u32)> = None;
    for url in candidates.into_iter().take(4) {
        let Some(bytes) = fetch_image_bytes(&url) else {
            continue;
        };
        let Some(logo) = inspect_transparent_png(&bytes) else {
            continue;
        };
        let short_side = logo.width.min(logo.height);
        if best.as_ref().is_none_or(|(_, size)| short_side > *size) {
            best = Some((url, short_side));
        }
    }
    best.map(|(url, _)| url)
}

/// Resolves transparent header logos. Each job is `(feed_id, page_url, known_icon)`.
pub fn discover_transparent_logos(jobs: Vec<(i64, String, Option<String>)>) -> Vec<(i64, String)> {
    if jobs.is_empty() {
        return Vec::new();
    }
    let worker_count = jobs.len().min(4);
    let next = AtomicUsize::new(0);
    let mut found = Vec::new();
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let jobs_ref = &jobs;
            let next_ref = &next;
            handles.push(scope.spawn(move || {
                let mut local = Vec::new();
                loop {
                    let index = next_ref.fetch_add(1, Ordering::Relaxed);
                    if index >= jobs_ref.len() {
                        break;
                    }
                    let (id, ref page, ref icon) = jobs_ref[index];
                    if let Some(logo) = discover_transparent_logo(page, icon.as_deref()) {
                        local.push((id, logo));
                    }
                }
                local
            }));
        }
        for handle in handles {
            if let Ok(batch) = handle.join() {
                found.extend(batch);
            }
        }
    });
    found
}

/// Looks up a raster or SVG site icon from the site's front page. No network when the URL is not http(s).
pub fn discover_site_icon(page_url: &str) -> Option<String> {
    let origin = origin_url_for(page_url)?;
    let client = fast_http_client()?;
    let resp = client.get(&origin).send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let final_url = resp.url().clone();
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if content_type.starts_with("image/") {
        return Some(final_url.to_string());
    }
    let bytes = read_limited_body(resp, final_url.as_str()).ok()?;
    let html = String::from_utf8_lossy(&bytes);
    choose_site_icon_from_html(&html, final_url.as_str())
}

/// Resolves missing site icons for a batch of feeds. Each job is `(feed_id, page_url)`.
pub fn discover_site_icons(jobs: Vec<(i64, String)>) -> Vec<(i64, String)> {
    if jobs.is_empty() {
        return Vec::new();
    }
    let worker_count = jobs.len().min(4);
    let next = AtomicUsize::new(0);
    let mut found = Vec::new();
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let jobs_ref = &jobs;
            let next_ref = &next;
            handles.push(scope.spawn(move || {
                let mut local = Vec::new();
                loop {
                    let index = next_ref.fetch_add(1, Ordering::Relaxed);
                    if index >= jobs_ref.len() {
                        break;
                    }
                    let (id, ref page) = jobs_ref[index];
                    if let Some(icon) = discover_site_icon(page) {
                        local.push((id, icon));
                    }
                }
                local
            }));
        }
        for handle in handles {
            if let Ok(batch) = handle.join() {
                found.extend(batch);
            }
        }
    });
    found
}

pub fn normalize_input_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("URL cannot be empty"));
    }
    let lower = trimmed.to_ascii_lowercase();
    let with_scheme = if lower.starts_with("http://") || lower.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed = Url::parse(&with_scheme).with_context(|| format!("invalid URL: {trimmed}"))?;
    Ok(parsed.to_string())
}

pub fn fetch_and_parse_feed(url: &str) -> Result<FetchedFeed> {
    let normalized = normalize_input_url(url)?;
    let parsed = Url::parse(&normalized).with_context(|| format!("invalid URL: {normalized}"))?;
    if !is_safe_public_url(&parsed) {
        return Err(anyhow!(
            "Blocked fetch to private or local address: {normalized}"
        ));
    }
    let client = http_client()?;
    let resp = client
        .get(&normalized)
        .header(
            reqwest::header::ACCEPT,
            "application/rss+xml, application/atom+xml, application/feed+json, application/xml, text/xml;q=0.9, */*;q=0.5",
        )
        .send()
        .with_context(|| format!("fetching {normalized}"))?;

    if !resp.status().is_success() {
        return Err(anyhow!("HTTP {} while fetching {normalized}", resp.status()));
    }

    let final_url = resp.url().to_string();
    let bytes = read_limited_body(resp, &final_url)?;

    parse_feed_bytes(&bytes, &final_url)
}

/// Discovers an RSS/Atom/JSON feed starting from either a feed URL or a regular website URL.
pub fn discover_and_fetch_feed(raw_input: &str) -> Result<FetchedFeed> {
    let normalized = normalize_input_url(raw_input)?;
    if let Some(yt_feed) = youtube_feed_url_from_url(&normalized)
        && let Ok(parsed) = fetch_and_parse_feed(&yt_feed)
    {
        return Ok(parsed);
    }
    let client = http_client()?;
    let resp = client
        .get(&normalized)
        .header(
            reqwest::header::ACCEPT,
            "application/rss+xml, application/atom+xml, application/feed+json, text/html, application/xml;q=0.9, */*;q=0.5",
        )
        .send()
        .with_context(|| format!("fetching {normalized}"))?;

    if !resp.status().is_success() {
        return Err(anyhow!("HTTP {} while fetching {normalized}", resp.status()));
    }

    let final_url = resp.url().to_string();
    let bytes = read_limited_body(resp, &final_url)?;

    if let Ok(parsed) = parse_feed_bytes(&bytes, &final_url) {
        return Ok(parsed);
    }

    let html = String::from_utf8_lossy(&bytes);
    let discovered = extract_feed_links_from_html(&html, &final_url);
    for candidate in discovered {
        if let Ok(parsed) = fetch_and_parse_feed(&candidate) {
            return Ok(parsed);
        }
    }

    if let Some(yt_feed) = extract_youtube_feed_url_from_html(&html)
        && let Ok(parsed) = fetch_and_parse_feed(&yt_feed)
    {
        return Ok(parsed);
    }

    if let Ok(base) = Url::parse(&final_url) {
        for suffix in [
            "/feed",
            "/rss",
            "/rss.xml",
            "/atom.xml",
            "/feed.xml",
            "/index.xml",
        ] {
            if let Ok(candidate) = base.join(suffix)
                && let Ok(parsed) = fetch_and_parse_feed(candidate.as_str())
            {
                return Ok(parsed);
            }
        }
    }

    Err(anyhow!(
        "No RSS, Atom, or JSON feed found at {final_url}"
    ))
}

/// Verifies that a URL resolves to a valid parseable feed (used to validate AI-suggested feeds).
pub fn verify_feed_url(url: &str) -> Option<FetchedFeed> {
    discover_and_fetch_feed(url).ok()
}

/// Builds an ordered, deduplicated list of candidate site URLs to probe when auto-repairing a feed.
pub fn repair_candidate_urls(current_feed_url: &str, site_url: &str) -> Vec<String> {
    let mut candidates = Vec::new();
    let mut seen = std::collections::HashSet::new();

    let mut push_unique = |raw: &str| {
        if let Ok(normalized) = normalize_input_url(raw) {
            let key = normalized.trim_end_matches('/').to_lowercase();
            if seen.insert(key) {
                candidates.push(normalized);
            }
        }
    };

    if !site_url.trim().is_empty() {
        push_unique(site_url);
    }

    if let Ok(normalized_feed) = normalize_input_url(current_feed_url)
        && let Ok(mut parsed) = Url::parse(&normalized_feed)
    {
        parsed.set_path("/");
        parsed.set_query(None);
        parsed.set_fragment(None);
        push_unique(parsed.as_str());
    }

    candidates
}

/// Attempts to re-discover a working feed URL starting from a feed's `site_url`
/// (or falling back to the origin of its current `feed_url`).
pub fn repair_feed_from_site(current_feed_url: &str, site_url: &str) -> Result<FetchedFeed> {
    let candidates = repair_candidate_urls(current_feed_url, site_url);
    if candidates.is_empty() {
        return Err(anyhow!(
            "No site URL or valid origin available to auto-repair this feed"
        ));
    }

    let mut last_err: Option<anyhow::Error> = None;
    for candidate in &candidates {
        match discover_and_fetch_feed(candidate) {
            Ok(fetched) => return Ok(fetched),
            Err(err) => last_err = Some(err),
        }
    }

    Err(last_err.unwrap_or_else(|| {
        anyhow!("Could not discover a working feed from {}", candidates.join(", "))
    }))
}

pub fn extract_feed_links_from_html(html: &str, base_url: &str) -> Vec<String> {
    let doc = Html::parse_document(html);
    let Ok(selector) = Selector::parse("link[rel~=\"alternate\"][href]") else {
        return Vec::new();
    };
    let base = Url::parse(base_url).ok();
    let mut results = Vec::new();

    for el in doc.select(&selector) {
        let link_type = el
            .value()
            .attr("type")
            .unwrap_or("")
            .to_lowercase();
        let is_feed = link_type.contains("rss")
            || link_type.contains("atom")
            || link_type.contains("feed+json")
            || link_type == "application/xml"
            || link_type == "text/xml";
        if !is_feed {
            continue;
        }
        if let Some(href) = el.value().attr("href") {
            let resolved = match &base {
                Some(b) => b.join(href).map(|u| u.to_string()).ok(),
                None => Some(href.to_string()),
            };
            if let Some(u) = resolved
                && !results.contains(&u)
            {
                results.push(u);
            }
        }
    }
    results
}

pub fn parse_feed_bytes(bytes: &[u8], feed_url: &str) -> Result<FetchedFeed> {
    let parsed = feed_rs::parser::parse(bytes)
        .with_context(|| format!("parsing feed from {feed_url}"))?;

    let title = parsed
        .title
        .as_ref()
        .map(|t| clean_inline_text(&t.content))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            Url::parse(feed_url)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
                .unwrap_or_else(|| feed_url.to_string())
        });

    let site_url = parsed
        .links
        .iter()
        .find(|l| l.rel.as_deref() == Some("alternate") || l.rel.is_none())
        .or_else(|| parsed.links.first())
        .map(|l| l.href.clone())
        .unwrap_or_else(|| {
            Url::parse(feed_url)
                .ok()
                .map(|mut u| {
                    u.set_path("/");
                    u.set_query(None);
                    u.to_string()
                })
                .unwrap_or_else(|| feed_url.to_string())
        });

    let description = parsed
        .description
        .as_ref()
        .map(|d| clean_inline_text(&d.content))
        .unwrap_or_default();

    let icon_url = parsed
        .icon
        .as_ref()
        .map(|i| i.uri.clone())
        .or_else(|| parsed.logo.as_ref().map(|l| l.uri.clone()));

    let mut articles = Vec::with_capacity(parsed.entries.len());
    for entry in parsed.entries {
        let article_url = entry
            .links
            .iter()
            .find(|l| l.rel.as_deref() == Some("alternate") || l.rel.is_none())
            .or_else(|| entry.links.first())
            .map(|l| l.href.clone())
            .unwrap_or_else(|| site_url.clone());

        let guid = if !entry.id.trim().is_empty() {
            entry.id.clone()
        } else {
            article_url.clone()
        };

        let entry_title = entry
            .title
            .as_ref()
            .map(|t| clean_inline_text(&t.content))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "(Untitled)".into());

        let author = entry
            .authors
            .first()
            .map(|a| a.name.trim().to_string())
            .filter(|s| !s.is_empty());

        let mut raw_content_html = entry
            .content
            .as_ref()
            .and_then(|c| c.body.clone())
            .or_else(|| entry.summary.as_ref().map(|s| s.content.clone()))
            .or_else(|| {
                entry
                    .media
                    .iter()
                    .find_map(|m| m.description.as_ref().map(|d| d.content.clone()))
            })
            .unwrap_or_default();

        if let Some(video_tag) = extract_entry_video_tag(&entry, &raw_content_html, &article_url) {
            raw_content_html = format!("{video_tag}\n{raw_content_html}");
        }

        let raw_summary = entry
            .summary
            .as_ref()
            .map(|s| extract_plain_text(&s.content))
            .unwrap_or_default();

        let content_text = extract_plain_text(&raw_content_html);
        let summary = if !raw_summary.trim().is_empty() {
            truncate_clean(&raw_summary, 320)
        } else {
            truncate_clean(&content_text, 320)
        };

        // Pick best image from media thumbnails, media content, or lead <img> in HTML.
        let image_url = extract_entry_image(&entry, &raw_content_html, Some(&article_url));

        let published_at = entry
            .published
            .or(entry.updated)
            .unwrap_or_else(Utc::now);

        articles.push(ParsedArticle {
            guid,
            title: entry_title,
            url: article_url,
            author,
            summary,
            content_html: raw_content_html,
            content_text,
            image_url,
            published_at,
        });
    }

    Ok(FetchedFeed {
        title,
        url: feed_url.to_string(),
        site_url,
        description,
        icon_url,
        articles,
    })
}

fn extract_entry_image(
    entry: &feed_rs::model::Entry,
    html: &str,
    base_url: Option<&str>,
) -> Option<String> {
    for media in &entry.media {
        if let Some(thumb) = media.thumbnails.first()
            && is_http_image_url(&thumb.image.uri)
        {
            return Some(thumb.image.uri.clone());
        }
        for content in &media.content {
            let is_img = content
                .content_type
                .as_ref()
                .map(|ct| ct.ty().as_str() == "image")
                .unwrap_or(false);
            if is_img
                && let Some(url) = &content.url
                && is_http_image_url(url.as_str())
            {
                return Some(url.to_string());
            }
        }
    }
    for link in &entry.links {
        if link.rel.as_deref() == Some("enclosure")
            && link
                .media_type
                .as_deref()
                .map(|m| m.starts_with("image/"))
                .unwrap_or(false)
            && is_http_image_url(&link.href)
        {
            return Some(link.href.clone());
        }
    }
    extract_lead_image(html, base_url).or_else(|| base_url.and_then(youtube_thumbnail_for_url))
}

fn is_http_image_url(u: &str) -> bool {
    let lower = u.to_ascii_lowercase();
    (lower.starts_with("http://") || lower.starts_with("https://"))
        && !lower.contains("1x1")
        && !lower.contains("/pixel.")
        && !lower.contains("pixel.gif")
        && !lower.contains("pixel.png")
        && !lower.contains("tracking-pixel")
        && !lower.contains("tracking_pixel")
        && !lower.contains("spacer.gif")
        && !lower.ends_with(".svg")
        && !lower.contains(".svg?")
}

pub fn extract_lead_image(html: &str, base_url: Option<&str>) -> Option<String> {
    if html.trim().is_empty() {
        return None;
    }
    let frag = Html::parse_fragment(html);
    let selector = Selector::parse("img[src]").ok()?;
    let base = base_url.and_then(|u| Url::parse(u).ok());

    for img in frag.select(&selector) {
        let Some(src) = img.value().attr("src") else {
            continue;
        };
        if src.starts_with("data:") {
            continue;
        }
        // Skip obvious tracking pixels.
        if let (Some(w), Some(h)) = (img.value().attr("width"), img.value().attr("height"))
            && (w == "1" || h == "1")
        {
            continue;
        }
        let resolved = match &base {
            Some(b) => b.join(src).map(|u| u.to_string()).ok(),
            None => Some(src.to_string()),
        };
        if let Some(url) = resolved
            && is_http_image_url(&url)
        {
            return Some(url);
        }
    }
    None
}

pub fn clean_inline_text(input: &str) -> String {
    if !input.contains('<') && !input.contains('&') {
        return input.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    extract_plain_text(input)
}

pub fn extract_plain_text(html: &str) -> String {
    if html.trim().is_empty() {
        return String::new();
    }
    let frag = Html::parse_fragment(html);
    let mut parts = Vec::new();
    collect_text_recursive(frag.root_element(), &mut parts);
    parts
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn collect_text_recursive(el: ElementRef<'_>, out: &mut Vec<String>) {
    let tag = el.value().name();
    if matches!(tag, "script" | "style" | "noscript" | "svg") {
        return;
    }
    for child in el.children() {
        match child.value() {
            Node::Text(t) => {
                let s = t.text.trim();
                if !s.is_empty() {
                    out.push(s.to_string());
                }
            }
            Node::Element(_) => {
                if let Some(child_el) = ElementRef::wrap(child) {
                    collect_text_recursive(child_el, out);
                }
            }
            _ => {}
        }
    }
}

/// Cached wrapper around [`parse_content_blocks`] so high-frequency GPUI renders
/// (e.g. 30fps embedded PiP playback or Full Post stream) never re-parse HTML on every frame.
pub fn parse_content_blocks_cached(
    article_id: i64,
    html: &str,
    fallback_text: &str,
    base_url: Option<&str>,
) -> std::sync::Arc<Vec<ContentBlock>> {
    use std::collections::HashMap;
    use std::hash::{DefaultHasher, Hash, Hasher};
    use std::sync::{Arc, Mutex, OnceLock};

    let mut hasher = DefaultHasher::new();
    article_id.hash(&mut hasher);
    html.len().hash(&mut hasher);
    fallback_text.len().hash(&mut hasher);
    base_url.hash(&mut hasher);
    // Hash prefix + suffix slices so edits/full-article swaps invalidate without hashing megabytes.
    let html_bytes = html.as_bytes();
    html_bytes[..html_bytes.len().min(256)].hash(&mut hasher);
    html_bytes[html_bytes.len().saturating_sub(256)..].hash(&mut hasher);
    let text_bytes = fallback_text.as_bytes();
    text_bytes[..text_bytes.len().min(128)].hash(&mut hasher);
    let key = (article_id, hasher.finish());

    static CACHE: OnceLock<Mutex<HashMap<(i64, u64), Arc<Vec<ContentBlock>>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(hit) = guard.get(&key)
    {
        return Arc::clone(hit);
    }

    let parsed = Arc::new(parse_content_blocks(html, fallback_text, base_url));
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 192 {
            guard.clear();
        }
        guard.insert(key, Arc::clone(&parsed));
    }
    parsed
}

/// Parses HTML article body into clean, structured typography blocks for the GPUI reader.
pub fn parse_content_blocks(html: &str, fallback_text: &str, base_url: Option<&str>) -> Vec<ContentBlock> {
    if html.trim().is_empty() {
        let mut blocks = fallback_paragraphs(fallback_text);
        prepend_article_url_video_if_needed(&mut blocks, base_url);
        return blocks;
    }

    let frag = Html::parse_fragment(html);
    let base = base_url.and_then(|u| Url::parse(u).ok());
    let mut blocks = Vec::new();
    walk_blocks(frag.root_element(), base.as_ref(), &mut blocks);

    if blocks.is_empty() {
        blocks = fallback_paragraphs(fallback_text);
    }
    prepend_article_url_video_if_needed(&mut blocks, base_url);
    blocks
}

fn fallback_paragraphs(text: &str) -> Vec<ContentBlock> {
    let mut out = Vec::new();
    for para in text.split("\n\n") {
        let cleaned = para.split_whitespace().collect::<Vec<_>>().join(" ");
        if !cleaned.is_empty() {
            out.push(ContentBlock::Paragraph(cleaned));
        }
    }
    if out.is_empty() && !text.trim().is_empty() {
        out.push(ContentBlock::Paragraph(text.trim().to_string()));
    }
    out
}

fn walk_blocks(el: ElementRef<'_>, base: Option<&Url>, out: &mut Vec<ContentBlock>) {
    let mut inline_buf = String::new();

    let flush_inline = |buf: &mut String, out: &mut Vec<ContentBlock>| {
        let cleaned = buf.split_whitespace().collect::<Vec<_>>().join(" ");
        if !cleaned.is_empty() {
            out.push(ContentBlock::Paragraph(cleaned));
        }
        buf.clear();
    };

    for child in el.children() {
        match child.value() {
            Node::Text(t) => {
                let s = t.text.trim();
                if !s.is_empty() {
                    if !inline_buf.is_empty() {
                        inline_buf.push(' ');
                    }
                    inline_buf.push_str(s);
                }
            }
            Node::Element(_) => {
                let Some(child_el) = ElementRef::wrap(child) else {
                    continue;
                };
                let tag = child_el.value().name();
                match tag {
                    "script" | "style" | "noscript" | "form" | "button" | "svg" => {}
                    "iframe" => {
                        flush_inline(&mut inline_buf, out);
                        if let Some(video_block) = extract_iframe_video(child_el, base) {
                            append_unique_video(out, video_block);
                        }
                    }
                    "video" => {
                        flush_inline(&mut inline_buf, out);
                        if let Some(video_block) = extract_html5_video(child_el, base) {
                            append_unique_video(out, video_block);
                        }
                    }
                    "a" => {
                        if let Some((video_block, _)) = extract_link_video(child_el, base) {
                            flush_inline(&mut inline_buf, out);
                            append_unique_video(out, video_block);
                        } else {
                            let text = collect_element_text(child_el);
                            if !text.is_empty() {
                                if !inline_buf.is_empty() {
                                    inline_buf.push(' ');
                                }
                                inline_buf.push_str(&text);
                            }
                        }
                    }
                    "h1" | "h2" | "h3" | "h4" => {
                        flush_inline(&mut inline_buf, out);
                        let level = tag.as_bytes()[1].saturating_sub(b'0');
                        let text = collect_element_text(child_el);
                        if !text.is_empty() {
                            out.push(ContentBlock::Heading { level, text });
                        }
                    }
                    "p" => {
                        flush_inline(&mut inline_buf, out);
                        let mut suppressed_imgs = Vec::new();
                        let mut extracted_video = false;
                        if let Ok(sel) = Selector::parse("iframe") {
                            for iframe in child_el.select(&sel) {
                                if let Some(vb) = extract_iframe_video(iframe, base) {
                                    append_unique_video(out, vb);
                                    extracted_video = true;
                                }
                            }
                        }
                        if let Ok(sel) = Selector::parse("video") {
                            for vid in child_el.select(&sel) {
                                if let Some(vb) = extract_html5_video(vid, base) {
                                    append_unique_video(out, vb);
                                    extracted_video = true;
                                }
                            }
                        }
                        if let Ok(sel) = Selector::parse("a[href]") {
                            for link in child_el.select(&sel) {
                                if let Some((vb, wrapped_img)) = extract_link_video(link, base) {
                                    if let Some(u) = wrapped_img {
                                        suppressed_imgs.push(u);
                                    }
                                    append_unique_video(out, vb);
                                    extracted_video = true;
                                }
                            }
                        }
                        // Extract embedded images inside <p> as image blocks too.
                        if let Ok(img_sel) = Selector::parse("img[src]") {
                            for img in child_el.select(&img_sel) {
                                let before = out.len();
                                push_img(img, base, out);
                                if out.len() > before
                                    && let Some(ContentBlock::Image { url, .. }) = out.last()
                                    && suppressed_imgs.iter().any(|s| s == url)
                                {
                                    out.pop();
                                }
                            }
                        }
                        let text = collect_element_text(child_el);
                        let is_bare_url = extracted_video
                            && (text.starts_with("http://") || text.starts_with("https://"))
                            && !text.contains(' ');
                        if !text.is_empty() && !is_bare_url {
                            out.push(ContentBlock::Paragraph(text));
                        }
                    }
                    "blockquote" => {
                        flush_inline(&mut inline_buf, out);
                        let text = collect_element_text(child_el);
                        if !text.is_empty() {
                            out.push(ContentBlock::Quote(text));
                        }
                    }
                    "pre" => {
                        flush_inline(&mut inline_buf, out);
                        let raw: String = child_el.text().collect();
                        let trimmed = raw.trim().to_string();
                        if !trimmed.is_empty() {
                            out.push(ContentBlock::Code(trimmed));
                        }
                    }
                    "li" => {
                        flush_inline(&mut inline_buf, out);
                        let text = collect_element_text(child_el);
                        if !text.is_empty() {
                            out.push(ContentBlock::ListItem(text));
                        }
                    }
                    "img" => {
                        flush_inline(&mut inline_buf, out);
                        push_img(child_el, base, out);
                    }
                    "div" | "section" | "article" | "main" | "ul" | "ol" | "figure" | "header"
                    | "body" | "html" => {
                        flush_inline(&mut inline_buf, out);
                        walk_blocks(child_el, base, out);
                    }
                    _ => {
                        let text = collect_element_text(child_el);
                        if !text.is_empty() {
                            if !inline_buf.is_empty() {
                                inline_buf.push(' ');
                            }
                            inline_buf.push_str(&text);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    flush_inline(&mut inline_buf, out);
}

fn push_img(img: ElementRef<'_>, base: Option<&Url>, out: &mut Vec<ContentBlock>) {
    let Some(src) = img.value().attr("src") else {
        return;
    };
    if src.starts_with("data:") {
        return;
    }
    let resolved = match base {
        Some(b) => b.join(src).map(|u| u.to_string()).ok(),
        None => Some(src.to_string()),
    };
    if let Some(url) = resolved
        && is_http_image_url(&url)
    {
        let alt = img.value().attr("alt").unwrap_or("").trim().to_string();
        out.push(ContentBlock::Image { url, alt });
    }
}

fn collect_element_text(el: ElementRef<'_>) -> String {
    let mut parts = Vec::new();
    collect_text_recursive(el, &mut parts);
    parts
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub struct StarterFeedSpec {
    pub title: &'static str,
    pub url: &'static str,
    pub site_url: &'static str,
    pub category: &'static str,
    pub description: &'static str,
}

pub fn starter_subscriptions() -> Vec<StarterFeedSpec> {
    vec![
        StarterFeedSpec {
            title: "Hacker News Frontpage",
            url: "https://hnrss.org/frontpage",
            site_url: "https://news.ycombinator.com",
            category: "Tech & Gadgets",
            description: "Top stories from Hacker News",
        },
        StarterFeedSpec {
            title: "Lobsters",
            url: "https://lobste.rs/rss",
            site_url: "https://lobste.rs",
            category: "Programming & Software",
            description: "Computing-focused community centered around link aggregation and discussion",
        },
        StarterFeedSpec {
            title: "Ars Technica",
            url: "https://feeds.arstechnica.com/arstechnica/index",
            site_url: "https://arstechnica.com",
            category: "Tech & Gadgets",
            description: "Serving the technologist for more than a quarter century",
        },
        StarterFeedSpec {
            title: "This Week in Rust",
            url: "https://this-week-in-rust.org/rss.xml",
            site_url: "https://this-week-in-rust.org",
            category: "Programming & Software",
            description: "Weekly news, crates, and updates from the Rust community",
        },
        StarterFeedSpec {
            title: "LWN.net",
            url: "https://lwn.net/headlines/rss",
            site_url: "https://lwn.net",
            category: "Linux & Open Source",
            description: "In-depth coverage of the Linux kernel and free software ecosystem",
        },
    ]
}
