# Omafeed

![Omafeed screenshot](docs/screenshot.png)

A GPU-accelerated RSS, Atom, and JSON Feed reader built with [GPUI](https://github.com/zed-industries/gpui) for Omarchy Linux. Combines Google Reader's keyboard-first speed and Feedly's rich presentation modes with live Omarchy theme inheritance and multi-agent AI workflows.

## Features

- **Presentation Modes**: Switch instantly between **Title List** (Google Reader compact rows), **Magazine** (Feedly thumbnail + headline + excerpt), **Cards** (visual multi-column card grid), and **Full Post** (expanded inline reader stream).
- **Feedly & Google Reader Organization**: Smart views (`All Articles`, `Unread`, `Starred`, `Read Later`), collapsible folder categories, unread counters, live search (`/`), sort order, auto-refresh, and OPML 2.0 import/export.
- **Any Omarchy AI Agent**: Automatically discovers installed Omarchy agents (`agy`, `claude`, `codex`, `grok`, `pi`, `opencode`, `copilot`, `crush`, `kimi`, `qwen`, `hermes`, `ollama`, or any custom CLI) and follows `omarchy default agent` by default.
  - **Article Workflows**: Summarize, Key Takeaways, Deep Analysis, and interactive Ask Agent Q&A right inside the reading pane.
  - **AI Daily Briefing**: Synthesize unread stories into a structured editorial morning briefing with history.
  - **Agent Feed Search & Catalog Curation**: Search for feeds on any topic using your Omarchy agent, populate a specific catalog category, or fill the entire multi-category catalog automatically (with live RSS/Atom verification).
- **Live Omarchy Theme Integration**: Watches `~/.local/state/omarchy/current/theme/colors.toml`, `~/.config/omarchy/shell.toml`, and Hyprland's `configreloaded` socket to inherit light/dark palettes, accents, and window corner rounding live.

## Keyboard Shortcuts

| Key | Action |
| --- | --- |
| `J` / `N` / `↓` | Next article |
| `K` / `P` / `↑` | Previous article |
| `M` | Toggle read / unread |
| `S` | Star / unstar article |
| `L` | Save to Read Later |
| `V` | Open original article in browser |
| `I` | AI summarize current article |
| `1` / `2` / `3` / `4` | Switch view: List / Magazine / Cards / Full Post |
| `R` | Refresh all feeds |
| `Shift + A` | Mark all read in current view |
| `/` or `Ctrl + F` | Focus search |
| `A` | Subscribe to new feed (with URL autodiscovery) |
| `G` then `A` / `U` / `S` | Go to All / Unread / Starred |
| `G` then `D` / `B` | Go to Discover & Catalog / AI Daily Briefing |
| `,` | Open Settings |
| `?` | Toggle shortcuts overlay |
| `Esc` | Close overlay / clear search |
| `Ctrl + Q` | Quit |

## Headless CLI

```bash
omafeed agents [--json]                 # List detected Omarchy AI agents
omafeed sync [--json]                   # Refresh all subscribed feeds
omafeed discover "rust gpu" [--json]    # Search feeds with active Omarchy agent
omafeed fill-catalog "AI & Machine Learning" [--json]
omafeed export-opml                     # Print subscriptions as OPML 2.0
```

## Build & Test

```bash
./bin/test
./bin/build
```
