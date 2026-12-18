use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use gpui::{FontWeight, Hsla, ObjectFit, div, img, prelude::*, px};

use crate::feeds::{site_initial, site_mark_slot, usable_site_icon_url};
use crate::images::{HeaderLogo, LogoInk, cached_path_for, inspect_transparent_png};
use crate::theme::OmarchyTheme;
use crate::ui::app::OmafeedsApp;

pub const SITE_MARK_PX: f32 = 18.0;

/// A fixed 18px site mark. Logos stay inside the box; a missing logo uses the site initial.
pub fn site_mark(title: &str, icon_path: Option<PathBuf>, theme: &OmarchyTheme) -> impl IntoElement {
    let Some(path) = icon_path else {
        return letter_mark(title, theme).into_any_element();
    };
    let size = px(SITE_MARK_PX);
    let plate = contrast_plate(&path, theme);
    let fallback_theme = theme.clone();
    let fallback_title = title.to_string();
    div()
        .w(size)
        .h(size)
        .flex_shrink_0()
        .overflow_hidden()
        .rounded(theme.small_radius())
        .border_1()
        .bg(plate.unwrap_or(theme.bg_elevated))
        .border_color(theme.border_subtle)
        .child(
            img(path)
                .w(size)
                .h(size)
                .rounded(theme.inner_small_radius())
                .object_fit(ObjectFit::Contain)
                .with_fallback(move || {
                    letter_mark(&fallback_title, &fallback_theme).into_any_element()
                }),
        )
        .into_any_element()
}

fn letter_mark(title: &str, theme: &OmarchyTheme) -> impl IntoElement {
    let size = px(SITE_MARK_PX);
    let palette = [
        theme.blue,
        theme.cyan,
        theme.green,
        theme.orange,
        theme.magenta,
        theme.yellow,
        theme.red,
    ];
    let color = palette[site_mark_slot(title, palette.len())];
    div()
        .w(size)
        .h(size)
        .flex_shrink_0()
        .overflow_hidden()
        .rounded(theme.small_radius())
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .bg(color.opacity(0.18))
        .border_color(color.opacity(0.45))
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .text_color(color)
        .child(site_initial(title))
}

/// Dark ink on a dark theme, or light ink on a light theme, needs a plate or the mark disappears.
fn contrast_plate(path: &Path, theme: &OmarchyTheme) -> Option<Hsla> {
    let needs_plate = match cached_icon_ink(path)? {
        LogoInk::Dark => !theme.is_light,
        LogoInk::Light => theme.is_light,
        LogoInk::Mixed => false,
    };
    if !needs_plate {
        return None;
    }
    let bg: Hsla = if theme.is_light {
        gpui::rgb(0x1c1b19).into()
    } else {
        gpui::rgb(0xf6f3ec).into()
    };
    Some(bg)
}

fn icon_ink_cache() -> &'static Mutex<HashMap<PathBuf, Option<LogoInk>>> {
    static CACHE: OnceLock<Mutex<HashMap<PathBuf, Option<LogoInk>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Warms icon ink classification off the UI thread so `render()` stays completely non-blocking.
pub fn warm_icon_ink(path: &Path) {
    let cache = icon_ink_cache();
    if let Ok(guard) = cache.lock()
        && guard.contains_key(path)
    {
        return;
    }
    let ink = icon_ink(path);
    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 512 {
            guard.clear();
        }
        guard.insert(path.to_path_buf(), ink);
    }
}

/// Non-blocking cache lookup for `render()` paths. Never performs disk I/O or PNG decoding.
fn cached_icon_ink(path: &Path) -> Option<LogoInk> {
    icon_ink_cache()
        .try_lock()
        .ok()
        .and_then(|guard| guard.get(path).copied().flatten())
}

fn icon_ink(path: &Path) -> Option<LogoInk> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if ext != "png" {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    inspect_transparent_png(&bytes).map(|logo| logo.ink)
}

/// Reading-header logo. Height stays fixed; width follows the image so a wordmark is not cropped.
/// A dark mark on a dark theme, or a light mark on a light theme, sits on a small contrasting plate.
pub fn render_header_logo(logo: &HeaderLogo, theme: &OmarchyTheme) -> impl IntoElement {
    let aspect = logo.width as f32 / (logo.height.max(1) as f32);
    let height = 28.0;
    let width = (height * aspect).clamp(28.0, 148.0);
    let needs_plate = match logo.ink {
        LogoInk::Dark => !theme.is_light,
        LogoInk::Light => theme.is_light,
        LogoInk::Mixed => false,
    };
    let mut frame = div().flex().items_center().justify_center().flex_shrink_0();
    if needs_plate {
        let bg: Hsla = if theme.is_light {
            gpui::rgb(0x1c1b19).into()
        } else {
            gpui::rgb(0xf6f3ec).into()
        };
        frame = frame.px_1p5().py_0p5().rounded(theme.small_radius()).bg(bg);
    }
    frame.child(
        img(logo.path.clone())
            .w(px(width))
            .h(px(height))
            .object_fit(ObjectFit::Contain),
    )
}

impl OmafeedsApp {
    pub fn header_logo(&self, feed_id: i64) -> Option<HeaderLogo> {
        let feed = self.feeds.iter().find(|feed| feed.id == feed_id)?;
        let url = feed.logo_url.as_deref()?;
        self.source_logos.get(url).and_then(|logo| logo.clone())
    }

    /// Classifies cached transparent logos so the reader can paint them without decoding every frame.
    pub fn prepare_source_logos(&mut self) {
        let jobs: Vec<(String, PathBuf)> = self
            .feeds
            .iter()
            .filter_map(|feed| {
                let url = feed.logo_url.as_deref()?;
                if self.source_logos.contains_key(url) {
                    return None;
                }
                let path = cached_path_for(url)?;
                Some((url.to_string(), path))
            })
            .collect();
        for (url, path) in jobs {
            self.note_source_logo_file(&url, &path);
        }
    }

    pub fn note_source_logo_file(&mut self, url: &str, path: &std::path::Path) {
        if self.source_logos.contains_key(url) {
            return;
        }
        if !self
            .feeds
            .iter()
            .any(|feed| feed.logo_url.as_deref() == Some(url))
        {
            return;
        }
        let logo = std::fs::read(path).ok().and_then(|bytes| {
            let inspected = inspect_transparent_png(&bytes)?;
            Some(HeaderLogo {
                path: path.to_path_buf(),
                ink: inspected.ink,
                width: inspected.width,
                height: inspected.height,
            })
        });
        self.image_paths.insert(url.to_string(), Some(path.to_path_buf()));
        self.source_logos.insert(url.to_string(), logo);
    }

    pub fn cached_site_icon(&self, feed_id: i64) -> Option<PathBuf> {
        let feed = self.feeds.iter().find(|feed| feed.id == feed_id)?;
        let url = usable_site_icon_url(feed.icon_url.as_deref())?;
        self.image_paths.get(url).and_then(|path| path.clone())
    }

    pub fn render_site_mark(&self, feed_id: i64, title: &str) -> impl IntoElement {
        site_mark(title, self.cached_site_icon(feed_id), &self.theme)
    }
}
