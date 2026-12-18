use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use scraper::{ElementRef, Html, Node, Selector};
use url::Url;

use crate::models::Article;

const MAX_HTML_BYTES: usize = 5 * 1024 * 1024;
const MIN_EXTRACTED_CHARS: usize = 120;
const MIN_EXTRACTED_WORDS: usize = 25;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedArticle {
    pub content_html: String,
    pub content_text: String,
    pub hero_image_url: Option<String>,
    pub inline_image_urls: Vec<String>,
}

const SKIP_TAGS: &[&str] = &[
    "script", "style", "noscript", "svg", "iframe", "form", "button", "input", "select",
    "textarea", "nav", "footer", "aside", "dialog", "template", "canvas", "audio", "video",
    "object", "embed",
];

const NEGATIVE_PATTERNS: &[&str] = &[
    "comment",
    "disqus",
    "sidebar",
    "footer",
    "navbar",
    "menu",
    "breadcrumb",
    "social",
    "share",
    "related",
    "recommend",
    "newsletter",
    "subscribe",
    "signup",
    "sign-up",
    "promo",
    "advert",
    "sponsor",
    "cookie",
    "consent",
    "popup",
    "modal",
    "paywall",
    "pagination",
    "pager",
    "widget",
    "combx",
    "masthead",
    "outbrain",
    "taboola",
    "toolbar",
    "trending",
    "popular-posts",
    "more-stories",
    "author-bio",
];

const NEGATIVE_EXACT_TOKENS: &[&str] = &["ad", "ads", "nav"];

const POSITIVE_PATTERNS: &[&str] = &[
    "article",
    "entry-content",
    "post-content",
    "article-body",
    "article-content",
    "story-body",
    "story-content",
    "post-body",
    "markdown-body",
    "prose",
    "blog-post",
    "rich-text",
    "main-content",
    "page-content",
    "content-body",
];

fn readability_http_client() -> Result<reqwest::blocking::Client> {
    static CLIENT: std::sync::OnceLock<Result<reqwest::blocking::Client, String>> =
        std::sync::OnceLock::new();
    CLIENT
        .get_or_init(|| {
            reqwest::blocking::Client::builder()
                .timeout(Duration::from_secs(15))
                .connect_timeout(Duration::from_secs(8))
                .redirect(crate::feeds::safe_redirect_policy(6))
                .user_agent("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Omafeeds/0.1 Chrome/126.0 Safari/537.36")
                .build()
                .map_err(|e| format!("creating HTTP client for full-article fetch: {e}"))
        })
        .clone()
        .map_err(|e| anyhow!(e))
}

/// Fetches a web page over HTTP(S) and extracts its readable main article content.
pub fn fetch_full_article(url: &str) -> Result<ExtractedArticle> {
    use std::io::Read as _;

    let trimmed = url.trim();
    let parsed = Url::parse(trimmed).map_err(|_| anyhow!("Article URL must start with http:// or https://"))?;
    if !crate::feeds::is_safe_public_url(&parsed) {
        return Err(anyhow!("Blocked full-article fetch to private or local address"));
    }

    let client = readability_http_client()?;

    let mut resp = client
        .get(trimmed)
        .header(
            reqwest::header::ACCEPT,
            "text/html,application/xhtml+xml;q=0.9,*/*;q=0.8",
        )
        .send()
        .with_context(|| format!("fetching {trimmed}"))?;

    if !resp.status().is_success() {
        return Err(anyhow!(
            "HTTP {} while fetching article",
            resp.status().as_u16()
        ));
    }

    if let Some(ct) = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
    {
        let lower = ct.to_lowercase();
        if !lower.contains("html") && !lower.contains("xml") && !lower.contains("text/plain") {
            return Err(anyhow!("Unsupported content type: {ct}"));
        }
    }

    if let Some(len) = resp.content_length()
        && len as usize > MAX_HTML_BYTES
    {
        return Err(anyhow!("Article page is too large to extract"));
    }

    let final_url = resp.url().to_string();
    let mut bytes = Vec::new();
    (&mut resp)
        .take(MAX_HTML_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("reading response body from {final_url}"))?;
    if bytes.len() > MAX_HTML_BYTES {
        return Err(anyhow!("Article page exceeded maximum size limit"));
    }

    let html = String::from_utf8_lossy(&bytes);
    extract_readable_article(&html, &final_url)
}

/// Extracts the main readable article HTML, plain text, and hero/inline images from raw HTML.
pub fn extract_readable_article(html: &str, base_url: &str) -> Result<ExtractedArticle> {
    if html.trim().is_empty() {
        return Err(anyhow!("Empty HTML response"));
    }

    let doc = Html::parse_document(html);
    let base = Url::parse(base_url).ok();
    let meta_hero = extract_meta_hero_image(&doc, base.as_ref());

    let candidate_selector = Selector::parse("article, main, [role=\"main\"], section, div, td")
        .map_err(|_| anyhow!("internal selector error"))?;

    let mut best_node: Option<ElementRef<'_>> = None;
    let mut best_score = f64::NEG_INFINITY;

    for el in doc.select(&candidate_selector) {
        if has_skipped_ancestor(el) || is_noise_element(el) {
            continue;
        }
        let score = score_candidate(el);
        if score > best_score {
            best_score = score;
            best_node = Some(el);
        }
    }

    // Fallback to <body> if no container scored above 0.
    let winning = match best_node {
        Some(node) if best_score > 0.0 => node,
        _ => {
            let body_sel = Selector::parse("body").ok();
            body_sel
                .and_then(|s| doc.select(&s).next())
                .unwrap_or_else(|| doc.root_element())
        }
    };

    let mut clean_html = String::new();
    let mut text_blocks: Vec<String> = Vec::new();
    let mut inline_images: Vec<String> = Vec::new();

    serialize_clean_subtree(
        winning,
        base.as_ref(),
        &mut clean_html,
        &mut text_blocks,
        &mut inline_images,
    );

    let content_text = text_blocks.join("\n\n");
    let char_count = content_text.chars().count();
    let word_count = content_text.split_whitespace().count();

    if char_count < MIN_EXTRACTED_CHARS || word_count < MIN_EXTRACTED_WORDS {
        return Err(anyhow!(
            "Could not extract readable article text (page may require JavaScript or a subscription)"
        ));
    }

    let hero_image_url = meta_hero.or_else(|| inline_images.first().cloned());

    Ok(ExtractedArticle {
        content_html: clean_html,
        content_text,
        hero_image_url,
        inline_image_urls: inline_images,
    })
}

/// Heuristic to detect RSS entries that only contain a short excerpt or link stub.
pub fn is_likely_truncated_teaser(article: &Article) -> bool {
    if article.has_full_content() {
        return false;
    }
    if !article.url.starts_with("http://") && !article.url.starts_with("https://") {
        return false;
    }

    let text = article.content_text.trim();
    if text.is_empty() {
        return true;
    }

    let lower = text.to_lowercase();
    let char_len = text.chars().count();
    let word_len = text.split_whitespace().count();

    // Very short link-aggregator stubs (e.g., Hacker News "Comments", Lobsters stubs)
    if char_len < 160 || word_len < 30 {
        return true;
    }

    // Explicit truncation markers near the end of the text
    let trimmed_end = text.trim_end();
    let has_ellipsis_ending = trimmed_end.ends_with("[…]")
        || trimmed_end.ends_with("[...]")
        || trimmed_end.ends_with("...")
        || trimmed_end.ends_with('…');
    if has_ellipsis_ending && char_len < 1400 {
        return true;
    }

    // Common teaser call-to-action phrases
    let teaser_phrases = [
        "read more",
        "continue reading",
        "read the full",
        "view full post",
        "read full article",
        "click here to read",
        "article url:",
        "comments url:",
    ];
    if char_len < 1400 && teaser_phrases.iter().any(|p| lower.contains(p)) {
        return true;
    }

    // Short body with at most 2 paragraphs in HTML
    if char_len < 600 && word_len < 100 {
        let p_count = article.content_html.matches("<p").count();
        if p_count <= 2 {
            return true;
        }
    }

    false
}

fn score_candidate(el: ElementRef<'_>) -> f64 {
    let tag = el.value().name();
    let mut prose_chars = 0usize;
    let mut prose_blocks = 0usize;
    let mut commas = 0usize;
    let mut link_chars = 0usize;

    collect_metrics(
        el,
        false,
        &mut prose_chars,
        &mut prose_blocks,
        &mut commas,
        &mut link_chars,
    );

    if prose_chars < 100 {
        return -100.0;
    }

    let link_density = if prose_chars == 0 {
        1.0
    } else {
        (link_chars as f64 / prose_chars as f64).min(1.0)
    };
    if link_density > 0.55 {
        return -50.0;
    }

    let mut score = (prose_chars as f64).sqrt() * 2.5
        + (prose_blocks as f64) * 8.0
        + (commas as f64) * 1.5;

    match tag {
        "article" => score += 35.0,
        "main" => score += 25.0,
        "section" => score += 5.0,
        _ => {}
    }

    if el.value().attr("role") == Some("main") {
        score += 25.0;
    }

    let id_class = element_id_and_class(el);
    if POSITIVE_PATTERNS.iter().any(|p| id_class.contains(p)) {
        score += 30.0;
    }
    if NEGATIVE_PATTERNS.iter().any(|p| id_class.contains(p)) {
        score -= 40.0;
    }

    // Penalize link-heavy containers.
    score *= 1.0 - link_density * 0.85;

    // Slight preference for tighter containers over huge wrapper divs with lots of non-prose children.
    let direct_div_children = el
        .children()
        .filter_map(ElementRef::wrap)
        .filter(|c| matches!(c.value().name(), "div" | "section" | "aside" | "nav"))
        .count();
    if direct_div_children > 8 && tag == "div" {
        score *= 0.85;
    }

    score
}

fn collect_metrics(
    el: ElementRef<'_>,
    in_link: bool,
    prose_chars: &mut usize,
    prose_blocks: &mut usize,
    commas: &mut usize,
    link_chars: &mut usize,
) {
    for child in el.children() {
        match child.value() {
            Node::Text(t) => {
                let s = t.text.trim();
                if !s.is_empty() {
                    let len = s.chars().count();
                    *prose_chars += len;
                    *commas += s.matches(',').count();
                    if in_link {
                        *link_chars += len;
                    }
                }
            }
            Node::Element(_) => {
                let Some(child_el) = ElementRef::wrap(child) else {
                    continue;
                };
                let tag = child_el.value().name();
                if SKIP_TAGS.contains(&tag) || is_noise_element(child_el) {
                    continue;
                }
                if matches!(tag, "p" | "blockquote" | "pre" | "li") {
                    let block_len = count_element_chars(child_el);
                    if block_len >= 25 {
                        *prose_blocks += 1;
                    }
                }
                let child_in_link = in_link || tag == "a";
                collect_metrics(
                    child_el,
                    child_in_link,
                    prose_chars,
                    prose_blocks,
                    commas,
                    link_chars,
                );
            }
            _ => {}
        }
    }
}

fn count_element_chars(el: ElementRef<'_>) -> usize {
    let mut total = 0usize;
    for child in el.children() {
        match child.value() {
            Node::Text(t) => total += t.text.trim().chars().count(),
            Node::Element(_) => {
                if let Some(c) = ElementRef::wrap(child)
                    && !SKIP_TAGS.contains(&c.value().name())
                {
                    total += count_element_chars(c);
                }
            }
            _ => {}
        }
    }
    total
}

fn has_skipped_ancestor(el: ElementRef<'_>) -> bool {
    let mut cur = el.parent();
    while let Some(node) = cur {
        if let Some(parent_el) = ElementRef::wrap(node)
            && (SKIP_TAGS.contains(&parent_el.value().name()) || is_noise_element(parent_el))
        {
            return true;
        }
        cur = node.parent();
    }
    false
}

fn is_noise_element(el: ElementRef<'_>) -> bool {
    let tag = el.value().name();
    if matches!(tag, "html" | "body" | "article" | "main") {
        return false;
    }
    if el.value().attr("aria-hidden") == Some("true") || el.value().attr("hidden").is_some() {
        return true;
    }
    if let Some(role) = el.value().attr("role")
        && matches!(
            role,
            "navigation" | "banner" | "contentinfo" | "complementary" | "search" | "dialog"
        )
    {
        return true;
    }
    let id_class = element_id_and_class(el);
    if id_class.is_empty() {
        return false;
    }
    if POSITIVE_PATTERNS.iter().any(|p| id_class.contains(p)) {
        return false;
    }
    if NEGATIVE_PATTERNS.iter().any(|p| id_class.contains(p)) {
        return true;
    }
    id_class
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|tok| NEGATIVE_EXACT_TOKENS.contains(&tok))
}

fn element_id_and_class(el: ElementRef<'_>) -> String {
    let id = el.value().attr("id").unwrap_or("");
    let class = el.value().attr("class").unwrap_or("");
    if id.is_empty() && class.is_empty() {
        return String::new();
    }
    format!("{id} {class}").to_lowercase()
}

fn extract_meta_hero_image(doc: &Html, base: Option<&Url>) -> Option<String> {
    let selectors = [
        "meta[property=\"og:image\"]",
        "meta[property=\"og:image:secure_url\"]",
        "meta[name=\"twitter:image\"]",
        "meta[name=\"twitter:image:src\"]",
        "link[rel=\"image_src\"]",
    ];
    for sel_str in selectors {
        let Ok(sel) = Selector::parse(sel_str) else {
            continue;
        };
        for el in doc.select(&sel) {
            let raw = el
                .value()
                .attr("content")
                .or_else(|| el.value().attr("href"));
            if let Some(src) = raw
                && let Some(resolved) = resolve_http_image(src, base)
            {
                return Some(resolved);
            }
        }
    }
    None
}

fn serialize_clean_subtree(
    el: ElementRef<'_>,
    base: Option<&Url>,
    out_html: &mut String,
    out_text: &mut Vec<String>,
    out_images: &mut Vec<String>,
) {
    let mut inline_buf = String::new();

    let flush_inline = |buf: &mut String, out_html: &mut String, out_text: &mut Vec<String>| {
        let cleaned = normalize_whitespace(buf);
        if !cleaned.is_empty() {
            out_html.push_str("<p>");
            out_html.push_str(&escape_html(&cleaned));
            out_html.push_str("</p>\n");
            out_text.push(cleaned);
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
                if SKIP_TAGS.contains(&tag) || is_noise_element(child_el) {
                    continue;
                }
                match tag {
                    "h1" | "h2" | "h3" | "h4" => {
                        flush_inline(&mut inline_buf, out_html, out_text);
                        let text = collect_clean_text(child_el);
                        if !text.is_empty() {
                            out_html.push_str(&format!("<{tag}>{}</{tag}>\n", escape_html(&text)));
                            out_text.push(text);
                        }
                    }
                    "p" => {
                        flush_inline(&mut inline_buf, out_html, out_text);
                        emit_descendant_images(child_el, base, out_html, out_images);
                        let text = collect_clean_text(child_el);
                        if !text.is_empty() {
                            out_html.push_str(&format!("<p>{}</p>\n", escape_html(&text)));
                            out_text.push(text);
                        }
                    }
                    "blockquote" => {
                        flush_inline(&mut inline_buf, out_html, out_text);
                        let text = collect_clean_text(child_el);
                        if !text.is_empty() {
                            out_html.push_str(&format!(
                                "<blockquote>{}</blockquote>\n",
                                escape_html(&text)
                            ));
                            out_text.push(text);
                        }
                    }
                    "pre" => {
                        flush_inline(&mut inline_buf, out_html, out_text);
                        let raw: String = child_el.text().collect();
                        let trimmed = raw.trim();
                        if !trimmed.is_empty() {
                            out_html.push_str(&format!("<pre>{}</pre>\n", escape_html(trimmed)));
                            out_text.push(trimmed.to_string());
                        }
                    }
                    "ul" | "ol" => {
                        flush_inline(&mut inline_buf, out_html, out_text);
                        let mut items = Vec::new();
                        for li_node in child_el.children() {
                            let Some(li) = ElementRef::wrap(li_node) else {
                                continue;
                            };
                            if li.value().name() != "li" || is_noise_element(li) {
                                continue;
                            }
                            let text = collect_clean_text(li);
                            if !text.is_empty() {
                                items.push(text);
                            }
                        }
                        if !items.is_empty() {
                            out_html.push_str(&format!("<{tag}>\n"));
                            for item in items {
                                out_html.push_str(&format!(
                                    "<li>{}</li>\n",
                                    escape_html(&item)
                                ));
                                out_text.push(format!("• {item}"));
                            }
                            out_html.push_str(&format!("</{tag}>\n"));
                        }
                    }
                    "img" => {
                        flush_inline(&mut inline_buf, out_html, out_text);
                        emit_single_image(child_el, base, out_html, out_images);
                    }
                    "figure" | "picture" => {
                        flush_inline(&mut inline_buf, out_html, out_text);
                        emit_descendant_images(child_el, base, out_html, out_images);
                        if let Ok(cap_sel) = Selector::parse("figcaption")
                            && let Some(cap) = child_el.select(&cap_sel).next()
                        {
                            let text = collect_clean_text(cap);
                            if !text.is_empty() {
                                out_html.push_str(&format!("<p>{}</p>\n", escape_html(&text)));
                                out_text.push(text);
                            }
                        }
                    }
                    "div" | "section" | "article" | "main" | "header" | "body" | "html" => {
                        flush_inline(&mut inline_buf, out_html, out_text);
                        serialize_clean_subtree(child_el, base, out_html, out_text, out_images);
                    }
                    _ => {
                        let text = collect_clean_text(child_el);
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

    flush_inline(&mut inline_buf, out_html, out_text);
}

fn emit_descendant_images(
    el: ElementRef<'_>,
    base: Option<&Url>,
    out_html: &mut String,
    out_images: &mut Vec<String>,
) {
    if let Ok(img_sel) = Selector::parse("img") {
        for img in el.select(&img_sel) {
            emit_single_image(img, base, out_html, out_images);
        }
    }
}

fn emit_single_image(
    img: ElementRef<'_>,
    base: Option<&Url>,
    out_html: &mut String,
    out_images: &mut Vec<String>,
) {
    if let (Some(w), Some(h)) = (img.value().attr("width"), img.value().attr("height"))
        && (w == "1" || h == "1")
    {
        return;
    }

    let candidate_src = img
        .value()
        .attr("src")
        .filter(|s| !s.trim().is_empty() && !s.trim().starts_with("data:"))
        .or_else(|| img.value().attr("data-src"))
        .or_else(|| img.value().attr("data-original"))
        .or_else(|| img.value().attr("data-lazy-src"))
        .or_else(|| {
            img.value()
                .attr("srcset")
                .and_then(|s| s.split(',').next())
                .and_then(|entry| entry.split_whitespace().next())
        });

    let Some(raw_src) = candidate_src else {
        return;
    };
    let Some(url) = resolve_http_image(raw_src, base) else {
        return;
    };
    if !out_images.contains(&url) {
        out_images.push(url.clone());
    }
    let alt = img.value().attr("alt").unwrap_or("").trim();
    out_html.push_str(&format!(
        "<img src=\"{}\" alt=\"{}\" />\n",
        escape_html(&url),
        escape_html(alt)
    ));
}

fn resolve_http_image(raw: &str, base: Option<&Url>) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("data:") {
        return None;
    }
    let resolved = match base {
        Some(b) => b.join(trimmed).map(|u| u.to_string()).ok()?,
        None => trimmed.to_string(),
    };
    if is_http_image_url(&resolved) {
        Some(resolved)
    } else {
        None
    }
}

fn is_http_image_url(u: &str) -> bool {
    let lower = u.to_lowercase();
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

fn collect_clean_text(el: ElementRef<'_>) -> String {
    let mut parts = Vec::new();
    collect_clean_text_rec(el, &mut parts);
    normalize_whitespace(&parts.join(" "))
}

fn collect_clean_text_rec(el: ElementRef<'_>, out: &mut Vec<String>) {
    let tag = el.value().name();
    if SKIP_TAGS.contains(&tag) || is_noise_element(el) {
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
                if let Some(c) = ElementRef::wrap(child) {
                    collect_clean_text_rec(c, out);
                }
            }
            _ => {}
        }
    }
}

fn normalize_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}
