use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::models::{PresentationMode, SortOrder};

fn default_bar_plugin_story_count() -> usize {
    5
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VideoPipMode {
    #[default]
    EmbeddedCorner,
    ExternalWindow,
}

impl VideoPipMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::EmbeddedCorner => "In-App Corner",
            Self::ExternalWindow => "Separate Window",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PipCorner {
    #[default]
    BottomRight,
    BottomLeft,
    TopRight,
    TopLeft,
}

impl PipCorner {
    pub fn all() -> [Self; 4] {
        [
            Self::TopLeft,
            Self::TopRight,
            Self::BottomLeft,
            Self::BottomRight,
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top Left",
            Self::TopRight => "Top Right",
            Self::BottomLeft => "Bottom Left",
            Self::BottomRight => "Bottom Right",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Self::TopLeft => "↖",
            Self::TopRight => "↗",
            Self::BottomLeft => "↙",
            Self::BottomRight => "↘",
        }
    }

    pub fn mpv_geometry(self) -> &'static str {
        match self {
            Self::TopLeft => "+24+24",
            Self::TopRight => "-24+24",
            Self::BottomLeft => "+24-24",
            Self::BottomRight => "-24-24",
        }
    }

    /// Steps clockwise through all four corners (`↘ -> ↙ -> ↖ -> ↗ -> ↘`).
    pub fn next_clockwise(self) -> Self {
        match self {
            Self::BottomRight => Self::BottomLeft,
            Self::BottomLeft => Self::TopLeft,
            Self::TopLeft => Self::TopRight,
            Self::TopRight => Self::BottomRight,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UserSettings {
    pub default_view: PresentationMode,
    pub sort_order: SortOrder,
    pub unread_only_default: bool,
    pub refresh_interval_minutes: u32,
    pub mark_read_on_open: bool,
    pub show_thumbnails: bool,
    pub reader_font_size: f32,
    pub reader_max_width: f32,
    pub preferred_agent: String,
    pub custom_agent_command: String,
    pub catalog_feeds_per_category: usize,
    pub auto_verify_agent_feeds: bool,
    pub show_ai_sidebar_hints: bool,
    #[serde(default)]
    pub mute_keywords: Vec<String>,
    #[serde(default)]
    pub watchlist_topics: Vec<String>,
    #[serde(default)]
    pub notify_watchlist_on_sync: bool,
    #[serde(default)]
    pub auto_fetch_full_articles: bool,
    #[serde(default = "default_bar_plugin_story_count")]
    pub bar_plugin_story_count: usize,
    #[serde(default = "default_true")]
    pub bar_plugin_show_unread_badge: bool,
    #[serde(default = "default_true")]
    pub bar_plugin_highlight_breaking: bool,
    #[serde(default = "default_true")]
    pub bar_plugin_show_summaries: bool,
    #[serde(default)]
    pub video_pip_mode: VideoPipMode,
    #[serde(default)]
    pub video_pip_corner: PipCorner,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            default_view: PresentationMode::Magazine,
            sort_order: SortOrder::NewestFirst,
            unread_only_default: false,
            refresh_interval_minutes: 15,
            mark_read_on_open: true,
            show_thumbnails: true,
            reader_font_size: 15.0,
            reader_max_width: 740.0,
            preferred_agent: "default".into(),
            custom_agent_command: String::new(),
            catalog_feeds_per_category: 6,
            auto_verify_agent_feeds: true,
            show_ai_sidebar_hints: true,
            mute_keywords: Vec::new(),
            watchlist_topics: Vec::new(),
            notify_watchlist_on_sync: false,
            auto_fetch_full_articles: false,
            bar_plugin_story_count: default_bar_plugin_story_count(),
            bar_plugin_show_unread_badge: true,
            bar_plugin_highlight_breaking: true,
            bar_plugin_show_summaries: true,
            video_pip_mode: VideoPipMode::EmbeddedCorner,
            video_pip_corner: PipCorner::BottomRight,
        }
    }
}

impl UserSettings {
    pub fn config_path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("omafeeds")
            .join("settings.toml")
    }

    pub fn load() -> Self {
        let path = Self::config_path();
        if !path.exists() {
            return Self::default();
        }
        match Self::load_from(&path) {
            Ok(settings) => settings,
            Err(err) => {
                log::warn!("failed loading settings from {}: {err}", path.display());
                Self::default()
            }
        }
    }

    pub fn load_from(path: &Path) -> Result<Self> {
        let content = fs::read_to_string(path)
            .with_context(|| format!("reading settings from {}", path.display()))?;
        let parsed: Self = toml::from_str(&content)
            .with_context(|| format!("parsing settings from {}", path.display()))?;
        Ok(parsed)
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::config_path())
    }

    /// Saves atomically via a unique temporary file in the same directory so a partial write
    /// or concurrent process can never corrupt or truncate the user's configuration.
    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("creating config directory {}", parent.display()))?;
        }
        let body = toml::to_string_pretty(self).context("serializing settings")?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("settings.toml");
        let tmp_path = path.with_file_name(format!(".{file_name}.{}.{nonce}.tmp", std::process::id()));
        fs::write(&tmp_path, body)
            .with_context(|| format!("writing temp settings to {}", tmp_path.display()))?;
        fs::rename(&tmp_path, path)
            .with_context(|| format!("renaming settings to {}", path.display()))?;
        Ok(())
    }
}
