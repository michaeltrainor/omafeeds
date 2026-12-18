use gpui::{FontWeight, Hsla, div, prelude::*, px};

use crate::catalog::{CategoryHue, category_brand};
use crate::theme::OmarchyTheme;

pub const CATEGORY_MARK_PX: f32 = 16.0;

pub fn category_color(name: &str, theme: &OmarchyTheme) -> Hsla {
    match category_brand(name).hue {
        CategoryHue::Red => theme.red,
        CategoryHue::Orange => theme.orange,
        CategoryHue::Yellow => theme.yellow,
        CategoryHue::Green => theme.green,
        CategoryHue::Cyan => theme.cyan,
        CategoryHue::Blue => theme.blue,
        CategoryHue::Magenta => theme.magenta,
        CategoryHue::Neutral => theme.fg_muted,
    }
}

pub fn category_soft(name: &str, theme: &OmarchyTheme) -> Hsla {
    category_color(name, theme).opacity(if theme.is_light { 0.14 } else { 0.18 })
}

/// Fixed-size category mark. The same topic keeps the same glyph and color everywhere.
pub fn category_mark(name: &str, theme: &OmarchyTheme) -> impl IntoElement {
    category_mark_sized(name, theme, CATEGORY_MARK_PX)
}

pub fn category_mark_sized(name: &str, theme: &OmarchyTheme, size: f32) -> impl IntoElement {
    let brand = category_brand(name);
    let color = category_color(name, theme);
    div()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .rounded(theme.small_radius())
        .border_1()
        .border_color(color.opacity(0.45))
        .bg(color.opacity(if theme.is_light { 0.14 } else { 0.18 }))
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .font_weight(FontWeight::BOLD)
        .text_color(color)
        .child(brand.icon)
}
