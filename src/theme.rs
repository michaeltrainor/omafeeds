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

#[derive(Debug, Clone)]
pub struct OmarchyTheme {
    pub is_light: bool,
    pub theme_name: String,
    pub ui_font: String,
    pub mono_font: String,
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
        dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join(".config/omarchy/current/theme.name")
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
        let rounding = read_hyprland_rounding().unwrap_or(0.0);
        let base_font = read_shell_base_font_size(&Self::shell_toml_path()).unwrap_or(12.0);
        let has_colors = !colors_str.trim().is_empty();
        let mut theme = Self::from_toml_str(&colors_str, has_colors, rounding, base_font, theme_name);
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

    /// Panel / card / button corner radius following Hyprland's `decoration:rounding`.
    pub fn radius(&self) -> Pixels {
        px(self.rounding)
    }

    /// Small controls / badges capped at min(4, rounding), following Omarchy convention.
    pub fn small_radius(&self) -> Pixels {
        px(self.rounding.min(4.0))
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
/// Sends a fresh `OmarchyTheme` on `tx` whenever the desktop theme or rounding changes.
pub fn spawn_theme_watcher(tx: mpsc::Sender<OmarchyTheme>) {
    // 1. Filesystem watcher on Omarchy theme & shell config directories.
    let tx_fs = tx.clone();
    thread::Builder::new()
        .name("omarchy-theme-watch".into())
        .spawn(move || {
            let (ev_tx, ev_rx) = mpsc::channel();
            let Ok(mut watcher) = RecommendedWatcher::new(
                move |res: notify::Result<notify::Event>| {
                    if let Ok(ev) = res
                        && matches!(
                            ev.kind,
                            EventKind::Modify(_) | EventKind::Create(_) | EventKind::Remove(_)
                        )
                    {
                        let _ = ev_tx.send(());
                    }
                },
                notify::Config::default(),
            ) else {
                return;
            };

            let watch_targets = [
                nearest_existing_ancestor(&OmarchyTheme::colors_toml_path()),
                nearest_existing_ancestor(&OmarchyTheme::shell_toml_path()),
            ];
            for target in watch_targets.into_iter().flatten() {
                let _ = watcher.watch(&target, RecursiveMode::NonRecursive);
            }

            while ev_rx.recv().is_ok() {
                // Coalesce burst of symlink/file replacement events during a theme switch.
                thread::sleep(Duration::from_millis(80));
                while ev_rx.try_recv().is_ok() {}
                let _ = tx_fs.send(OmarchyTheme::load_live());
            }
        })
        .ok();

    // 2. Hyprland event socket watcher for live `decoration:rounding` updates.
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
                            if line.starts_with("configreloaded>>") {
                                let _ = tx.send(OmarchyTheme::load_live());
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
