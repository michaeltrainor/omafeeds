use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Utc};
use scraper::{ElementRef, Html, Node, Selector};
use url::Url;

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

pub fn http_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(12))
        .connect_timeout(Duration::from_secs(6))
        .redirect(reqwest::redirect::Policy::limited(6))
        .user_agent("Omafeeds/0.1 (+https://omarchy.org; RSS/Atom Reader)")
        .build()
        .context("creating HTTP client")
}

pub fn normalize_input_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("URL cannot be empty"));
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_string()
    } else {
        format!("https://{trimmed}")
    };
    let parsed = Url::parse(&with_scheme).with_context(|| format!("invalid URL: {trimmed}"))?;
    Ok(parsed.to_string())
}

pub fn fetch_and_parse_feed(url: &str) -> Result<FetchedFeed> {
    let normalized = normalize_input_url(url)?;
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
    (u.starts_with("http://") || u.starts_with("https://"))
        && !u.contains("1x1")
        && !u.contains("pixel")
        && !u.ends_with(".svg")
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
