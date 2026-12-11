<p align="center">
  <img src="docs/omafeeds-banner.jpg" alt="Omafeeds — GPU-Accelerated RSS & AI Daily Newsroom · Made with Omarchy" width="100%" />
</p>

<p align="center">
  <a href="https://omarchy.org"><img src="https://img.shields.io/badge/Made%20with-Omarchy-7aa2f7?style=for-the-badge&logo=archlinux&logoColor=white" alt="Made with Omarchy" /></a>
  <img src="https://img.shields.io/badge/Built%20with-Rust%20%2B%20GPUI-bb9af7?style=for-the-badge&logo=rust&logoColor=white" alt="Rust + GPUI" />
  <img src="https://img.shields.io/badge/Wayland-120fps%20GPU-9ece6a?style=for-the-badge" alt="Wayland 120fps GPU" />
  <img src="https://img.shields.io/badge/License-MIT-e0af68?style=for-the-badge" alt="MIT License" />
</p>

<p align="center">
  <strong>A native, GPU-accelerated RSS, Atom, and JSON Feed newsroom crafted on <a href="https://omarchy.org">Omarchy Linux</a>.</strong><br/>
  Combines Google Reader's keyboard-first speed, Feedly's rich layouts, a deduplicated AI front page, a live Breaking News wire, and live Omarchy theme inheritance.
</p>

---

<p align="center">
  <img src="docs/omafeeds-screenshot-1080p.png" alt="Omafeeds Desktop Screenshot" width="100%" />
</p>

## Highlights

- **Omafeeds Daily (Deduplicated AI Front Page):** Opens directly to a newspaper-style front page with a Lead Story hero, Top Stories grid, thematic news desks, and Worth a Deep Read. Powered by structured JSON output from your Omarchy AI agent (`grok`, `agy`, `claude`, `codex`, `pi`, `ollama`, etc.), overlapping stories across feeds are automatically clustered into a single card with clickable **"Also covered by"** source chips.
- **Breaking News Live Wire:** A toggleable right-hand ticker on the Daily Front Page showing the freshest incoming stories across all subscriptions with zero AI token overhead.
- **980+ Local Feed Directory (Cache-First):** Pre-populated with 20 free open-source community OPML directories (`engineering-blogs`, `awesome-tech-rss`, `awesome-rss-feeds`) plus 178 hand-curated feeds across 28 topics. Searches verify live feeds concurrently in Rust and prune dead links before ever spending AI tokens.
- **Four Presentation Modes:** Switch instantaneously between **Title List** (`1`), **Magazine** (`2`), **Cards** (`3`), and **Full Post** (`4`).
- **Any Omarchy AI Agent:** Automatically discovers installed Omarchy agents and follows `omarchy default agent` for one-click **Summarize**, **Key Takeaways**, **Deep Analysis**, interactive **Ask Agent** Q&A, and feed discovery.
- **Live Omarchy Theme Integration:** Watches `~/.local/state/omarchy/current/theme/colors.toml`, `~/.config/omarchy/shell.toml`, and Hyprland's `configreloaded` socket to inherit dark/light palettes, accents, font size, and corner rounding live.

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
| `G` then `D` / `B` | Go to Discover & Catalog / Omafeeds Daily |
| `,` | Open Settings |
| `?` | Toggle shortcuts overlay |
| `Esc` | Close overlay / clear search |
| `Ctrl + Q` | Quit |

## Headless CLI

```bash
omafeeds agents [--json]                 # List detected Omarchy AI agents
omafeeds sync [--json]                   # Refresh all subscribed feeds
omafeeds sync-catalog [--json]           # Cache 980+ feeds from free OPML directories
omafeeds discover "rust gpu" [--json]    # Search feeds (cache-first, then Omarchy agent)
omafeeds fill-catalog "AI & Machine Learning" [--json]
omafeeds export-opml                     # Print subscriptions as OPML 2.0
```

## Build & Test

```bash
./bin/test
./bin/build
```

## Made with Omarchy

Omafeeds was designed, built, and themed natively on **[Omarchy](https://omarchy.org)** — Arch Linux + Hyprland + live theme sync + Omarchy AI agent integration.

> Social preview graphic included at [`docs/omafeeds-social-preview.jpg`](docs/omafeeds-social-preview.jpg) for GitHub repository settings.
