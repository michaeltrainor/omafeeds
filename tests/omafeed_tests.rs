use std::fs;
use std::os::unix::fs::PermissionsExt;

use omafeed::agent::{
    extract_json_array, parse_coverage_comparison_json, parse_daily_brief_json,
    parse_suggested_feeds_json, run_agent_prompt, run_coverage_comparison,
    search_feeds_with_agent,
};
use omafeed::config::UserSettings;
use omafeed::feeds::{
    extract_feed_links_from_html, parse_content_blocks, parse_feed_bytes,
};
use omafeed::models::{
    Article, BriefCoverage, BriefStory, ContentBlock, DailyBriefEdition, NavTarget,
    PresentationMode, SortOrder,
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
fn brief_story_cluster_helpers_and_cache_key_are_order_independent() {
    let story_a = BriefStory {
        article_id: 20,
        headline: "Kernel 7.0 Ships".into(),
        summary: "Summary".into(),
        why_it_matters: String::new(),
        source_name: "Ars Technica".into(),
        category: "Tech".into(),
        url: "https://ars.example/1".into(),
        image_url: None,
        published_label: "1h ago".into(),
        also_covered_by: vec![
            BriefCoverage {
                article_id: 10,
                source_name: "Phoronix".into(),
                title: "Linux 7.0".into(),
                url: "https://phoronix.example/1".into(),
            },
            BriefCoverage {
                article_id: 30,
                source_name: "LWN.net".into(),
                title: "7.0 Release".into(),
                url: "https://lwn.example/1".into(),
            },
            // Duplicate primary ID should be deduplicated
            BriefCoverage {
                article_id: 20,
                source_name: "Ars Technica".into(),
                title: "Duplicate".into(),
                url: "https://ars.example/1".into(),
            },
        ],
    };

    let story_b = BriefStory {
        article_id: 10,
        also_covered_by: vec![
            BriefCoverage {
                article_id: 30,
                source_name: "LWN.net".into(),
                title: "7.0 Release".into(),
                url: "https://lwn.example/1".into(),
            },
            BriefCoverage {
                article_id: 20,
                source_name: "Ars Technica".into(),
                title: "Kernel 7.0 Ships".into(),
                url: "https://ars.example/1".into(),
            },
        ],
        ..story_a.clone()
    };

    assert_eq!(story_a.source_count(), 3);
    assert_eq!(story_a.cluster_article_ids(), vec![20, 10, 30]);
    assert_eq!(story_a.coverage_cache_key(), "10,20,30");
    assert_eq!(story_a.coverage_cache_key(), story_b.coverage_cache_key());
}

#[test]
fn parses_coverage_comparison_from_grok_envelope_fences_and_errors() {
    let now = chrono::Utc::now();
    let make_article = |id: i64, feed: &str, title: &str, url: &str| Article {
        id,
        feed_id: id,
        feed_title: feed.into(),
        feed_category: "Linux & Open Source".into(),
        guid: format!("cmp-{id}"),
        title: title.into(),
        url: url.into(),
        author: None,
        summary: format!("Summary from {feed}"),
        content_html: String::new(),
        content_text: format!("Full reporting from {feed} on {title}."),
        image_url: None,
        published_at: now,
        is_read: false,
        is_starred: false,
        is_read_later: false,
        ai_summary: None,
        ai_takeaways: None,
    };

    let articles = vec![
        make_article(10, "Ars Technica", "Linux 7.0 Released", "https://ars.example/linux-7"),
        make_article(11, "Phoronix", "Linux 7.0 Benchmarks", "https://phoronix.example/linux-7"),
        make_article(12, "LWN.net", "Linux 7.0 Merge Window", "https://lwn.example/linux-7"),
    ];

    let grok_envelope = r#"{
      "is_error": false,
      "structured_output": {
        "story_headline": "Linux 7.0 Kernel Release",
        "consensus": [
          "Linus Torvalds tagged Linux 7.0 on schedule.",
          "The release introduces major scheduler and AMD/Intel driver updates.",
          "   "
        ],
        "unique_details": [
          {
            "source_name": "Phoronix",
            "details": ["Published 40-workload Ryzen 9 benchmark suite showing 12% gains."]
          },
          {
            "source_name": "LWN.net",
            "details": ["Detailed the internal Rust-for-Linux binder review debates."]
          },
          {
            "source_name": "EmptySource",
            "details": ["   "]
          }
        ],
        "framing_differences": [
          {
            "aspect": "Primary Focus",
            "comparison": "Consumer usability vs. raw hardware performance vs. kernel architecture.",
            "source_angles": [
              { "source_name": "Ars Technica", "angle": "Frames 7.0 around desktop responsiveness for everyday Linux users." },
              { "source_name": "Phoronix", "angle": "Focuses on quantitative gaming and server throughput benchmarks." },
              { "source_name": "LWN.net", "angle": "Highlights maintainer process and subsystem design tradeoffs." }
            ]
          }
        ]
      }
    }"#;

    let cmp = parse_coverage_comparison_json(grok_envelope, "Fallback Headline", &articles, "grok")
        .unwrap();
    assert_eq!(cmp.story_headline, "Linux 7.0 Kernel Release");
    assert_eq!(cmp.agent_name, "grok");
    assert_eq!(cmp.consensus.len(), 2);
    assert_eq!(cmp.sources.len(), 3);
    assert_eq!(cmp.unique_details.len(), 2);
    assert_eq!(cmp.unique_details[0].source_name, "Phoronix");
    assert_eq!(cmp.unique_details[0].article_id, Some(11));
    assert_eq!(cmp.unique_details[1].source_name, "LWN.net");
    assert_eq!(cmp.unique_details[1].article_id, Some(12));
    assert_eq!(cmp.framing_differences.len(), 1);
    assert_eq!(cmp.framing_differences[0].source_angles.len(), 3);

    // Markdown-fenced JSON with surrounding prose also parses cleanly.
    let fenced = r#"Here is the comparison:
```json
{
  "story_headline": "",
  "consensus": ["Both outlets confirm the 7.0 release date."],
  "unique_details": [],
  "framing_differences": []
}
```"#;
    let cmp2 =
        parse_coverage_comparison_json(fenced, "Fallback Headline", &articles, "claude").unwrap();
    assert_eq!(cmp2.story_headline, "Fallback Headline");
    assert_eq!(cmp2.consensus.len(), 1);

    // Grok error envelope surfaces the agent error cleanly.
    let err_env = r#"{"is_error": true, "result": "Rate limit exceeded"}"#;
    let err = parse_coverage_comparison_json(err_env, "H", &articles, "grok").unwrap_err();
    assert!(err.to_string().contains("Rate limit exceeded"));
}

#[test]
fn storage_loads_cluster_articles_and_caches_coverage_comparisons() {
    let db = Storage::open_in_memory().unwrap();
    let feed_a = db
        .add_feed("Ars Technica", "https://ars.example/rss", "", "Tech", "", None)
        .unwrap();
    let feed_b = db
        .add_feed("Phoronix", "https://phoronix.example/rss", "", "Linux", "", None)
        .unwrap();

    let rss_a = br#"<?xml version="1.0" encoding="UTF-8"?><rss version="2.0"><channel><title>Ars</title><link>https://ars.example</link>
      <item><guid>ars-1</guid><title>Linux 7.0 Arrives</title><link>https://ars.example/1</link><description>Ars coverage.</description></item>
    </channel></rss>"#;
    let rss_b = br#"<?xml version="1.0" encoding="UTF-8"?><rss version="2.0"><channel><title>Phoronix</title><link>https://phoronix.example</link>
      <item><guid>phx-1</guid><title>Linux 7.0 Benchmarks</title><link>https://phoronix.example/1</link><description>Phoronix benchmarks.</description></item>
    </channel></rss>"#;

    db.upsert_articles(feed_a, &parse_feed_bytes(rss_a, "https://ars.example/rss").unwrap().articles)
        .unwrap();
    db.upsert_articles(feed_b, &parse_feed_bytes(rss_b, "https://phoronix.example/rss").unwrap().articles)
        .unwrap();

    let all = db
        .query_articles(&NavTarget::AllArticles, false, "", SortOrder::NewestFirst, 10)
        .unwrap();
    let id_a = all.iter().find(|a| a.feed_title == "Ars Technica").unwrap().id;
    let id_b = all.iter().find(|a| a.feed_title == "Phoronix").unwrap().id;

    // get_articles_by_ids preserves requested order and skips unknown IDs.
    let loaded = db.get_articles_by_ids(&[id_b, 99999, id_a]).unwrap();
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0].id, id_b);
    assert_eq!(loaded[1].id, id_a);

    let cache_key = format!("{},{}", id_a.min(id_b), id_a.max(id_b));
    assert!(db.get_coverage_comparison(&cache_key).unwrap().is_none());

    let raw = r#"{"story_headline":"Linux 7.0","consensus":["Shipped today"],"unique_details":[{"source_name":"Phoronix","details":["Benchmarks"]}],"framing_differences":[]}"#;
    let cmp = parse_coverage_comparison_json(raw, "Linux 7.0", &loaded, "grok").unwrap();
    db.save_coverage_comparison(&cache_key, id_b, &cmp).unwrap();

    let hit = db.get_coverage_comparison(&cache_key).unwrap().unwrap();
    assert_eq!(hit, cmp);
    assert!(db.list_cached_coverage_keys().unwrap().contains(&cache_key));

    // Re-saving under the same key overwrites cleanly.
    let raw2 = r#"{"story_headline":"Linux 7.0 Updated","consensus":["Updated fact"],"unique_details":[],"framing_differences":[]}"#;
    let cmp2 = parse_coverage_comparison_json(raw2, "Linux 7.0", &loaded, "claude").unwrap();
    db.save_coverage_comparison(&cache_key, id_b, &cmp2).unwrap();
    let hit2 = db.get_coverage_comparison(&cache_key).unwrap().unwrap();
    assert_eq!(hit2.story_headline, "Linux 7.0 Updated");
    assert_eq!(hit2.agent_name, "claude");
}

#[test]
fn runs_coverage_comparison_end_to_end_with_mock_agent() {
    let dir = TempDir::new().unwrap();
    let script = dir.path().join("mock-compare-agent.sh");
    fs::write(
        &script,
        r#"#!/bin/sh
cat <<'EOF'
{"story_headline":"Wayland Protocol 2.0","consensus":["Wayland 2.0 is now stable."],"unique_details":[{"source_name":"Source A","details":["Notes compositor latency dropped 30%."]}],"framing_differences":[{"aspect":"Tone","comparison":"Optimistic vs cautious.","source_angles":[{"source_name":"Source A","angle":"Celebrates performance gains."},{"source_name":"Source B","angle":"Highlights legacy app migration work."}]}]}
EOF
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

    let mut settings = UserSettings::default();
    settings.preferred_agent = "custom".into();
    settings.custom_agent_command = format!("{} {{prompt}}", script.display());

    let now = chrono::Utc::now();
    let make_art = |id: i64, source: &str| Article {
        id,
        feed_id: id,
        feed_title: source.into(),
        feed_category: "Linux".into(),
        guid: format!("g-{id}"),
        title: format!("Wayland 2.0 by {source}"),
        url: format!("https://example.org/{id}"),
        author: None,
        summary: "Summary".into(),
        content_html: String::new(),
        content_text: format!("Detailed text from {source}."),
        image_url: None,
        published_at: now,
        is_read: false,
        is_starred: false,
        is_read_later: false,
        ai_summary: None,
        ai_takeaways: None,
    };

    let single = vec![make_art(1, "Source A")];
    let err = run_coverage_comparison(&settings, "Wayland 2.0", &single).unwrap_err();
    assert!(err.to_string().contains("At least 2"));

    let pair = vec![make_art(1, "Source A"), make_art(2, "Source B")];
    let (agent_id, cmp) = run_coverage_comparison(&settings, "Wayland 2.0", &pair).unwrap();
    assert_eq!(agent_id, "custom");
    assert_eq!(cmp.story_headline, "Wayland Protocol 2.0");
    assert_eq!(cmp.consensus, vec!["Wayland 2.0 is now stable."]);
    assert_eq!(cmp.unique_details[0].article_id, Some(1));
    assert_eq!(cmp.framing_differences[0].source_angles.len(), 2);
}
