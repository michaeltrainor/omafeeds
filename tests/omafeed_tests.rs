use std::fs;
use std::os::unix::fs::PermissionsExt;

use omafeed::agent::{
    extract_json_array, parse_daily_brief_json, parse_suggested_feeds_json, run_agent_prompt,
    search_feeds_with_agent,
};
use omafeed::config::UserSettings;
use omafeed::feeds::{
    extract_feed_links_from_html, parse_content_blocks, parse_feed_bytes,
};
use omafeed::models::{
    Article, ContentBlock, DailyBriefEdition, NavTarget, PresentationMode, SortOrder,
};
use omafeed::storage::Storage;
use omafeed::theme::{OmarchyTheme, parse_colors_toml, read_shell_base_font_size};
use tempfile::TempDir;

#[test]
fn theme_parses_quoted_bare_and_commented_colors_toml() {
    let toml = r##"
        mode = "dark"
        background = "#1a1b26"   # main bg
        foreground = #c0caf5     # bare hex with comment
        accent = '#ffd60a'       # single-quoted bright yellow
        red = "#f7768e"
    "##;
    let (mode, map) = parse_colors_toml(toml);
    assert_eq!(mode.as_deref(), Some("dark"));
    assert_eq!(map.get("background"), Some(&0x1a1b26));
    assert_eq!(map.get("foreground"), Some(&0xc0caf5));
    assert_eq!(map.get("accent"), Some(&0xffd60a));
    assert_eq!(map.get("red"), Some(&0xf7768e));

    let theme = OmarchyTheme::from_toml_str(toml, true, 8.0, 14.0, "Tokyo Night".into());
    assert!(!theme.is_light);
    assert_eq!(theme.rounding, 8.0);
    assert_eq!(theme.base_font_size, 14.0);
    // Bright yellow accent must get dark foreground text for readability.
    assert!(theme.accent_fg.l < 0.2);

    // Light theme detection when background is bright.
    let light_toml = r##"
        mode = "light"
        background = "#eff1f5"
        foreground = "#4c4f69"
        accent = "#1e66f5"
    "##;
    let light = OmarchyTheme::from_toml_str(light_toml, true, 0.0, 12.0, "Catppuccin Latte".into());
    assert!(light.is_light);
    // Dark blue accent must get bright foreground text.
    assert!(light.accent_fg.l > 0.85);
}

#[test]
fn shell_toml_base_font_size_parses() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("shell.toml");
    fs::write(&path, "[font]\nbase-size = 14\n").unwrap();
    assert_eq!(read_shell_base_font_size(&path), Some(14.0));
}

#[test]
fn parses_rss_and_atom_feeds_and_extracts_blocks_and_images() {
    let rss = br#"<?xml version="1.0" encoding="UTF-8"?>
    <rss version="2.0">
      <channel>
        <title>Omarchy Dispatch</title>
        <link>https://example.org</link>
        <description>Desktop engineering news</description>
        <item>
          <guid>post-1</guid>
          <title>GPUI Meets Wayland</title>
          <link>https://example.org/gpui</link>
          <description><![CDATA[
            <h2>Fast Rendering</h2>
            <p>GPUI renders at 120fps on Linux.</p>
            <blockquote>Clean pixels matter.</blockquote>
            <pre>cargo build --release</pre>
            <ul><li>Zero lag</li><li>Crisp type</li></ul>
            <p><img src="/hero.jpg" alt="Hero"/></p>
          ]]></description>
        </item>
      </channel>
    </rss>"#;

    let fetched = parse_feed_bytes(rss, "https://example.org/rss.xml").unwrap();
    assert_eq!(fetched.title, "Omarchy Dispatch");
    assert_eq!(fetched.articles.len(), 1);
    let art = &fetched.articles[0];
    assert_eq!(art.title, "GPUI Meets Wayland");
    assert_eq!(
        art.image_url.as_deref(),
        Some("https://example.org/hero.jpg")
    );

    let blocks = parse_content_blocks(&art.content_html, &art.content_text, Some(&art.url));
    assert!(blocks.iter().any(|b| matches!(b, ContentBlock::Heading { level: 2, text } if text == "Fast Rendering")));
    assert!(blocks.iter().any(|b| matches!(b, ContentBlock::Quote(q) if q.contains("Clean pixels"))));
    assert!(blocks.iter().any(|b| matches!(b, ContentBlock::Code(c) if c.contains("cargo build"))));
    assert!(blocks.iter().any(|b| matches!(b, ContentBlock::ListItem(l) if l == "Zero lag")));
}

#[test]
fn autodiscovers_feed_links_from_html() {
    let html = r#"<!doctype html><html><head>
        <link rel="alternate" type="application/rss+xml" title="RSS" href="/feed.xml" />
        <link rel="alternate" type="application/atom+xml" title="Atom" href="https://blog.example.org/atom.xml" />
        <link rel="stylesheet" href="/style.css" />
    </head><body></body></html>"#;

    let links = extract_feed_links_from_html(html, "https://blog.example.org/post/1");
    assert_eq!(
        links,
        vec![
            "https://blog.example.org/feed.xml".to_string(),
            "https://blog.example.org/atom.xml".to_string(),
        ]
    );
}

#[test]
fn storage_handles_feeds_articles_flags_search_ai_and_opml_roundtrip() {
    let db = Storage::open_in_memory().unwrap();
    assert!(db.seed_defaults_if_first_run().unwrap());
    assert!(!db.seed_defaults_if_first_run().unwrap());

    let catalog = db.list_catalog(None, "").unwrap();
    assert!(catalog.len() >= 25);

    let rss = br#"<?xml version="1.0" encoding="UTF-8"?>
    <rss version="2.0"><channel><title>Rust Weekly</title><link>https://rust.example</link>
      <item><guid>a1</guid><title>Async Traits Land</title><link>https://rust.example/1</link><description>Great news for Rust devs.</description></item>
      <item><guid>a2</guid><title>GPUI 0.3 Released</title><link>https://rust.example/2</link><description>GPU UI toolkit updates.</description></item>
    </channel></rss>"#;
    let parsed = parse_feed_bytes(rss, "https://rust.example/rss.xml").unwrap();
    let feed_id = db
        .add_feed(
            &parsed.title,
            &parsed.url,
            &parsed.site_url,
            "Programming & Rust",
            "",
            None,
        )
        .unwrap();

    assert_eq!(db.upsert_articles(feed_id, &parsed.articles).unwrap(), 2);
    // Re-upserting same GUIDs does not duplicate.
    assert_eq!(db.upsert_articles(feed_id, &parsed.articles).unwrap(), 0);

    let found = db
        .query_articles(&NavTarget::Feed(feed_id), false, "GPUI", SortOrder::NewestFirst, 50)
        .unwrap();
    assert_eq!(found.len(), 1);
    let art_id = found[0].id;

    // Star, read later, mark read, AI summary persistence.
    assert!(db.toggle_article_starred(art_id).unwrap());
    assert!(db.toggle_article_read_later(art_id).unwrap());
    db.set_article_read(art_id, true).unwrap();
    db.save_article_ai_summary(art_id, "GPUI 0.3 brings fast rendering.").unwrap();

    let starred = db
        .query_articles(&NavTarget::Starred, false, "", SortOrder::NewestFirst, 50)
        .unwrap();
    assert_eq!(starred.len(), 1);
    assert_eq!(
        starred[0].ai_summary.as_deref(),
        Some("GPUI 0.3 brings fast rendering.")
    );
    assert!(starred[0].is_read);

    // Mark all read in feed marks the remaining article read too.
    assert_eq!(db.mark_all_read(&NavTarget::Feed(feed_id)).unwrap(), 1);
    let unread = db
        .query_articles(&NavTarget::Feed(feed_id), true, "", SortOrder::NewestFirst, 50)
        .unwrap();
    assert!(unread.is_empty());

    // Digest persistence.
    let digest = db
        .save_digest("Morning Briefing", "TOP HEADLINES\n- GPUI 0.3", "agy")
        .unwrap();
    assert_eq!(digest.agent_name, "agy");
    assert_eq!(db.list_digests(5).unwrap().len(), 1);

    // OPML export -> import into a fresh database preserves categories and URLs.
    let opml = db.export_opml().unwrap();
    assert!(opml.contains("https://rust.example/rss.xml"));
    assert!(opml.contains("Programming &amp; Rust"));

    let db2 = Storage::open_in_memory().unwrap();
    let imported = db2.import_opml(&opml).unwrap();
    assert!(imported >= 1);
    let feeds2 = db2.list_feeds().unwrap();
    let rust_feed = feeds2
        .iter()
        .find(|f| f.url == "https://rust.example/rss.xml")
        .unwrap();
    assert_eq!(rust_feed.category, "Programming & Rust");
}

#[test]
fn settings_save_and_load_atomically() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("settings.toml");
    let mut settings = UserSettings::default();
    settings.default_view = PresentationMode::Cards;
    settings.preferred_agent = "agy".into();
    settings.reader_font_size = 17.0;
    settings.save_to(&path).unwrap();

    let loaded = UserSettings::load_from(&path).unwrap();
    assert_eq!(loaded.default_view, PresentationMode::Cards);
    assert_eq!(loaded.preferred_agent, "agy");
    assert_eq!(loaded.reader_font_size, 17.0);
}

#[test]
fn parses_agent_json_even_inside_markdown_fences_and_runs_custom_agent() {
    let fenced = r#"Sure! Here are great feeds:
```json
[
  {
    "title": "Wayland Weekly",
    "url": "https://wayland.example/rss.xml",
    "site_url": "https://wayland.example",
    "category": "Linux & Open Source",
    "description": "Weekly compositor updates.",
    "tags": ["Wayland", "Hyprland"]
  }
]
```
Hope that helps!"#;

    assert!(extract_json_array(fenced).is_some());
    let parsed = parse_suggested_feeds_json(fenced, "General", "agy").unwrap();
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].title, "Wayland Weekly");
    assert_eq!(parsed[0].source, "agent:agy");
    assert_eq!(parsed[0].tags, vec!["wayland", "hyprland"]);

    // End-to-end test using a fake agent script in a temp directory.
    let dir = TempDir::new().unwrap();
    let script = dir.path().join("mock-agent.sh");
    fs::write(
        &script,
        r#"#!/bin/sh
cat <<'EOF'
[{"title":"Mock Feed","url":"https://mock.example/feed.xml","site_url":"https://mock.example","category":"AI & Machine Learning","description":"Curated by mock agent","tags":["ai","rss"]}]
EOF
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

    let mut settings = UserSettings::default();
    settings.preferred_agent = "custom".into();
    settings.custom_agent_command = format!("{} {{prompt}}", script.display());
    settings.auto_verify_agent_feeds = false;

    let (agent_id, raw) = run_agent_prompt(&settings, "hello").unwrap();
    assert_eq!(agent_id, "custom");
    assert!(raw.contains("Mock Feed"));

    let (agent_id2, feeds) = search_feeds_with_agent(&settings, "ai", 3).unwrap();
    assert_eq!(agent_id2, "custom");
    assert_eq!(feeds.len(), 1);
    assert_eq!(feeds[0].title, "Mock Feed");
}

#[test]
fn parses_grok_structured_json_envelope_and_persists_to_catalog() {
    let grok_envelope = r#"{
      "text": "{\"feeds\":[{\"title\":\"Rust Blog\",\"url\":\"https://blog.rust-lang.org/feed.xml\",\"site_url\":\"https://blog.rust-lang.org/\",\"category\":\"Programming & Software\",\"description\":\"Official Rust blog.\",\"tags\":[\"Rust\",\"Official\"]}]}",
      "stopReason": "end_turn",
      "is_error": false,
      "structuredOutput": {
        "feeds": [
          {
            "title": "Rust Blog",
            "url": "https://blog.rust-lang.org/feed.xml",
            "site_url": "https://blog.rust-lang.org/",
            "category": "Programming & Software",
            "description": "Official Rust blog.",
            "tags": ["Rust", "Official"]
          },
          {
            "title": "Boiling Steam",
            "url": "https://boilingsteam.com/feed/",
            "site_url": "https://boilingsteam.com/",
            "category": "",
            "description": "Linux gaming news.",
            "tags": ["Linux", "Gaming"]
          }
        ]
      },
      "structured_output": {
        "feeds": [
          {
            "title": "Rust Blog",
            "url": "https://blog.rust-lang.org/feed.xml",
            "site_url": "https://blog.rust-lang.org/",
            "category": "Programming & Software",
            "description": "Official Rust blog.",
            "tags": ["Rust", "Official"]
          },
          {
            "title": "Boiling Steam",
            "url": "https://boilingsteam.com/feed/",
            "site_url": "https://boilingsteam.com/",
            "category": "",
            "description": "Linux gaming news.",
            "tags": ["Linux", "Gaming"]
          }
        ]
      }
    }"#;

    let parsed = parse_suggested_feeds_json(grok_envelope, "Discovered", "grok").unwrap();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].title, "Rust Blog");
    assert_eq!(parsed[0].url, "https://blog.rust-lang.org/feed.xml");
    assert_eq!(parsed[0].site_url, "https://blog.rust-lang.org/");
    assert_eq!(parsed[0].category, "Programming & Software");
    assert_eq!(parsed[0].tags, vec!["rust", "official"]);
    assert_eq!(parsed[0].source, "agent:grok");
    // Empty category falls back to default_category.
    assert_eq!(parsed[1].category, "Discovered");

    // Verify catalog storage accepts and searches the parsed entries cleanly.
    let db = Storage::open_in_memory().unwrap();
    let inserted = db.upsert_catalog_entries(&parsed).unwrap();
    assert_eq!(inserted, 2);
    let hits = db.list_catalog(Some("Programming & Software"), "Rust Blog").unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].source, "agent:grok");

    // Direct {"feeds": [...]} object wrapped in prose/fences also parses.
    let wrapped_obj = "Here you go:\n```json\n{\"feeds\":[{\"title\":\"LWN\",\"url\":\"https://lwn.net/headlines/rss\",\"site_url\":\"https://lwn.net\",\"category\":\"Linux & Open Source\",\"description\":\"Kernel news\",\"tags\":[\"linux\"]}]}\n```";
    let parsed_obj = parse_suggested_feeds_json(wrapped_obj, "Discovered", "grok").unwrap();
    assert_eq!(parsed_obj.len(), 1);
    assert_eq!(parsed_obj[0].title, "LWN");

    // Grok error envelope surfaces the agent error cleanly.
    let err_envelope = r#"{"is_error": true, "result": "Not signed in"}"#;
    let err = parse_suggested_feeds_json(err_envelope, "Discovered", "grok").unwrap_err();
    assert!(err.to_string().contains("Not signed in"));
}

#[test]
fn parses_and_deduplicates_structured_daily_brief_from_grok_envelope() {
    let now = chrono::Utc::now();
    let make_article = |id: i64, feed: &str, cat: &str, title: &str, url: &str| Article {
        id,
        feed_id: id,
        feed_title: feed.into(),
        feed_category: cat.into(),
        guid: format!("guid-{id}"),
        title: title.into(),
        url: url.into(),
        author: None,
        summary: format!("Summary for {title}"),
        content_html: String::new(),
        content_text: format!("Body for {title}"),
        image_url: Some(format!("https://img.example/{id}.jpg")),
        published_at: now,
        is_read: false,
        is_starred: false,
        is_read_later: false,
        ai_summary: None,
        ai_takeaways: None,
    };

    let articles = vec![
        make_article(10, "Ars Technica", "Tech & Gadgets", "Linux 7.0 Released", "https://ars.example/linux-7"),
        make_article(11, "Phoronix", "Linux & Open Source", "Linux 7.0 Kernel Launches Today", "https://phoronix.example/linux-7"),
        make_article(12, "LWN.net", "Linux & Open Source", "Linux 7.0 Highlights", "https://lwn.example/linux-7"),
        make_article(20, "Zed Blog", "Programming & Software", "GPUI 0.4 Performance", "https://zed.example/gpui-04"),
        make_article(30, "Quanta Magazine", "Science & Research", "New Prime Gap Bound", "https://quanta.example/primes"),
    ];

    let grok_envelope = r#"{
      "is_error": false,
      "structured_output": {
        "edition_summary": "Linux 7.0 headlines today alongside Rust UI performance gains and math breakthroughs.",
        "lead_story": {
          "article_id": 10,
          "headline": "Linux 7.0 Arrives With Major Scheduler Upgrades",
          "summary": "The new kernel release brings broad hardware support and scheduling improvements.",
          "why_it_matters": "Desktop Linux responsiveness improves out of the box.",
          "duplicate_article_ids": [11, 12, 9999]
        },
        "top_stories": [
          {
            "article_id": 11,
            "headline": "Duplicate that must be dropped",
            "summary": "Already merged into lead story.",
            "why_it_matters": "",
            "duplicate_article_ids": []
          },
          {
            "article_id": 20,
            "headline": "GPUI 0.4 Cuts Frame Times in Half",
            "summary": "GPU text and layout batching speeds up Linux rendering.",
            "why_it_matters": "Native Rust apps feel even snappier on Wayland.",
            "duplicate_article_ids": []
          }
        ],
        "sections": [
          {
            "title": "Science & Ideas",
            "stories": [
              {
                "article_id": 30,
                "headline": "Mathematicians Tighten Prime Gap Bounds",
                "summary": "A new analytic technique narrows the distance between consecutive primes.",
                "why_it_matters": "Advances number theory methods.",
                "duplicate_article_ids": []
              }
            ]
          }
        ],
        "deep_reads": []
      }
    }"#;

    let edition = parse_daily_brief_json(grok_envelope, &articles).unwrap();
    assert_eq!(edition.duplicates_filtered, 2);
    assert_eq!(edition.total_articles_considered, 5);

    let lead = edition.lead_story.as_ref().unwrap();
    assert_eq!(lead.article_id, 10);
    assert_eq!(lead.source_name, "Ars Technica");
    assert_eq!(lead.url, "https://ars.example/linux-7");
    assert_eq!(lead.image_url.as_deref(), Some("https://img.example/10.jpg"));
    assert_eq!(lead.also_covered_by.len(), 2);
    assert_eq!(lead.also_covered_by[0].source_name, "Phoronix");
    assert_eq!(lead.also_covered_by[1].source_name, "LWN.net");

    // Article 11 was already merged into lead_story, so top_stories must only have article 20.
    assert_eq!(edition.top_stories.len(), 1);
    assert_eq!(edition.top_stories[0].article_id, 20);
    assert_eq!(edition.sections.len(), 1);
    assert_eq!(edition.sections[0].stories[0].article_id, 30);

    // Serialization round-trip + legacy plain-text fallback detection.
    let json_str = serde_json::to_string(&edition).unwrap();
    let parsed_back = DailyBriefEdition::from_digest_content(&json_str).unwrap();
    assert_eq!(parsed_back, edition);
    assert!(DailyBriefEdition::from_digest_content("TOP HEADLINES\n- Plain text").is_none());
}

#[test]
fn parses_community_opml_directory_and_prunes_dead_urls() {
    let opml = r#"<?xml version="1.0" encoding="UTF-8"?>
    <opml version="1.0">
      <body>
        <outline text="Engineering">
          <outline text="Stripe Blog" title="Stripe Engineering" type="rss" xmlUrl="https://stripe.com/blog/feed.rss" htmlUrl="https://stripe.com/blog" />
          <outline text="Duplicate Stripe" type="rss" xmlUrl="https://stripe.com/blog/feed.rss/" />
          <outline text="Dead Feed" type="rss" xmlUrl="https://dead.example/rss.xml" />
          <outline text="Invalid Scheme" type="rss" xmlUrl="ftp://bad.example/rss.xml" />
        </outline>
      </body>
    </opml>"#;

    let entries = omafeed::catalog::parse_opml_catalog_entries(
        opml,
        "Programming & Software",
        &["engineering"],
        "engineering-blogs",
    );
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].title, "Stripe Engineering");
    assert_eq!(entries[0].source, "directory:engineering-blogs");
    assert!(!entries[0].verified);

    let db = Storage::open_in_memory().unwrap();
    assert_eq!(db.upsert_catalog_entries(&entries).unwrap(), 2);
    assert_eq!(
        db.delete_catalog_urls(&["https://dead.example/rss.xml".into()])
            .unwrap(),
        1
    );
    let remaining = db.list_catalog(Some("Programming & Software"), "").unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].url, "https://stripe.com/blog/feed.rss");
}

#[test]
fn reader_shortcuts_do_not_capture_typing_in_text_inputs() {
    use gpui::{KeyBinding, KeyContext, Keymap, Keystroke};

    let reader = Some("Reader && !TextInput");
    let mut keymap = Keymap::default();
    keymap.add_bindings([
        KeyBinding::new("j", omafeed::ui::app::NextArticle, reader),
        KeyBinding::new("a", omafeed::ui::app::OpenAddFeed, reader),
        KeyBinding::new("g a", omafeed::ui::app::GoAllArticles, reader),
        KeyBinding::new("/", omafeed::ui::app::FocusSearch, reader),
        KeyBinding::new("shift-a", omafeed::ui::app::MarkAllRead, reader),
        KeyBinding::new("?", omafeed::ui::app::ToggleShortcuts, reader),
        KeyBinding::new("1", omafeed::ui::app::ViewTitleList, reader),
    ]);

    let mut reader_ctx = KeyContext::default();
    reader_ctx.add("Reader");

    let mut input_ctx = KeyContext::default();
    input_ctx.add("TextInput");

    // Outside a TextInput: reader shortcuts match and `g` starts a chord.
    let stack_reader = vec![reader_ctx.clone()];
    let (m_j, _) = keymap.bindings_for_input(&[Keystroke::parse("j").unwrap()], &stack_reader);
    assert_eq!(m_j.len(), 1);
    let (_, p_g) = keymap.bindings_for_input(&[Keystroke::parse("g").unwrap()], &stack_reader);
    assert!(p_g);

    // Inside a TextInput (nested under Reader): NONE of these keys may match or pend.
    let stack_input = vec![reader_ctx, input_ctx];
    for key in ["j", "a", "g", "/", "shift-a", "?", "1"] {
        let (matched, pending) =
            keymap.bindings_for_input(&[Keystroke::parse(key).unwrap()], &stack_input);
        assert!(
            matched.is_empty() && !pending,
            "key '{key}' must not be captured while TextInput is focused"
        );
    }
}

#[test]
fn curated_catalog_is_rich_unique_and_searchable() {
    use std::collections::{HashMap, HashSet};

    let categories = omafeed::catalog::all_catalog_categories();
    let entries = omafeed::catalog::curated_catalog();

    assert!(categories.len() >= 25, "expected at least 25 topic categories");
    assert!(entries.len() >= 150, "expected at least 150 curated feeds");

    let mut seen_urls = HashSet::new();
    let mut per_category: HashMap<&str, usize> = HashMap::new();
    for entry in &entries {
        assert!(
            entry.url.starts_with("http://") || entry.url.starts_with("https://"),
            "invalid url: {}",
            entry.url
        );
        assert!(
            seen_urls.insert(entry.url.to_lowercase()),
            "duplicate catalog URL: {}",
            entry.url
        );
        *per_category.entry(entry.category.as_str()).or_insert(0) += 1;
    }

    for cat in &categories {
        let count = per_category.get(cat).copied().unwrap_or(0);
        assert!(
            count >= 5,
            "category '{cat}' has only {count} feeds (expected >= 5)"
        );
    }

    // Verify tag and keyword search work through SQLite Storage.
    let db = Storage::open_in_memory().unwrap();
    db.seed_defaults_if_first_run().unwrap();

    let rust_hits = db.list_catalog(None, "#rust").unwrap();
    assert!(rust_hits.len() >= 2);
    let cooking_hits = db.list_catalog(Some("Food & Cooking"), "").unwrap();
    assert!(cooking_hits.len() >= 5);
    let space_hits = db.list_catalog(None, "nasa").unwrap();
    assert!(space_hits.len() >= 1);
}

#[test]
fn detects_youtube_vimeo_peertube_and_html5_videos_in_content_blocks() {
    use omafeed::models::VideoProvider;
    use omafeed::video::detect_video_url;

    // Canonical URL + thumbnail synthesis across YouTube URL shapes.
    for raw in [
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ&t=42s",
        "https://youtu.be/dQw4w9WgXcQ",
        "https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ",
        "https://www.youtube.com/shorts/dQw4w9WgXcQ",
        "https://m.youtube.com/live/dQw4w9WgXcQ",
    ] {
        let v = detect_video_url(raw, None, None).expect(raw);
        assert_eq!(v.provider, VideoProvider::YouTube);
        assert_eq!(v.url, "https://www.youtube.com/watch?v=dQw4w9WgXcQ");
        assert_eq!(
            v.thumbnail_url.as_deref(),
            Some("https://i.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg")
        );
    }

    // Vimeo and PeerTube URLs.
    let vimeo = detect_video_url("https://player.vimeo.com/video/123456789?h=abc", None, None)
        .unwrap();
    assert_eq!(vimeo.provider, VideoProvider::Vimeo);
    assert_eq!(vimeo.url, "https://vimeo.com/123456789");

    let peertube = detect_video_url(
        "https://tilvids.com/videos/embed/9c9de5e8-0a1e-484a-b099-e80766180a6d",
        Some("PeerTube Talk".into()),
        None,
    )
    .unwrap();
    assert_eq!(peertube.provider, VideoProvider::PeerTube);
    assert_eq!(
        peertube.url,
        "https://tilvids.com/videos/watch/9c9de5e8-0a1e-484a-b099-e80766180a6d"
    );
    assert_eq!(peertube.title.as_deref(), Some("PeerTube Talk"));

    // HTML embeds: iframe (YouTube + Vimeo), HTML5 <video><source>, and linked thumbnail deduplication.
    let html = r#"
        <p>Intro paragraph.</p>
        <iframe src="https://www.youtube.com/embed/abcDEF12345" title="GPUI Demo"></iframe>
        <p><a href="https://youtu.be/abcDEF12345"><img src="https://i.ytimg.com/vi/abcDEF12345/hqdefault.jpg" alt="dup"/></a></p>
        <p><iframe src="https://player.vimeo.com/video/76979871" title="Vimeo Reel"></iframe></p>
        <video poster="/thumbs/clip.jpg" title="Local Clip">
            <source src="/media/clip.mp4" type="video/mp4" />
        </video>
    "#;
    let blocks = parse_content_blocks(html, "", Some("https://blog.example.org/post/1"));
    let videos: Vec<_> = blocks
        .iter()
        .filter_map(|b| match b {
            ContentBlock::Video {
                url,
                thumbnail_url,
                title,
                provider,
            } => Some((url.as_str(), thumbnail_url.as_deref(), title.as_deref(), *provider)),
            _ => None,
        })
        .collect();

    assert_eq!(videos.len(), 3, "expected 3 deduplicated video blocks, got: {videos:?}");
    assert_eq!(
        videos[0],
        (
            "https://www.youtube.com/watch?v=abcDEF12345",
            Some("https://i.ytimg.com/vi/abcDEF12345/hqdefault.jpg"),
            Some("GPUI Demo"),
            VideoProvider::YouTube,
        )
    );
    assert_eq!(
        videos[1],
        (
            "https://vimeo.com/76979871",
            None,
            Some("Vimeo Reel"),
            VideoProvider::Vimeo,
        )
    );
    assert_eq!(
        videos[2],
        (
            "https://blog.example.org/media/clip.mp4",
            Some("https://blog.example.org/thumbs/clip.jpg"),
            Some("Local Clip"),
            VideoProvider::Direct,
        )
    );
    // The linked YouTube thumbnail image must not also be emitted as a duplicate Image block.
    assert!(
        !blocks.iter().any(|b| matches!(b, ContentBlock::Image { .. })),
        "linked video thumbnail should not duplicate as Image block"
    );
}

#[test]
fn parses_youtube_atom_and_rss_video_enclosures_into_video_blocks() {
    use omafeed::models::VideoProvider;

    let yt_atom = br#"<?xml version="1.0" encoding="UTF-8"?>
    <feed xmlns:yt="http://www.youtube.com/xml/schemas/2015"
          xmlns:media="http://search.yahoo.com/mrss/"
          xmlns="http://www.w3.org/2005/Atom">
      <title>Omarchy Channel</title>
      <link rel="alternate" href="https://www.youtube.com/channel/UC1234567890123456789012"/>
      <entry>
        <id>yt:video:xyz98765432</id>
        <title>Building Omafeed in GPUI</title>
        <link rel="alternate" href="https://www.youtube.com/watch?v=xyz98765432"/>
        <media:group>
          <media:title>Building Omafeed in GPUI</media:title>
          <media:content url="https://www.youtube.com/v/xyz98765432?version=3" type="application/x-shockwave-flash"/>
          <media:thumbnail url="https://i1.ytimg.com/vi/xyz98765432/hqdefault.jpg"/>
          <media:description>Walkthrough of GPU-accelerated RSS reading on Linux.</media:description>
        </media:group>
      </entry>
    </feed>"#;

    let fetched = parse_feed_bytes(
        yt_atom,
        "https://www.youtube.com/feeds/videos.xml?channel_id=UC1234567890123456789012",
    )
    .unwrap();
    assert_eq!(fetched.articles.len(), 1);
    let art = &fetched.articles[0];
    assert!(art.content_text.contains("GPU-accelerated RSS"));
    assert_eq!(
        art.image_url.as_deref(),
        Some("https://i1.ytimg.com/vi/xyz98765432/hqdefault.jpg")
    );

    let blocks = parse_content_blocks(&art.content_html, &art.content_text, Some(&art.url));
    let video_blocks: Vec<_> = blocks
        .iter()
        .filter(|b| matches!(b, ContentBlock::Video { .. }))
        .collect();
    assert_eq!(video_blocks.len(), 1, "YouTube Atom entry must emit exactly 1 video block");
    assert!(matches!(
        video_blocks[0],
        ContentBlock::Video {
            url,
            provider: VideoProvider::YouTube,
            ..
        } if url == "https://www.youtube.com/watch?v=xyz98765432"
    ));

    // Standard RSS <enclosure type="video/mp4">
    let rss = br#"<?xml version="1.0" encoding="UTF-8"?>
    <rss version="2.0"><channel>
      <title>Video Podcast</title>
      <link>https://cast.example.org</link>
      <item>
        <guid>ep-1</guid>
        <title>Episode 1</title>
        <link>https://cast.example.org/ep1</link>
        <description>Show notes for episode 1.</description>
        <enclosure url="https://cdn.example.org/ep1.mp4" length="12345" type="video/mp4"/>
      </item>
    </channel></rss>"#;

    let cast = parse_feed_bytes(rss, "https://cast.example.org/feed.xml").unwrap();
    let ep = &cast.articles[0];
    let ep_blocks = parse_content_blocks(&ep.content_html, &ep.content_text, Some(&ep.url));
    assert!(ep_blocks.iter().any(|b| matches!(
        b,
        ContentBlock::Video {
            url,
            provider: VideoProvider::Direct,
            ..
        } if url == "https://cdn.example.org/ep1.mp4"
    )));
}

#[test]
fn discovers_youtube_channel_and_playlist_rss_feeds() {
    use omafeed::video::{extract_youtube_feed_url_from_html, youtube_feed_url_from_url};

    assert_eq!(
        youtube_feed_url_from_url("https://www.youtube.com/channel/UC_x5XG1OV2P6uZZ5FSM9Ttw/videos")
            .as_deref(),
        Some("https://www.youtube.com/feeds/videos.xml?channel_id=UC_x5XG1OV2P6uZZ5FSM9Ttw")
    );
    assert_eq!(
        youtube_feed_url_from_url("https://m.youtube.com/playlist?list=PL12345_abc").as_deref(),
        Some("https://www.youtube.com/feeds/videos.xml?playlist_id=PL12345_abc")
    );
    assert_eq!(youtube_feed_url_from_url("https://example.com/channel/UC123456789012"), None);

    let handle_html_meta = r#"<html><head>
        <meta itemprop="channelId" content="UC_x5XG1OV2P6uZZ5FSM9Ttw" />
    </head><body></body></html>"#;
    assert_eq!(
        extract_youtube_feed_url_from_html(handle_html_meta).as_deref(),
        Some("https://www.youtube.com/feeds/videos.xml?channel_id=UC_x5XG1OV2P6uZZ5FSM9Ttw")
    );

    let handle_html_json = r#"<html><body><script>
        var ytInitialData = {"metadata":{"channelMetadataRenderer":{"externalId":"UCuAXFkgsw1L7xaCfnd5JJOw"}}};
    </script></body></html>"#;
    assert_eq!(
        extract_youtube_feed_url_from_html(handle_html_json).as_deref(),
        Some("https://www.youtube.com/feeds/videos.xml?channel_id=UCuAXFkgsw1L7xaCfnd5JJOw")
    );
}

#[test]
fn mpv_pip_args_and_player_fallback_and_cleanup() {
    use std::path::Path;
    use omafeed::models::VideoProvider;
    use omafeed::video::{LaunchOutcome, VideoBackends, VideoPlayer, build_mpv_pip_args};

    let args = build_mpv_pip_args(
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        Some("Demo Video"),
        Some(Path::new("/usr/bin/yt-dlp")),
    );
    assert!(args.iter().any(|a| a == "--hwdec=auto-safe"));
    assert!(args.iter().any(|a| a == "--ontop"));
    assert!(args.iter().any(|a| a == "--wayland-app-id=omafeed-pip"));
    assert!(args.iter().any(|a| a == "--script-opts=ytdl_hook-ytdl_path=/usr/bin/yt-dlp"));
    assert!(args.iter().any(|a| a == "--force-media-title=Demo Video"));
    assert_eq!(args[args.len() - 2], "--");
    assert_eq!(args[args.len() - 1], "https://www.youtube.com/watch?v=dQw4w9WgXcQ");

    // Missing mpv falls back cleanly to browser.
    let mut player = VideoPlayer::new();
    let missing = VideoBackends {
        mpv: None,
        yt_dlp: None,
    };
    assert!(matches!(
        player.play_with_backends(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            None,
            VideoProvider::YouTube,
            &missing
        ),
        LaunchOutcome::FallbackToBrowser { .. }
    ));

    // Missing yt-dlp for YouTube also falls back cleanly to browser.
    let no_ytdl = VideoBackends {
        mpv: Some("/usr/bin/mpv".into()),
        yt_dlp: None,
    };
    assert!(matches!(
        player.play_with_backends(
            "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
            None,
            VideoProvider::YouTube,
            &no_ytdl
        ),
        LaunchOutcome::FallbackToBrowser { .. }
    ));

    // Process spawn + clean stop reaping using /bin/sleep.
    let outcome = player.spawn_command(Path::new("sleep"), &["10".to_string()], "https://example.org/v.mp4");
    assert!(matches!(outcome, LaunchOutcome::Launched { .. }));
    assert_eq!(player.active_url(), Some("https://example.org/v.mp4"));
    assert!(player.stop());
    assert_eq!(player.active_url(), None);
    assert!(!player.stop());
}
