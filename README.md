<p align="center">
  <img src="docs/omafeeds-banner.jpg" alt="Omafeeds — GPU-Accelerated RSS & AI Daily Newsroom · Made with Omarchy" width="100%" />
</p>

<p align="center">
  <a href="https://omarchy.org"><img src="https://img.shields.io/badge/Made%20with-Omarchy-7aa2f7?style=for-the-badge&logo=archlinux&logoColor=white" alt="Made with Omarchy" /></a>
  <img src="https://img.shields.io/badge/Built%20with-Rust%20%2B%20GPUI-bb9af7?style=for-the-badge&logo=rust&logoColor=white" alt="Rust + GPUI" />
  <img src="https://img.shields.io/badge/Wayland-120fps%20GPU-9ece6a?style=for-the-badge&logo=linux&logoColor=white" alt="Wayland 120fps GPU" />
  <img src="https://img.shields.io/badge/License-MIT-e0af68?style=for-the-badge" alt="MIT License" />
</p>

<p align="center">
  <strong>More than an RSS reader — a native, 120fps GPU-accelerated sense-making newsroom crafted on <a href="https://omarchy.org">Omarchy Linux</a>.</strong><br/>
  Connect the dots across your feeds with interactive Story Constellations, Cross-Feed Bridges, Living Storylines, Personal Research Dossiers, a sub-5ms Local Knowledge Graph, and a deduplicated AI Daily Front Page.
</p>

---

<p align="center">
  <img src="docs/omafeeds-screenshot-1080p.png" alt="Omafeeds 1080p Desktop Screenshot" width="100%" />
</p>

## What's New: Connect-the-Dots Sense-Making Engine

Omafeeds goes beyond chronological post lists by surfacing hidden relationships across news, technical blogs, and essays:

- **Story Constellations (`G` then `C`):** A 120fps GPU-rendered interactive visual map of your current news cycle. Articles are laid out deterministically by category sector and connected by typed Bézier edges (**Triggers**, **Explains**, **Contradicts**, **BuildsOn**). Hover or click any edge to inspect *why* two stories connect, filter by time window, category, domain, or edge type, and double-click any node to jump straight into the Reader.
- **Cross-Feed Bridges & Two-Angles Tension Radar:** Click **`✦ Find Connections`** on the Omafeeds Daily front page to uncover **Hidden Connections** (non-obvious links bridging separate categories like policy → engineering → markets) and **Two-Angles Tension Radar** cards pairing competing theses and counter-arguments side by side — cached locally in SQLite.
- **Living Storylines (`G` then `L`):** Automatically threads multi-day and multi-week developments into longitudinal timelines across **News → Tech → Essay** stages. Pin key threads to your sidebar and see a highlighted **"What changed since last week"** delta card every time the storyline updates.
- **Personal Research Dossiers (`G` then `O`):** Pin articles from the Reader toolbar or right-click menu into named research folders, add per-article annotations and workspace notes, synthesize a cited **AI Research Memo**, and export clean **Markdown** reports.
- **Local Knowledge Graph & FTS5 (Zero-Token, <5ms):** Every ingested article is indexed locally into SQLite FTS5 (`articles_fts`) and an automatic concept graph (`article_concepts`). Open any story in the Reader to see a zero-token **"Related in Archive"** strip prioritized for cross-feed and cross-category discoveries.

## AI Newsroom & Reading Experience

- **Omafeeds Daily (Deduplicated AI Front Page):** Opens directly to a newspaper-style front page with a Lead Story hero, Top Stories grid, thematic news desks, and Worth a Deep Read. Overlapping stories across feeds are clustered into a single card with clickable **"Also covered by"** source chips. Scope briefs by **Today / 48h / 7d** or per-category, and browse past **Editions**.
- **Compare Coverage (Local Ground News):** On any multi-source story cluster, click **`✦ Compare N Sources`** to break down **Consensus**, **Key Differences**, **Framing & Bias**, and **What's Missing** across outlets.
- **Breaking News Live Wire:** A toggleable right-hand ticker on the Daily Front Page showing the freshest incoming stories across all subscriptions with zero AI token overhead.
- **Full-Article Readability Mode:** Automatically detects truncated teaser feeds and extracts the clean full article (with hero images) right inside Omafeeds, with one-click fallback to the original RSS snippet.
- **Native Video Playback:** Detects YouTube, Vimeo, PeerTube, and HTML5 video enclosures in feeds and plays them in a floating Picture-in-Picture `mpv` window directly from the Reader.
- **Four Presentation Modes & Focus Mode:** Switch instantaneously between **Title List** (`1`), **Magazine** (`2`), **Cards** (`3`), and **Full Post** (`4`), or press **`Z`** for distraction-free **Focus Reading Mode**.
- **Any Omarchy AI Agent:** Automatically discovers installed Omarchy agents (`grok`, `agy`, `claude`, `codex`, `pi`, `ollama`, etc.) and follows `omarchy default agent` for one-click **Summarize**, **Key Takeaways**, **Deep Analysis**, interactive **Ask Agent** Q&A, and structured JSON intelligence workflows.

## Desktop Integration, Speed & Signal Control

- **Omarchy Top-Bar Plugin (`mtd3v.omafeeds`):** Sits cleanly in your Omarchy bar, showing unread/breaking status and a hover/click briefing card of your top stories that deep-links straight into Omafeeds via Unix IPC. Install, update, and configure directly in **Settings → Top Bar**.
- **Morning Brief Background Service:** Enable a `systemd --user` timer (`omafeeds service enable --at 07:00`) to sync feeds, generate your deduplicated Morning Brief in the background, and fire a desktop notification before you even open the app.
- **Signal Control:** Mute noisy keywords, domains, or topics and highlight high-signal stories across your feeds without unsubscribing.
- **Feed Health Doctor:** Automatically monitors feed freshness, HTTP errors, and redirects, offering one-click auto-repair in Settings.
- **980+ Local Feed Directory (Cache-First):** Pre-populated with 20 free open-source community OPML directories (`engineering-blogs`, `awesome-tech-rss`, `awesome-rss-feeds`) plus curated feeds across 28 topics. Searches verify live feeds concurrently in Rust and prune dead links before spending AI tokens.
- **Command Palette & Full Mouse/Keyboard Navigation:** Jump anywhere with **`Ctrl + K`**, navigate history with **Mouse Back/Forward** or `Alt + ←/→`, middle-click to open in browser, and right-click feeds, articles, or reader text for context menus.
- **Live Omarchy Theme Integration:** Watches `~/.local/state/omarchy/current/theme/colors.toml`, `~/.config/omarchy/shell.toml`, and Hyprland's reload events to inherit dark/light palettes, accents, font size, and corner rounding live.

## Keyboard & Mouse Shortcuts

| Input | Action |
| --- | --- |
| `Ctrl + K` | Open Command Palette |
| `J` / `N` / `↓` | Next article |
| `K` / `P` / `↑` | Previous article |
| `M` | Toggle read / unread |
| `S` | Star / unstar article |
| `L` | Save to Read Later |
| `V` | Open original article in browser |
| `I` | AI summarize current article |
| `Z` | Toggle Focus Reading Mode |
| `1` / `2` / `3` / `4` | Switch view: List / Magazine / Cards / Full Post |
| `R` | Refresh all feeds |
| `Shift + A` | Mark all read in current view |
| `/` or `Ctrl + F` | Focus search |
| `A` | Subscribe to new feed (with URL autodiscovery) |
| `G` then `A` / `U` / `S` | Go to All / Unread / Starred |
| `G` then `D` / `B` / `C` | Go to Discover / Omafeeds Daily / Story Constellations |
| `G` then `L` / `O` | Go to Living Storylines / Research Dossiers |
| `Alt + ←` / `→` or Mouse Back/Fwd | Navigate history back / forward |
| Right-Click | Context menu (feeds, stories, Pin to Dossier, reader) |
| Middle-Click | Open original link in browser |
| `,` | Open Settings |
| `?` / `Esc` | Toggle shortcuts overlay / close overlay |
| `Ctrl + Q` | Quit Omafeeds |

## Headless CLI

```bash
omafeeds                                      # Launch the desktop app
omafeeds open --article <id>                  # Deep-link to an article via IPC
omafeeds top-stories [--json]                 # Print top 5 stories & unread/breaking status
omafeeds agents [--json]                      # List detected Omarchy AI agents
omafeeds sync [--json]                        # Refresh all subscribed feeds headlessly
omafeeds brief [--sync] [--notify] [--json]   # Generate & save a deduplicated Daily Brief
omafeeds service enable --at 07:00            # Schedule the Morning Brief systemd user timer
omafeeds service status [--json]              # Check Morning Brief timer status
omafeeds sync-catalog [--json]                # Cache 980+ feeds from free OPML directories
omafeeds discover "rust gpu" [--json]         # Search feeds (cache-first, then Omarchy agent)
omafeeds fill-catalog "AI & Machine Learning" # Populate a catalog category with your agent
omafeeds export-opml                          # Print subscriptions as OPML 2.0 XML
```

## Build & Test

```bash
./bin/test
./bin/build
```

## Made with Omarchy

Omafeeds was designed, built, and themed natively on **[Omarchy](https://omarchy.org)** — Arch Linux + Hyprland + live theme sync + Omarchy top-bar plugin + Omarchy AI agent integration.

> Social preview graphic included at [`docs/omafeeds-social-preview.jpg`](docs/omafeeds-social-preview.jpg) for GitHub repository settings.
