use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use gpui::{Hsla, Pixels, px, rgb};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CornersMode {
    #[default]
    Theme,
    Sharp,
    Rounded,
}

impl CornersMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Sharp => "Sharp",
            Self::Rounded => "Rounded",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TransparencyMode {
    #[default]
    Opaque,
    Transparent,
    Glassy,
}

impl TransparencyMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Opaque => "Opaque",
            Self::Transparent => "Transparent",
            Self::Glassy => "Glassy",
        }
    }
}

#[derive(Debug, Clone)]
pub struct OmarchyTheme {
    pub is_light: bool,
    pub theme_name: String,
    pub ui_font: String,
    pub mono_font: String,
    pub corners_mode: CornersMode,
    pub transparency_mode: TransparencyMode,
    pub rounding: f32,
    pub base_font_size: f32,

    pub bg: Hsla,
    pub bg_dark: Hsla,
    pub bg_darker: Hsla,
    pub bg_elevated: Hsla,
    pub surface_hover: Hsla,
    pub selection: Hsla,
    pub border: Hsla,
    pub border_subtle: Hsla,

    pub fg: Hsla,
    pub fg_bright: Hsla,
    pub fg_muted: Hsla,
    pub fg_subtle: Hsla,

    pub accent: Hsla,
    pub accent_fg: Hsla,
    pub accent_soft: Hsla,

    pub red: Hsla,
    pub orange: Hsla,
    pub yellow: Hsla,
    pub green: Hsla,
    pub cyan: Hsla,
    pub blue: Hsla,
    pub magenta: Hsla,

    pub raw_colors: HashMap<String, u32>,
}

impl Default for OmarchyTheme {
    fn default() -> Self {
        Self::from_toml_str("", false, 0.0, 12.0, "Default".into())
    }
}

impl OmarchyTheme {
    pub fn colors_toml_path() -> PathBuf {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".local/state/omarchy/current/theme/colors.toml")
    }

    pub fn shell_toml_path() -> PathBuf {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/omarchy/shell.toml")
    }

    pub fn theme_name_path() -> PathBuf {
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
        let state_path = home.join(".local/state/omarchy/current/theme.name");
        if state_path.exists() {
            state_path
        } else {
            home.join(".config/omarchy/current/theme.name")
        }
    }

    pub fn hypr_toggles_dir() -> PathBuf {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".local/state/omarchy/toggles/hypr")
    }

    pub fn theme_hyprland_path() -> PathBuf {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".local/state/omarchy/current/theme/hyprland.lua")
    }

    pub fn hypr_config_dir() -> PathBuf {
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/hypr")
    }

    pub fn load_live() -> Self {
        let colors_path = Self::colors_toml_path();
        let colors_str = fs::read_to_string(&colors_path).unwrap_or_default();
        let theme_name = fs::read_to_string(Self::theme_name_path())
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if colors_str.is_empty() {
                    "Omarchy Fallback".into()
                } else {
                    "Omarchy Active".into()
                }
            });
        let (corners_mode, rounding) = resolve_omarchy_rounding(
            &Self::hypr_toggles_dir(),
            &Self::theme_hyprland_path(),
            read_hyprland_rounding(),
        );
        let transparency_mode = resolve_omarchy_transparency(
            &Self::hypr_toggles_dir(),
            read_omarchy_transparency_cli(),
        );
        let base_font = read_shell_base_font_size(&Self::shell_toml_path()).unwrap_or(12.0);
        let has_colors = !colors_str.trim().is_empty();
        let mut theme = Self::from_toml_str(&colors_str, has_colors, rounding, base_font, theme_name);
        theme.corners_mode = corners_mode;
        theme.transparency_mode = transparency_mode;
        theme.ui_font = detect_system_font("sans-serif", "Liberation Sans");
        theme.mono_font = detect_system_font("monospace", "JetBrainsMono Nerd Font");
        theme
    }

    pub fn from_toml_str(
        content: &str,
        _from_file: bool,
        rounding: f32,
        base_font_size: f32,
        theme_name: String,
    ) -> Self {
        let (mode_hint, colors) = parse_colors_toml(content);

        // Omarchy fallback palette if not running under Omarchy.
        let bg_hex = *colors.get("background").unwrap_or(&0x1a1b26);
        let fg_hex = *colors.get("foreground").unwrap_or(&0xc0caf5);
        let accent_hex = *colors.get("accent").unwrap_or(&0xffd60a);

        let is_light = match mode_hint.as_deref() {
            Some("light") => true,
            Some("dark") => false,
            _ => relative_luminance(bg_hex) > 0.45,
        };

        let bg_dark_hex = colors.get("dark_background").copied().unwrap_or_else(|| {
            if is_light {
                shift_hex(bg_hex, -0.04)
            } else {
                shift_hex(bg_hex, -0.03)
            }
        });
        let bg_darker_hex = colors.get("darker_background").copied().unwrap_or_else(|| {
            if is_light {
                shift_hex(bg_hex, -0.07)
            } else {
                shift_hex(bg_hex, -0.06)
            }
        });
        let bg_elevated_hex = colors.get("lighter_background").copied().unwrap_or_else(|| {
            if is_light {
                shift_hex(bg_hex, 0.04)
            } else {
                shift_hex(bg_hex, 0.05)
            }
        });
        let selection_hex = colors.get("selection").copied().unwrap_or_else(|| {
            if is_light {
                mix_hex(bg_hex, accent_hex, 0.14)
            } else {
                mix_hex(bg_hex, accent_hex, 0.20)
            }
        });
        let muted_hex = colors.get("muted").copied().unwrap_or_else(|| {
            if is_light {
                mix_hex(bg_hex, fg_hex, 0.22)
            } else {
                mix_hex(bg_hex, fg_hex, 0.25)
            }
        });
        let fg_bright_hex = colors
            .get("bright_foreground")
            .or_else(|| colors.get("light_foreground"))
            .copied()
            .unwrap_or_else(|| {
                if is_light {
                    shift_hex(fg_hex, -0.10)
                } else {
                    shift_hex(fg_hex, 0.12)
                }
            });
        let fg_muted_hex = colors.get("dark_foreground").copied().unwrap_or_else(|| {
            mix_hex(fg_hex, bg_hex, 0.38)
        });

        let bg: Hsla = rgb(bg_hex).into();
        let bg_dark: Hsla = rgb(bg_dark_hex).into();
        let bg_darker: Hsla = rgb(bg_darker_hex).into();
        let bg_elevated: Hsla = rgb(bg_elevated_hex).into();
        let selection: Hsla = rgb(selection_hex).into();
        let fg: Hsla = rgb(fg_hex).into();
        let fg_bright: Hsla = rgb(fg_bright_hex).into();
        let fg_muted: Hsla = rgb(fg_muted_hex).into();
        let fg_subtle: Hsla = rgb(mix_hex(fg_hex, bg_hex, 0.55)).into();
        let accent: Hsla = rgb(accent_hex).into();
        let accent_fg: Hsla = if relative_luminance(accent_hex) > 0.48 {
            rgb(0x111218).into()
        } else {
            rgb(0xf8f9fc).into()
        };
        let accent_soft = accent.opacity(if is_light { 0.14 } else { 0.16 });
        let surface_hover = if is_light {
            rgb(mix_hex(bg_hex, fg_hex, 0.06)).into()
        } else {
            rgb(mix_hex(bg_hex, fg_hex, 0.07)).into()
        };
        let border: Hsla = rgb(muted_hex).into();
        let border_subtle = border.opacity(if is_light { 0.35 } else { 0.45 });

        let red = rgb(*colors.get("red").unwrap_or(&0xf7768e)).into();
        let orange = rgb(*colors.get("orange").unwrap_or(&0xeb927b)).into();
        let yellow = rgb(*colors.get("yellow").unwrap_or(&0xe0af68)).into();
        let green = rgb(*colors.get("green").unwrap_or(&0x9ece6a)).into();
        let cyan = rgb(*colors.get("cyan").unwrap_or(&0x449dab)).into();
        let blue = rgb(*colors.get("blue").unwrap_or(&0x7aa2f7)).into();
        let magenta = rgb(*colors.get("magenta").unwrap_or(&0xad8ee6)).into();

        Self {
            is_light,
            theme_name,
            ui_font: "Liberation Sans".into(),
            mono_font: "monospace".into(),
            corners_mode: CornersMode::Theme,
            transparency_mode: TransparencyMode::Opaque,
            rounding: rounding.max(0.0),
            base_font_size: base_font_size.clamp(10.0, 22.0),
            bg,
            bg_dark,
            bg_darker,
            bg_elevated,
            surface_hover,
            selection,
            border,
            border_subtle,
            fg,
            fg_bright,
            fg_muted,
            fg_subtle,
            accent,
            accent_fg,
            accent_soft,
            red,
            orange,
            yellow,
            green,
            cyan,
            blue,
            magenta,
            raw_colors: colors,
        }
    }

    /// Panel / card / modal / hero-media corner radius following Omarchy's corners option.
    pub fn radius(&self) -> Pixels {
        px(self.rounding)
    }

    /// Concentric corner radius for flush children (cover images, banners, strips, bars)
    /// sitting directly inside a 1px-bordered `radius()` card or modal.
    pub fn inner_radius(&self) -> Pixels {
        px((self.rounding - 1.0).max(0.0))
    }

    /// Small controls / inputs / buttons / badges capped at min(4, rounding), following Omarchy convention.
    pub fn small_radius(&self) -> Pixels {
        px(self.rounding.min(4.0))
    }

    /// Concentric corner radius for flush images inside a 1px-bordered `small_radius()` frame.
    pub fn inner_small_radius(&self) -> Pixels {
        px((self.rounding.min(4.0) - 1.0).max(0.0))
    }

    /// Subtle radius for thin accent strips and indicator bars, sharp when rounding is 0.
    pub fn micro_radius(&self) -> Pixels {
        px(self.rounding.min(2.0))
    }

    /// Sidebar, rail, and chrome surface color adapted to Omarchy's transparency mode.
    pub fn chrome_bg(&self) -> Hsla {
        match self.transparency_mode {
            TransparencyMode::Opaque => self.bg_dark,
            TransparencyMode::Transparent => self.bg_dark.opacity(if self.is_light { 0.92 } else { 0.88 }),
            TransparencyMode::Glassy => self.bg_dark.opacity(if self.is_light { 0.82 } else { 0.76 }),
        }
    }

    /// Primary workspace background — stays crisp for reading while letting subtle blur breathe in Glassy mode.
    pub fn canvas_bg(&self) -> Hsla {
        match self.transparency_mode {
            TransparencyMode::Opaque => self.bg,
            TransparencyMode::Transparent => self.bg.opacity(if self.is_light { 0.96 } else { 0.94 }),
            TransparencyMode::Glassy => self.bg.opacity(if self.is_light { 0.91 } else { 0.88 }),
        }
    }

    /// Elevated floating surfaces (modals, Quick-Peek drawer, Triage deck, PiP overlay).
    pub fn modal_bg(&self) -> Hsla {
        match self.transparency_mode {
            TransparencyMode::Opaque => self.bg,
            TransparencyMode::Transparent => self.bg.opacity(if self.is_light { 0.96 } else { 0.95 }),
            TransparencyMode::Glassy => self.bg.opacity(if self.is_light { 0.90 } else { 0.88 }),
        }
    }

    /// Crisp subtle highlight border for glass/translucent elevated panels.
    pub fn glass_border(&self) -> Hsla {
        match self.transparency_mode {
            TransparencyMode::Glassy => {
                if self.is_light {
                    self.fg.opacity(0.18)
                } else {
                    self.fg_bright.opacity(0.22)
                }
            }
            TransparencyMode::Transparent => self.border.opacity(0.82),
            TransparencyMode::Opaque => self.border,
        }
    }

    /// Blends a sampled cover-image RGB hex into a theme-harmonious editorial glow color.
    pub fn cover_glow(&self, sampled_hex: u32) -> Hsla {
        let accent_hex = *self.raw_colors.get("accent").unwrap_or(&0x7aa2f7);
        let mixed = mix_hex(sampled_hex, accent_hex, 0.22);
        let mut color: Hsla = rgb(mixed).into();
        if self.is_light {
            color.l = color.l.clamp(0.32, 0.56);
            color.s = color.s.clamp(0.35, 0.75);
        } else {
            color.l = color.l.clamp(0.50, 0.74);
            color.s = color.s.clamp(0.35, 0.78);
        }
        color
    }

    pub fn ui_scale(&self) -> f32 {
        (self.base_font_size / 12.0).clamp(0.85, 1.5)
    }
}

/// Parses Omarchy `colors.toml` values whether quoted, bare, or with trailing comments.
pub fn parse_colors_toml(content: &str) -> (Option<String>, HashMap<String, u32>) {
    let mut mode = None;
    let mut map = HashMap::new();

    for raw_line in content.lines() {
        let line = strip_trailing_comment(raw_line).trim();
        if line.is_empty() || line.starts_with('[') {
            continue;
        }
        let Some((key_raw, val_raw)) = line.split_once('=') else {
            continue;
        };
        let key = key_raw.trim().to_lowercase();
        let val = val_raw
            .trim()
            .trim_matches('"')
            .trim_matches('\'')
            .trim();

        if key == "mode" {
            mode = Some(val.to_lowercase());
            continue;
        }
        if let Some(hex) = parse_hex_color(val) {
            map.insert(key, hex);
        }
    }

    (mode, map)
}

fn strip_trailing_comment(line: &str) -> &str {
    let mut in_quote = false;
    let mut quote_char = '"';
    for (idx, ch) in line.char_indices() {
        if in_quote {
            if ch == quote_char {
                in_quote = false;
            }
        } else if ch == '"' || ch == '\'' {
            in_quote = true;
            quote_char = ch;
        } else if ch == '#' {
            // If this `#` starts a bare hex color like `accent = #7aa2f7`, keep it.
            let rest = &line[idx + 1..];
            let hex_len = rest.chars().take_while(|c| c.is_ascii_hexdigit()).count();
            if hex_len == 6 || hex_len == 3 {
                continue;
            }
            return &line[..idx];
        }
    }
    line
}

pub fn parse_hex_color(val: &str) -> Option<u32> {
    let stripped = val.strip_prefix('#').unwrap_or(val);
    if stripped.len() == 6 && stripped.chars().all(|c| c.is_ascii_hexdigit()) {
        u32::from_str_radix(stripped, 16).ok()
    } else if stripped.len() == 3 && stripped.chars().all(|c| c.is_ascii_hexdigit()) {
        let chars: Vec<char> = stripped.chars().collect();
        let expanded = format!(
            "{0}{0}{1}{1}{2}{2}",
            chars[0], chars[1], chars[2]
        );
        u32::from_str_radix(&expanded, 16).ok()
    } else {
        None
    }
}

pub fn relative_luminance(hex: u32) -> f32 {
    let r = ((hex >> 16) & 0xff) as f32 / 255.0;
    let g = ((hex >> 8) & 0xff) as f32 / 255.0;
    let b = (hex & 0xff) as f32 / 255.0;
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn shift_hex(hex: u32, delta: f32) -> u32 {
    let adj = |c: u32| -> u32 {
        let v = (c as f32 / 255.0 + delta).clamp(0.0, 1.0);
        (v * 255.0).round() as u32
    };
    (adj((hex >> 16) & 0xff) << 16) | (adj((hex >> 8) & 0xff) << 8) | adj(hex & 0xff)
}

fn mix_hex(a: u32, b: u32, t: f32) -> u32 {
    let mix = |ca: u32, cb: u32| -> u32 {
        let v = (ca as f32 * (1.0 - t) + cb as f32 * t).clamp(0.0, 255.0);
        v.round() as u32
    };
    let r = mix((a >> 16) & 0xff, (b >> 16) & 0xff);
    let g = mix((a >> 8) & 0xff, (b >> 8) & 0xff);
    let b_c = mix(a & 0xff, b & 0xff);
    (r << 16) | (g << 8) | b_c
}

pub fn parse_transparency_mode(raw: &str) -> Option<TransparencyMode> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "opaque" => Some(TransparencyMode::Opaque),
        "transparent" => Some(TransparencyMode::Transparent),
        "glassy" => Some(TransparencyMode::Glassy),
        _ => None,
    }
}

pub fn read_omarchy_transparency_cli() -> Option<TransparencyMode> {
    let output = Command::new("omarchy")
        .args(["hyprland", "window", "transparency"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_transparency_mode(&text)
}

pub fn resolve_omarchy_transparency(
    toggles_dir: &Path,
    cli_mode: Option<TransparencyMode>,
) -> TransparencyMode {
    if let Some(mode) = cli_mode {
        return mode;
    }
    if toggles_dir.join("window-glassy.lua").exists()
        || toggles_dir.join("transparency-glassy.lua").exists()
    {
        TransparencyMode::Glassy
    } else if toggles_dir.join("window-opaque.lua").exists()
        || toggles_dir.join("transparency-opaque.lua").exists()
    {
        TransparencyMode::Opaque
    } else if toggles_dir.join("window-transparent.lua").exists()
        || toggles_dir.join("transparency-transparent.lua").exists()
    {
        TransparencyMode::Transparent
    } else {
        TransparencyMode::Opaque
    }
}

pub fn read_omarchy_corners_mode(toggles_dir: &Path) -> CornersMode {
    if toggles_dir.join("corners-rounded.lua").exists() {
        CornersMode::Rounded
    } else if toggles_dir.join("corners-sharp.lua").exists() {
        CornersMode::Sharp
    } else {
        CornersMode::Theme
    }
}

/// Parses `rounding = <number>` from an Omarchy Hyprland Lua config file,
/// handling both multi-line and inline Lua tables while ignoring Lua comments (`--`)
/// and keys like `rounding_power`.
pub fn parse_lua_rounding(content: &str) -> Option<f32> {
    let mut found = None;
    for raw_line in content.lines() {
        let line = raw_line.split("--").next().unwrap_or("");
        let bytes = line.as_bytes();
        let needle = b"rounding";
        let mut idx = 0usize;
        while idx + needle.len() <= bytes.len() {
            if &bytes[idx..idx + needle.len()] == needle {
                let prev_ok = idx == 0
                    || !(bytes[idx - 1].is_ascii_alphanumeric() || bytes[idx - 1] == b'_');
                let after = idx + needle.len();
                let next_ok = after == bytes.len()
                    || !(bytes[after].is_ascii_alphanumeric() || bytes[after] == b'_');
                if prev_ok && next_ok {
                    let rest = line[after..].trim_start();
                    if let Some(after_eq) = rest.strip_prefix('=') {
                        let num_token: String = after_eq
                            .trim_start()
                            .chars()
                            .take_while(|c| c.is_ascii_digit() || *c == '.')
                            .collect();
                        if !num_token.is_empty()
                            && let Ok(val) = num_token.parse::<f32>()
                            && val.is_finite()
                        {
                            found = Some(val.max(0.0));
                        }
                    }
                }
                idx = after;
            } else {
                idx += 1;
            }
        }
    }
    found
}

/// Resolves Omarchy's active corners mode (`rounded`, `sharp`, or `theme`) and effective pixel radius.
/// Prefers Hyprland's live `decoration:rounding` when available, falling back to Omarchy's toggle/theme files.
pub fn resolve_omarchy_rounding(
    toggles_dir: &Path,
    theme_hyprland_path: &Path,
    live_hyprland_rounding: Option<f32>,
) -> (CornersMode, f32) {
    let mode = read_omarchy_corners_mode(toggles_dir);
    if let Some(live) = live_hyprland_rounding.filter(|v| v.is_finite()) {
        return (mode, live.max(0.0));
    }
    let fallback = match mode {
        CornersMode::Sharp => 0.0,
        CornersMode::Rounded => fs::read_to_string(toggles_dir.join("corners-rounded.lua"))
            .ok()
            .and_then(|s| parse_lua_rounding(&s))
            .unwrap_or(6.0),
        CornersMode::Theme => fs::read_to_string(theme_hyprland_path)
            .ok()
            .and_then(|s| parse_lua_rounding(&s))
            .unwrap_or(0.0),
    };
    (mode, fallback.max(0.0))
}

pub fn read_hyprland_rounding() -> Option<f32> {
    let output = Command::new("hyprctl")
        .args(["-j", "getoption", "decoration:rounding"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let val: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    val.get("int")
        .and_then(|v| v.as_f64())
        .or_else(|| val.get("float").and_then(|v| v.as_f64()))
        .map(|f| f as f32)
}

pub fn read_shell_base_font_size(path: &Path) -> Option<f32> {
    let content = fs::read_to_string(path).ok()?;
    let val: toml::Value = toml::from_str(&content).ok()?;
    val.get("font")
        .and_then(|f| f.get("base-size"))
        .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
        .map(|f| f as f32)
}

fn detect_system_font(pattern: &str, fallback: &str) -> String {
    Command::new("fc-match")
        .args(["-f", "%{family}", pattern])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .split(',')
                .next()
                .unwrap_or("")
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback.to_string())
}

/// Starts event-driven watchers for Omarchy theme files and Hyprland's `configreloaded` socket.
/// Sends a fresh `OmarchyTheme` on `tx` whenever the desktop theme, transparency, or rounding changes.
pub fn spawn_theme_watcher(tx: mpsc::Sender<OmarchyTheme>) {
    // Coalesce both filesystem and Hyprland socket reload events through one debounced channel
    // so switching an Omarchy theme only runs `OmarchyTheme::load_live()` once.
    let (signal_tx, signal_rx) = mpsc::channel::<()>();

    // 1. Hyprland event socket watcher for live `decoration:rounding` / config reload updates.
    let signal_hypr = signal_tx.clone();
    thread::Builder::new()
        .name("hyprland-event-watch".into())
        .spawn(move || {
            loop {
                let Some(sock_path) = hyprland_event_socket_path() else {
                    return;
                };
                match UnixStream::connect(&sock_path) {
                    Ok(stream) => {
                        let reader = BufReader::new(stream);
                        for line in reader.lines().map_while(Result::ok) {
                            if line.starts_with("configreloaded>>") && signal_hypr.send(()).is_err()
                            {
                                return;
                            }
                        }
                    }
                    Err(_) => {
                        thread::sleep(Duration::from_secs(3));
                    }
                }
            }
        })
        .ok();

    // 2. Filesystem watcher + debouncer in one thread (drops watcher cleanly when `tx` closes).
    let signal_fs = signal_tx;
    thread::Builder::new()
        .name("omarchy-theme-watch".into())
        .spawn(move || {
            let watcher = RecommendedWatcher::new(
                move |res: notify::Result<notify::Event>| {
                    if let Ok(ev) = res
                        && matches!(
                            ev.kind,
                            EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_)
                        )
                    {
                        let _ = signal_fs.send(());
                    }
                },
                notify::Config::default(),
            )
            .ok()
            .map(|mut w| {
                // Watch the parent directory of the `theme` symlink (not just the resolved target)
                // plus recursive toggles so symlink swaps and newly created toggles are always seen.
                let state_current = dirs::state_dir()
                    .or_else(|| dirs::home_dir().map(|h| h.join(".local/state")))
                    .map(|d| d.join("omarchy/current"));
                let config_current = dirs::config_dir().map(|d| d.join("omarchy/current"));

                let toggles_exact = OmarchyTheme::hypr_toggles_dir();
                let non_recursive_targets = [
                    state_current.as_deref().and_then(existing_dir_or_ancestor),
                    config_current.as_deref().and_then(existing_dir_or_ancestor),
                    nearest_existing_ancestor(&OmarchyTheme::colors_toml_path()),
                    nearest_existing_ancestor(&OmarchyTheme::theme_name_path()),
                    nearest_existing_ancestor(&OmarchyTheme::shell_toml_path()),
                    existing_dir_or_ancestor(&OmarchyTheme::hypr_config_dir()),
                    if !toggles_exact.is_dir() {
                        nearest_existing_ancestor(&toggles_exact)
                    } else {
                        None
                    },
                ];
                let mut watched: Vec<PathBuf> = Vec::new();
                for target in non_recursive_targets.into_iter().flatten() {
                    if !watched.contains(&target) {
                        let _ = w.watch(&target, RecursiveMode::NonRecursive);
                        watched.push(target);
                    }
                }
                if toggles_exact.is_dir() {
                    let _ = w.watch(&toggles_exact, RecursiveMode::Recursive);
                }
                w
            });

            while signal_rx.recv().is_ok() {
                thread::sleep(Duration::from_millis(140));
                while signal_rx.try_recv().is_ok() {}
                if tx.send(OmarchyTheme::load_live()).is_err() {
                    break;
                }
            }
            drop(watcher);
        })
        .ok();
}

fn existing_dir_or_ancestor(path: &Path) -> Option<PathBuf> {
    if path.is_dir() {
        Some(path.to_path_buf())
    } else {
        nearest_existing_ancestor(path)
    }
}

fn nearest_existing_ancestor(path: &Path) -> Option<PathBuf> {
    let mut cur = path.parent()?;
    loop {
        if cur.exists() {
            return Some(cur.to_path_buf());
        }
        cur = cur.parent()?;
    }
}

fn hyprland_event_socket_path() -> Option<PathBuf> {
    let runtime = std::env::var("XDG_RUNTIME_DIR").ok()?;
    let sig = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok()?;
    let path = PathBuf::from(runtime)
        .join("hypr")
        .join(sig)
        .join(".socket2.sock");
    path.exists().then_some(path)
}
