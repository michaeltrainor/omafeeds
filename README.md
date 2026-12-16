<p align="center">
  <img src="docs/omafeeds-banner.jpg" alt="Omafeeds — An RSS reader for Omarchy · Made with Omarchy" width="100%" />
</p>

<p align="center">
  <a href="https://omarchy.org"><img src="https://img.shields.io/badge/Made%20with-Omarchy-7aa2f7?style=for-the-badge&logo=archlinux&logoColor=white" alt="Made with Omarchy" /></a>
  <img src="https://img.shields.io/badge/Built%20with-Rust%20%2B%20GPUI-bb9af7?style=for-the-badge&logo=rust&logoColor=white" alt="Rust + GPUI" />
  <img src="https://img.shields.io/badge/Wayland%20%2B%20X11-Native-9ece6a?style=for-the-badge&logo=linux&logoColor=white" alt="Wayland + X11 Native" />
  <img src="https://img.shields.io/badge/License-MIT-e0af68?style=for-the-badge" alt="MIT License" />
</p>

<p align="center">
  <strong>An RSS reader for <a href="https://omarchy.org">Omarchy</a>.</strong><br/>
  A daily front page, the story you open, and the feeds in your sidebar. You click through it. The bar chip only jumps back into the app.
</p>

---

<p align="center">
  <img src="docs/omafeeds-screenshot-1080p.png" alt="Omafeeds 1080p Desktop Screenshot" width="100%" />
</p>

## The daily front page

Omafeeds opens on a page of what your feeds published.

- **Lead story and top stories.** When several sites cover the same thing, they fold into one card. The other outlets sit underneath it.
- **Compare.** On a card with more than one source, Compare shows where they agree, where they differ, and what is missing.
- **Find connections.** From the front page, this lists links across categories and pairs of stories that argue opposite sides.
- **Breaking.** A column of the newest items, with Sync. Hide it when you want the page quiet.
- **Today, 48h, and 7d.** Narrow the edition, or open an older one from Editions.

## Reading a story

Open a story from the front page, the sidebar, or All Articles.

- **Title list, magazine, cards, and the full post.** Switch from the view controls in the window.
- **The article itself.** A short feed teaser can be replaced with the full page. One click returns to the feed text.
- **Video.** YouTube, Vimeo, PeerTube, and HTML5 clips open in a floating window.
- **The agent you already use.** Summarize, takeaways, and questions go to whichever Omarchy agent is installed.

Related stories from your own library show up under the one you are reading.

## Research

Open Research on a post. The agent splits it into topics, brings in related stories from your library, and keeps a summary on the page as you add a topic or a source.

## Feeds

The sidebar is the library: All Articles, Unread, Starred, Read Later, and each subscription, grouped by category.

- **Discover.** Starter packs, a YouTube shelf, and topic hubs. Follow a feed from the card.
- **Storylines.** A thread that continues across days. Pin one in the sidebar and see what changed.
- **Quiet and repair.** Mute a noisy topic, and fix a feed that stopped updating, from Settings.

Colors, type size, and corner radius follow the Omarchy theme you already use.

## On the bar

`mtd3v.omafeeds` is a status chip for this app. It shows how many stories are unread or breaking, and a short card of the top few. Click a story and it opens in Omafeeds. It is not a separate reader.

Install and configure it from **Settings → Top Bar**.

## Morning brief

A user timer can sync feeds and post the daily brief before you open the app:

```bash
omafeeds service enable --at 07:00
```

## Shortcuts

The buttons do these. The keys are optional.

| Input | Action |
| --- | --- |
| `Ctrl + K` | Open Command Palette |
| `J` / `N` / `↓` | Next article |
| `K` / `↑` | Previous article |
| `M` | Toggle read / unread |
| `S` | Star / unstar article |
| `L` | Save to Read Later |
| `F` | Fetch full article |
| `P` | Play video in floating window |
| `V` | Open original article in browser |
| `I` | AI summarize current article |
| `Z` | Toggle Focus Reading Mode |
| `1` / `2` / `3` / `4` | Switch view: List / Magazine / Cards / Full Post |
| `R` | Refresh all feeds |
| `Shift + A` | Mark all read in current view |
| `/` or `Ctrl + F` | Focus search |
| `A` | Subscribe to new feed (with URL autodiscovery) |
| `G` then `A` / `U` / `S` | Go to All / Unread / Starred |
| `G` then `D` / `B` / `L` / `R` | Go to Discover / Omafeeds Daily / Storylines / Research |
| `Alt + ←` / `→` or Mouse Back/Fwd | Navigate history back / forward |
| Right-Click | Context menu (feeds, stories, reader) |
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
omafeeds import-opml <file>                   # Subscribe to feeds from an OPML file
omafeeds export-opml                          # Print subscriptions as OPML 2.0 XML
```

## Build & Test

```bash
./bin/test
./bin/build
```

## Made with Omarchy

Omafeeds is a desktop app for [Omarchy](https://omarchy.org). It follows the theme you already use, and it can ask the Omarchy agent you already run. The bar chip only opens the app.

> Social preview graphic included at [`docs/omafeeds-social-preview.jpg`](docs/omafeeds-social-preview.jpg) for GitHub repository settings.
