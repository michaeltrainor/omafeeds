use std::fs;
use std::os::unix::fs::PermissionsExt;

use omafeeds::agent::{
    extract_json_array, parse_daily_brief_json, parse_suggested_feeds_json, run_agent_prompt,
    search_feeds_with_agent,
};
use omafeeds::config::{PipCorner, UserSettings, VideoPipMode};
use omafeeds::feeds::{
    choose_site_icon_from_html, extract_feed_links_from_html, parse_content_blocks, parse_feed_bytes,
    site_initial, site_mark_slot, usable_site_icon_url,
};
use omafeeds::models::{
    Article, ContentBlock, DailyBriefEdition, NavTarget, PresentationMode, SortOrder,
};
use omafeeds::storage::Storage;
use omafeeds::theme::{
    CornersMode, OmarchyTheme, TransparencyMode, parse_colors_toml, parse_lua_rounding,
    parse_transparency_mode, read_omarchy_corners_mode, read_shell_base_font_size,
    resolve_omarchy_rounding, resolve_omarchy_transparency,
};
use tempfile::TempDir;
use omafeeds::agent::{
    build_daily_brief_prompt, parse_coverage_comparison_json, parse_daily_brief_json_with_meta,
    run_article_ai_action, run_coverage_comparison,
};
use omafeeds::feeds::ParsedArticle;
use omafeeds::models::{
    AiActionKind, BriefCoverage, BriefScope, BriefStory, BriefWindow,
};
use omafeeds::readability::{extract_readable_article, is_likely_truncated_teaser};

#[test]
fn site_icon_choice_prefers_png_and_storage_keeps_the_first_mark() {
    let html = r#"
      <html><head>
        <link rel="stylesheet" href="/app.css">
        <link rel="icon" href="/favicon.ico" sizes="32x32">
        <link rel="apple-touch-icon" href="/apple-touch-icon.png">
        <link rel="mask-icon" href="/mask.svg">
      </head></html>
    "#;
    let chosen = choose_site_icon_from_html(html, "https://example.com/news/story").unwrap();
    assert_eq!(chosen, "https://example.com/apple-touch-icon.png");
    assert_eq!(
        usable_site_icon_url(Some("  https://cdn.example/logo.png  ")),
        Some("https://cdn.example/logo.png")
    );
    assert!(usable_site_icon_url(Some("logo.png")).is_none());
    assert_eq!(site_initial("  ars technica"), "A");
    assert_eq!(site_initial("!!!"), "•");
    assert_eq!(site_mark_slot("Ars", 6), site_mark_slot("Ars", 6));

    let db = Storage::open_in_memory().unwrap();
    let id = db
        .add_feed(
            "Ars",
            "https://feeds.example/rss",
            "https://example.com",
            "Tech",
            "",
            None,
        )
        .unwrap();
    assert!(
        db.set_feed_icon_if_empty(id, "https://example.com/apple-touch-icon.png")
            .unwrap()
    );
    assert!(
        !db.set_feed_icon_if_empty(id, "https://example.com/other.png")
            .unwrap()
    );
    let feed = db
        .list_feeds()
        .unwrap()
        .into_iter()
        .find(|feed| feed.id == id)
        .unwrap();
    assert_eq!(
        feed.icon_url.as_deref(),
        Some("https://example.com/apple-touch-icon.png")
    );
}

#[test]
fn header_logo_candidates_prefer_png_and_storage_keeps_the_first_logo() {
    use omafeeds::feeds::png_logo_candidates;

    let html = r#"
      <html><head>
        <link rel="apple-touch-icon" href="/apple-touch-icon.png">
        <link rel="icon" type="image/jpeg" href="/photo.jpg">
        <link rel="icon" type="image/png" href="/logo.png" sizes="128x128">
        <link rel="mask-icon" href="/mask.png">
      </head></html>
    "#;
    let found = png_logo_candidates(html, "https://example.com/news/story");
    assert_eq!(
        found.first().map(String::as_str),
        Some("https://example.com/logo.png")
    );
    assert!(found.iter().all(|url| !url.ends_with(".jpg")));
    assert!(found.iter().all(|url| !url.contains("mask")));

    let db = Storage::open_in_memory().unwrap();
    let id = db
        .add_feed(
            "Ars",
            "https://feeds.example/logo-rss",
            "https://example.com",
            "Tech",
            "",
            Some("https://example.com/apple-touch-icon.png"),
        )
        .unwrap();
    assert!(
        db.set_feed_logo_if_empty(id, "https://example.com/logo.png")
            .unwrap()
    );
    assert!(
        !db.set_feed_logo_if_empty(id, "https://example.com/other.png")
            .unwrap()
    );
    let feed = db
        .list_feeds()
        .unwrap()
        .into_iter()
        .find(|feed| feed.id == id)
        .unwrap();
    assert_eq!(feed.logo_url.as_deref(), Some("https://example.com/logo.png"));
    assert_eq!(
        feed.icon_url.as_deref(),
        Some("https://example.com/apple-touch-icon.png")
    );
}

#[test]
fn category_brands_are_stable_across_aliases_and_unique_per_topic() {
    use std::collections::HashSet;

    use omafeeds::catalog::{CategoryHue, all_catalog_categories, category_brand};

    assert_eq!(category_brand("Music"), category_brand("Music & Audio"));
    assert_eq!(category_brand("games"), category_brand("Gaming & Interactive"));
    assert_eq!(
        category_brand("Technology and Science"),
        category_brand("Tech & Gadgets")
    );
    assert_eq!(
        category_brand("Development and Coding"),
        category_brand("Programming & Software")
    );
    assert_eq!(
        category_brand("Art and Animation"),
        category_brand("Blender")
    );
    assert_eq!(category_brand("").hue, CategoryHue::Neutral);
    assert_eq!(category_brand("   ").icon, "•");

    let mut seen = HashSet::new();
    for cat in all_catalog_categories() {
        let brand = category_brand(cat);
        assert_ne!(brand.hue, CategoryHue::Neutral, "{cat}");
        assert!(
            seen.insert((brand.icon, brand.hue)),
            "duplicate brand for {cat}: {brand:?}"
        );
    }
    assert_eq!(
        category_brand("Neighborhood Notes"),
        category_brand("Neighborhood Notes")
    );
}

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
fn omarchy_corners_mode_lua_parsing_and_radius_scale() {
    // Lua rounding parser handles Omarchy toggle syntax and ignores comments & rounding_power.
    let lua = r#"
-- Round window corners, whatever the theme sets.
-- rounding = 99
hl.config({
  decoration = {
    rounding = 6,
    rounding_power = 3,
  },
})
"#;
    assert_eq!(parse_lua_rounding(lua), Some(6.0));
    assert_eq!(parse_lua_rounding("decoration.rounding = 10\n"), Some(10.0));
    assert_eq!(parse_lua_rounding("-- rounding = 8\n"), None);

    let dir = TempDir::new().unwrap();
    let toggles = dir.path().join("toggles/hypr");
    fs::create_dir_all(&toggles).unwrap();
    let theme_hypr = dir.path().join("theme/hyprland.lua");
    fs::create_dir_all(theme_hypr.parent().unwrap()).unwrap();
    fs::write(&theme_hypr, "hl.config({ decoration = { rounding = 8 } })\n").unwrap();

    // Default Theme mode reads theme hyprland.lua when hyprctl is unavailable.
    assert_eq!(read_omarchy_corners_mode(&toggles), CornersMode::Theme);
    assert_eq!(
        resolve_omarchy_rounding(&toggles, &theme_hypr, None),
        (CornersMode::Theme, 8.0)
    );
    // Live hyprctl value always takes precedence while preserving the toggle mode.
    assert_eq!(
        resolve_omarchy_rounding(&toggles, &theme_hypr, Some(4.0)),
        (CornersMode::Theme, 4.0)
    );

    // Sharp toggle overrides theme rounding to 0px.
    fs::write(toggles.join("corners-sharp.lua"), "hl.config({ decoration = { rounding = 0 } })\n")
        .unwrap();
    assert_eq!(read_omarchy_corners_mode(&toggles), CornersMode::Sharp);
    assert_eq!(
        resolve_omarchy_rounding(&toggles, &theme_hypr, None),
        (CornersMode::Sharp, 0.0)
    );
    fs::remove_file(toggles.join("corners-sharp.lua")).unwrap();

    // Rounded toggle parses corners-rounded.lua (and defaults to 6px).
    fs::write(toggles.join("corners-rounded.lua"), lua).unwrap();
    assert_eq!(read_omarchy_corners_mode(&toggles), CornersMode::Rounded);
    assert_eq!(
        resolve_omarchy_rounding(&toggles, &theme_hypr, None),
        (CornersMode::Rounded, 6.0)
    );

    // Radius scale stays strictly sharp at 0px and concentric when rounded.
    let sharp = OmarchyTheme::from_toml_str("", false, 0.0, 12.0, "Sharp".into());
    assert_eq!(f32::from(sharp.radius()), 0.0);
    assert_eq!(f32::from(sharp.inner_radius()), 0.0);
    assert_eq!(f32::from(sharp.small_radius()), 0.0);
    assert_eq!(f32::from(sharp.inner_small_radius()), 0.0);
    assert_eq!(f32::from(sharp.micro_radius()), 0.0);

    let rounded = OmarchyTheme::from_toml_str("", false, 6.0, 12.0, "Rounded".into());
    assert_eq!(f32::from(rounded.radius()), 6.0);
    assert_eq!(f32::from(rounded.inner_radius()), 5.0);
    assert_eq!(f32::from(rounded.small_radius()), 4.0);
    assert_eq!(f32::from(rounded.inner_small_radius()), 3.0);
    assert_eq!(f32::from(rounded.micro_radius()), 2.0);
}

#[test]
fn omarchy_transparency_modes_and_cover_glow_behave_cleanly() {
    assert_eq!(parse_transparency_mode("glassy\n"), Some(TransparencyMode::Glassy));
    assert_eq!(parse_transparency_mode("Transparent"), Some(TransparencyMode::Transparent));
    assert_eq!(parse_transparency_mode("opaque"), Some(TransparencyMode::Opaque));
    assert_eq!(parse_transparency_mode("unknown"), None);

    let dir = TempDir::new().unwrap();
    let toggles = dir.path().join("toggles/hypr");
    fs::create_dir_all(&toggles).unwrap();
    assert_eq!(resolve_omarchy_transparency(&toggles, None), TransparencyMode::Opaque);
    assert_eq!(
        resolve_omarchy_transparency(&toggles, Some(TransparencyMode::Transparent)),
        TransparencyMode::Transparent
    );
    fs::write(toggles.join("window-glassy.lua"), "-- glassy\n").unwrap();
    assert_eq!(resolve_omarchy_transparency(&toggles, None), TransparencyMode::Glassy);

    let mut theme = OmarchyTheme::from_toml_str("", false, 6.0, 12.0, "Test".into());
    theme.transparency_mode = TransparencyMode::Opaque;
    assert_eq!(theme.chrome_bg().a, 1.0);
    assert_eq!(theme.canvas_bg().a, 1.0);
    theme.transparency_mode = TransparencyMode::Glassy;
    assert!(theme.chrome_bg().a < 0.85);
    assert!(theme.canvas_bg().a > theme.chrome_bg().a);

    // Dominant cover-color extraction on a vibrant orange PNG.
    let mut png_bytes = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png_bytes, 16, 16);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let mut pixels = Vec::with_capacity(16 * 16 * 3);
        for _ in 0..16 * 16 {
            pixels.extend_from_slice(&[235, 110, 40]);
        }
        writer.write_image_data(&pixels).unwrap();
    }
    let hex = omafeeds::images::sample_cover_accent_hex(&png_bytes).expect("sampled cover color");
    let r = (hex >> 16) & 0xff;
    let b = hex & 0xff;
    assert!(r > 180 && b < 80, "expected warm orange sample, got #{hex:06x}");
    let glow = theme.cover_glow(hex);
    assert!(glow.l >= 0.45 && glow.l <= 0.78);
}

#[test]
fn video_pip_settings_corners_sparklines_research_clips_and_triage_session() {
    // Video PiP mode & corner settings round-trip + mpv geometry args.
    let dir = TempDir::new().unwrap();
    let cfg_path = dir.path().join("settings.toml");
    let mut settings = UserSettings::default();
    assert_eq!(settings.video_pip_mode, VideoPipMode::EmbeddedCorner);
    assert_eq!(settings.video_pip_corner, PipCorner::BottomRight);
    settings.video_pip_mode = VideoPipMode::ExternalWindow;
    settings.video_pip_corner = PipCorner::TopLeft;
    settings.save_to(&cfg_path).unwrap();
    let loaded = UserSettings::load_from(&cfg_path).unwrap();
    assert_eq!(loaded.video_pip_mode, VideoPipMode::ExternalWindow);
    assert_eq!(loaded.video_pip_corner, PipCorner::TopLeft);
    assert_eq!(PipCorner::BottomRight.next_clockwise(), PipCorner::BottomLeft);
    assert_eq!(PipCorner::BottomLeft.next_clockwise(), PipCorner::TopLeft);
    assert_eq!(PipCorner::TopLeft.next_clockwise(), PipCorner::TopRight);
    assert_eq!(PipCorner::TopRight.next_clockwise(), PipCorner::BottomRight);

    let args = omafeeds::video::build_mpv_pip_args_with_options(
        "https://example.org/demo.mp4",
        Some("Demo"),
        None,
        PipCorner::TopLeft,
        Some(42.5),
    );
    assert!(args.iter().any(|a| a == "--geometry=+24+24"));
    assert!(args.iter().any(|a| a == "--start=42.5"));

    // 7-day feed activity sparklines + one-click reader quote clipping to Research.
    let db = Storage::open_in_memory().unwrap();
    let feed_id = db
        .add_feed("https://example.org/rss", "Beat Feed", "https://example.org", "Tech", "", None)
        .unwrap();
    let now = chrono::Utc::now();
    let p1 = ParsedArticle {
        guid: "sp-1".into(),
        title: "Breakthrough Story".into(),
        url: "https://example.org/story-1".into(),
        author: None,
        summary: "Summary".into(),
        content_html: "<p>First key insight paragraph.</p>".into(),
        content_text: "First key insight paragraph.".into(),
        image_url: None,
        published_at: now - chrono::Duration::days(2),
    };
    let p2 = ParsedArticle {
        guid: "sp-2".into(),
        title: "Follow-up Story".into(),
        url: "https://example.org/story-2".into(),
        author: None,
        summary: "Summary".into(),
        content_html: "<p>Second story today.</p>".into(),
        content_text: "Second story today.".into(),
        image_url: None,
        published_at: now,
    };
    db.upsert_articles(feed_id, &[p1, p2]).unwrap();
    let sparks = db.feed_activity_sparklines_at(7, now).unwrap();
    let series = sparks.get(&feed_id).expect("sparkline series for feed");
    assert_eq!(series.len(), 7);
    assert_eq!(series[4], 1);
    assert_eq!(series[6], 1);

    let articles = db
        .query_articles(&NavTarget::AllArticles, false, "", SortOrder::NewestFirst, 10)
        .unwrap();
    let proj_id = db.create_research_project("Reading Clips").unwrap();
    db.clip_quote_to_research(
        proj_id,
        articles[0].id,
        &articles[0].title,
        &articles[0].feed_title,
        &articles[0].url,
        "First highlight from the story.",
    )
    .unwrap();
    db.clip_quote_to_research(
        proj_id,
        articles[0].id,
        &articles[0].title,
        &articles[0].feed_title,
        &articles[0].url,
        "Second distinct highlight from the same story.",
    )
    .unwrap();
    let records = db.list_project_records(proj_id).unwrap();
    assert_eq!(records.len(), 2);

    // Triage Deck session transitions + undo.
    let mut triage = omafeeds::ui::triage::TriageSession::new(vec![10, 20, 30]);
    assert_eq!(triage.current_article_id(), Some(10));
    assert_eq!(triage.record(omafeeds::ui::triage::TriageDecision::Archived), Some(10));
    assert_eq!(triage.record(omafeeds::ui::triage::TriageDecision::SavedLater), Some(20));
    assert_eq!(triage.cleared, 1);
    assert_eq!(triage.saved_later, 1);
    assert_eq!(triage.current_article_id(), Some(30));
    let undone = triage.undo().unwrap();
    assert_eq!(undone.article_id, 20);
    assert_eq!(triage.saved_later, 0);
    assert_eq!(triage.current_article_id(), Some(20));
    assert_eq!(triage.record(omafeeds::ui::triage::TriageDecision::Starred), Some(20));
    assert_eq!(triage.record(omafeeds::ui::triage::TriageDecision::Skipped), Some(30));
    assert!(triage.is_complete());
    assert_eq!(triage.progress_ratio(), 1.0);
}

#[test]
fn investigation_dossier_parsing_persistence_and_local_author_publisher_context() {
    use omafeeds::investigation::{
        ClaimStatus, ExplanationFit, LeadCategory, build_investigation_prompt,
        build_registry_links, lead_launch_url, parse_investigation_dossier,
    };

    let db = Storage::open_in_memory().unwrap();
    let feed_a = db
        .add_feed("Outlet A", "https://outlet-a.example/rss", "https://outlet-a.example", "Tech", "", None)
        .unwrap();
    let feed_b = db
        .add_feed("Outlet B", "https://outlet-b.example/rss", "https://outlet-b.example", "Tech", "", None)
        .unwrap();
    let now = chrono::Utc::now();
    db.upsert_articles(
        feed_a,
        &[
            ParsedArticle {
                guid: "inv-1".into(),
                title: "Chip Startup Claims 10x Efficiency Leap".into(),
                url: "https://outlet-a.example/chip-leap".into(),
                author: Some("Jane Reporter".into()),
                summary: "Startup cites internal benchmark.".into(),
                content_html: "<p>Acme Silicon claims 10x efficiency based on internal tests.</p>".into(),
                content_text: "Acme Silicon claims 10x efficiency based on internal tests.".into(),
                image_url: None,
                published_at: now,
            },
            ParsedArticle {
                guid: "inv-2".into(),
                title: "Why AI Hardware Startups Are Raising Record Rounds".into(),
                url: "https://outlet-a.example/ai-rounds".into(),
                author: Some("Other Writer".into()),
                summary: "Funding wave.".into(),
                content_html: "<p>Funding wave in hardware.</p>".into(),
                content_text: "Funding wave in hardware.".into(),
                image_url: None,
                published_at: now - chrono::Duration::days(1),
            },
        ],
    )
    .unwrap();
    db.upsert_articles(
        feed_b,
        &[ParsedArticle {
            guid: "inv-3".into(),
            title: "Earlier Profile of Acme Silicon Founders".into(),
            url: "https://outlet-b.example/acme-profile".into(),
            author: Some("Jane Reporter".into()),
            summary: "Prior reporting by Jane Reporter.".into(),
            content_html: "<p>Prior piece by the same writer at another outlet.</p>".into(),
            content_text: "Prior piece by the same writer at another outlet.".into(),
            image_url: None,
            published_at: now - chrono::Duration::days(5),
        }],
    )
    .unwrap();

    let articles = db
        .query_articles(&NavTarget::Feed(feed_a), false, "", SortOrder::NewestFirst, 10)
        .unwrap();
    let target = &articles[0];

    let local_ctx = db
        .load_local_archive_context(target.id, &std::collections::HashSet::new())
        .unwrap();
    assert_eq!(local_ctx.author_other_articles.len(), 1);
    assert_eq!(local_ctx.author_other_articles[0].feed_title, "Outlet B");
    assert_eq!(local_ctx.publisher_other_articles.len(), 1);

    let prompt = build_investigation_prompt(&local_ctx).unwrap();
    assert!(prompt.contains("Jane Reporter"));
    assert!(prompt.contains("Earlier Profile of Acme Silicon Founders"));
    assert!(prompt.contains("Why AI Hardware Startups Are Raising Record Rounds"));

    let raw_json = r#"```json
    {
      "purpose_tag": "PR / Launch",
      "verdict_headline": "Core 10x efficiency claim rests solely on unverified vendor benchmarks.",
      "trigger_context": "Published alongside Acme Silicon's Series B announcement.",
      "who_benefits": "Acme Silicon and its Series B investors.",
      "claims": [
        {
          "claim": "Acme Silicon achieves 10x efficiency over rival GPUs.",
          "verbatim_quote": "Acme Silicon claims 10x efficiency based on internal tests.",
          "status": "single_source",
          "is_load_bearing": true,
          "evidence_note": "No peer-reviewed or MLPerf benchmark published.",
          "what_would_change": "Independent MLPerf submission with matching workloads.",
          "source_urls": ["https://mlcommons.org", "not-a-url"]
        },
        {
          "claim": "The company announced a Series B funding round.",
          "verbatim_quote": "announced Series B",
          "status": "corroborated",
          "is_load_bearing": false,
          "evidence_note": "Confirmed by SEC Form D filing.",
          "what_would_change": "Retraction of filing.",
          "source_urls": ["https://www.sec.gov/edgar"]
        }
      ],
      "author": {
        "name": "Jane Reporter",
        "role_and_beat": "Semiconductor & venture beat reporter",
        "background": "Previously wrote for Outlet B covering startups.",
        "framing_tendency": "Access-driven launch coverage",
        "affiliations_or_incentives": "None disclosed",
        "reliability_note": "Accurate on funding scoops, rarely tests vendor benchmarks."
      },
      "publisher": {
        "name": "Outlet A",
        "ownership_and_funding": "Venture-backed tech media network",
        "business_model": "Display ads and sponsored events",
        "editorial_lens": "Fast-moving startup launch news",
        "audience_and_incentives": "Founders and investors seeking rapid launch buzz"
      },
      "adversarial": {
        "steelman": "Early architectural prototypes can show large gains on narrow kernels.",
        "red_team": "Vendor-selected benchmarks routinely omit memory bandwidth and power overhead.",
        "fragility_warning": "Without independent MLPerf data, the entire 10x leap headline collapses.",
        "unstated_assumptions": ["Internal test reflects real production workloads"],
        "omitted_context": ["No comparison to latest rival silicon generation"],
        "rhetoric_flags": ["Single-source vendor claim stated in headline"],
        "competing_explanations": [
          {
            "label": "Genuine narrow-kernel speedup",
            "summary": "Real gains only on synthetic quantized workload.",
            "fit": "strong",
            "key_evidence": "Consistent with early-stage accelerator demos"
          },
          {
            "label": "Broad 10x general-purpose leap",
            "summary": "Outperforms rivals across all workloads.",
            "fit": "weak",
            "key_evidence": "No independent benchmarks or shipping hardware"
          }
        ]
      },
      "leads": [
        {
          "category": "primary_source",
          "title": "MLPerf Inference Results",
          "why_look": "Check if Acme Silicon submitted independent benchmarks.",
          "url_or_query": "https://mlcommons.org/benchmarks/inference-datacenter/"
        },
        {
          "category": "different_incentive",
          "title": "SemiAnalysis / Chips and Cheese technical breakdown",
          "why_look": "Independent hardware engineers scrutinizing architecture claims.",
          "url_or_query": "Acme Silicon benchmark analysis"
        }
      ]
    }
    ```"#;

    let dossier = parse_investigation_dossier(raw_json, Some(target), "grok").unwrap();
    assert_eq!(dossier.purpose_tag, "PR / Launch");
    assert_eq!(dossier.claims.len(), 2);
    assert_eq!(dossier.claims[0].status, ClaimStatus::SingleSource);
    assert!(dossier.claims[0].is_load_bearing);
    assert_eq!(dossier.claims[0].source_urls, vec!["https://mlcommons.org"]);
    assert_eq!(dossier.claim_counts(), (1, 1, 0, 0));
    assert_eq!(dossier.unverified_claim_count(), 1);
    assert_eq!(dossier.adversarial.competing_explanations[0].fit, ExplanationFit::Strong);
    assert_eq!(dossier.adversarial.competing_explanations[1].fit, ExplanationFit::Weak);
    assert_eq!(dossier.leads[0].category, LeadCategory::PrimarySource);
    assert_eq!(dossier.leads[1].category, LeadCategory::DifferentIncentive);
    assert!(lead_launch_url(&dossier.leads[1].url_or_query).starts_with("https://duckduckgo.com/?q="));

    let proj_id = db.create_research_project("Chip Investigation").unwrap();
    db.save_investigation_dossier(proj_id, &dossier).unwrap();
    let loaded = db.load_investigation_dossier(proj_id).unwrap().expect("saved dossier");
    assert_eq!(loaded.verdict_headline, dossier.verdict_headline);
    assert_eq!(loaded.claims.len(), 2);

    let registries = build_registry_links(&target.title, target.author.as_deref(), &target.feed_title, &target.url);
    assert!(registries.iter().any(|r| r.label == "Google Scholar"));
    assert!(registries.iter().any(|r| r.label == "SEC EDGAR"));
    assert!(registries.iter().any(|r| r.label == "Wayback Archive"));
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
        full_content_html: None,
        full_content_text: None,
        full_image_url: None,
        full_fetched_at: None,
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

    let entries = omafeeds::catalog::parse_opml_catalog_entries(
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
        KeyBinding::new("j", omafeeds::ui::app::NextArticle, reader),
        KeyBinding::new("a", omafeeds::ui::app::OpenAddFeed, reader),
        KeyBinding::new("g a", omafeeds::ui::app::GoAllArticles, reader),
        KeyBinding::new("/", omafeeds::ui::app::FocusSearch, reader),
        KeyBinding::new("shift-a", omafeeds::ui::app::MarkAllRead, reader),
        KeyBinding::new("?", omafeeds::ui::app::ToggleShortcuts, reader),
        KeyBinding::new("1", omafeeds::ui::app::ViewTitleList, reader),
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

    let categories = omafeeds::catalog::all_catalog_categories();
    let entries = omafeeds::catalog::curated_catalog();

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


// === Tests from feat/morning-brief-service ===
#[test]
fn sqlite_wal_concurrency_handles_parallel_cli_and_gui_access() {
    use chrono::Utc;
    use omafeeds::feeds::ParsedArticle;

    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("omafeeds.db");

    // Initialize DB and verify WAL + busy_timeout pragmas.
    let init_db = Storage::open_at(&db_path).unwrap();
    let feed_id = init_db
        .add_feed(
            "Concurrent Feed",
            "https://example.org/rss.xml",
            "https://example.org",
            "Tech",
            "",
            None,
        )
        .unwrap();
    drop(init_db);

    let check_conn = rusqlite::Connection::open(&db_path).unwrap();
    let mode: String = check_conn
        .query_row("PRAGMA journal_mode;", [], |r| r.get(0))
        .unwrap();
    assert_eq!(mode.to_lowercase(), "wal");
    drop(check_conn);

    // Simulate concurrent GUI + background CLI service connections to the same DB.
    let path_a = db_path.clone();
    let path_b = db_path.clone();

    let writer_a = std::thread::spawn(move || {
        let db = Storage::open_at(&path_a).unwrap();
        for i in 0..25 {
            let batch = vec![ParsedArticle {
                guid: format!("cli-art-{i}"),
                title: format!("CLI Synced Article {i}"),
                url: format!("https://example.org/cli/{i}"),
                author: None,
                summary: "Summary".into(),
                content_html: "<p>Body</p>".into(),
                content_text: "Body".into(),
                image_url: None,
                published_at: Utc::now(),
            }];
            db.upsert_articles(feed_id, &batch).unwrap();
            if i % 5 == 0 {
                db.save_digest(&format!("Morning Brief #{i}"), "{}", "grok")
                    .unwrap();
            }
        }
    });

    let writer_b = std::thread::spawn(move || {
        let db = Storage::open_at(&path_b).unwrap();
        for i in 0..25 {
            let batch = vec![ParsedArticle {
                guid: format!("gui-art-{i}"),
                title: format!("GUI Refreshed Article {i}"),
                url: format!("https://example.org/gui/{i}"),
                author: None,
                summary: "Summary".into(),
                content_html: "<p>Body</p>".into(),
                content_text: "Body".into(),
                image_url: None,
                published_at: Utc::now(),
            }];
            db.upsert_articles(feed_id, &batch).unwrap();
            let _ = db
                .query_articles(&NavTarget::AllArticles, false, "", SortOrder::NewestFirst, 50)
                .unwrap();
            let _ = db.list_digests(10).unwrap();
        }
    });

    writer_a.join().unwrap();
    writer_b.join().unwrap();

    let verify_db = Storage::open_at(&db_path).unwrap();
    let counts = verify_db.smart_counts().unwrap();
    assert_eq!(counts.all, 50);
    let digests = verify_db.list_digests(20).unwrap();
    assert_eq!(digests.len(), 5);
}

#[test]
fn headless_brief_generates_deduplicated_edition_and_persists_to_db() {
    use chrono::Utc;
    use omafeeds::feeds::ParsedArticle;
    use omafeeds::service::{BriefOptions, edition_story_count, run_headless_brief};

    let dir = TempDir::new().unwrap();
    let db_path = dir.path().join("omafeeds.db");
    let db = Storage::open_at(&db_path).unwrap();

    let feed_a = db
        .add_feed("Ars Technica", "https://ars.example/rss", "", "Tech", "", None)
        .unwrap();
    let feed_b = db
        .add_feed("The Verge", "https://verge.example/rss", "", "Tech", "", None)
        .unwrap();
    let feed_c = db
        .add_feed("LWN", "https://lwn.example/rss", "", "Linux", "", None)
        .unwrap();

    db.upsert_articles(
        feed_a,
        &[ParsedArticle {
            guid: "g1".into(),
            title: "Rust 2.0 Lands With Zero-Copy Async".into(),
            url: "https://ars.example/rust".into(),
            author: None,
            summary: "Major Rust milestone".into(),
            content_html: "<p>Details</p>".into(),
            content_text: "Details".into(),
            image_url: None,
            published_at: Utc::now(),
        }],
    )
    .unwrap();
    db.upsert_articles(
        feed_b,
        &[ParsedArticle {
            guid: "g2".into(),
            title: "Rust 2.0 Announced Today".into(),
            url: "https://verge.example/rust".into(),
            author: None,
            summary: "Duplicate coverage".into(),
            content_html: "<p>Dup</p>".into(),
            content_text: "Dup".into(),
            image_url: None,
            published_at: Utc::now(),
        }],
    )
    .unwrap();
    db.upsert_articles(
        feed_c,
        &[
            ParsedArticle {
                guid: "g3".into(),
                title: "Rust 2.0 Kernel Impact".into(),
                url: "https://lwn.example/rust".into(),
                author: None,
                summary: "Another angle on same release".into(),
                content_html: "<p>Kernel</p>".into(),
                content_text: "Kernel".into(),
                image_url: None,
                published_at: Utc::now(),
            },
            ParsedArticle {
                guid: "g4".into(),
                title: "Wayland Color Management Reaches Stable".into(),
                url: "https://lwn.example/wayland".into(),
                author: None,
                summary: "HDR support across compositors".into(),
                content_html: "<p>Wayland</p>".into(),
                content_text: "Wayland".into(),
                image_url: None,
                published_at: Utc::now(),
            },
        ],
    )
    .unwrap();

    let all = db
        .query_articles(&NavTarget::AllArticles, false, "", SortOrder::NewestFirst, 50)
        .unwrap();
    let id_ars = all.iter().find(|a| a.guid == "g1").unwrap().id;
    let id_verge = all.iter().find(|a| a.guid == "g2").unwrap().id;
    let id_lwn_dup = all.iter().find(|a| a.guid == "g3").unwrap().id;
    let id_wayland = all.iter().find(|a| a.guid == "g4").unwrap().id;

    // Mock custom agent returning a Grok-style structured JSON envelope.
    let script_path = dir.path().join("mock-grok.sh");
    let mock_payload = serde_json::json!({
        "type": "result",
        "is_error": false,
        "structured_output": {
            "edition_summary": "Systems and Linux graphics lead today's edition.",
            "lead_story": {
                "article_id": id_ars,
                "headline": "Rust 2.0 Ships Zero-Copy Async",
                "summary": "The release cuts allocation overhead across async runtimes.",
                "why_it_matters": "Major win for systems services.",
                "duplicate_article_ids": [id_verge, id_lwn_dup]
            },
            "top_stories": [
                {
                    "article_id": id_wayland,
                    "headline": "Wayland Color Management Stabilizes",
                    "summary": "Compositors agree on HDR color protocol.",
                    "why_it_matters": "Consistent color on Linux desktops.",
                    "duplicate_article_ids": []
                }
            ],
            "sections": [],
            "deep_reads": []
        }
    });
    fs::write(
        &script_path,
        format!("#!/bin/sh\ncat <<'EOF'\n{mock_payload}\nEOF\n"),
    )
    .unwrap();
    let mut perms = fs::metadata(&script_path).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&script_path, perms).unwrap();

    let mut settings = UserSettings::default();
    settings.preferred_agent = "custom".into();
    settings.custom_agent_command = script_path.to_string_lossy().into_owned();

    let result = run_headless_brief(
        &db,
        &settings,
        &BriefOptions {
            sync: false,
            notify: false,
            agent_override: None,
        },
    )
    .unwrap();

    assert!(result.sync.is_none());
    assert!(!result.notified);
    let edition = result.edition.expect("structured DailyBriefEdition");
    assert_eq!(edition.duplicates_filtered, 2);
    assert_eq!(edition_story_count(&edition), 2);
    let lead = edition.lead_story.as_ref().unwrap();
    assert_eq!(lead.headline, "Rust 2.0 Ships Zero-Copy Async");
    assert_eq!(lead.also_covered_by.len(), 2);

    // Confirm the GUI can load the saved digest directly as a DailyBriefEdition.
    let stored = db.list_digests(5).unwrap();
    assert_eq!(stored.len(), 1);
    let roundtrip = DailyBriefEdition::from_digest_content(&stored[0].content).unwrap();
    assert_eq!(roundtrip, edition);
}

#[test]
fn brief_notification_formats_lead_headline_and_duplicate_count() {
    use chrono::Utc;
    use omafeeds::models::{BriefStory, DigestRecord};
    use omafeeds::service::format_brief_notification;

    let record = DigestRecord {
        id: 1,
        title: "Morning Brief · Dec 10, 07:00".into(),
        content: "Legacy plain text line\nSecond line".into(),
        agent_name: "grok".into(),
        created_at: Utc::now(),
        scope: BriefScope::AllFeeds,
        window: BriefWindow::Today,
    };

    let story = |headline: &str| BriefStory {
        article_id: 1,
        headline: headline.into(),
        summary: "Summary".into(),
        why_it_matters: String::new(),
        source_name: "Ars".into(),
        category: "Tech".into(),
        url: "https://example.org".into(),
        image_url: None,
        published_label: "1h ago".into(),
        also_covered_by: vec![],
    };

    let edition = DailyBriefEdition {
        masthead: "OMAFEEDS DAILY".into(),
        edition_summary: "Busy morning.".into(),
        lead_story: Some(story("Linux 7.0 Adds Native GPUI Acceleration")),
        top_stories: vec![story("Rust 2.0 Ships")],
        sections: vec![],
        deep_reads: vec![],
        duplicates_filtered: 4,
        total_articles_considered: 42,
        scope: BriefScope::AllFeeds,
        window: BriefWindow::Today,
    };

    let (title, body) = format_brief_notification(Some(&edition), &record);
    assert_eq!(title, "Omafeeds Morning Brief");
    assert!(body.contains("Linux 7.0 Adds Native GPUI Acceleration"));
    assert!(body.contains("4 duplicates merged"));
    assert!(body.contains("2 stories"));

    // Singular grammar check & fallback when lead_story is None.
    let single_edition = DailyBriefEdition {
        masthead: "OMAFEEDS DAILY".into(),
        edition_summary: String::new(),
        lead_story: None,
        top_stories: vec![story("Single Top Story")],
        sections: vec![],
        deep_reads: vec![],
        duplicates_filtered: 1,
        total_articles_considered: 10,
        scope: BriefScope::AllFeeds,
        window: BriefWindow::Today,
    };
    let (_, single_body) = format_brief_notification(Some(&single_edition), &record);
    assert!(single_body.contains("Single Top Story"));
    assert!(single_body.contains("1 duplicate merged"));
    assert!(single_body.contains("1 story"));

    // Plain-text fallback when edition is None.
    let (_, plain_body) = format_brief_notification(None, &record);
    assert_eq!(plain_body, "Legacy plain text line");
}

#[test]
fn systemd_calendar_normalization_and_unit_rendering() {
    use std::path::PathBuf;
    use omafeeds::service::{
        SERVICE_UNIT_NAME, ServiceUnitConfig, TIMER_UNIT_NAME, install_unit_files,
        normalize_calendar_spec, query_service_status_in, remove_unit_files, render_service_unit,
        render_timer_unit,
    };

    assert_eq!(normalize_calendar_spec("07:00").unwrap(), "*-*-* 07:00:00");
    assert_eq!(normalize_calendar_spec("7:05").unwrap(), "*-*-* 07:05:00");
    assert_eq!(
        normalize_calendar_spec("06:30:15").unwrap(),
        "*-*-* 06:30:15"
    );
    assert_eq!(
        normalize_calendar_spec("Mon..Fri 07:30").unwrap(),
        "Mon..Fri 07:30"
    );
    assert_eq!(normalize_calendar_spec("daily").unwrap(), "daily");
    assert!(normalize_calendar_spec("").is_err());
    assert!(normalize_calendar_spec("25:00").is_err());
    assert!(normalize_calendar_spec("07:60").is_err());
    assert!(normalize_calendar_spec("07:00\nExecStart=/bin/sh").is_err());

    let cfg = ServiceUnitConfig {
        exec_path: PathBuf::from("/usr/local/bin/omafeeds"),
        schedule: "*-*-* 07:00:00".into(),
        notify: true,
        agent_override: Some("grok".into()),
    };
    let service = render_service_unit(&cfg);
    assert!(service.contains("Type=oneshot"));
    assert!(service.contains("After=network-online.target"));
    assert!(service.contains("agent-accounts/bin"));
    assert!(service.contains("ExecStart=/usr/local/bin/omafeeds brief --sync --notify --agent grok"));

    let no_notify_cfg = ServiceUnitConfig {
        exec_path: PathBuf::from("/opt/my apps/omafeeds"),
        schedule: "Mon..Fri 07:30".into(),
        notify: false,
        agent_override: None,
    };
    let service_no_notify = render_service_unit(&no_notify_cfg);
    assert!(service_no_notify.contains("ExecStart=\"/opt/my apps/omafeeds\" brief --sync\n"));
    assert!(!service_no_notify.contains("--notify"));

    let timer = render_timer_unit(&cfg);
    assert!(timer.contains("OnCalendar=*-*-* 07:00:00"));
    assert!(timer.contains("Persistent=true"));
    assert!(timer.contains("WantedBy=timers.target"));

    // Test atomic install, status inspection, and removal in an isolated TempDir.
    let dir = TempDir::new().unwrap();
    let (svc_path, tmr_path) = install_unit_files(dir.path(), &cfg).unwrap();
    assert_eq!(svc_path, dir.path().join(SERVICE_UNIT_NAME));
    assert_eq!(tmr_path, dir.path().join(TIMER_UNIT_NAME));
    assert!(svc_path.is_file());
    assert!(tmr_path.is_file());

    let status = query_service_status_in(dir.path());
    assert!(status.installed);
    assert_eq!(status.schedule.as_deref(), Some("*-*-* 07:00:00"));
    assert_eq!(
        status.exec_start.as_deref(),
        Some("/usr/local/bin/omafeeds brief --sync --notify --agent grok")
    );

    assert!(remove_unit_files(dir.path()).unwrap());
    assert!(!svc_path.exists());
    assert!(!tmr_path.exists());
    assert!(!remove_unit_files(dir.path()).unwrap());
}


// === Tests from feat/command-palette ===
#[test]
fn command_palette_fuzzy_matching_and_ranking() {
    use omafeeds::ui::command_palette::fuzzy_match;

    // Exact > prefix > word boundary > scattered subsequence.
    let exact = fuzzy_match("rust", "Rust").expect("exact match");
    let prefix = fuzzy_match("rust", "Rust Weekly").expect("prefix match");
    let boundary = fuzzy_match("rb", "Refresh Brief").expect("word boundary match");
    let scattered = fuzzy_match("rb", "ReaXdingXBar").expect("scattered match");

    assert!(exact.score > prefix.score);
    assert!(boundary.score > scattered.score);
    assert_eq!(exact.indices, vec![0, 1, 2, 3]);
    assert_eq!(boundary.indices, vec![0, 8]);

    // Non-matching queries return None.
    assert!(fuzzy_match("zzz", "Refresh Brief").is_none());
    assert!(fuzzy_match("longerquery", "short").is_none());

    // Empty query matches cleanly with score 0.
    let empty = fuzzy_match("   ", "Anything").expect("empty query matches");
    assert_eq!(empty.score, 0);
    assert!(empty.indices.is_empty());
}

#[test]
fn command_palette_builder_prefix_filters_and_dedup() {
    use std::collections::HashSet;

    use chrono::Utc;
    use omafeeds::models::{AgentInfo, CatalogEntry, Feed, SmartCounts};
    use omafeeds::ui::command_palette::{
        PaletteAction, PaletteContext, PaletteKind, build_palette_items, filter_palette_items,
    };

    let feeds = vec![
        Feed {
            id: 1,
            title: "Rust Blog".into(),
            url: "https://blog.rust-lang.org/feed.xml".into(),
            site_url: "https://blog.rust-lang.org".into(),
            category: "Tech & Engineering".into(),
            description: "Official Rust language blog".into(),
            icon_url: None,
            logo_url: None,
            last_fetched_at: None,
            last_error: None,
            unread_count: 3,
            total_count: 10,
        },
        Feed {
            id: 2,
            title: "LWN.net".into(),
            url: "https://lwn.net/headlines/rss".into(),
            site_url: "https://lwn.net".into(),
            category: "Tech & Engineering".into(),
            description: "Linux kernel and free software news".into(),
            icon_url: None,
            logo_url: None,
            last_fetched_at: None,
            last_error: None,
            unread_count: 2,
            total_count: 8,
        },
    ];

    let articles = vec![Article {
        id: 42,
        feed_id: 1,
        feed_title: "Rust Blog".into(),
        feed_category: "Tech & Engineering".into(),
        guid: "g-42".into(),
        title: "Announcing Rust 1.90".into(),
        url: "https://blog.rust-lang.org/1.90".into(),
        author: Some("Rust Team".into()),
        summary: "Release notes".into(),
        content_html: String::new(),
        content_text: "Release notes for Rust".into(),
        image_url: None,
        published_at: Utc::now(),
        is_read: false,
        is_starred: true,
        is_read_later: false,
        ai_summary: None,
        ai_takeaways: None,
        full_content_html: None,
        full_content_text: None,
        full_image_url: None,
        full_fetched_at: None,
    }];

    let catalog = vec![
        CatalogEntry {
            id: 100,
            title: "Rust Blog".into(),
            url: "https://blog.rust-lang.org/feed.xml".into(),
            site_url: "https://blog.rust-lang.org".into(),
            category: "Tech & Engineering".into(),
            description: "Official Rust blog".into(),
            tags: vec!["rust".into()],
            source: "curated".into(),
            verified: true,
            source_kind: omafeeds::models::CatalogSourceKind::Publication,
            featured: true,
            popularity: 92,
        },
        CatalogEntry {
            id: 101,
            title: "Quanta Magazine".into(),
            url: "https://www.quantamagazine.org/feed/".into(),
            site_url: "https://www.quantamagazine.org".into(),
            category: "Science".into(),
            description: "Math, physics, and CS reporting".into(),
            tags: vec!["science".into(), "physics".into()],
            source: "curated".into(),
            verified: true,
            source_kind: omafeeds::models::CatalogSourceKind::Publication,
            featured: true,
            popularity: 90,
        },
    ];

    let agents = vec![AgentInfo {
        id: "claude".into(),
        name: "Claude Code".into(),
        binary: "claude".into(),
        available: true,
        is_omarchy_default: true,
        description: "Anthropic Claude CLI".into(),
    }];

    let mut subscribed_urls = HashSet::new();
    subscribed_urls.insert("https://blog.rust-lang.org/feed.xml".into());

    let counts = SmartCounts {
        all: 18,
        unread: 5,
        starred: 1,
        read_later: 0,
    };

    let pctx = PaletteContext {
        feeds: &feeds,
        articles: &articles,
        catalog: &catalog,
        agents: &agents,
        subscribed_urls: &subscribed_urls,
        preferred_agent: "claude",
        show_breaking_wire: true,
        show_digest_history: false,
        unread_only: false,
        sort_order: SortOrder::NewestFirst,
        view_mode: PresentationMode::Magazine,
        has_selected_article: true,
        counts: &counts,
    };

    let items = build_palette_items(&pctx);

    // Core app actions are searchable.
    let brief_hits = filter_palette_items(&items, "ref brief", 10);
    assert!(
        brief_hits
            .iter()
            .any(|m| matches!(m.item.action, PaletteAction::RefreshDailyBrief))
    );

    let dir_hits = filter_palette_items(&items, "sync free dir", 10);
    assert!(
        dir_hits
            .iter()
            .any(|m| matches!(m.item.action, PaletteAction::SyncFreeDirectory))
    );

    let wire_hits = filter_palette_items(&items, "breaking wire", 10);
    assert!(
        wire_hits
            .iter()
            .any(|m| matches!(m.item.action, PaletteAction::ToggleBreakingWire))
    );

    let opml_hits = filter_palette_items(&items, "opml", 10);
    assert!(
        opml_hits
            .iter()
            .any(|m| matches!(m.item.action, PaletteAction::ExportOpml))
    );

    let agent_hits = filter_palette_items(&items, "switch claude", 10);
    assert!(agent_hits.iter().any(|m| matches!(
        &m.item.action,
        PaletteAction::SwitchAgent { id, .. } if id == "claude"
    )));

    // Prefix filters restrict results strictly to their target kinds.
    let actions_only = filter_palette_items(&items, ">", 100);
    assert!(!actions_only.is_empty());
    assert!(actions_only.iter().all(|m| m.item.kind == PaletteKind::Action));

    let feeds_and_cats = filter_palette_items(&items, "@", 100);
    assert!(!feeds_and_cats.is_empty());
    assert!(
        feeds_and_cats
            .iter()
            .all(|m| matches!(m.item.kind, PaletteKind::Feed | PaletteKind::Category))
    );

    let catalog_only = filter_palette_items(&items, "+quanta", 10);
    assert_eq!(catalog_only.len(), 1);
    assert!(matches!(
        catalog_only[0].item.action,
        PaletteAction::SubscribeCatalog(_)
    ));

    // Already-subscribed catalog entry navigates to the existing feed instead of re-subscribing.
    let subscribed_cat = filter_palette_items(&items, "+rust", 10);
    assert_eq!(subscribed_cat.len(), 1);
    assert!(matches!(
        subscribed_cat[0].item.action,
        PaletteAction::Navigate(NavTarget::Feed(1))
    ));

    // Recent article matching works.
    let art_hits = filter_palette_items(&items, "1.90", 10);
    assert!(
        art_hits
            .iter()
            .any(|m| matches!(m.item.action, PaletteAction::OpenArticle(42)))
    );
}

#[test]
fn command_palette_selection_step_wraps_cleanly() {
    use omafeeds::ui::command_palette::step_selection;

    assert_eq!(step_selection(0, 0, 1), 0);
    assert_eq!(step_selection(0, 0, -1), 0);
    assert_eq!(step_selection(0, 5, 1), 1);
    assert_eq!(step_selection(4, 5, 1), 0);
    assert_eq!(step_selection(0, 5, -1), 4);
    assert_eq!(step_selection(2, 5, -1), 1);
}

#[test]
fn command_palette_keybindings_do_not_leak_to_reader() {
    use gpui::{KeyBinding, KeyContext, Keymap, Keystroke};
    use omafeeds::ui::app::{
        CloseOverlay, NextArticle, PaletteClose, PaletteConfirm, PaletteDown, PaletteUp,
        PrevArticle, ToggleCommandPalette,
    };
    use omafeeds::ui::text_input::{InputEscape, InputSubmit};

    let reader = Some("Reader && !TextInput && !CommandPalette");
    let mut keymap = Keymap::default();
    keymap.add_bindings([
        KeyBinding::new("ctrl-k", ToggleCommandPalette, None),
        KeyBinding::new("up", PaletteUp, Some("CommandPalette")),
        KeyBinding::new("down", PaletteDown, Some("CommandPalette")),
        KeyBinding::new("enter", PaletteConfirm, Some("CommandPalette && !TextInput")),
        KeyBinding::new("escape", PaletteClose, Some("CommandPalette && !TextInput")),
        KeyBinding::new("escape", CloseOverlay, Some("!TextInput && !CommandPalette")),
        KeyBinding::new("enter", InputSubmit, Some("TextInput")),
        KeyBinding::new("escape", InputEscape, Some("TextInput")),
        KeyBinding::new("up", PrevArticle, reader),
        KeyBinding::new("down", NextArticle, reader),
        KeyBinding::new("j", NextArticle, reader),
        KeyBinding::new("k", PrevArticle, reader),
    ]);

    let mut reader_ctx = KeyContext::default();
    reader_ctx.add("Reader");
    let mut palette_ctx = KeyContext::default();
    palette_ctx.add("CommandPalette");
    let mut input_ctx = KeyContext::default();
    input_ctx.add("TextInput");

    // Stack when palette input is focused: Reader -> CommandPalette -> TextInput.
    let stack = vec![reader_ctx, palette_ctx, input_ctx];

    // Up/Down route to PaletteUp/PaletteDown (NOT PrevArticle/NextArticle).
    let (up_matched, _) = keymap.bindings_for_input(&[Keystroke::parse("up").unwrap()], &stack);
    assert_eq!(up_matched.len(), 1);
    assert!(up_matched[0].action().partial_eq(&PaletteUp));

    let (down_matched, _) =
        keymap.bindings_for_input(&[Keystroke::parse("down").unwrap()], &stack);
    assert_eq!(down_matched.len(), 1);
    assert!(down_matched[0].action().partial_eq(&PaletteDown));

    // Enter/Escape route to TextInput (never leaking to Reader).
    let (enter_matched, _) =
        keymap.bindings_for_input(&[Keystroke::parse("enter").unwrap()], &stack);
    assert_eq!(enter_matched.len(), 1);
    assert!(enter_matched[0].action().partial_eq(&InputSubmit));

    let (esc_matched, _) =
        keymap.bindings_for_input(&[Keystroke::parse("escape").unwrap()], &stack);
    assert_eq!(esc_matched.len(), 1);
    assert!(esc_matched[0].action().partial_eq(&InputEscape));

    // Ctrl+K toggles the palette from inside the input too.
    let (ctrl_k, _) = keymap.bindings_for_input(&[Keystroke::parse("ctrl-k").unwrap()], &stack);
    assert_eq!(ctrl_k.len(), 1);
    assert!(ctrl_k[0].action().partial_eq(&ToggleCommandPalette));

    // Reader single-key shortcuts do not fire while palette is open.
    for key in ["j", "k"] {
        let (matched, pending) =
            keymap.bindings_for_input(&[Keystroke::parse(key).unwrap()], &stack);
        assert!(matched.is_empty() && !pending);
    }
}


// === Tests from feat/feed-health-doctor ===
#[test]
fn feed_health_metrics_and_classification_across_all_statuses() {
    use chrono::{Duration, Utc};
    use omafeeds::feeds::ParsedArticle;
    use omafeeds::models::FeedHealthStatus;

    let db = Storage::open_in_memory().unwrap();
    let now = Utc::now();

    let make_article = |guid: &str, days_ago: i64| ParsedArticle {
        guid: guid.to_string(),
        title: format!("Post {guid}"),
        url: format!("https://example.org/{guid}"),
        author: None,
        summary: "Summary".into(),
        content_html: "<p>Body</p>".into(),
        content_text: "Body".into(),
        image_url: None,
        published_at: now - Duration::days(days_ago),
    };

    // 1. Healthy feed: fetched cleanly, moderate volume, high read ratio.
    let healthy_id = db
        .add_feed(
            "Healthy Weekly",
            "https://healthy.example/rss.xml",
            "https://healthy.example",
            "Tech",
            "",
            None,
        )
        .unwrap();
    db.record_feed_fetch_success(healthy_id, None, None, None, None)
        .unwrap();
    let healthy_arts = vec![make_article("h1", 2), make_article("h2", 9), make_article("h3", 16)];
    db.upsert_articles(healthy_id, &healthy_arts).unwrap();
    let stored_healthy = db
        .query_articles(&NavTarget::Feed(healthy_id), false, "", SortOrder::NewestFirst, 10)
        .unwrap();
    db.set_article_read(stored_healthy[0].id, true).unwrap();
    db.set_article_read(stored_healthy[1].id, true).unwrap();

    // 2. Failing feed: two consecutive fetch errors.
    let failing_id = db
        .add_feed(
            "Broken Feed",
            "https://broken.example/old-rss.xml",
            "https://broken.example",
            "Tech",
            "",
            None,
        )
        .unwrap();
    db.record_feed_fetch_error(failing_id, "HTTP 404 Not Found")
        .unwrap();
    db.record_feed_fetch_error(failing_id, "HTTP 410 Gone")
        .unwrap();

    // 3. Noisy feed: 90 articles in last 30 days (~21/wk), all unread.
    let noisy_id = db
        .add_feed(
            "Firehose News",
            "https://noisy.example/feed.xml",
            "https://noisy.example",
            "News",
            "",
            None,
        )
        .unwrap();
    db.record_feed_fetch_success(noisy_id, None, None, None, None)
        .unwrap();
    let noisy_arts: Vec<_> = (0..90)
        .map(|i| make_article(&format!("n{i}"), (i % 25) as i64))
        .collect();
    db.upsert_articles(noisy_id, &noisy_arts).unwrap();

    // 4. Dormant feed: fetched cleanly, last article published 95 days ago.
    let dormant_id = db
        .add_feed(
            "Sleepy Blog",
            "https://dormant.example/atom.xml",
            "https://dormant.example",
            "Essays",
            "",
            None,
        )
        .unwrap();
    db.record_feed_fetch_success(dormant_id, None, None, None, None)
        .unwrap();
    db.upsert_articles(dormant_id, &[make_article("d1", 95)])
        .unwrap();

    let reports = db.list_feed_health_at(now).unwrap();
    assert_eq!(reports.len(), 4);

    // Sorted by severity: Failing -> Noisy -> Dormant -> Healthy.
    assert_eq!(reports[0].feed_id, failing_id);
    assert_eq!(reports[0].status, FeedHealthStatus::Failing);
    assert_eq!(reports[0].consecutive_failures, 2);
    assert_eq!(reports[0].last_error.as_deref(), Some("HTTP 410 Gone"));

    assert_eq!(reports[1].feed_id, noisy_id);
    assert_eq!(reports[1].status, FeedHealthStatus::Noisy);
    assert_eq!(reports[1].total_articles, 90);
    assert_eq!(reports[1].unread_articles, 90);
    assert!((reports[1].posts_per_week - 21.0).abs() < 0.05);
    assert_eq!(reports[1].read_ratio, 0.0);

    assert_eq!(reports[2].feed_id, dormant_id);
    assert_eq!(reports[2].status, FeedHealthStatus::Dormant);
    assert_eq!(reports[2].recent_articles_30d, 0);
    assert_eq!(reports[2].posts_per_week, 0.0);

    assert_eq!(reports[3].feed_id, healthy_id);
    assert_eq!(reports[3].status, FeedHealthStatus::Healthy);
    assert_eq!(reports[3].read_articles, 2);
    assert_eq!(reports[3].unread_articles, 1);
    assert!((reports[3].read_ratio - (2.0 / 3.0)).abs() < 0.01);

    // Fetch recovery clears last_error and resets consecutive_failures.
    db.record_feed_fetch_success(failing_id, None, None, None, None)
        .unwrap();
    let after = db.list_feed_health_at(now).unwrap();
    let recovered = after.iter().find(|r| r.feed_id == failing_id).unwrap();
    assert_eq!(recovered.consecutive_failures, 0);
    assert!(recovered.last_error.is_none());
}

#[test]
fn feed_health_classification_edge_cases() {
    use chrono::{Duration, Utc};
    use omafeeds::models::{FeedHealthStatus, classify_feed_health};

    let now = Utc::now();

    // Brand-new never-fetched feed is not falsely marked Dormant.
    assert_eq!(
        classify_feed_health(None, None, 0, 0, 0, 0.0, 0.0, None, now),
        FeedHealthStatus::Healthy
    );

    // Fetched feed with zero articles is Dormant.
    assert_eq!(
        classify_feed_health(Some(now), None, 0, 0, 0, 0.0, 0.0, None, now),
        FeedHealthStatus::Dormant
    );

    // Failing takes precedence over Noisy and Dormant.
    assert_eq!(
        classify_feed_health(
            Some(now),
            Some("timeout"),
            1,
            100,
            95,
            0.05,
            30.0,
            Some(now - Duration::days(120)),
            now
        ),
        FeedHealthStatus::Failing
    );

    // High unread backlog with very low read ratio triggers Noisy even at moderate volume.
    assert_eq!(
        classify_feed_health(
            Some(now),
            None,
            0,
            60,
            55,
            5.0 / 60.0,
            6.0,
            Some(now - Duration::days(1)),
            now
        ),
        FeedHealthStatus::Noisy
    );
}

#[test]
fn feed_auto_repair_updates_url_preserves_articles_and_rejects_conflicts() {
    use chrono::Utc;
    use omafeeds::feeds::ParsedArticle;

    let db = Storage::open_in_memory().unwrap();
    let feed_a = db
        .add_feed(
            "Old Feed",
            "https://site.example/broken.xml",
            "https://site.example",
            "Engineering",
            "",
            None,
        )
        .unwrap();
    let _feed_b = db
        .add_feed(
            "Other Feed",
            "https://other.example/rss.xml",
            "https://other.example",
            "News",
            "",
            None,
        )
        .unwrap();

    db.upsert_articles(
        feed_a,
        &[ParsedArticle {
            guid: "g1".into(),
            title: "Existing Post".into(),
            url: "https://site.example/post-1".into(),
            author: None,
            summary: "Kept".into(),
            content_html: String::new(),
            content_text: "Kept".into(),
            image_url: None,
            published_at: Utc::now(),
        }],
    )
    .unwrap();
    let art_id = db
        .query_articles(&NavTarget::Feed(feed_a), false, "", SortOrder::NewestFirst, 10)
        .unwrap()[0]
        .id;
    db.toggle_article_starred(art_id).unwrap();
    db.record_feed_fetch_error(feed_a, "HTTP 404").unwrap();

    // Updating to a URL already owned by another feed must fail cleanly.
    let conflict = db.update_feed_url(
        feed_a,
        "https://other.example/rss.xml",
        None,
        None,
        None,
        None,
    );
    assert!(conflict.is_err());

    // Updating to a new URL clears error, resets failures, and preserves category + starred article.
    db.update_feed_url(
        feed_a,
        "https://site.example/new-feed.xml",
        Some("Repaired Feed"),
        Some("https://site.example"),
        Some("Fresh description"),
        None,
    )
    .unwrap();

    let feeds = db.list_feeds().unwrap();
    let repaired = feeds.iter().find(|f| f.id == feed_a).unwrap();
    assert_eq!(repaired.url, "https://site.example/new-feed.xml");
    assert_eq!(repaired.title, "Repaired Feed");
    assert_eq!(repaired.category, "Engineering");
    assert!(repaired.last_error.is_none());

    let starred = db
        .query_articles(&NavTarget::Starred, false, "", SortOrder::NewestFirst, 10)
        .unwrap();
    assert_eq!(starred.len(), 1);
    assert_eq!(starred[0].id, art_id);
}

#[test]
fn repair_candidate_urls_prioritizes_site_url_and_deduplicates() {
    use omafeeds::feeds::repair_candidate_urls;

    let candidates = repair_candidate_urls(
        "https://feeds.example.org/old/rss.xml",
        "https://blog.example.org/",
    );
    assert_eq!(
        candidates,
        vec![
            "https://blog.example.org/".to_string(),
            "https://feeds.example.org/".to_string(),
        ]
    );

    // Same origin deduplicates cleanly.
    let deduped = repair_candidate_urls(
        "https://blog.example.org/old-feed.xml",
        "blog.example.org",
    );
    assert_eq!(deduped, vec!["https://blog.example.org/".to_string()]);

    // Empty site_url falls back to feed origin.
    let fallback = repair_candidate_urls("https://kernel.example.org/rss/all.xml", "");
    assert_eq!(fallback, vec!["https://kernel.example.org/".to_string()]);
}


// === Tests from feat/signal-control ===
#[test]
fn signal_control_settings_default_and_roundtrip() {
    let dir = TempDir::new().unwrap();
    let legacy_path = dir.path().join("legacy.toml");
    fs::write(&legacy_path, "reader_font_size = 16.0\n").unwrap();
    let legacy = UserSettings::load_from(&legacy_path).unwrap();
    assert!(legacy.mute_keywords.is_empty());
    assert!(legacy.watchlist_topics.is_empty());
    assert!(!legacy.notify_watchlist_on_sync);

    let path = dir.path().join("signals.toml");
    let mut settings = UserSettings::default();
    settings.mute_keywords = vec!["sponsored".into(), "crypto".into()];
    settings.watchlist_topics = vec!["Rust".into(), "AI".into()];
    settings.notify_watchlist_on_sync = true;
    settings.save_to(&path).unwrap();

    let loaded = UserSettings::load_from(&path).unwrap();
    assert_eq!(loaded.mute_keywords, vec!["sponsored", "crypto"]);
    assert_eq!(loaded.watchlist_topics, vec!["Rust", "AI"]);
    assert!(loaded.notify_watchlist_on_sync);
}

#[test]
fn signal_control_matching_precedence_and_word_boundaries() {
    use omafeeds::signals::{
        add_rule, build_watchlist_notifications, filter_daily_brief_edition, is_article_muted,
        matched_watchlist_topics, matches_keyword, remove_rule,
    };

    // Normalization & case-insensitive deduplication.
    let mut rules = Vec::new();
    assert!(!add_rule(&mut rules, "   "));
    assert!(add_rule(&mut rules, "  Sponsored   Post "));
    assert!(!add_rule(&mut rules, "sponsored post"));
    assert_eq!(rules, vec!["Sponsored Post"]);
    assert!(remove_rule(&mut rules, "SPONSORED POST"));
    assert!(rules.is_empty());

    // Short alphanumeric tokens require word boundaries; longer phrases use substring.
    assert!(matches_keyword("OpenAI releases new AI model", "ai"));
    assert!(matches_keyword("AI-powered Linux desktop", "ai"));
    assert!(!matches_keyword("He said it would rain today", "ai"));
    assert!(matches_keyword("Cryptocurrency markets wobble", "crypto"));
    assert!(matches_keyword("This is a Sponsored Post from Acme", "sponsored post"));

    let now = chrono::Utc::now();
    let make_art = |id: i64, title: &str, summary: &str, feed: &str, cat: &str| Article {
        id,
        feed_id: 1,
        feed_title: feed.into(),
        feed_category: cat.into(),
        guid: format!("g-{id}"),
        title: title.into(),
        url: format!("https://example.org/{id}"),
        author: Some("Jane Doe".into()),
        summary: summary.into(),
        content_html: String::new(),
        content_text: summary.into(),
        image_url: None,
        published_at: now,
        is_read: false,
        is_starred: false,
        is_read_later: false,
        ai_summary: None,
        ai_takeaways: None,
        full_content_html: None,
        full_content_text: None,
        full_image_url: None,
        full_fetched_at: None,
    };

    let rust_ai = make_art(1, "Rust + AI Compiler Benchmarks", "Fast builds", "LWN", "Systems");
    let sponsored_rust = make_art(2, "Sponsored: Rust Cloud Hosting", "Promo", "AdBlog", "Tech");
    let plain = make_art(3, "He said rain is expected", "Weather report", "Daily", "Weather");

    let muted = vec!["sponsored".into()];
    let watch = vec!["Rust".into(), "AI".into()];

    assert!(!is_article_muted(&rust_ai, &muted));
    assert!(is_article_muted(&sponsored_rust, &muted));
    assert_eq!(
        matched_watchlist_topics(&rust_ai, &watch, &muted),
        vec!["Rust", "AI"]
    );
    // Mute takes precedence over watchlist.
    assert!(matched_watchlist_topics(&sponsored_rust, &watch, &muted).is_empty());
    // "ai" must not match "said" or "rain".
    assert!(matched_watchlist_topics(&plain, &watch, &muted).is_empty());

    // Daily Brief filtering promotes from top_stories when lead is muted and drops empty sections.
    let story = |id: i64, headline: &str| omafeeds::models::BriefStory {
        article_id: id,
        headline: headline.into(),
        summary: format!("Summary of {headline}"),
        why_it_matters: String::new(),
        source_name: "News".into(),
        category: "Tech".into(),
        url: format!("https://example.org/{id}"),
        image_url: None,
        published_label: "1h ago".into(),
        also_covered_by: vec![],
    };
    let edition = DailyBriefEdition {
        masthead: "OMAFEEDS DAILY".into(),
        edition_summary: "Today".into(),
        lead_story: Some(story(1, "Sponsored Crypto Giveaway")),
        top_stories: vec![story(2, "Linux 7.0 Released"), story(3, "GPUI Updates")],
        sections: vec![omafeeds::models::BriefSection {
            title: "Promo".into(),
            stories: vec![story(4, "Sponsored Deal")],
        }],
        deep_reads: vec![story(5, "Rust Async Internals")],
        duplicates_filtered: 0,
        total_articles_considered: 5,
        scope: BriefScope::AllFeeds,
        window: BriefWindow::Today,
    };
    let filtered = filter_daily_brief_edition(&edition, &muted);
    assert_eq!(filtered.lead_story.as_ref().unwrap().article_id, 2);
    assert_eq!(filtered.top_stories.len(), 1);
    assert_eq!(filtered.top_stories[0].article_id, 3);
    assert!(filtered.sections.is_empty());
    assert_eq!(filtered.deep_reads.len(), 1);

    // Notification payload batching: <= 3 individual, 4+ grouped.
    let two = vec![
        (&rust_ai, vec!["Rust".into(), "AI".into()]),
        (&plain, vec!["Weather".into()]),
    ];
    let payloads_two = build_watchlist_notifications(&two);
    assert_eq!(payloads_two.len(), 2);
    assert!(payloads_two[0].0.contains("Rust, AI"));

    let four = vec![
        (&rust_ai, vec!["Rust".into()]),
        (&rust_ai, vec!["AI".into()]),
        (&rust_ai, vec!["Rust".into()]),
        (&rust_ai, vec!["AI".into()]),
    ];
    let payloads_four = build_watchlist_notifications(&four);
    assert_eq!(payloads_four.len(), 1);
    assert!(payloads_four[0].0.contains("4 new stories"));
    assert!(payloads_four[0].1.contains("…and 1 more"));
}

#[test]
fn storage_mute_filtering_and_new_article_id_tracking() {
    let db = Storage::open_in_memory().unwrap();
    let rss = br#"<?xml version="1.0" encoding="UTF-8"?>
    <rss version="2.0"><channel><title>Tech Wire</title><link>https://wire.example</link>
      <item><guid>m1</guid><title>Sponsored: Buy Widget</title><link>https://wire.example/1</link><description>Ad copy</description></item>
      <item><guid>m2</guid><title>Rust 2.0 Roadmap</title><link>https://wire.example/2</link><description>Systems news</description></item>
      <item><guid>m3</guid><title>Hyprland Compositor Tips</title><link>https://wire.example/3</link><description>Wayland guide</description></item>
    </channel></rss>"#;
    let parsed = parse_feed_bytes(rss, "https://wire.example/rss.xml").unwrap();
    let feed_id = db
        .add_feed(&parsed.title, &parsed.url, &parsed.site_url, "Tech", "", None)
        .unwrap();

    let new_ids = db
        .upsert_articles_returning_new_ids(feed_id, &parsed.articles)
        .unwrap();
    assert_eq!(new_ids.len(), 3);
    // Re-upserting existing GUIDs returns no new IDs.
    let repeat_ids = db
        .upsert_articles_returning_new_ids(feed_id, &parsed.articles)
        .unwrap();
    assert!(repeat_ids.is_empty());

    let loaded = db.get_articles_by_ids(&new_ids).unwrap();
    assert_eq!(loaded.len(), 3);

    let muted = vec!["sponsored".into()];
    let visible = db
        .query_articles_filtered(
            &NavTarget::AllArticles,
            false,
            "",
            &muted,
            SortOrder::NewestFirst,
            10,
        )
        .unwrap();
    assert_eq!(visible.len(), 2);
    assert!(visible.iter().all(|a| !a.title.contains("Sponsored")));

    let counts = db.smart_counts_filtered(&muted).unwrap();
    assert_eq!(counts.all, 2);
    assert_eq!(counts.unread, 2);

    let feeds = db.list_feeds_filtered(&muted).unwrap();
    assert_eq!(feeds[0].unread_count, 2);
    assert_eq!(feeds[0].total_count, 2);
}


// === Tests from feat/full-article-reader ===
#[test]
fn readability_extracts_main_article_strips_boilerplate_and_resolves_images() {
    let html = r#"<!doctype html>
    <html>
      <head>
        <title>Rust GPUI Deep Dive</title>
        <meta property="og:image" content="/assets/hero-cover.jpg" />
        <style>.body { color: red; }</style>
        <script>console.log("tracking");</script>
      </head>
      <body>
        <nav class="navbar">
          <a href="/">Home</a>
          <a href="/news">News</a>
          <a href="/about">About</a>
        </nav>
        <aside class="sidebar">
          <p>Subscribe to our newsletter for weekly updates and exclusive deals.</p>
          <a href="/promo">Click here</a>
        </aside>
        <main>
          <article class="post-content">
            <h1>Building Fast Desktop Apps in Rust</h1>
            <p>Modern desktop software on Linux benefits tremendously from GPU-accelerated UI frameworks that keep frame times low, predictable, and crisp on high-DPI displays.</p>
            <h2>Architecture Overview</h2>
            <p>By separating state management from layout and painting, GPUI lets developers compose complex split-pane interfaces with clean ergonomics and minimal allocations.</p>
            <blockquote>Fast feedback loops make reading and writing software genuinely joyful.</blockquote>
            <pre>cargo test --workspace</pre>
            <ul>
              <li>Deterministic SQLite storage with WAL mode</li>
              <li>Native Wayland and X11 rendering without Electron overhead</li>
            </ul>
            <p>
              <img src="data:image/gif;base64,R0lGODlhAQABAAAAACw=" data-src="/assets/diagram.png" alt="Pipeline diagram" />
              <img src="https://tracker.example/pixel.gif" width="1" height="1" />
              <img src="/assets/icon.svg" />
            </p>
            <div class="newsletter-signup">Sign up for our daily email digest!</div>
            <div class="related-posts"><a href="/other">Related Story 1</a></div>
          </article>
        </main>
        <footer>Copyright 2026 Example Media. All rights reserved.</footer>
      </body>
    </html>"#;

    let extracted =
        extract_readable_article(html, "https://blog.example.org/posts/rust-gpui").unwrap();

    assert_eq!(
        extracted.hero_image_url.as_deref(),
        Some("https://blog.example.org/assets/hero-cover.jpg")
    );
    assert_eq!(
        extracted.inline_image_urls,
        vec!["https://blog.example.org/assets/diagram.png".to_string()]
    );
    assert!(extracted.content_text.contains("GPU-accelerated UI frameworks"));
    assert!(extracted.content_text.contains("cargo test --workspace"));
    assert!(!extracted.content_text.contains("Sign up for our daily email"));
    assert!(!extracted.content_text.contains("Copyright 2026"));
    assert!(!extracted.content_text.contains("console.log"));

    let blocks = parse_content_blocks(
        &extracted.content_html,
        &extracted.content_text,
        Some("https://blog.example.org/posts/rust-gpui"),
    );
    assert!(blocks.iter().any(|b| matches!(b, ContentBlock::Heading { level: 2, text } if text == "Architecture Overview")));
    assert!(blocks.iter().any(|b| matches!(b, ContentBlock::Quote(q) if q.contains("Fast feedback loops"))));
    assert!(blocks.iter().any(|b| matches!(b, ContentBlock::Code(c) if c.contains("cargo test"))));
    assert!(blocks.iter().any(|b| matches!(b, ContentBlock::ListItem(l) if l.contains("Wayland"))));
    assert!(blocks.iter().any(|b| matches!(b, ContentBlock::Image { url, .. } if url == "https://blog.example.org/assets/diagram.png")));

    // Empty or JS-only pages must error cleanly rather than returning empty/garbage content.
    let js_only = "<html><body><div id=\"root\"></div><script>boot()</script></body></html>";
    assert!(extract_readable_article(js_only, "https://spa.example.org/post").is_err());
}

#[test]
fn truncated_teaser_detection_distinguishes_stubs_from_full_articles() {
    let now = chrono::Utc::now();
    let base_article = |html: &str, text: &str, full_text: Option<&str>| Article {
        id: 1,
        feed_id: 1,
        feed_title: "Example Feed".into(),
        feed_category: "Tech".into(),
        guid: "g1".into(),
        title: "Test Post".into(),
        url: "https://example.org/post".into(),
        author: None,
        summary: text.into(),
        content_html: html.into(),
        content_text: text.into(),
        image_url: None,
        published_at: now,
        is_read: false,
        is_starred: false,
        is_read_later: false,
        ai_summary: None,
        ai_takeaways: None,
        full_content_html: full_text.map(|t| format!("<p>{t}</p>")),
        full_content_text: full_text.map(str::to_string),
        full_image_url: None,
        full_fetched_at: full_text.map(|_| now),
    };

    // Short HN-style stub
    let hn_stub = base_article("<p><a href=\"https://news.ycombinator.com\">Comments</a></p>", "Comments", None);
    assert!(is_likely_truncated_teaser(&hn_stub));

    // Ellipsis teaser
    let ellipsis = base_article(
        "<p>A brief intro paragraph that cuts off right before the interesting part […]</p>",
        "A brief intro paragraph that cuts off right before the interesting part […]",
        None,
    );
    assert!(is_likely_truncated_teaser(&ellipsis));

    // Full multi-paragraph RSS article should NOT be flagged as truncated
    let long_body = "Paragraph one explains the full technical context of the release in detail with concrete benchmark numbers and architectural trade-offs across Linux desktop compositors. ".repeat(6);
    let full_rss = base_article(
        &format!("<p>{long_body}</p><p>{long_body}</p><p>{long_body}</p>"),
        &long_body,
        None,
    );
    assert!(!is_likely_truncated_teaser(&full_rss));

    // Already-fetched article is never flagged for auto-fetch again
    let already_fetched = base_article("<p>Short</p>", "Short", Some("Full cached text here."));
    assert!(!is_likely_truncated_teaser(&already_fetched));
}

#[test]
fn storage_caches_full_article_preserves_on_reupsert_migrates_legacy_db_and_feeds_ai() {
    let db = Storage::open_in_memory().unwrap();
    let rss = br#"<?xml version="1.0" encoding="UTF-8"?>
    <rss version="2.0"><channel><title>Teaser News</title><link>https://teaser.example</link>
      <item><guid>t1</guid><title>Kernel Scheduler Deep Dive</title><link>https://teaser.example/sched</link><description>Short RSS teaser only [...]</description></item>
    </channel></rss>"#;
    let parsed = parse_feed_bytes(rss, "https://teaser.example/rss.xml").unwrap();
    let feed_id = db
        .add_feed(&parsed.title, &parsed.url, &parsed.site_url, "Linux", "", None)
        .unwrap();
    assert_eq!(db.upsert_articles(feed_id, &parsed.articles).unwrap(), 1);

    let initial = db
        .query_articles(&NavTarget::Feed(feed_id), false, "", SortOrder::NewestFirst, 10)
        .unwrap();
    let art_id = initial[0].id;
    assert!(!initial[0].has_full_content());
    assert!(initial[0].image_url.is_none());

    // Cache full article HTML, text, and hero image.
    let full_text = "The new EEVDF scheduler introduces latency-nice tuning and eliminates priority inversion across NUMA nodes.";
    let full_html = format!("<p>{full_text}</p>");
    db.save_article_full_content(
        art_id,
        &full_html,
        full_text,
        Some("https://teaser.example/hero.jpg"),
    )
    .unwrap();

    // Re-upserting the RSS feed must NOT wipe cached full_content_*.
    assert_eq!(db.upsert_articles(feed_id, &parsed.articles).unwrap(), 0);

    // Search must match keywords that only exist inside full_content_text.
    let hits = db
        .query_articles(&NavTarget::AllArticles, false, "EEVDF", SortOrder::NewestFirst, 10)
        .unwrap();
    assert_eq!(hits.len(), 1);
    let art = &hits[0];
    assert!(art.has_full_content());
    assert_eq!(art.effective_content_text(), full_text);
    assert_eq!(
        art.effective_image_url(),
        Some("https://teaser.example/hero.jpg")
    );
    assert_eq!(
        art.image_url.as_deref(),
        Some("https://teaser.example/hero.jpg")
    );

    // Verify AI action receives the cached full text (not the short RSS teaser).
    let dir = TempDir::new().unwrap();
    let script = dir.path().join("echo-prompt.sh");
    fs::write(&script, "#!/bin/sh\nprintf '%s' \"$1\"\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

    let mut settings = UserSettings::default();
    settings.preferred_agent = "custom".into();
    settings.custom_agent_command = format!("{} {{prompt}}", script.display());

    let (_, echoed_prompt) =
        run_article_ai_action(&settings, art, &AiActionKind::Summarize).unwrap();
    assert!(echoed_prompt.contains("EEVDF scheduler"));
    assert!(!echoed_prompt.contains("Short RSS teaser only"));

    // Verify settings default + roundtrip for auto_fetch_full_articles.
    let settings_path = dir.path().join("settings.toml");
    fs::write(&settings_path, "reader_font_size = 16.0\n").unwrap();
    let legacy_loaded = UserSettings::load_from(&settings_path).unwrap();
    assert!(!legacy_loaded.auto_fetch_full_articles);

    let mut updated_settings = legacy_loaded;
    updated_settings.auto_fetch_full_articles = true;
    updated_settings.save_to(&settings_path).unwrap();
    assert!(
        UserSettings::load_from(&settings_path)
            .unwrap()
            .auto_fetch_full_articles
    );

    // Verify legacy SQLite DB without full_content_* columns migrates cleanly on open_at.
    let legacy_db_path = dir.path().join("legacy.db");
    {
        let conn = rusqlite::Connection::open(&legacy_db_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE feeds (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                url TEXT NOT NULL UNIQUE,
                site_url TEXT NOT NULL DEFAULT '',
                category TEXT NOT NULL DEFAULT 'General',
                description TEXT NOT NULL DEFAULT '',
                icon_url TEXT,
                last_fetched_at TEXT,
                last_error TEXT
            );
            CREATE TABLE articles (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                feed_id INTEGER NOT NULL REFERENCES feeds(id) ON DELETE CASCADE,
                guid TEXT NOT NULL,
                title TEXT NOT NULL,
                url TEXT NOT NULL,
                author TEXT,
                summary TEXT NOT NULL DEFAULT '',
                content_html TEXT NOT NULL DEFAULT '',
                content_text TEXT NOT NULL DEFAULT '',
                image_url TEXT,
                published_at TEXT NOT NULL,
                is_read INTEGER NOT NULL DEFAULT 0,
                is_starred INTEGER NOT NULL DEFAULT 0,
                is_read_later INTEGER NOT NULL DEFAULT 0,
                ai_summary TEXT,
                ai_takeaways TEXT,
                fetched_at TEXT NOT NULL,
                UNIQUE(feed_id, guid)
            );",
        )
        .unwrap();
    }
    let migrated = Storage::open_at(&legacy_db_path).unwrap();
    let f_id = migrated
        .add_feed("Legacy", "https://legacy.example/rss", "", "General", "", None)
        .unwrap();
    migrated.upsert_articles(f_id, &parsed.articles).unwrap();
    let legacy_arts = migrated
        .query_articles(&NavTarget::AllArticles, false, "", SortOrder::NewestFirst, 10)
        .unwrap();
    assert_eq!(legacy_arts.len(), 1);
    migrated
        .save_article_full_content(legacy_arts[0].id, "<p>Full</p>", "Full", None)
        .unwrap();
}


// === Tests from feat/compare-coverage ===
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
        full_content_html: None,
        full_content_text: None,
        full_image_url: None,
        full_fetched_at: None,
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
        full_content_html: None,
        full_content_text: None,
        full_image_url: None,
        full_fetched_at: None,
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


// === Tests from feat/focus-and-scoped-briefs ===
#[test]
fn focus_mode_shortcut_binds_z_only_outside_text_inputs() {
    use gpui::{KeyBinding, KeyContext, Keymap, Keystroke};

    let reader = Some("Reader && !TextInput");
    let mut keymap = Keymap::default();
    keymap.add_bindings([KeyBinding::new("z", omafeeds::ui::app::ToggleFocusMode, reader)]);

    let mut reader_ctx = KeyContext::default();
    reader_ctx.add("Reader");

    let mut input_ctx = KeyContext::default();
    input_ctx.add("TextInput");

    let (matched_reader, _) =
        keymap.bindings_for_input(&[Keystroke::parse("z").unwrap()], &[reader_ctx.clone()]);
    assert_eq!(matched_reader.len(), 1);

    let (matched_input, pending_input) = keymap.bindings_for_input(
        &[Keystroke::parse("z").unwrap()],
        &[reader_ctx, input_ctx],
    );
    assert!(matched_input.is_empty() && !pending_input);
}

#[test]
fn scoped_brief_queries_filter_by_time_window_category_and_unread() {
    let db = Storage::open_in_memory().unwrap();
    let rust_feed = db
        .add_feed("Rust Blog", "https://rust.example/rss", "https://rust.example", "Rust", "", None)
        .unwrap();
    let linux_feed = db
        .add_feed("Linux News", "https://linux.example/rss", "https://linux.example", "Linux", "", None)
        .unwrap();

    let now = chrono::Utc::now();
    let make = |guid: &str, title: &str, hours_ago: i64| ParsedArticle {
        guid: guid.into(),
        title: title.into(),
        url: format!("https://example.org/{guid}"),
        author: None,
        summary: format!("Summary {title}"),
        content_html: String::new(),
        content_text: format!("Body {title}"),
        image_url: None,
        published_at: now - chrono::Duration::hours(hours_ago),
    };

    db.upsert_articles(
        rust_feed,
        &[
            make("r-2h", "Rust 2h ago", 2),
            make("r-36h", "Rust 36h ago", 36),
            make("r-5d", "Rust 5d ago", 24 * 5),
            make("r-14d", "Rust 14d ago", 24 * 14),
        ],
    )
    .unwrap();
    db.upsert_articles(linux_feed, &[make("l-3h", "Linux 3h ago", 3)])
        .unwrap();

    // Today (24h) across all feeds: r-2h and l-3h.
    let today_all = db
        .query_articles_for_brief(&BriefScope::AllFeeds, BriefWindow::Today, false, 50)
        .unwrap();
    assert_eq!(today_all.len(), 2);

    // 48h Catch-Up across all feeds: r-2h, l-3h, r-36h.
    let catchup_all = db
        .query_articles_for_brief(&BriefScope::AllFeeds, BriefWindow::CatchUp48h, false, 50)
        .unwrap();
    assert_eq!(catchup_all.len(), 3);

    // This Week (7d) across all feeds: r-2h, l-3h, r-36h, r-5d (excludes r-14d).
    let week_all = db
        .query_articles_for_brief(&BriefScope::AllFeeds, BriefWindow::ThisWeek, false, 50)
        .unwrap();
    assert_eq!(week_all.len(), 4);
    assert!(week_all.iter().all(|a| a.guid != "r-14d"));

    // Category-scoped ("Rust") for 48h: only r-2h and r-36h.
    let rust_48h = db
        .query_articles_for_brief(
            &BriefScope::Category("Rust".into()),
            BriefWindow::CatchUp48h,
            false,
            50,
        )
        .unwrap();
    assert_eq!(rust_48h.len(), 2);
    assert!(rust_48h.iter().all(|a| a.feed_category == "Rust"));

    // Unread-only filter excludes read articles.
    db.set_article_read(rust_48h[0].id, true).unwrap();
    let rust_48h_unread = db
        .query_articles_for_brief(
            &BriefScope::Category("Rust".into()),
            BriefWindow::CatchUp48h,
            true,
            50,
        )
        .unwrap();
    assert_eq!(rust_48h_unread.len(), 1);
}

#[test]
fn scoped_digest_metadata_persists_and_legacy_json_defaults() {
    let db = Storage::open_in_memory().unwrap();
    let rec1 = db
        .save_digest_scoped(
            "All Feeds · Today · Dec 10, 15:00",
            "{}",
            "agy",
            &BriefScope::AllFeeds,
            BriefWindow::Today,
        )
        .unwrap();
    let rec2 = db
        .save_digest_scoped(
            "Rust · 48h · Dec 10, 15:05",
            "{}",
            "claude",
            &BriefScope::Category("Rust".into()),
            BriefWindow::CatchUp48h,
        )
        .unwrap();

    assert_eq!(rec1.scope, BriefScope::AllFeeds);
    assert_eq!(rec1.window, BriefWindow::Today);
    assert_eq!(rec2.scope, BriefScope::Category("Rust".into()));
    assert_eq!(rec2.window, BriefWindow::CatchUp48h);

    let listed = db.list_digests(10).unwrap();
    assert_eq!(listed.len(), 2);
    let rust_saved = listed.iter().find(|d| d.id == rec2.id).unwrap();
    assert_eq!(rust_saved.scope, BriefScope::Category("Rust".into()));
    assert_eq!(rust_saved.window, BriefWindow::CatchUp48h);

    // Legacy DailyBriefEdition JSON without `scope` or `window` fields deserializes with defaults.
    let legacy_json = r#"{
      "masthead": "OMAFEEDS DAILY",
      "edition_summary": "Legacy summary.",
      "lead_story": null,
      "top_stories": [],
      "sections": [],
      "deep_reads": [],
      "duplicates_filtered": 0,
      "total_articles_considered": 3
    }"#;
    let parsed = DailyBriefEdition::from_digest_content(legacy_json).unwrap();
    assert_eq!(parsed.scope, BriefScope::AllFeeds);
    assert_eq!(parsed.window, BriefWindow::Today);
}

#[test]
fn scoped_brief_prompt_and_hydration_include_window_and_category() {
    let now = chrono::Utc::now();
    let articles = vec![Article {
        id: 42,
        feed_id: 1,
        feed_title: "LWN.net".into(),
        feed_category: "Linux & Open Source".into(),
        guid: "g-42".into(),
        title: "Kernel Scheduler Deep Dive".into(),
        url: "https://lwn.example/42".into(),
        author: None,
        summary: "Scheduler improvements land in mainline.".into(),
        content_html: String::new(),
        content_text: "Scheduler improvements land in mainline.".into(),
        image_url: None,
        published_at: now,
        is_read: false,
        is_starred: false,
        is_read_later: false,
        ai_summary: None,
        ai_takeaways: None,
        full_content_html: None,
        full_content_text: None,
        full_image_url: None,
        full_fetched_at: None,
    }];

    let cat_scope = BriefScope::Category("Linux & Open Source".into());
    let prompt_48h = build_daily_brief_prompt(&articles, &cat_scope, BriefWindow::CatchUp48h);
    assert!(prompt_48h.contains("48 hours"));
    assert!(prompt_48h.contains("Linux & Open Source"));
    assert!(prompt_48h.contains("[id=42]"));

    let prompt_week =
        build_daily_brief_prompt(&articles, &BriefScope::AllFeeds, BriefWindow::ThisWeek);
    assert!(prompt_week.contains("7 days"));
    assert!(prompt_week.contains("all of the user's RSS feeds"));

    let raw_json = r#"{
      "edition_summary": "Kernel scheduling leads Linux coverage over the past 48 hours.",
      "lead_story": {
        "article_id": 42,
        "headline": "Kernel Scheduler Overhaul Lands",
        "summary": "Major scheduling changes merge into mainline.",
        "why_it_matters": "Improves desktop latency.",
        "duplicate_article_ids": []
      },
      "top_stories": [],
      "sections": [],
      "deep_reads": []
    }"#;

    let edition = parse_daily_brief_json_with_meta(
        raw_json,
        &articles,
        cat_scope.clone(),
        BriefWindow::CatchUp48h,
    )
    .unwrap();
    assert_eq!(edition.scope, cat_scope);
    assert_eq!(edition.window, BriefWindow::CatchUp48h);
    assert_eq!(edition.masthead, "LINUX & OPEN SOURCE · 48H CATCH-UP");
    assert_eq!(edition.lead_story.as_ref().unwrap().article_id, 42);
}


// === Tests from feat/omarchy-topbar-plugin ===
#[test]
fn top_stories_snapshot_from_brief_and_fallback() {
    use chrono::{Duration, Utc};
    use omafeeds::feeds::ParsedArticle;
    use omafeeds::models::{BriefCoverage, BriefStory, DailyBriefEdition};
    use omafeeds::top_stories::{
        TopStoriesSnapshot, build_top_stories_snapshot, write_snapshot_atomic,
    };

    let db = Storage::open_in_memory().unwrap();
    let feed_id = db
        .add_feed("Ars Technica", "https://ars.example/rss", "", "Tech", "", None)
        .unwrap();

    let now = Utc::now();
    let articles: Vec<ParsedArticle> = (1..=6)
        .map(|idx| ParsedArticle {
            guid: format!("story-{idx}"),
            title: format!("Headline {idx}"),
            url: format!("https://ars.example/{idx}"),
            author: None,
            summary: format!("Summary text for story {idx}."),
            content_html: String::new(),
            content_text: format!("Body {idx}"),
            image_url: None,
            published_at: now - Duration::minutes(idx * 15),
        })
        .collect();
    db.upsert_articles(feed_id, &articles).unwrap();

    // Without a digest, fallback returns up to 5 newest unread articles.
    // A single source is not breaking just because it is recent.
    let fallback = build_top_stories_snapshot(&db, 5).unwrap();
    assert_eq!(fallback.stories.len(), 5);
    assert_eq!(fallback.unread_count, 6);
    assert!(!fallback.has_breaking);
    assert_eq!(fallback.breaking_count, 0);
    assert!(fallback.brief_generated_at.is_none());
    assert_eq!(fallback.stories[0].merged_count, 1);

    let stored = db
        .query_articles(
            &NavTarget::AllArticles,
            false,
            "",
            SortOrder::NewestFirst,
            10,
        )
        .unwrap();
    let a1 = &stored[0];
    let a2 = &stored[1];

    // Verify get_article_by_id finds exact article.
    let fetched = db.get_article_by_id(a1.id).unwrap().unwrap();
    assert_eq!(fetched.id, a1.id);
    assert_eq!(fetched.title, a1.title);

    // Save a structured DailyBriefEdition with merged coverage and verify top-stories uses it.
    let edition = DailyBriefEdition {
        masthead: "Daily Brief".into(),
        edition_summary: "Big day in tech.".into(),
        lead_story: Some(BriefStory {
            article_id: a1.id,
            headline: "Major Kernel Release".into(),
            summary: "Linux ships major scheduling improvements.".into(),
            why_it_matters: "Faster desktop responsiveness.".into(),
            source_name: "Ars Technica".into(),
            category: "Tech".into(),
            url: a1.url.clone(),
            image_url: None,
            published_label: "yesterday".into(),
            also_covered_by: vec![
                BriefCoverage {
                    article_id: a2.id,
                    source_name: "LWN".into(),
                    title: "Kernel release notes".into(),
                    url: a2.url.clone(),
                },
                BriefCoverage {
                    article_id: stored[2].id,
                    source_name: "Phoronix".into(),
                    title: "Benchmarks".into(),
                    url: stored[2].url.clone(),
                },
            ],
        }),
        top_stories: vec![BriefStory {
            article_id: a2.id,
            headline: "Rust 2024 Stabilized".into(),
            summary: "New edition lands with async improvements.".into(),
            why_it_matters: "Cleaner code.".into(),
            source_name: "LWN".into(),
            category: "Tech".into(),
            url: a2.url.clone(),
            image_url: None,
            published_label: "30m ago".into(),
            also_covered_by: vec![],
        }],
        sections: vec![],
        deep_reads: vec![],
        duplicates_filtered: 2,
        total_articles_considered: 6,
        scope: BriefScope::AllFeeds,
        window: BriefWindow::Today,
    };
    let json_content = serde_json::to_string(&edition).unwrap();
    db.save_digest("Edition", &json_content, "grok").unwrap();

    let snap = build_top_stories_snapshot(&db, 5).unwrap();
    assert_eq!(snap.schema_version, 1);
    assert!(snap.brief_generated_at.is_some());
    assert_eq!(snap.stories.len(), 5);
    assert_eq!(snap.stories[0].article_id, a1.id);
    assert_eq!(snap.stories[0].headline, "Major Kernel Release");
    assert_eq!(snap.stories[0].merged_count, 3);
    assert_eq!(snap.stories[0].extra_sources, 2);
    assert!(snap.stories[0].is_breaking);
    assert_ne!(snap.stories[0].published_label, "yesterday");
    assert!(!snap.stories[1].is_breaking);
    assert_eq!(snap.breaking_count, 1);

    // Atomic file write & JSON round-trip.
    let tmp = tempfile::tempdir().unwrap();
    let status_path = tmp.path().join("omafeeds").join("bar-status.json");
    write_snapshot_atomic(&snap, &status_path).unwrap();
    let raw = std::fs::read_to_string(&status_path).unwrap();
    let roundtrip: TopStoriesSnapshot = serde_json::from_str(&raw).unwrap();
    assert_eq!(roundtrip.stories.len(), 5);
    assert_eq!(roundtrip.stories[0].merged_count, 3);
}

#[test]
fn ipc_unix_socket_roundtrip_and_stale_cleanup() {
    use omafeeds::ipc::{IpcCommand, spawn_ipc_server_at, try_send_to_socket};
    use std::sync::mpsc;
    use std::time::Duration;

    let tmp = tempfile::tempdir().unwrap();
    let sock_path = tmp.path().join("omafeeds-test.sock");

    // No server running yet -> returns false.
    assert!(!try_send_to_socket(&sock_path, &IpcCommand::Focus));

    // Create a stale socket file to verify server cleans it up automatically.
    std::fs::write(&sock_path, b"stale").unwrap();
    assert!(sock_path.exists());

    let (tx, rx) = mpsc::channel();
    let guard = spawn_ipc_server_at(sock_path.clone(), tx).unwrap();

    // Send OpenArticle command and verify round-trip.
    let sent = try_send_to_socket(&sock_path, &IpcCommand::OpenArticle { article_id: 77 });
    assert!(sent, "IPC client should receive ok acknowledgement");
    let received = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(received, IpcCommand::OpenArticle { article_id: 77 });

    // Send OpenNav command.
    assert!(try_send_to_socket(
        &sock_path,
        &IpcCommand::OpenNav {
            nav: "briefing".into()
        }
    ));
    let received_nav = rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(
        received_nav,
        IpcCommand::OpenNav {
            nav: "briefing".into()
        }
    );

    // Dropping guard removes the socket file cleanly.
    drop(guard);
    assert!(!sock_path.exists());
}


// === Tests from feat/video-playback ===
#[test]
fn detects_youtube_vimeo_peertube_and_html5_videos_in_content_blocks() {
    use omafeeds::models::VideoProvider;
    use omafeeds::video::detect_video_url;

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
    use omafeeds::models::VideoProvider;

    let yt_atom = br#"<?xml version="1.0" encoding="UTF-8"?>
    <feed xmlns:yt="http://www.youtube.com/xml/schemas/2015"
          xmlns:media="http://search.yahoo.com/mrss/"
          xmlns="http://www.w3.org/2005/Atom">
      <title>Omarchy Channel</title>
      <link rel="alternate" href="https://www.youtube.com/channel/UC1234567890123456789012"/>
      <entry>
        <id>yt:video:xyz98765432</id>
        <title>Building Omafeeds in GPUI</title>
        <link rel="alternate" href="https://www.youtube.com/watch?v=xyz98765432"/>
        <media:group>
          <media:title>Building Omafeeds in GPUI</media:title>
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
    use omafeeds::video::{extract_youtube_feed_url_from_html, youtube_feed_url_from_url};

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
    use omafeeds::models::VideoProvider;
    use omafeeds::video::{LaunchOutcome, VideoBackends, VideoPlayer, build_mpv_pip_args};

    let args = build_mpv_pip_args(
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        Some("Demo Video"),
        Some(Path::new("/usr/bin/yt-dlp")),
    );
    assert!(args.iter().any(|a| a == "--hwdec=auto-safe"));
    assert!(args.iter().any(|a| a == "--ontop"));
    assert!(args.iter().any(|a| a == "--wayland-app-id=omafeeds-pip"));
    assert!(args.iter().any(|a| a == "--target-colorspace-hint=no"));
    assert!(!args.iter().any(|a| a == "--force-window=immediate"));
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

#[test]
fn nav_history_tracks_back_forward_dedup_branch_truncation_cap_and_feed_pruning() {
    use omafeeds::ui::nav_history::{NavEntry, NavHistory};

    let mut brief = NavEntry::new(NavTarget::AiBriefing);
    brief.selected_digest_id = Some(10);
    brief.brief_window = BriefWindow::Today;

    let mut history = NavHistory::with_capacity(brief.clone(), 4);
    assert!(!history.can_go_back());
    assert!(!history.can_go_forward());
    assert_eq!(history.current(), &brief);

    // Duplicate push is a no-op.
    assert!(!history.push(brief.clone()));
    assert_eq!(history.len(), 1);

    // Navigate from Daily Brief -> Article 42 -> Feed 7 -> Discover("Rust").
    let mut art_42 = NavEntry::new(NavTarget::AllArticles);
    art_42.selected_article_id = Some(42);
    assert!(history.push(art_42.clone()));

    let mut feed_7 = NavEntry::new(NavTarget::Feed(7));
    feed_7.selected_article_id = Some(99);
    assert!(history.push(feed_7.clone()));

    let mut discover_rust = NavEntry::new(NavTarget::Discover);
    discover_rust.selected_catalog_category = "Rust".into();
    assert!(history.push(discover_rust.clone()));

    assert_eq!(history.len(), 4);
    assert!(history.can_go_back());
    assert!(!history.can_go_forward());

    // Back twice -> lands on Article 42, then Brief.
    assert_eq!(history.go_back(), Some(feed_7.clone()));
    assert_eq!(history.go_back(), Some(art_42.clone()));
    assert!(history.can_go_back());
    assert!(history.can_go_forward());

    // Forward once -> Feed 7.
    assert_eq!(history.go_forward(), Some(feed_7.clone()));

    // Pushing a new target truncates forward branch (Discover("Rust") is dropped).
    let starred = NavEntry::new(NavTarget::Starred);
    assert!(history.push(starred.clone()));
    assert!(!history.can_go_forward());
    assert_eq!(history.len(), 4);

    // Pushing beyond capacity (4) evicts oldest entry (brief).
    let unread = NavEntry::new(NavTarget::Unread);
    assert!(history.push(unread.clone()));
    assert_eq!(history.len(), 4);
    assert_eq!(history.current(), &unread);

    // Pruning feed 7 removes Feed(7) and keeps cursor valid.
    history.prune_feed(7);
    assert_eq!(history.current(), &unread);
    assert_eq!(history.go_back(), Some(starred));
    assert_eq!(history.go_back(), Some(art_42));
    assert_eq!(history.go_back(), None);
}

#[test]
fn context_menu_builders_and_viewport_clamping() {
    use omafeeds::models::CatalogEntry;
    use omafeeds::ui::context_menu::{
        ContextMenuAction, ContextMenuEntry, ContextMenuTarget, build_context_menu_entries,
        clamp_menu_position, estimate_menu_height,
    };

    // Sidebar feed menu has open, mark read, refresh, browser, copy, and destructive unsubscribe.
    let feed_entries = build_context_menu_entries(&ContextMenuTarget::SidebarFeed {
        feed_id: 12,
        title: "Rust Blog".into(),
        url: "https://blog.rust-lang.org/feed.xml".into(),
        site_url: "https://blog.rust-lang.org".into(),
    });
    assert!(feed_entries.iter().any(|e| matches!(
        e,
        ContextMenuEntry::Item {
            action: ContextMenuAction::MarkNavRead(NavTarget::Feed(12)),
            ..
        }
    )));
    assert!(feed_entries.iter().any(|e| matches!(
        e,
        ContextMenuEntry::Item {
            danger: true,
            action: ContextMenuAction::UnsubscribeFeed(12),
            ..
        }
    )));

    // Sidebar category menu includes Brief Category and Mark All Read.
    let cat_entries = build_context_menu_entries(&ContextMenuTarget::SidebarCategory {
        category: "Tech".into(),
        collapsed: false,
    });
    assert!(cat_entries.iter().any(|e| matches!(
        e,
        ContextMenuEntry::Item {
            action: ContextMenuAction::BriefCategory(c),
            ..
        } if c == "Tech"
    )));
    assert!(cat_entries.iter().any(|e| matches!(
        e,
        ContextMenuEntry::Item {
            action: ContextMenuAction::MarkNavRead(NavTarget::Category(c)),
            ..
        } if c == "Tech"
    )));

    // Article menu omits "Open in Reader" when already in_reader, includes it otherwise.
    let list_art = build_context_menu_entries(&ContextMenuTarget::Article {
        article_id: 5,
        feed_id: 2,
        url: "https://example.org/post".into(),
        is_read: false,
        is_starred: false,
        is_read_later: false,
        has_full_content: false,
        viewing_full: false,
        in_reader: false,
    });
    assert!(list_art.iter().any(|e| matches!(
        e,
        ContextMenuEntry::Item {
            action: ContextMenuAction::OpenArticleInReader(5),
            ..
        }
    )));
    assert!(list_art.iter().any(|e| matches!(
        e,
        ContextMenuEntry::Item {
            action: ContextMenuAction::CopyLink(u),
            ..
        } if u == "https://example.org/post"
    )));

    let reader_art = build_context_menu_entries(&ContextMenuTarget::Article {
        article_id: 5,
        feed_id: 2,
        url: "https://example.org/post".into(),
        is_read: true,
        is_starred: true,
        is_read_later: true,
        has_full_content: true,
        viewing_full: true,
        in_reader: true,
    });
    assert!(!reader_art.iter().any(|e| matches!(
        e,
        ContextMenuEntry::Item {
            action: ContextMenuAction::OpenArticleInReader(_),
            ..
        }
    )));

    // Daily Brief story with multiple sources includes Compare Coverage.
    let brief_story = BriefStory {
        article_id: 88,
        headline: "Major Release".into(),
        source_name: "LWN".into(),
        category: "Linux".into(),
        summary: "Summary".into(),
        why_it_matters: "Important".into(),
        url: "https://lwn.net/1".into(),
        image_url: None,
        published_label: "1h ago".into(),
        also_covered_by: vec![BriefCoverage {
            article_id: 89,
            source_name: "Phoronix".into(),
            title: "Major Release".into(),
            url: "https://phoronix.com/1".into(),
        }],
    };
    let brief_entries = build_context_menu_entries(&ContextMenuTarget::BriefStory {
        story: brief_story,
        is_read: false,
        is_starred: false,
        is_read_later: false,
        has_full_content: false,
    });
    assert!(brief_entries.iter().any(|e| matches!(
        e,
        ContextMenuEntry::Item {
            action: ContextMenuAction::CompareStoryCoverage(_),
            ..
        }
    )));

    // Catalog feed menu omits Follow when already subscribed.
    let cat_feed = CatalogEntry {
        id: 1,
        title: "Lobsters".into(),
        url: "https://lobste.rs/rss".into(),
        site_url: "https://lobste.rs".into(),
        category: "Tech".into(),
        description: "Computing links".into(),
        tags: vec!["rust".into()],
        source: "builtin".into(),
        verified: true,
        source_kind: omafeeds::models::CatalogSourceKind::Community,
        featured: true,
        popularity: 94,
    };
    let subbed_entries = build_context_menu_entries(&ContextMenuTarget::CatalogFeed {
        entry: cat_feed,
        is_subscribed: true,
    });
    assert!(!subbed_entries.iter().any(|e| matches!(
        e,
        ContextMenuEntry::Item {
            action: ContextMenuAction::SubscribeCatalog(_),
            ..
        }
    )));

    // Viewport clamping keeps menu within [8, viewport - size - 8].
    let est_h = estimate_menu_height(&list_art);
    assert!(est_h > 100.0);
    let (cx, cy) = clamp_menu_position((1180.0, 760.0), (236.0, est_h), (1200.0, 800.0));
    assert!(cx + 236.0 <= 1200.0 - 8.0 + 0.01);
    assert!(cy + est_h <= 800.0 - 8.0 + 0.01);
    assert_eq!(clamp_menu_position((-10.0, -5.0), (200.0, 150.0), (1200.0, 800.0)), (8.0, 8.0));
}

#[test]
fn user_settings_bar_plugin_fields_default_and_round_trip() {
    use omafeeds::config::UserSettings;

    // Legacy settings.toml without any bar_plugin_* fields must deserialize with sensible defaults.
    let legacy_toml = r#"
refresh_interval_minutes = 30
mark_read_on_open = false
"#;
    let parsed: UserSettings = toml::from_str(legacy_toml).expect("parse legacy settings");
    assert_eq!(parsed.refresh_interval_minutes, 30);
    assert!(!parsed.mark_read_on_open);
    assert_eq!(parsed.bar_plugin_story_count, 5);
    assert!(parsed.bar_plugin_show_unread_badge);
    assert!(parsed.bar_plugin_highlight_breaking);
    assert!(parsed.bar_plugin_show_summaries);

    // Custom bar plugin settings must persist and reload cleanly.
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("settings.toml");
    let custom = UserSettings {
        bar_plugin_story_count: 8,
        bar_plugin_show_unread_badge: false,
        bar_plugin_highlight_breaking: false,
        bar_plugin_show_summaries: false,
        ..UserSettings::default()
    };
    custom.save_to(&path).expect("save custom settings");
    let reloaded = UserSettings::load_from(&path).expect("reload custom settings");
    assert_eq!(reloaded.bar_plugin_story_count, 8);
    assert!(!reloaded.bar_plugin_show_unread_badge);
    assert!(!reloaded.bar_plugin_highlight_breaking);
    assert!(!reloaded.bar_plugin_show_summaries);
}

#[test]
fn top_stories_snapshot_respects_plugin_settings_and_display_defaults() {
    use chrono::Utc;
    use omafeeds::config::UserSettings;
    use omafeeds::feeds::ParsedArticle;
    use omafeeds::storage::Storage;
    use omafeeds::top_stories::{
        BarPluginDisplayPrefs, TopStoriesSnapshot, build_top_stories_snapshot_with_settings,
    };

    let db = Storage::open_in_memory().expect("in-memory db");
    let feed_id = db
        .add_feed("Test Wire", "https://example.org/feed.xml", "", "Tech", "", None)
        .expect("insert feed");
    let now = Utc::now();
    let articles: Vec<ParsedArticle> = (1..=7)
        .map(|i| ParsedArticle {
            guid: format!("story-{i}"),
            title: format!("Headline {i}"),
            url: format!("https://example.org/story/{i}"),
            author: None,
            summary: format!("Summary text {i}"),
            content_html: String::new(),
            content_text: format!("Body {i}"),
            image_url: None,
            published_at: now - chrono::Duration::minutes(i * 5),
        })
        .collect();
    db.upsert_articles(feed_id, &articles).expect("insert articles");

    let settings = UserSettings {
        bar_plugin_story_count: 3,
        bar_plugin_show_unread_badge: false,
        bar_plugin_highlight_breaking: true,
        bar_plugin_show_summaries: false,
        ..UserSettings::default()
    };
    let snapshot =
        build_top_stories_snapshot_with_settings(&db, &settings).expect("build snapshot");
    assert_eq!(snapshot.stories.len(), 3);
    assert_eq!(
        snapshot.display,
        BarPluginDisplayPrefs {
            show_unread_badge: false,
            highlight_breaking: true,
            show_summaries: false,
        }
    );

    // Backwards-compatibility: snapshot JSON without `display` deserializes with all-true defaults.
    let legacy_json = serde_json::json!({
        "schema_version": 1,
        "updated_at": Utc::now(),
        "brief_generated_at": null,
        "unread_count": 2,
        "breaking_count": 0,
        "has_breaking": false,
        "stories": []
    });
    let parsed: TopStoriesSnapshot =
        serde_json::from_value(legacy_json).expect("deserialize legacy snapshot");
    assert_eq!(parsed.display, BarPluginDisplayPrefs::default());
}

#[test]
fn bar_plugin_files_install_update_legacy_cleanup_and_uninstall() {
    use omafeeds::top_stories::{
        LEGACY_PLUGIN_ID, PLUGIN_ID, install_bar_plugin_files, query_bar_plugin_status_in,
        uninstall_bar_plugin_files,
    };

    let dir = tempfile::tempdir().expect("tempdir");
    let plugins_dir = dir.path();

    // Create a stale legacy copy to verify install cleans it up.
    let legacy_dir = plugins_dir.join(LEGACY_PLUGIN_ID);
    std::fs::create_dir_all(&legacy_dir).expect("create legacy dir");
    std::fs::write(legacy_dir.join("manifest.json"), "{}").expect("write legacy manifest");

    let before = query_bar_plugin_status_in(plugins_dir);
    assert!(!before.installed);
    assert!(before.legacy_present);

    let target = install_bar_plugin_files(plugins_dir).expect("install plugin files");
    assert_eq!(target, plugins_dir.join(PLUGIN_ID));
    assert!(!legacy_dir.exists(), "legacy plugin dir should be removed");

    let installed = query_bar_plugin_status_in(plugins_dir);
    assert!(installed.installed);
    assert!(installed.up_to_date);
    assert!(!installed.legacy_present);
    assert!(target.join("i18n/en.json").is_file());
    let qml = std::fs::read_to_string(target.join("BarWidget.qml")).expect("read widget");
    assert!(qml.contains("id: storyRepeater"));
    assert!(qml.contains("itemAt"));
    assert!(!qml.contains("interval: 15000"));
    assert!(qml.contains("footer.syncFailed"));

    // Tampering with a file marks the installed copy out of date.
    std::fs::write(target.join("BarWidget.qml"), "// old").expect("tamper qml");
    let stale = query_bar_plugin_status_in(plugins_dir);
    assert!(stale.installed);
    assert!(!stale.up_to_date);

    // Uninstall removes everything cleanly.
    assert!(uninstall_bar_plugin_files(plugins_dir).expect("uninstall"));
    let after = query_bar_plugin_status_in(plugins_dir);
    assert!(!after.installed);
    assert!(!after.up_to_date);
    assert!(!uninstall_bar_plugin_files(plugins_dir).expect("idempotent uninstall"));
}

// --- Living Storylines ---

#[test]
fn storylines_sqlite_crud_chronological_order_pin_and_preserve() {
    use chrono::{Duration, Utc};
    use omafeeds::storylines::{
        StorylineArticleLink, StorylineExtraction, StorylineStage, StorylineUpdate,
    };

    let db = Storage::open_in_memory().expect("in-memory db");
    let feed_id = db
        .add_feed(
            "Systems Weekly",
            "https://example.org/rss.xml",
            "https://example.org",
            "Tech",
            "Systems engineering",
            None,
        )
        .expect("add feed");

    let now = Utc::now();
    let parsed = vec![
        ParsedArticle {
            guid: "sl-1".into(),
            title: "Rust Compiler Gains Parallel Frontend".into(),
            url: "https://example.org/sl-1".into(),
            author: Some("Alice".into()),
            summary: "Initial announcement of parallel rustc frontend.".into(),
            content_html: "<p>Announcement</p>".into(),
            content_text: "Announcement".into(),
            image_url: None,
            published_at: now - Duration::days(10),
        },
        ParsedArticle {
            guid: "sl-2".into(),
            title: "Benchmarking Parallel Rustc on Large Workspaces".into(),
            url: "https://example.org/sl-2".into(),
            author: Some("Bob".into()),
            summary: "Detailed compile-time benchmarks and memory profiles.".into(),
            content_html: "<p>Benchmarks</p>".into(),
            content_text: "Benchmarks".into(),
            image_url: None,
            published_at: now - Duration::days(5),
        },
        ParsedArticle {
            guid: "sl-3".into(),
            title: "Why Build Latency Shapes Software Architecture".into(),
            url: "https://example.org/sl-3".into(),
            author: Some("Carol".into()),
            summary: "Long-form essay on fast feedback loops.".into(),
            content_html: "<p>Essay</p>".into(),
            content_text: "Essay".into(),
            image_url: None,
            published_at: now - Duration::days(1),
        },
    ];
    let ids = db
        .upsert_articles_returning_new_ids(feed_id, &parsed)
        .expect("insert articles");
    assert_eq!(ids.len(), 3);

    // Initial extraction creates a storyline with News + Tech articles.
    let initial = StorylineExtraction {
        storylines: vec![StorylineUpdate {
            existing_storyline_id: None,
            slug: "parallel-rustc".into(),
            title: "Parallel Rust Compiler Frontend".into(),
            topic_summary: "Tracking rustc's move to a parallel frontend.".into(),
            delta_summary: "Initial benchmarks landed showing 30% faster builds.".into(),
            articles: vec![
                StorylineArticleLink {
                    article_id: ids[1],
                    stage: StorylineStage::Tech,
                    milestone_note: "First real-world workspace benchmarks.".into(),
                },
                StorylineArticleLink {
                    article_id: ids[0],
                    stage: StorylineStage::News,
                    milestone_note: "Feature announced on nightly.".into(),
                },
            ],
        }],
    };
    let affected = db
        .apply_storyline_extraction(&initial, "grok")
        .expect("apply initial");
    assert_eq!(affected.len(), 1);
    let sid = affected[0];

    // Pin storyline and verify ordering + chronological News -> Tech articles.
    assert!(db.toggle_storyline_pinned(sid).expect("pin storyline"));
    let list = db.list_storylines().expect("list storylines");
    assert_eq!(list.len(), 1);
    assert!(list[0].is_pinned);
    assert_eq!(list[0].articles.len(), 2);
    assert_eq!(list[0].articles[0].article_id, ids[0]);
    assert_eq!(list[0].articles[0].stage, StorylineStage::News);
    assert_eq!(list[0].articles[1].article_id, ids[1]);
    assert_eq!(list[0].articles[1].stage, StorylineStage::Tech);
    let original_first_seen = list[0].first_seen_at;

    // Subsequent update threads the Essay article in, updates delta, and preserves pin + first_seen_at.
    let followup = StorylineExtraction {
        storylines: vec![StorylineUpdate {
            existing_storyline_id: Some(sid),
            slug: "parallel-rustc".into(),
            title: "Parallel Rust Compiler Frontend".into(),
            topic_summary: "Tracking rustc's parallel frontend rollout and impact.".into(),
            delta_summary: "New essays explore how faster compiles reshape monorepo design.".into(),
            articles: vec![StorylineArticleLink {
                article_id: ids[2],
                stage: StorylineStage::Essay,
                milestone_note: "Synthesizes architectural implications.".into(),
            }],
        }],
    };
    db.apply_storyline_extraction(&followup, "grok")
        .expect("apply followup");

    let updated = db
        .get_storyline(sid)
        .expect("get storyline")
        .expect("storyline exists");
    assert!(updated.is_pinned, "pin flag must be preserved across updates");
    assert_eq!(updated.first_seen_at, original_first_seen);
    assert_eq!(updated.articles.len(), 3);
    assert_eq!(updated.stage_counts(), (1, 1, 1));
    assert_eq!(updated.articles[2].article_id, ids[2]);
    assert_eq!(updated.articles[2].stage, StorylineStage::Essay);
    assert!(updated.delta_summary.contains("monorepo"));

    // Delete cascades cleanly.
    db.delete_storyline(sid).expect("delete storyline");
    assert!(db.list_storylines().expect("list empty").is_empty());
}

#[test]
fn storylines_prompt_and_grok_json_schema_parsing() {
    use chrono::Utc;
    use omafeeds::storylines::{
        STORYLINES_JSON_SCHEMA, Storyline, StorylineStage, build_storylines_prompt,
        normalize_storyline_slug, parse_storylines_json,
    };

    // Schema must be valid JSON with additionalProperties: false.
    let schema_val: serde_json::Value =
        serde_json::from_str(STORYLINES_JSON_SCHEMA).expect("valid storylines schema JSON");
    assert_eq!(schema_val["additionalProperties"], false);

    let now = Utc::now();
    let articles = vec![
        Article {
            id: 101,
            feed_id: 1,
            feed_title: "TechWire".into(),
            feed_category: "Tech".into(),
            guid: "g1".into(),
            title: "Open-Weight Reasoning Model v2 Ships".into(),
            url: "https://example.org/101".into(),
            author: None,
            summary: "New open weights released.".into(),
            content_html: String::new(),
            content_text: String::new(),
            image_url: None,
            published_at: now,
            is_read: false,
            is_starred: false,
            is_read_later: false,
            ai_summary: None,
            ai_takeaways: None,
            full_content_html: None,
            full_content_text: None,
            full_image_url: None,
            full_fetched_at: None,
        },
        Article {
            id: 102,
            feed_id: 2,
            feed_title: "DeepSystems".into(),
            feed_category: "AI".into(),
            guid: "g2".into(),
            title: "Inside the Attention Kernel of Model v2".into(),
            url: "https://example.org/102".into(),
            author: None,
            summary: "Kernel benchmarks and quantization analysis.".into(),
            content_html: String::new(),
            content_text: String::new(),
            image_url: None,
            published_at: now,
            is_read: false,
            is_starred: false,
            is_read_later: false,
            ai_summary: None,
            ai_takeaways: None,
            full_content_html: None,
            full_content_text: None,
            full_image_url: None,
            full_fetched_at: None,
        },
    ];

    let existing = vec![Storyline {
        id: 7,
        slug: "open-weight-reasoning".into(),
        title: "Open-Weight Reasoning Models".into(),
        topic_summary: "Tracking open-weight reasoning releases.".into(),
        delta_summary: "v1 launched last week.".into(),
        is_pinned: true,
        first_seen_at: now,
        last_updated_at: now,
        agent_name: "grok".into(),
        articles: Vec::new(),
    }];

    let prompt = build_storylines_prompt(&existing, &articles, 14);
    assert!(prompt.contains("storyline_id=7"));
    assert!(prompt.contains("open-weight-reasoning"));
    assert!(prompt.contains("[id=101]"));
    assert!(prompt.contains("[id=102]"));

    // Parse Grok `--output-format json --json-schema` structured_output envelope,
    // filtering out hallucinated article_id 999 and deduplicating 101.
    let grok_envelope = r#"{
        "type": "result",
        "is_error": false,
        "structured_output": {
            "storylines": [
                {
                    "existing_storyline_id": 7,
                    "slug": "ignored-when-existing",
                    "title": "Open-Weight Reasoning Models",
                    "topic_summary": "Evolution of open-weight reasoning architectures.",
                    "delta_summary": "v2 shipped this week with verified kernel speedups.",
                    "articles": [
                        {"article_id": 101, "stage": "news", "milestone_note": "v2 release announced."},
                        {"article_id": 101, "stage": "news", "milestone_note": "duplicate id ignored."},
                        {"article_id": 102, "stage": "technical", "milestone_note": "Deep dive on attention kernels."},
                        {"article_id": 999, "stage": "essay", "milestone_note": "hallucinated id filtered out."}
                    ]
                }
            ]
        }
    }"#;

    let parsed = parse_storylines_json(grok_envelope, &articles, &existing)
        .expect("parse grok storyline envelope");
    assert_eq!(parsed.storylines.len(), 1);
    let sl = &parsed.storylines[0];
    assert_eq!(sl.existing_storyline_id, Some(7));
    assert_eq!(sl.slug, "open-weight-reasoning");
    assert_eq!(sl.articles.len(), 2);
    assert_eq!(sl.articles[0].article_id, 101);
    assert_eq!(sl.articles[0].stage, StorylineStage::News);
    assert_eq!(sl.articles[1].article_id, 102);
    assert_eq!(sl.articles[1].stage, StorylineStage::Tech);

    // Error envelope must surface as Err.
    let err_env = r#"{"is_error": true, "result": "rate limit exceeded"}"#;
    assert!(parse_storylines_json(err_env, &articles, &existing).is_err());

    assert_eq!(
        normalize_storyline_slug("", "Wayland & Linux Desktop 2026!"),
        "wayland-linux-desktop-2026"
    );
    assert_eq!(NavTarget::Storylines.title(&[]), "Living Storylines");
}

#[test]
fn storylines_end_to_end_with_mock_agent() {
    use chrono::Utc;
    use omafeeds::storylines::run_storylines_update;

    let dir = TempDir::new().expect("tempdir");
    let script = dir.path().join("mock-storylines-agent.sh");
    fs::write(
        &script,
        r#"#!/bin/sh
cat <<'EOF'
{
  "storylines": [
    {
      "existing_storyline_id": null,
      "slug": "linux-wayland-hdr",
      "title": "Linux Wayland HDR Adoption",
      "topic_summary": "Tracking HDR protocol and compositor support on Linux.",
      "delta_summary": "Compositors merged color-management v1 and essays weigh desktop readiness.",
      "articles": [
        {"article_id": 1, "stage": "news", "milestone_note": "Protocol v1 merged."},
        {"article_id": 2, "stage": "essay", "milestone_note": "State of Linux HDR reflection."}
      ]
    }
  ]
}
EOF
"#,
    )
    .expect("write mock script");
    let mut perms = fs::metadata(&script).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&script, perms).unwrap();

    let db = Storage::open_in_memory().expect("db");
    let feed_id = db
        .add_feed("Linux Desk", "https://example.org/linux.xml", "", "Linux", "", None)
        .unwrap();
    let now = Utc::now();
    db.upsert_articles(
        feed_id,
        &[
            ParsedArticle {
                guid: "hdr-1".into(),
                title: "Wayland Color Management v1 Merged".into(),
                url: "https://example.org/hdr-1".into(),
                author: None,
                summary: "Protocol milestone.".into(),
                content_html: String::new(),
                content_text: String::new(),
                image_url: None,
                published_at: now - chrono::Duration::days(6),
            },
            ParsedArticle {
                guid: "hdr-2".into(),
                title: "Reflecting on HDR on the Linux Desktop".into(),
                url: "https://example.org/hdr-2".into(),
                author: None,
                summary: "Long-form essay.".into(),
                content_html: String::new(),
                content_text: String::new(),
                image_url: None,
                published_at: now - chrono::Duration::days(1),
            },
        ],
    )
    .unwrap();

    let recent = db.query_articles_for_storylines(14, 50).unwrap();
    assert_eq!(recent.len(), 2);

    let mut settings = UserSettings::default();
    settings.preferred_agent = "custom".into();
    settings.custom_agent_command = script.to_string_lossy().into_owned();

    let (agent_id, extraction) =
        run_storylines_update(&settings, &[], &recent, 14).expect("run mock storylines");
    assert_eq!(agent_id, "custom");
    assert_eq!(extraction.storylines.len(), 1);

    db.apply_storyline_extraction(&extraction, &agent_id)
        .expect("persist extracted storylines");
    let stored = db.list_storylines().expect("list stored storylines");
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].slug, "linux-wayland-hdr");
    assert_eq!(stored[0].articles.len(), 2);
    assert_eq!(stored[0].stage_counts(), (1, 0, 1));
}

// --- Cross-Feed Bridges & Tension Radar Tests ---

fn sense_article(id: i64, feed_id: i64, source: &str, category: &str, title: &str) -> Article {
    Article {
        id,
        feed_id,
        feed_title: source.into(),
        feed_category: category.into(),
        guid: format!("sense-{id}"),
        title: title.into(),
        url: format!("https://example.test/{id}"),
        author: None,
        summary: format!("Summary for {title}"),
        content_html: String::new(),
        content_text: format!("Body of {title} from {source}."),
        image_url: None,
        published_at: chrono::Utc::now(),
        is_read: false,
        is_starred: false,
        is_read_later: false,
        ai_summary: None,
        ai_takeaways: None,
        full_content_html: None,
        full_content_text: None,
        full_image_url: None,
        full_fetched_at: None,
    }
}

#[test]
fn parses_cross_feed_sense_from_grok_envelope_fences_and_errors() {
    use omafeeds::bridges::{BridgeRelationship, parse_cross_feed_sense};
    use omafeeds::models::BriefWindow;

    let articles = vec![
        sense_article(10, 1, "Nature", "Science", "Lab equipment paper"),
        sense_article(11, 2, "Politico", "Politics", "Export-control hearing"),
        sense_article(12, 3, "Quanta", "Science", "Materials replication study"),
        sense_article(13, 4, "The Economist", "Business", "Market price note"),
        sense_article(14, 1, "Wired", "Technology", "Radio-band gadget review"),
    ];

    let envelope = r#"{
      "is_error": false,
      "structured_output": {
        "bridges": [
          {
            "article_ids": [10, 11, 13],
            "relationship": "technical_context",
            "insight": "Chip export rules are changing the lab equipment scientists can buy."
          },
          {
            "article_ids": [10, 12],
            "relationship": "technical_context",
            "insight": "Both cover lab hardware."
          },
          {
            "article_ids": [10, 999, 11],
            "relationship": "policy_impact",
            "insight": "A hearing and a paper describe the same supply shock."
          },
          {
            "article_ids": [11],
            "relationship": "policy_impact",
            "insight": "Too few articles."
          },
          {
            "article_ids": [10, 11],
            "relationship": "vibes",
            "insight": "Not a real relationship."
          },
          {
            "article_ids": [13, 14],
            "relationship": "second_order_effect",
            "insight": "   "
          },
          {
            "article_ids": [10, 11, 12, 13, 14],
            "relationship": "second_order_effect",
            "insight": "Five articles is too many for one bridge."
          },
          {
            "article_ids": [12, 13],
            "relationship": "second_order_effect",
            "insight": "A materials paper moves a market price."
          },
          {
            "article_ids": [14, 11],
            "relationship": "Policy Impact",
            "insight": "A gadget review and a bill target the same radio band."
          },
          {
            "article_ids": [12, 11],
            "relationship": "technical_context",
            "insight": "Fifth kept bridge ties a paper to a hearing."
          },
          {
            "article_ids": [14, 13],
            "relationship": "policy_impact",
            "insight": "Sixth bridge is past the cap."
          }
        ],
        "tensions": [
          {
            "topic": "  Export rules  ",
            "thesis_article_id": 11,
            "thesis": "  The bill should wait.  ",
            "counter_article_id": 10,
            "counter_argument": "The paper is enough to act."
          },
          {
            "topic": "Same outlet",
            "thesis_article_id": 10,
            "thesis": "Labs want speed.",
            "counter_article_id": 14,
            "counter_argument": "Devices need time."
          },
          {
            "topic": "Same article",
            "thesis_article_id": 10,
            "thesis": "One side.",
            "counter_article_id": 10,
            "counter_argument": "The other side."
          },
          {
            "topic": "Missing source",
            "thesis_article_id": 11,
            "thesis": "Known side.",
            "counter_article_id": 999,
            "counter_argument": "Unknown side."
          },
          {
            "topic": "Empty counter",
            "thesis_article_id": 12,
            "thesis": "Replication matters.",
            "counter_article_id": 13,
            "counter_argument": "   "
          },
          {
            "topic": "Standards",
            "thesis_article_id": 12,
            "thesis": "Replication is the bottleneck.",
            "counter_article_id": 13,
            "counter_argument": "The price already moved."
          },
          {
            "topic": "Spectrum",
            "thesis_article_id": 14,
            "thesis": "The radio band is crowded.",
            "counter_article_id": 11,
            "counter_argument": "The bill ignores device makers."
          },
          {
            "topic": "Fourth",
            "thesis_article_id": 13,
            "thesis": "Markets will wait.",
            "counter_article_id": 10,
            "counter_argument": "Labs cannot wait."
          }
        ]
      }
    }"#;

    let sense = parse_cross_feed_sense(envelope, BriefWindow::Today, &articles, "grok").unwrap();
    assert_eq!(sense.agent_name, "grok");
    assert_eq!(sense.cache_key, "bridges:today:10,11,12,13,14");
    assert_eq!(sense.bridges.len(), 5);
    assert_eq!(
        sense.bridges[0].relationship,
        BridgeRelationship::TechnicalContext
    );
    assert_eq!(
        sense.bridges[0].insight,
        "Chip export rules are changing the lab equipment scientists can buy."
    );
    assert_eq!(
        sense.bridges[0]
            .articles
            .iter()
            .map(|article| article.article_id)
            .collect::<Vec<_>>(),
        vec![10, 11, 13]
    );
    assert_eq!(sense.bridges[0].articles[1].source_name, "Politico");
    assert_eq!(sense.bridges[0].articles[1].category, "Politics");
    assert_eq!(
        sense.bridges[1]
            .articles
            .iter()
            .map(|article| article.article_id)
            .collect::<Vec<_>>(),
        vec![10, 11]
    );
    assert_eq!(
        sense.bridges[1].relationship,
        BridgeRelationship::PolicyImpact
    );
    assert_eq!(
        sense.bridges[4].insight,
        "Fifth kept bridge ties a paper to a hearing."
    );
    assert!(
        sense
            .bridges
            .iter()
            .all(|bridge| bridge.insight != "Sixth bridge is past the cap.")
    );

    assert_eq!(sense.tensions.len(), 3);
    assert_eq!(sense.tensions[0].topic, "Export rules");
    assert_eq!(sense.tensions[0].thesis, "The bill should wait.");
    assert_eq!(sense.tensions[0].thesis_source, "Politico");
    assert_eq!(sense.tensions[0].counter_source, "Nature");
    assert_eq!(sense.tensions[2].topic, "Spectrum");
    assert!(
        sense
            .tensions
            .iter()
            .all(|tension| tension.topic != "Fourth")
    );

    let fenced = r#"Here is the pass:
```json
{"bridges":[],"tensions":[{"topic":"Tone","thesis_article_id":10,"thesis":"Optimistic.","counter_article_id":11,"counter_argument":"Cautious."}]}
```"#;
    let fenced_sense =
        parse_cross_feed_sense(fenced, BriefWindow::CatchUp48h, &articles, "claude").unwrap();
    assert_eq!(fenced_sense.bridges.len(), 0);
    assert_eq!(fenced_sense.tensions.len(), 1);
    assert_eq!(fenced_sense.tensions[0].topic, "Tone");
    assert!(fenced_sense.cache_key.starts_with("bridges:48h:"));

    let err = parse_cross_feed_sense(
        r#"{"is_error": true, "result": "Rate limit exceeded"}"#,
        BriefWindow::Today,
        &articles,
        "grok",
    )
    .unwrap_err();
    assert!(err.to_string().contains("Rate limit exceeded"));

    let empty = parse_cross_feed_sense(
        r#"{"bridges":[],"tensions":[]}"#,
        BriefWindow::Today,
        &articles,
        "grok",
    )
    .unwrap_err();
    assert!(empty.to_string().contains("any bridges or tensions"));
}

#[test]
fn selects_diverse_bridge_candidates_across_categories() {
    use omafeeds::bridges::{bridges_cache_key, select_bridge_candidates};
    use omafeeds::models::BriefWindow;

    let articles = vec![
        sense_article(1, 1, "Nature", "Science", "Newest science"),
        sense_article(2, 2, "Politico", "Politics", "Newest policy"),
        sense_article(3, 3, "Quanta", "Science", "Second science"),
        sense_article(4, 4, "The Economist", "Politics", "Second policy"),
        sense_article(5, 5, "Ars Technica", "Technology", "Newest tech"),
        sense_article(6, 6, "ScienceDaily", "Science", "Third science"),
        sense_article(7, 7, "Literary Hub", "Culture", "skip-this culture note"),
        sense_article(8, 8, "Wired", "Technology", "Second tech"),
    ];

    let picked = select_bridge_candidates(&articles, &["skip-this".into()]).unwrap();
    assert_eq!(
        picked.iter().map(|article| article.id).collect::<Vec<_>>(),
        vec![1, 2, 5, 3, 4, 8]
    );

    let mut reversed = picked.clone();
    reversed.reverse();
    assert_eq!(
        bridges_cache_key(BriefWindow::Today, &picked),
        bridges_cache_key(BriefWindow::Today, &reversed)
    );
    assert_eq!(
        bridges_cache_key(BriefWindow::Today, &picked),
        "bridges:today:1,2,3,4,5,8"
    );
    assert_ne!(
        bridges_cache_key(BriefWindow::Today, &picked),
        bridges_cache_key(BriefWindow::ThisWeek, &picked)
    );

    let one_category = vec![
        sense_article(1, 1, "Nature", "Science", "One"),
        sense_article(2, 2, "Quanta", "Science", "Two"),
        sense_article(3, 3, "ScienceDaily", "Science", "Three"),
        sense_article(4, 4, "Ars Technica", "Science", "Four"),
    ];
    let err = select_bridge_candidates(&one_category, &[]).unwrap_err();
    assert!(err.to_string().contains("at least two categories"));

    let too_few = vec![
        sense_article(1, 1, "Nature", "Science", "Only science"),
        sense_article(2, 2, "Politico", "Politics", "Only policy"),
    ];
    let err = select_bridge_candidates(&too_few, &[]).unwrap_err();
    assert!(err.to_string().contains("at least 4"));
}

#[test]
fn storage_caches_story_bridges_and_tensions() {
    use omafeeds::bridges::{
        BridgeArticleRef, BridgeRelationship, CrossFeedSense, StoryBridge, StoryTension,
    };

    let db = Storage::open_in_memory().unwrap();
    let generated_at = chrono::DateTime::parse_from_rfc3339("2026-04-01T12:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let sense = CrossFeedSense {
        cache_key: "bridges:today:10,11,13".into(),
        bridges: vec![
            StoryBridge {
                articles: vec![
                    BridgeArticleRef {
                        article_id: 10,
                        headline: "Lab equipment, supply | paper".into(),
                        source_name: "Nature".into(),
                        category: "Science".into(),
                        url: "https://example.test/10".into(),
                    },
                    BridgeArticleRef {
                        article_id: 11,
                        headline: "Export hearing".into(),
                        source_name: "Politico".into(),
                        category: "Politics".into(),
                        url: "https://example.test/11".into(),
                    },
                ],
                relationship: BridgeRelationship::PolicyImpact,
                insight: "A paper and a hearing describe one supply chain.".into(),
            },
            StoryBridge {
                articles: vec![
                    BridgeArticleRef {
                        article_id: 13,
                        headline: "Price note".into(),
                        source_name: "The Economist".into(),
                        category: "Business".into(),
                        url: "https://example.test/13".into(),
                    },
                    BridgeArticleRef {
                        article_id: 10,
                        headline: "Lab equipment, supply | paper".into(),
                        source_name: "Nature".into(),
                        category: "Science".into(),
                        url: "https://example.test/10".into(),
                    },
                ],
                relationship: BridgeRelationship::SecondOrderEffect,
                insight: "The price move follows the lab result.".into(),
            },
        ],
        tensions: vec![StoryTension {
            topic: "Pace".into(),
            thesis_article_id: 11,
            thesis_headline: "Export hearing".into(),
            thesis_source: "Politico".into(),
            thesis: "The bill should wait.".into(),
            counter_article_id: 10,
            counter_headline: "Lab equipment, supply | paper".into(),
            counter_source: "Nature".into(),
            counter_argument: "The paper is enough to act.".into(),
        }],
        agent_name: "grok".into(),
        generated_at,
    };

    assert!(
        db.load_cross_feed_sense(&sense.cache_key)
            .unwrap()
            .is_none()
    );
    db.save_cross_feed_sense(&sense).unwrap();
    let loaded = db.load_cross_feed_sense(&sense.cache_key).unwrap().unwrap();
    assert_eq!(loaded, sense);

    let mut replaced = sense.clone();
    replaced.bridges.pop();
    replaced.tensions.clear();
    replaced.bridges[0].insight = "Updated link.".into();
    replaced.agent_name = "claude".into();
    db.save_cross_feed_sense(&replaced).unwrap();
    let loaded = db.load_cross_feed_sense(&sense.cache_key).unwrap().unwrap();
    assert_eq!(loaded.bridges.len(), 1);
    assert!(loaded.tensions.is_empty());
    assert_eq!(loaded.bridges[0].insight, "Updated link.");
    assert_eq!(loaded.agent_name, "claude");

    let mut other = sense.clone();
    other.cache_key = "bridges:7d:10,11,13".into();
    other.agent_name = "grok".into();
    db.save_cross_feed_sense(&other).unwrap();
    let today = db.load_cross_feed_sense(&sense.cache_key).unwrap().unwrap();
    assert_eq!(today.agent_name, "claude");
    assert_eq!(today.bridges.len(), 1);
    let week = db.load_cross_feed_sense(&other.cache_key).unwrap().unwrap();
    assert_eq!(week.bridges.len(), 2);
    assert_eq!(week.tensions.len(), 1);
    assert_eq!(
        week.bridges[0].articles[0].headline,
        "Lab equipment, supply | paper"
    );
}

#[test]
fn runs_cross_feed_synthesis_end_to_end_with_mock_agent() {
    use omafeeds::bridges::{BridgeRelationship, run_cross_feed_synthesis};
    use omafeeds::models::BriefWindow;

    let dir = TempDir::new().unwrap();
    let script = dir.path().join("mock-bridges-agent.sh");
    fs::write(
        &script,
        r#"#!/bin/sh
cat <<'EOF'
{"bridges":[{"article_ids":[1,2,4],"relationship":"policy_impact","insight":"A lab result, a bill, and a market note describe one supply chain."}],"tensions":[{"topic":"Pace","thesis_article_id":2,"thesis":"The bill should wait for replication.","counter_article_id":1,"counter_argument":"The lab result is already solid enough to act."}]}
EOF
"#,
    )
    .unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();

    let mut settings = UserSettings::default();
    settings.preferred_agent = "custom".into();
    settings.custom_agent_command = format!("{} {{prompt}}", script.display());

    let articles = vec![
        sense_article(1, 1, "Nature", "Science", "Lab result"),
        sense_article(2, 2, "Politico", "Politics", "Export bill"),
        sense_article(3, 3, "Quanta", "Science", "Replication note"),
        sense_article(4, 4, "The Economist", "Business", "Market note"),
    ];

    let (agent_id, sense) =
        run_cross_feed_synthesis(&settings, BriefWindow::Today, &articles).unwrap();
    assert_eq!(agent_id, "custom");
    assert_eq!(sense.bridges.len(), 1);
    assert_eq!(
        sense.bridges[0].relationship,
        BridgeRelationship::PolicyImpact
    );
    assert_eq!(
        sense.bridges[0]
            .articles
            .iter()
            .map(|article| article.article_id)
            .collect::<Vec<_>>(),
        vec![1, 2, 4]
    );
    assert_eq!(sense.bridges[0].articles[0].source_name, "Nature");
    assert_eq!(sense.tensions.len(), 1);
    assert_eq!(sense.tensions[0].topic, "Pace");
    assert_eq!(sense.tensions[0].thesis_source, "Politico");
    assert_eq!(sense.tensions[0].counter_headline, "Lab result");
    assert_eq!(sense.cache_key, "bridges:today:1,2,3,4");

    let same_category = vec![
        sense_article(1, 1, "Nature", "Science", "One"),
        sense_article(2, 2, "Quanta", "Science", "Two"),
        sense_article(3, 3, "ScienceDaily", "Science", "Three"),
        sense_article(4, 4, "Ars Technica", "Science", "Four"),
    ];
    let err = run_cross_feed_synthesis(&settings, BriefWindow::Today, &same_category).unwrap_err();
    assert!(err.to_string().contains("at least two categories"));

    let too_few = vec![
        sense_article(1, 1, "Nature", "Science", "Only science"),
        sense_article(2, 2, "Politico", "Politics", "Only policy"),
    ];
    let err = run_cross_feed_synthesis(&settings, BriefWindow::Today, &too_few).unwrap_err();
    assert!(err.to_string().contains("at least 4"));
}

fn graph_has_concept(concepts: &[omafeeds::graph::ExtractedConcept], needle: &str) -> bool {
    let needle = needle.to_lowercase();
    concepts
        .iter()
        .any(|concept| concept.norm == needle || concept.display.to_lowercase() == needle)
}

fn graph_parsed(
    guid: &str,
    title: &str,
    body: &str,
    published_at: chrono::DateTime<chrono::Utc>,
) -> ParsedArticle {
    ParsedArticle {
        guid: guid.into(),
        title: title.into(),
        url: format!("https://example.org/{guid}"),
        author: None,
        summary: String::new(),
        content_html: String::new(),
        content_text: body.into(),
        image_url: None,
        published_at,
    }
}

#[test]
fn extracts_local_concepts_and_filters_stopwords() {
    let headline =
        omafeeds::graph::extract_concepts("Linus Torvalds Merges Linux 7.0 on Wayland", "");
    assert!(graph_has_concept(&headline, "linus torvalds"));
    assert!(graph_has_concept(&headline, "linux"));
    assert!(graph_has_concept(&headline, "wayland"));
    assert!(!graph_has_concept(&headline, "merges"));
    assert!(!graph_has_concept(&headline, "on"));

    let noisy = omafeeds::graph::extract_concepts(
        "Warren Buffett's Will Leaves Major Gifts to Family",
        "The estate plan names Debbie Bosanek.",
    );
    assert!(graph_has_concept(&noisy, "warren buffett"));
    assert!(graph_has_concept(&noisy, "debbie bosanek"));
    assert!(!graph_has_concept(&noisy, "major gifts"));
    assert!(!graph_has_concept(&noisy, "eerie comments"));

    let tech = omafeeds::graph::extract_concepts("Rust 1.80 and SQLite FTS5 land in Hyprland", "");
    assert!(graph_has_concept(&tech, "rust"));
    assert!(graph_has_concept(&tech, "sqlite"));
    assert!(graph_has_concept(&tech, "fts5"));
    assert!(graph_has_concept(&tech, "hyprland"));
    assert!(!graph_has_concept(&tech, "land"));
    assert!(!graph_has_concept(&tech, "and"));

    let body = omafeeds::graph::extract_concepts("Notes", "the wayland protocol in this release");
    assert!(graph_has_concept(&body, "wayland"));
}

#[test]
fn indexes_articles_into_fts_and_concept_rows() {
    let db = Storage::open_in_memory().unwrap();
    let feed = db
        .add_feed(
            "Omarchy Dispatch",
            "https://omarchy.example/rss",
            "",
            "Linux",
            "",
            None,
        )
        .unwrap();
    let now = chrono::Utc::now();
    db.upsert_articles(
        feed,
        &[graph_parsed(
            "hypr-1",
            "Hyprland 0.40 ships a new Wayland protocol",
            "The compositor gains a Wayland extension.",
            now,
        )],
    )
    .unwrap();
    let id = db
        .query_articles(
            &NavTarget::AllArticles,
            false,
            "",
            SortOrder::NewestFirst,
            5,
        )
        .unwrap()[0]
        .id;
    let concepts = db.list_article_concepts(id).unwrap();
    assert!(
        concepts.iter().any(|(display, _, weight)| {
            display.eq_ignore_ascii_case("hyprland") && *weight > 0.0
        })
    );
    assert!(concepts.iter().any(|(display, kind, _)| {
        display.eq_ignore_ascii_case("wayland") && kind == "technology"
    }));
    assert!(db.search_fts("Hyprland").unwrap().contains(&id));
    assert!(db.search_fts("zzzznotaterm").unwrap().is_empty());
}

#[test]
fn find_related_prefers_other_feeds_and_returns_shared_concepts() {
    let db = Storage::open_in_memory().unwrap();
    let tech = db
        .add_feed(
            "Ars Technica",
            "https://ars.example/rss",
            "",
            "Tech",
            "",
            None,
        )
        .unwrap();
    let linux = db
        .add_feed(
            "Phoronix",
            "https://phoronix.example/rss",
            "",
            "Linux",
            "",
            None,
        )
        .unwrap();
    let food = db
        .add_feed(
            "Serious Eats",
            "https://eats.example/rss",
            "",
            "Food",
            "",
            None,
        )
        .unwrap();
    let now = chrono::Utc::now();
    db.upsert_articles(
        tech,
        &[
            graph_parsed(
                "ars-hypr",
                "Hyprland 0.40 ships a new Wayland protocol",
                "",
                now - chrono::Duration::hours(3),
            ),
            graph_parsed(
                "ars-pack",
                "Hyprland Wayland packaging notes for Arch",
                "",
                now,
            ),
        ],
    )
    .unwrap();
    db.upsert_articles(
        linux,
        &[graph_parsed(
            "phx-hypr",
            "Hyprland 0.40 Wayland compositor benchmarks",
            "",
            now - chrono::Duration::hours(1),
        )],
    )
    .unwrap();
    db.upsert_articles(
        food,
        &[graph_parsed(
            "pasta",
            "Pasta recipe with tomatoes and basil",
            "Boil the tomatoes, then fold in the basil.",
            now,
        )],
    )
    .unwrap();

    let articles = db
        .query_articles(
            &NavTarget::AllArticles,
            false,
            "",
            SortOrder::NewestFirst,
            10,
        )
        .unwrap();
    let source = articles
        .iter()
        .find(|article| article.guid == "ars-hypr")
        .unwrap();
    let pasta = articles
        .iter()
        .find(|article| article.guid == "pasta")
        .unwrap();
    let related = db.find_related_articles(source.id, 5).unwrap();
    assert!(related.iter().all(|hit| hit.article_id != pasta.id));
    assert_eq!(related.len(), 2);
    assert_eq!(related[0].feed_title, "Phoronix");
    assert!(related[0].cross_feed);
    assert!(related[0].cross_category);
    assert!(related[0].score > related[1].score);
    assert!(!related[1].cross_feed);
    assert!(
        related[0]
            .shared_concepts
            .iter()
            .any(|label| label.eq_ignore_ascii_case("hyprland"))
    );
    assert!(
        related[0]
            .shared_concepts
            .iter()
            .any(|label| label.eq_ignore_ascii_case("wayland"))
    );

    let again = db.find_related_articles(source.id, 5).unwrap();
    assert_eq!(again, related);
}

#[test]
fn find_related_median_stays_under_five_milliseconds() {
    let db = Storage::open_in_memory().unwrap();
    let feed = db
        .add_feed(
            "Linux Desk",
            "https://desk.example/rss",
            "",
            "Linux",
            "",
            None,
        )
        .unwrap();
    let now = chrono::Utc::now();
    let articles: Vec<ParsedArticle> = (0..80)
        .map(|i| {
            graph_parsed(
                &format!("desk-{i}"),
                &format!("Hyprland {i} Wayland compositor"),
                "A Wayland compositor note from the archive.",
                now - chrono::Duration::minutes(i),
            )
        })
        .collect();
    db.upsert_articles(feed, &articles).unwrap();
    let source = db
        .query_articles(
            &NavTarget::AllArticles,
            false,
            "",
            SortOrder::NewestFirst,
            1,
        )
        .unwrap()[0]
        .id;

    let _ = db.uncached_find_related_articles(source, 5).unwrap();
    let mut samples = Vec::with_capacity(40);
    for _ in 0..40 {
        let started = std::time::Instant::now();
        let hits = db.uncached_find_related_articles(source, 5).unwrap();
        samples.push(started.elapsed());
        assert_eq!(hits.len(), 5);
        assert!(hits.iter().all(|hit| hit.article_id != source));
    }
    samples.sort();
    let median = samples[samples.len() / 2];
    assert!(
        median.as_secs_f64() * 1000.0 < 5.0,
        "median related query took {median:?}"
    );
}

#[test]
fn full_content_reindex_adds_concepts() {
    let db = Storage::open_in_memory().unwrap();
    let feed = db
        .add_feed(
            "Graphics Weekly",
            "https://gpu.example/rss",
            "",
            "Tech",
            "",
            None,
        )
        .unwrap();
    db.upsert_articles(
        feed,
        &[graph_parsed(
            "gpu-1",
            "Graphics backend update",
            "A short excerpt.",
            chrono::Utc::now(),
        )],
    )
    .unwrap();
    let id = db
        .query_articles(
            &NavTarget::AllArticles,
            false,
            "",
            SortOrder::NewestFirst,
            5,
        )
        .unwrap()[0]
        .id;
    let before = db.list_article_concepts(id).unwrap();
    assert!(
        before
            .iter()
            .all(|(display, _, _)| !display.eq_ignore_ascii_case("webgpu"))
    );

    db.save_article_full_content(
        id,
        "<p>The new WebGPU backend lands in this engine.</p>",
        "The new WebGPU backend lands in this engine.",
        None,
    )
    .unwrap();
    let after = db.list_article_concepts(id).unwrap();
    assert!(
        after
            .iter()
            .any(|(display, _, _)| display.eq_ignore_ascii_case("webgpu"))
    );
    assert!(db.search_fts("WebGPU").unwrap().contains(&id));
}

#[test]
fn graph_schema_survives_reopen_and_reindex_is_idempotent() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("graph.db");
    let article = graph_parsed(
        "reopen-1",
        "Hyprland 0.40 ships a new Wayland protocol",
        "Wayland stays in the body.",
        chrono::Utc::now(),
    );
    {
        let db = Storage::open_at(&path).unwrap();
        let feed = db
            .add_feed(
                "Omarchy Dispatch",
                "https://omarchy.example/rss",
                "",
                "Linux",
                "",
                None,
            )
            .unwrap();
        db.upsert_articles(feed, &[article.clone()]).unwrap();
    }
    let db = Storage::open_at(&path).unwrap();
    let id = db
        .query_articles(
            &NavTarget::AllArticles,
            false,
            "",
            SortOrder::NewestFirst,
            5,
        )
        .unwrap()[0]
        .id;
    let first = db.list_article_concepts(id).unwrap();
    assert!(!first.is_empty());
    let feed = db
        .add_feed(
            "Omarchy Dispatch",
            "https://omarchy.example/rss",
            "",
            "Linux",
            "",
            None,
        )
        .unwrap();
    assert_eq!(db.upsert_articles(feed, &[article]).unwrap(), 0);
    let second = db.list_article_concepts(id).unwrap();
    assert_eq!(first.len(), second.len());
    assert!(db.search_fts("Wayland").unwrap().contains(&id));
}

#[test]
fn delete_feed_removes_concept_and_fts_rows() {
    let db = Storage::open_in_memory().unwrap();
    let feed = db
        .add_feed(
            "Omarchy Dispatch",
            "https://omarchy.example/rss",
            "",
            "Linux",
            "",
            None,
        )
        .unwrap();
    db.upsert_articles(
        feed,
        &[graph_parsed(
            "gone-1",
            "Hyprland 0.40 ships a new Wayland protocol",
            "",
            chrono::Utc::now(),
        )],
    )
    .unwrap();
    let id = db
        .query_articles(
            &NavTarget::AllArticles,
            false,
            "",
            SortOrder::NewestFirst,
            5,
        )
        .unwrap()[0]
        .id;
    assert!(!db.list_article_concepts(id).unwrap().is_empty());
    assert!(db.search_fts("Hyprland").unwrap().contains(&id));

    db.delete_feed(feed).unwrap();
    assert!(db.get_article_by_id(id).unwrap().is_none());
    assert!(db.list_article_concepts(id).unwrap().is_empty());
    assert!(!db.search_fts("Hyprland").unwrap().contains(&id));
}

// --- Omafeeds Newsstand Catalog Tests ---

#[test]
fn newsstand_starter_packs_youtube_creators_and_shorts_free_conversion() {
    use omafeeds::catalog::{curated_catalog, starter_packs, youtube_shorts_free_url};
    use omafeeds::models::CatalogSourceKind;

    let catalog = curated_catalog();
    assert!(catalog.len() >= 200, "catalog should have 200+ curated sources");

    // Verify YouTube creators are present and classified accurately.
    let yt_count = catalog
        .iter()
        .filter(|e| e.source_kind == CatalogSourceKind::YouTube)
        .count();
    assert!(yt_count >= 20, "expected >= 20 curated YouTube creators, got {yt_count}");

    // Verify Shorts-free UULF URL conversion.
    let converted = youtube_shorts_free_url(
        "https://www.youtube.com/feeds/videos.xml?channel_id=UCHnyfMqiRRG1u-2MsSQLbXA",
    );
    assert_eq!(
        converted.as_deref(),
        Some("https://www.youtube.com/feeds/videos.xml?playlist_id=UULFHnyfMqiRRG1u-2MsSQLbXA")
    );
    assert_eq!(youtube_shorts_free_url("https://example.com/rss"), None);

    // Every Starter Pack feed URL must exist in the curated catalog.
    let packs = starter_packs();
    assert!(packs.len() >= 7);
    for pack in &packs {
        assert!(!pack.feed_urls.is_empty());
        for url in pack.feed_urls {
            assert!(
                catalog
                    .iter()
                    .any(|e| e.url.trim_end_matches('/').eq_ignore_ascii_case(url.trim_end_matches('/'))),
                "starter pack '{}' references missing catalog URL: {}",
                pack.id,
                url
            );
        }
    }
}

#[test]
fn catalog_junk_filter_and_subscription_sync_preserve_curated_metadata() {
    use omafeeds::catalog::{is_junk_feed_url, normalize_subscription_category, parse_opml_catalog_entries};

    assert!(is_junk_feed_url("https://screenrant.com/feed/", "ScreenRant"));
    assert!(is_junk_feed_url("http://localhost:8080/rss", "Local"));
    assert!(!is_junk_feed_url("https://80.lv/feed/", "80 Level"));

    let opml = r#"<?xml version="1.0" encoding="UTF-8"?>
<opml version="2.0"><body>
  <outline text="ScreenRant" xmlUrl="https://screenrant.com/feed/" />
  <outline text="80 Level" xmlUrl="https://80.lv/feed/" htmlUrl="https://80.lv" />
</body></opml>"#;
    let parsed = parse_opml_catalog_entries(opml, "3D, Blender & Animation", &["3d"], "test");
    assert_eq!(parsed.len(), 1);
    assert_eq!(parsed[0].title, "80 Level");

    assert_eq!(
        normalize_subscription_category("Art and Animation"),
        "3D, Blender & Animation"
    );
    assert_eq!(
        normalize_subscription_category("Development and Coding"),
        "Programming & Software"
    );

    let dir = tempfile::tempdir().unwrap();
    let db = Storage::open_at(&dir.path().join("newsstand.db")).unwrap();
    db.seed_defaults_if_first_run().unwrap();
    db.add_feed(
        "My Custom Indie Blog",
        "https://custom-indie.example.org/rss.xml",
        "https://custom-indie.example.org",
        "Art and Animation",
        "Custom 3D shader experiments",
        None,
    )
    .unwrap();
    let added = db.sync_subscriptions_into_catalog().unwrap();
    assert_eq!(added, 1);

    let hits = db
        .list_catalog(Some("3D, Blender & Animation"), "Custom Indie")
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].source, "subscribed");
    assert_eq!(hits[0].popularity, 78);
}

#[test]
fn search_uses_fts_and_catch_up_keeps_the_edition() {
    use chrono::{Duration, Utc};
    use omafeeds::feeds::ParsedArticle;
    use omafeeds::graph::fts_match_expression;
    use omafeeds::models::{NavTarget, SortOrder};

    assert_eq!(
        fts_match_expression("rust \"gpu\" OR drop"),
        Some("rust* AND gpu* AND drop*".into())
    );
    assert_eq!(fts_match_expression("a"), None);

    let db = Storage::open_in_memory().unwrap();
    let tables = db.table_names().unwrap();
    assert!(!tables.iter().any(|name| name == "dossiers" || name == "dossier_items"));

    let feed = db
        .add_feed("Desk", "https://desk.example/rss", "", "Linux", "", None)
        .unwrap();
    let now = Utc::now();
    db.upsert_articles(
        feed,
        &[
            ParsedArticle {
                guid: "old".into(),
                title: "Ancient Hyprland note".into(),
                url: "https://desk.example/old".into(),
                author: None,
                summary: "wayland compositor history".into(),
                content_html: String::new(),
                content_text: "A wayland note from last year.".into(),
                image_url: None,
                published_at: now - Duration::days(10),
            },
            ParsedArticle {
                guid: "new".into(),
                title: "Hyprland 0.50 ships".into(),
                url: "https://desk.example/new".into(),
                author: None,
                summary: "Fresh wayland release.".into(),
                content_html: String::new(),
                content_text: "Hyprland release notes.".into(),
                image_url: None,
                published_at: now - Duration::hours(1),
            },
        ],
    )
    .unwrap();

    let found = db
        .query_articles(&NavTarget::AllArticles, false, "hyprland", SortOrder::NewestFirst, 10)
        .unwrap();
    assert_eq!(found.len(), 2);

    let keep = db
        .query_articles(&NavTarget::AllArticles, false, "ships", SortOrder::NewestFirst, 5)
        .unwrap();
    assert_eq!(keep.len(), 1);
    let marked = db.mark_read_before(now - Duration::hours(2), &[keep[0].id]).unwrap();
    assert_eq!(marked, 1);
    let unread = db
        .query_articles(&NavTarget::Unread, true, "", SortOrder::NewestFirst, 10)
        .unwrap();
    assert_eq!(unread.len(), 1);
    assert_eq!(unread[0].guid, "new");
    assert!(db.attention_since().unwrap() > now - Duration::minutes(1));
}

#[test]
fn cli_rejects_unknown_commands_and_sync_flags() {
    let bin = env!("CARGO_BIN_EXE_omafeeds");
    let unknown = std::process::Command::new(bin)
        .arg("not-a-command")
        .output()
        .expect("spawn omafeeds");
    assert!(!unknown.status.success());
    let err = String::from_utf8_lossy(&unknown.stderr);
    assert!(err.contains("Unknown command"), "{err}");

    let flag = std::process::Command::new(bin)
        .args(["sync", "--not-a-flag"])
        .output()
        .expect("spawn omafeeds sync");
    assert!(!flag.status.success());
    let err = String::from_utf8_lossy(&flag.stderr);
    assert!(err.contains("Unknown option"), "{err}");
    assert!(!err.contains("Synced"), "{err}");
}

#[test]
fn research_project_links_sources_and_infographic() {
    use chrono::{Duration, Utc};
    use omafeeds::feeds::ParsedArticle;
    use omafeeds::research::{
        claim_spans, edge_samples, infographic_svg, layout_nodes, parse_wikipedia_summary,
        reference_links, research_canvas_height, research_draft_prompt, research_node_width,
        subjects_from_article,
        wikipedia_is_fresh, ResearchSubject, WikiSummary, KIND_HISTORICAL, KIND_MATHEMATICAL,
        KIND_SCIENTIFIC,
    };

    let historical = claim_spans("The wall was opened in 1989 after a long winter.");
    assert_eq!(historical[0].kind, KIND_HISTORICAL);
    let scientific = claim_spans("The returned sample weighed 2.5 kg in the clean lab.");
    assert_eq!(scientific[0].kind, KIND_SCIENTIFIC);
    let math = claim_spans("The field equation relates curvature to energy and momentum.");
    assert_eq!(math[0].kind, KIND_MATHEMATICAL);

    let seeds = subjects_from_article(
        "Warren Buffett's Will Leaves Major Gifts to Family",
        "The estate plan names Debbie Bosanek.",
    );
    assert!(seeds.iter().any(|seed| seed.norm == "warren buffett"));
    assert!(seeds.iter().any(|seed| seed.norm == "debbie bosanek"));
    assert!(!seeds.iter().any(|seed| seed.norm.contains("major gifts")));

    let links = reference_links(KIND_SCIENTIFIC, "Higgs boson");
    assert!(links.iter().any(|link| link.source_url.contains("arxiv.org")));
    assert!(links.iter().any(|link| link.origin == "grokipedia"));
    assert!(links.iter().any(|link| link.origin == "x"));
    let history_links = reference_links(KIND_HISTORICAL, "Berlin Wall");
    assert!(!history_links.iter().any(|link| link.source_url.contains("arxiv.org")));

    let summary = parse_wikipedia_summary(
        r#"{"title":"Berlin Wall","extract":"A barrier that divided Berlin.","content_urls":{"desktop":{"page":"https://en.wikipedia.org/wiki/Berlin_Wall"}}}"#,
    )
    .unwrap();
    assert_eq!(summary.title, "Berlin Wall");
    assert!(wikipedia_is_fresh(&Utc::now().to_rfc3339(), Utc::now()));
    assert!(!wikipedia_is_fresh(
        &(Utc::now() - Duration::days(40)).to_rfc3339(),
        Utc::now()
    ));

    let db = Storage::open_in_memory().unwrap();
    let feed = db
        .add_feed("Desk", "https://desk.example/rss", "", "History", "", None)
        .unwrap();
    let now = Utc::now();
    db.upsert_articles(
        feed,
        &[ParsedArticle {
            guid: "wall".into(),
            title: "The wall was opened in 1989 after a long winter".into(),
            url: "https://desk.example/wall".into(),
            author: None,
            summary: "The returned sample weighed 2.5 kg in the clean lab.".into(),
            content_html: String::new(),
            content_text: "Debbie Bosanek kept the records.".into(),
            image_url: None,
            published_at: now,
        }],
    )
    .unwrap();
    let article_id = db
        .query_articles(&NavTarget::AllArticles, false, "", SortOrder::NewestFirst, 1)
        .unwrap()[0]
        .id;
    let project_id = db.create_research_project("Berlin notes").unwrap();
    let added = db.import_article_subjects(project_id, article_id).unwrap();
    assert!(added >= 1);
    let view = db.load_research_project(project_id).unwrap();
    assert!(view.subjects.len() >= 2);
    let from = view.subjects[0].id;
    let to = view.subjects[1].id;
    db.add_project_edge(project_id, from, to, "context").unwrap();
    assert!(db.add_project_edge(project_id, from, from, "context").is_err());
    assert!(db.add_project_edge(project_id, from, to, "invented").is_err());
    let saved = db.save_reference_links(project_id).unwrap();
    assert!(saved > 0);
    let view = db.load_research_project(project_id).unwrap();
    assert_eq!(view.edges.len(), 1);
    assert!(!view.records.is_empty());
    let subject = &view.subjects[0];
    let wiki_url = reference_links(&subject.kind, &subject.display)
        .into_iter()
        .find(|link| link.source_title == "Wikipedia")
        .unwrap()
        .source_url;
    db.save_wikipedia_record(
        subject.id,
        &WikiSummary {
            title: subject.display.clone(),
            extract: "Open source notes stay stored.".into(),
            page_url: wiki_url.clone(),
        },
    )
    .unwrap();
    db.save_reference_links(project_id).unwrap();
    let kept = db.load_research_project(project_id).unwrap();
    let row = kept
        .records
        .iter()
        .find(|record| record.source_url == wiki_url)
        .unwrap();
    assert_eq!(row.quote, "Open source notes stay stored.");
    assert!(db.wikipedia_record(subject.id).unwrap().is_some());
    assert_eq!(db.mark_all_read(&NavTarget::Research).unwrap(), 0);
    assert_eq!(db.mark_all_read(&NavTarget::Discover).unwrap(), 0);
    assert!(!db
        .query_articles(&NavTarget::AllArticles, false, "", SortOrder::NewestFirst, 1)
        .unwrap()[0]
        .is_read);

    db.save_project_draft(project_id, "A note with a gap.", "test-agent")
        .unwrap();
    let draft = db.latest_project_draft(project_id).unwrap().unwrap();
    assert_eq!(draft.agent_name, "test-agent");

    let nodes = layout_nodes(&view.subjects);
    assert_eq!(nodes.len(), view.subjects.len());
    assert!(nodes.iter().all(|node| node.x > 0.0 && node.x < 520.0));
    let samples = edge_samples(nodes[0].x, nodes[0].y, nodes[1].x, nodes[1].y);
    assert!(!samples.is_empty());
    assert!(!edge_samples(0.0, 0.0, 20.0, 0.0).is_empty());
    let crowded: Vec<ResearchSubject> = (0..12)
        .map(|i| ResearchSubject {
            id: i,
            norm: format!("n{i}"),
            display: format!("Node {i}"),
            kind: "topic".into(),
            note: String::new(),
        })
        .collect();
    let placed = layout_nodes(&crowded);
    let width = research_node_width(placed.len());
    let mut min_gap = f32::MAX;
    for left in &placed {
        for right in &placed {
            if left.subject_id == right.subject_id {
                continue;
            }
            let dx = left.x - right.x;
            let dy = left.y - right.y;
            min_gap = min_gap.min((dx * dx + dy * dy).sqrt());
        }
    }
    assert!(
        min_gap + 0.5 >= width,
        "node boxes overlap: gap {min_gap} width {width}"
    );
    let pair = layout_nodes(&[
        ResearchSubject {
            id: 1,
            norm: "a".into(),
            display: "Alpha".into(),
            kind: "topic".into(),
            note: String::new(),
        },
        ResearchSubject {
            id: 2,
            norm: "b".into(),
            display: "Beta".into(),
            kind: "topic".into(),
            note: String::new(),
        },
    ]);
    assert!((pair[0].y - pair[1].y).abs() < 0.5);
    assert!(pair[0].x + 40.0 < pair[1].x);
    assert!(pair.iter().all(|node| node.y > 0.0 && node.y < research_canvas_height(2)));
    let svg = infographic_svg("Berlin notes", &nodes, &view.edges, &[("Wikipedia".into(), "A barrier".into())]);
    assert!(svg.contains("Berlin notes"));
    assert!(svg.contains("&lt;") || !svg.contains("<script"));
    let prompt = research_draft_prompt(
        "Berlin notes",
        &[("Berlin Wall".into(), "historical".into())],
        &[("Berlin Wall".into(), "context".into(), "Debbie Bosanek".into())],
        &[("Berlin Wall".into(), "A barrier".into(), "https://en.wikipedia.org/wiki/Berlin_Wall".into())],
    );
    assert!(prompt.contains("Berlin Wall"));
    assert!(prompt.contains("Gaps"));
}

#[test]
fn research_breakdown_summary_keeps_related_posts() {
    use chrono::{Duration, Utc};
    use omafeeds::feeds::ParsedArticle;
    use omafeeds::models::{NavTarget, SortOrder};
    use omafeeds::research::{
        parse_research_breakdown, parse_research_summary, ResearchPost, ORIGIN_READING, ORIGIN_RELATED,
    };
    use omafeeds::storage::Storage;

    let people = parse_research_breakdown(
        r#"{"summary":"People named in the post.","topics":[{"name":"Ada Lovelace","kind":"people","context":"Named in the post.","related":[]}],"links":[]}"#,
        &[],
    )
    .unwrap();
    assert_eq!(people.topics[0].kind, "person");

    let fenced = parse_research_breakdown(
        "notes before\n{\"summary\":\"Fenced reading.\",\"topics\":[{\"name\":\"Ada\",\"kind\":\"science\",\"context\":\"A measured claim.\",\"related\":[]}],\"links\":[]}\n",
        &[],
    )
    .unwrap();
    assert!(fenced.summary.contains("Fenced reading."));
    assert_eq!(fenced.topics[0].kind, "scientific");

    let wrapped = parse_research_breakdown(
        r#"{"is_error":false,"structured_output":{"summary":"A second reading.","topics":[{"name":"Checkpoint Charlie","kind":"person","context":"Named as a crossing.","related":[{"article_id":5,"note":"Not on the allowed list."}]}],"links":[]}}"#,
        &[],
    )
    .unwrap();
    assert_eq!(wrapped.topics[0].kind, "person");
    assert!(wrapped.topics[0].related.is_empty());
    assert!(parse_research_breakdown(r#"{"is_error":true,"result":"nope"}"#, &[]).is_err());
    assert!(
        parse_research_breakdown(r#"{"summary":"Only a summary.","topics":[],"links":[]}"#, &[])
            .is_err()
    );

    let updated = parse_research_summary(
        r#"{"structured_output":{"summary":"Updated after a link."}}"#,
    )
    .unwrap();
    assert!(updated.contains("Updated after a link."));
    assert!(parse_research_summary(r#"{"summary":"  "}"#).is_err());

    let db = Storage::open_in_memory().unwrap();
    let feed = db
        .add_feed("Desk", "https://desk.example/rss", "", "History", "", None)
        .unwrap();
    let now = Utc::now();
    db.upsert_articles(
        feed,
        &[
            ParsedArticle {
                guid: "wall".into(),
                title: "The Berlin Wall opened in 1989".into(),
                url: "https://desk.example/wall".into(),
                author: None,
                summary: "The wall opened and the political bargain stayed open.".into(),
                content_html: String::new(),
                content_text: String::new(),
                image_url: None,
                published_at: now,
            },
            ParsedArticle {
                guid: "night".into(),
                title: "The announcement was read at midnight".into(),
                url: "https://desk.example/night".into(),
                author: None,
                summary: "A later report on the night the announcement was read.".into(),
                content_html: String::new(),
                content_text: String::new(),
                image_url: None,
                published_at: now - Duration::hours(2),
            },
        ],
    )
    .unwrap();
    let articles = db
        .query_articles(&NavTarget::AllArticles, false, "", SortOrder::NewestFirst, 10)
        .unwrap();
    let source_id = articles
        .iter()
        .find(|article| article.title.contains("Berlin Wall"))
        .unwrap()
        .id;
    let related_id = articles
        .iter()
        .find(|article| article.title.contains("announcement"))
        .unwrap()
        .id;
    let raw = format!(
        r#"{{"summary":"The post places the opening in 1989. A related story adds the night the announcement was read.","topics":[{{"name":"Berlin Wall","kind":"history","context":"The post says the wall opened in 1989 and leaves the political bargain open.","related":[{{"article_id":{related_id},"note":"Adds the night the announcement was read."}},{{"article_id":999,"note":"Invented source."}}]}},{{"name":"Checkpoint Charlie","kind":"place","context":"Named as a crossing that stayed in use.","related":[]}},{{"name":"Berlin Wall","kind":"topic","context":"Duplicate topic."}}],"links":[{{"from":"Berlin Wall","relation":"context","to":"Checkpoint Charlie"}},{{"from":"Berlin Wall","relation":"supports","to":"No Such Topic"}},{{"from":"Berlin Wall","relation":"invented","to":"Checkpoint Charlie"}},{{"from":"Berlin Wall","relation":"same as","to":"Berlin Wall"}}]}}"#
    );
    let breakdown = parse_research_breakdown(&raw, &[related_id]).unwrap();
    assert_eq!(breakdown.topics.len(), 2);
    assert_eq!(breakdown.topics[0].kind, "historical");
    assert_eq!(breakdown.topics[1].kind, "topic");
    assert_eq!(breakdown.topics[0].related.len(), 1);
    assert_eq!(breakdown.topics[0].related[0].article_id, related_id);
    assert_eq!(breakdown.links.len(), 1);
    assert_eq!(breakdown.links[0].relation, "context");

    let project_id = db.create_research_project("Wall").unwrap();
    let related_posts = vec![ResearchPost {
        id: related_id,
        title: "The announcement was read at midnight".into(),
        url: "https://desk.example/night".into(),
        feed_title: "Desk".into(),
        body: "A later report.".into(),
    }];
    db.apply_research_breakdown(
        project_id,
        source_id,
        "https://desk.example/wall",
        &related_posts,
        &breakdown,
    )
    .unwrap();
    let view = db.load_research_project(project_id).unwrap();
    assert!(view.summary.contains("1989"));
    assert!(view.subjects.iter().any(|subject| subject.norm == "berlin wall"));
    assert!(view.subjects.iter().any(|subject| subject.norm == "checkpoint charlie"));
    let wall_id = view
        .subjects
        .iter()
        .find(|subject| subject.norm == "berlin wall")
        .unwrap()
        .id;
    let reading = view
        .records
        .iter()
        .find(|record| record.subject_id == wall_id && record.origin == ORIGIN_READING)
        .unwrap();
    assert_eq!(reading.article_id, Some(source_id));
    assert!(reading.quote.contains("political bargain"));
    let related = view
        .records
        .iter()
        .find(|record| record.subject_id == wall_id && record.origin == ORIGIN_RELATED)
        .unwrap();
    assert_eq!(related.article_id, Some(related_id));
    assert!(related.quote.contains("announcement"));
    assert_eq!(view.edges.len(), 1);
    assert_eq!(view.edges[0].relation, "context");

    let mut again = breakdown.clone();
    again.topics[0].context = "Updated context from a second read.".into();
    again.summary = "Second summary.".into();
    db.apply_research_breakdown(
        project_id,
        source_id,
        "https://desk.example/wall",
        &related_posts,
        &again,
    )
    .unwrap();
    let view = db.load_research_project(project_id).unwrap();
    assert_eq!(view.summary, "Second summary.");
    let readings: Vec<_> = view
        .records
        .iter()
        .filter(|record| record.subject_id == wall_id && record.origin == ORIGIN_READING)
        .collect();
    assert_eq!(readings.len(), 1);
    assert_eq!(readings[0].quote, "Updated context from a second read.");
    assert_eq!(view.edges.len(), 1);

    let gate = parse_research_breakdown(
        r#"{"summary":"Now includes the gate.","topics":[{"name":"Brandenburg Gate","kind":"topic","context":"The square in front of the gate.","related":[]}],"links":[]}"#,
        &[],
    )
    .unwrap();
    db.apply_research_breakdown(project_id, source_id, "", &[], &gate)
        .unwrap();
    let view = db.load_research_project(project_id).unwrap();
    assert!(view.summary.contains("gate"));
    assert!(view.subjects.iter().any(|subject| subject.norm == "berlin wall"));
    assert!(view.subjects.iter().any(|subject| subject.norm == "brandenburg gate"));
    assert_eq!(view.edges.len(), 1);
    let gate_id = view
        .subjects
        .iter()
        .find(|subject| subject.norm == "brandenburg gate")
        .unwrap()
        .id;
    let gate_reading = view
        .records
        .iter()
        .find(|record| record.subject_id == gate_id && record.origin == ORIGIN_READING)
        .unwrap();
    assert_eq!(
        gate_reading.source_url,
        format!("omafeeds://article/{source_id}")
    );
    assert_eq!(gate_reading.article_id, Some(source_id));

    let prepared = db.prepare_research_prompt(project_id, source_id).unwrap();
    assert!(prepared.prompt.contains("The Berlin Wall opened in 1989"));
    assert!(prepared.prompt.contains("Berlin Wall"));
    assert!(prepared.prompt.contains("Topics already in this project"));
    assert!(db.prepare_research_prompt(project_id, 999_999).is_err());
    assert!(db.prepare_research_prompt(999_999, source_id).is_err());

    let charlie = view
        .subjects
        .iter()
        .find(|subject| subject.norm == "checkpoint charlie")
        .unwrap();
    db.remove_project_subject(project_id, charlie.id).unwrap();
    let view = db.load_research_project(project_id).unwrap();
    assert!(view.subjects.iter().all(|subject| subject.norm != "checkpoint charlie"));
    assert!(view.subjects.iter().any(|subject| subject.norm == "berlin wall"));
    assert!(view.edges.is_empty());
}

#[test]
fn topic_research_stores_web_context_for_known_topics_and_links() {
    use omafeeds::research::{
        parse_topic_research, SubjectSeed, ORIGIN_WEB, KIND_TECHNOLOGY, KIND_TOPIC,
    };
    use omafeeds::storage::Storage;

    let topics = vec!["FDA".to_string(), "Blood test".to_string()];
    let links = vec![("FDA".into(), "context".into(), "Blood test".into())];
    let raw = r#"{
        "summary": "FDA cleared a multi-cancer blood test.",
        "findings": [
            {
                "topic": "FDA",
                "context": "The agency cleared a screening test.",
                "sources": [
                    {"title": "FDA notice", "url": "https://www.fda.gov/news", "quote": "The agency cleared the test."},
                    {"title": "Bad", "url": "ftp://files.example/x", "quote": "not a web page"}
                ]
            },
            {
                "topic": "Invented Lab",
                "context": "Should be dropped.",
                "sources": [
                    {"title": "Nope", "url": "https://example.com/nope", "quote": "Invented."}
                ]
            }
        ],
        "links": [
            {"from": "FDA", "relation": "context", "to": "Blood test", "note": "The clearance is about this test."},
            {"from": "FDA", "relation": "supports", "to": "Unknown", "note": "Dropped."},
            {"from": "FDA", "relation": "invented", "to": "Blood test", "note": "Dropped relation."}
        ]
    }"#;
    let parsed = parse_topic_research(raw, &topics, &links).unwrap();
    assert!(parsed.summary.contains("multi-cancer"));
    assert_eq!(parsed.findings.len(), 1);
    assert_eq!(parsed.findings[0].topic, "FDA");
    assert_eq!(parsed.findings[0].sources.len(), 1);
    assert_eq!(parsed.findings[0].sources[0].url, "https://www.fda.gov/news");
    assert_eq!(parsed.links.len(), 1);
    assert!(parsed.links[0].note.contains("clearance"));

    let wrapped = parse_topic_research(
        r#"{"structured_output":{"summary":"Wrapped.","findings":[{"topic":"FDA","context":"From the envelope.","sources":[]}],"links":[]}}"#,
        &topics,
        &[],
    )
    .unwrap();
    assert!(wrapped.summary.contains("Wrapped."));
    assert_eq!(wrapped.findings[0].context, "From the envelope.");
    assert!(
        parse_topic_research(r#"{"summary":"  ","findings":[],"links":[]}"#, &topics, &links)
            .is_err()
    );

    let db = Storage::open_in_memory().unwrap();
    let project_id = db
        .create_research_project("FDA approves a blood test")
        .unwrap();
    db.add_research_seeds(
        project_id,
        None,
        &[
            SubjectSeed {
                norm: "fda".into(),
                display: "FDA".into(),
                kind: KIND_TECHNOLOGY.into(),
                span: "FDA".into(),
            },
            SubjectSeed {
                norm: "blood test".into(),
                display: "Blood test".into(),
                kind: KIND_TOPIC.into(),
                span: "Blood test".into(),
            },
        ],
    )
    .unwrap();
    let subjects = db.list_project_subjects(project_id).unwrap();
    let fda_id = subjects.iter().find(|subject| subject.norm == "fda").unwrap().id;
    let blood_id = subjects
        .iter()
        .find(|subject| subject.norm == "blood test")
        .unwrap()
        .id;
    db.add_project_edge(project_id, fda_id, blood_id, "context")
        .unwrap();
    db.apply_topic_research(project_id, &parsed).unwrap();
    let view = db.load_research_project(project_id).unwrap();
    assert_eq!(view.subjects.len(), 2);
    let fda = view.subjects.iter().find(|subject| subject.norm == "fda").unwrap();
    assert!(fda.note.contains("cleared"));
    let web: Vec<_> = view
        .records
        .iter()
        .filter(|record| record.origin == ORIGIN_WEB)
        .collect();
    assert_eq!(web.len(), 1);
    assert_eq!(web[0].source_url, "https://www.fda.gov/news");
    assert_eq!(web[0].quote, "The agency cleared the test.");
    assert_eq!(view.edges.len(), 1);
    assert!(view.edges[0].note.contains("clearance"));
    assert!(view.summary.contains("multi-cancer"));

    let again = parse_topic_research(
        r#"{"summary":"Updated from the web.","findings":[{"topic":"FDA","context":"A later note.","sources":[{"title":"FDA notice","url":"https://www.fda.gov/news","quote":"Updated quote."}]}],"links":[{"from":"FDA","relation":"context","to":"Blood test","note":"Still about this test."}]}"#,
        &topics,
        &links,
    )
    .unwrap();
    db.apply_topic_research(project_id, &again).unwrap();
    let view = db.load_research_project(project_id).unwrap();
    let web: Vec<_> = view
        .records
        .iter()
        .filter(|record| record.origin == ORIGIN_WEB)
        .collect();
    assert_eq!(web.len(), 1);
    assert_eq!(web[0].quote, "Updated quote.");
    assert!(view
        .subjects
        .iter()
        .find(|subject| subject.norm == "fda")
        .unwrap()
        .note
        .contains("later"));
    assert_eq!(view.subjects.len(), 2);
    assert_eq!(view.edges.len(), 1);

    let prepared = db.prepare_topic_research(project_id, Some(fda_id)).unwrap();
    assert!(prepared.prompt.contains("web search"));

    use omafeeds::models::VideoProvider;
    use omafeeds::research::{
        build_zine_spread, clips_in_article, zine_svg, ProjectEdge, ResearchSubject,
    };
    let clips = clips_in_article(
        "Desk",
        r#"<p>Briefing</p><iframe src="https://www.youtube.com/embed/dQw4w9WgXcQ" title="Hearing"></iframe>"#,
        "",
        "https://desk.example/post",
    );
    assert_eq!(clips.len(), 1);
    assert!(clips[0].url.contains("watch?v=dQw4w9WgXcQ"));
    assert_eq!(clips[0].provider, VideoProvider::YouTube);
    assert_eq!(clips[0].title, "Hearing");
    assert!(clips_in_article("Desk", "<p>No media.</p>", "", "https://desk.example/post").is_empty());

    let spread = build_zine_spread(
        "FDA notes",
        "The agency cleared a test.",
        &[
            ResearchSubject {
                id: fda_id,
                norm: "fda".into(),
                display: "FDA".into(),
                kind: "technology".into(),
                note: "The agency cleared a screening test.".into(),
            },
            ResearchSubject {
                id: blood_id,
                norm: "blood test".into(),
                display: "Blood test".into(),
                kind: "topic".into(),
                note: String::new(),
            },
        ],
        &[ProjectEdge {
            id: 1,
            from_subject_id: fda_id,
            to_subject_id: blood_id,
            relation: "context".into(),
            from_display: "FDA".into(),
            to_display: "Blood test".into(),
            note: "The clearance is about this test.".into(),
        }],
        &[("FDA notice".into(), "The agency cleared <the> test.".into())],
    );
    assert_eq!(spread.topics.len(), 2);
    assert!(spread.quote.contains("<the>"));
    let svg = zine_svg(&spread);
    assert!(svg.contains("FDA notes"));
    assert!(svg.contains("FDA"));
    assert!(svg.contains("&lt;the&gt;"));
    assert!(svg.contains("context"));
    assert!(prepared.topics.iter().any(|topic| topic == "FDA"));
    assert!(prepared.topics.iter().any(|topic| topic == "Blood test"));
    assert_eq!(prepared.links.len(), 1);
    assert!(prepared.prompt.contains("A later note."));

    let video = parse_topic_research(
        r#"{"summary":"A hearing.","findings":[{"topic":"FDA","context":"A hearing was posted.","sources":[{"title":"Hearing","url":"https://www.youtube.com/watch?v=dQw4w9WgXcQ","quote":"The hearing is online."}]}],"links":[]}"#,
        &topics,
        &[],
    )
    .unwrap();
    db.apply_topic_research(project_id, &video).unwrap();
    let stored = db.list_project_clips(project_id).unwrap();
    assert!(stored.iter().any(|clip| clip.url.contains("dQw4w9WgXcQ")));
    assert_eq!(stored[0].context, "From the web");
}

#[test]
fn video_player_surfaces_wayland_display_errors_even_on_zero_exit() {
    use std::path::Path;
    use std::thread;
    use std::time::Duration;
    use omafeeds::video::{LaunchOutcome, PlaybackPoll, VideoPlayer};

    let mut player = VideoPlayer::new();
    let outcome = player.spawn_command(
        Path::new("sh"),
        &[
            "-c".to_string(),
            "echo 'wp_color_manager_v1#26: error 1: CM Surface already exists' >&2; exit 0"
                .to_string(),
        ],
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
    );
    let playback_id = match outcome {
        LaunchOutcome::Launched { playback_id, .. } => playback_id,
        other => panic!("expected Launched, got {other:?}"),
    };

    let mut final_poll = PlaybackPoll::Running;
    for _ in 0..40 {
        final_poll = player.poll_status(playback_id);
        if final_poll != PlaybackPoll::Running {
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    match final_poll {
        PlaybackPoll::ExitedWithError(msg) => {
            assert!(msg.contains("CM Surface already exists"), "unexpected msg: {msg}");
        }
        other => panic!("expected ExitedWithError, got {other:?}"),
    }
}

#[test]
fn responsive_layout_metrics_scale_across_compact_medium_wide_and_ultrawide() {
    use omafeeds::ui::layout::{LayoutMetrics, SizeClass};

    let compact = LayoutMetrics::from_viewport(960.0, false);
    assert_eq!(compact.size_class, SizeClass::Compact);
    assert!(!compact.research_split_overview());
    assert_eq!(compact.research_topic_columns(), 1);
    assert!(!compact.storylines_split_layout());
    let compact_brief_w = compact.brief_content_width(false, true);
    assert!(!compact.brief_lead_horizontal(compact_brief_w));
    assert_eq!(compact.brief_story_columns(compact_brief_w), 1);

    let medium = LayoutMetrics::from_viewport(1400.0, false);
    assert_eq!(medium.size_class, SizeClass::Medium);
    assert!(medium.research_topic_columns() >= 2);
    let medium_brief_w = medium.brief_content_width(false, true);
    assert!(medium.brief_lead_horizontal(medium_brief_w));
    assert!(medium.brief_story_columns(medium_brief_w) >= 2);

    let wide = LayoutMetrics::from_viewport(1920.0, false);
    assert_eq!(wide.size_class, SizeClass::Wide);
    assert!(wide.research_split_overview());
    assert!(wide.research_split_map());
    assert!(wide.research_topic_columns() >= 3);
    assert!(wide.storylines_split_layout());
    let wide_brief_w = wide.brief_content_width(false, true);
    assert!(wide.brief_story_columns(wide_brief_w) >= 3);

    let ultra = LayoutMetrics::from_viewport(2560.0, false);
    assert_eq!(ultra.size_class, SizeClass::Ultrawide);
    assert!(ultra.research_max_width > wide.research_max_width);
    assert!(ultra.brief_max_width > wide.brief_max_width);
    assert!(ultra.sidebar_width > compact.sidebar_width);

    let focus = LayoutMetrics::from_viewport(1400.0, true);
    assert_eq!(focus.sidebar_width, 0.0);
    assert!(focus.workspace_width > medium.workspace_width);
}

#[test]
fn investigation_unwraps_grok_envelope_and_prevents_unverified_inversion() {
    use omafeeds::investigation::{ClaimStatus, parse_investigation_dossier};

    assert_eq!(ClaimStatus::from_str_loose("unverified"), ClaimStatus::SingleSource);
    assert_eq!(ClaimStatus::from_str_loose("unconfirmed"), ClaimStatus::SingleSource);
    assert_eq!(
        ClaimStatus::from_str_loose("not corroborated"),
        ClaimStatus::SingleSource
    );
    assert_eq!(ClaimStatus::from_str_loose("corroborated"), ClaimStatus::Corroborated);
    assert_eq!(ClaimStatus::from_str_loose("disputed"), ClaimStatus::Disputed);
    assert_eq!(
        ClaimStatus::from_str_loose("missing_context"),
        ClaimStatus::MissingContext
    );

    let grok_wrapped = r#"{
        "type": "result",
        "is_error": false,
        "structured_output": {
            "purpose_tag": "Original Reporting",
            "verdict_headline": "Core benchmark claim is corroborated; timeline claim remains unverified.",
            "trigger_context": "Product announcement day",
            "who_benefits": "Hardware vendor",
            "claims": [
                {
                    "claim": "Ship date is next quarter",
                    "verbatim_quote": "Units ship in Q3.",
                    "status": "unverified",
                    "is_load_bearing": true,
                    "evidence_note": "No independent supply-chain confirmation yet.",
                    "what_would_change": "Distributor SKU listings.",
                    "source_urls": ["https://example.com/spec", "not a valid url"]
                }
            ],
            "author": {"name": "Alex", "role_and_beat": "Chips", "background": "", "framing_tendency": "", "affiliations_or_incentives": "", "reliability_note": ""},
            "publisher": {"name": "TechWire", "ownership_and_funding": "", "business_model": "", "editorial_lens": "", "audience_and_incentives": ""},
            "adversarial": {"steelman": "Solid lab numbers", "red_team": "Vendor-supplied bench", "fragility_warning": "", "unstated_assumptions": [], "omitted_context": [], "rhetoric_flags": [], "competing_explanations": []},
            "leads": []
        }
    }"#;
    let dossier = parse_investigation_dossier(grok_wrapped, None, "grok").unwrap();
    assert_eq!(dossier.claims.len(), 1);
    assert_eq!(dossier.claims[0].status, ClaimStatus::SingleSource);
    assert_eq!(
        dossier.claims[0].source_urls,
        vec!["https://example.com/spec".to_string()]
    );

    let error_envelope = r#"{"is_error": true, "result": "quota exceeded"}"#;
    let err = parse_investigation_dossier(error_envelope, None, "grok").unwrap_err();
    assert!(err.to_string().contains("quota exceeded") || err.to_string().contains("parsing"));
}

#[test]
fn fts5_search_handles_hyphens_and_apostrophes_without_syntax_errors() {
    use chrono::Utc;
    use omafeeds::feeds::ParsedArticle;
    use omafeeds::graph::fts_match_expression;
    use omafeeds::models::{NavTarget, SortOrder};

    assert_eq!(fts_match_expression("gpt-5"), Some("\"gpt-5\"*".into()));
    assert_eq!(
        fts_match_expression("O'Reilly's"),
        Some("\"O'Reilly's\"*".into())
    );

    let db = Storage::open_in_memory().unwrap();
    let feed = db
        .add_feed("Tech", "https://tech.example/rss", "", "Tech", "", None)
        .unwrap();
    db.upsert_articles(
        feed,
        &[
            ParsedArticle {
                guid: "a1".into(),
                title: "GPT-5 architecture deep dive".into(),
                url: "https://tech.example/gpt-5".into(),
                author: None,
                summary: "An open-source look at GPT-5 inference".into(),
                content_html: String::new(),
                content_text: "Details on GPT-5 inference and open-source kernels.".into(),
                image_url: None,
                published_at: Utc::now(),
            },
            ParsedArticle {
                guid: "a2".into(),
                title: "O'Reilly's guide to Rust".into(),
                url: "https://tech.example/oreilly".into(),
                author: None,
                summary: "Practical systems programming".into(),
                content_html: String::new(),
                content_text: "O'Reilly's classic book updated.".into(),
                image_url: None,
                published_at: Utc::now(),
            },
        ],
    )
    .unwrap();

    let hits_gpt = db
        .query_articles_filtered(
            &NavTarget::AllArticles,
            false,
            "gpt-5",
            &[],
            SortOrder::NewestFirst,
            20,
        )
        .unwrap();
    assert_eq!(hits_gpt.len(), 1);
    assert_eq!(hits_gpt[0].guid, "a1");

    let hits_apostrophe = db
        .query_articles_filtered(
            &NavTarget::AllArticles,
            false,
            "O'Reilly's",
            &[],
            SortOrder::NewestFirst,
            20,
        )
        .unwrap();
    assert_eq!(hits_apostrophe.len(), 1);
    assert_eq!(hits_apostrophe[0].guid, "a2");
}

#[test]
fn opml_import_preserves_folders_across_non_self_closing_feed_outlines() {
    let opml = r#"<?xml version="1.0" encoding="UTF-8"?>
<opml version="2.0">
  <body>
    <outline text="Systems" title="Systems">
      <outline type="rss" text="Feed One" xmlUrl="https://one.example/rss" htmlUrl="https://one.example"></outline>
      <outline type="rss" text="Feed Two" xmlUrl="https://two.example/rss" htmlUrl="https://two.example"></outline>
    </outline>
  </body>
</opml>"#;
    let db = Storage::open_in_memory().unwrap();
    let imported = db.import_opml(opml).unwrap();
    assert_eq!(imported, 2);
    let feeds = db.list_feeds().unwrap();
    assert_eq!(feeds.len(), 2);
    assert!(feeds.iter().all(|f| f.category == "Systems"));
}

#[test]
fn readability_preserves_lead_paragraph_and_pixel_images_and_blocks_ssrf() {
    use omafeeds::feeds::is_safe_public_url;
    use omafeeds::readability::extract_readable_article;
    use url::Url;

    let html = r#"
    <html><body>
      <main>
        <div class="lead-paragraph pad-4 read-time">
          <p>Google announced the Pixel 10 with a custom chip and major camera upgrades for everyday photographers.</p>
          <p>Benchmarks show a 35 percent battery improvement across sustained workloads and thermal tests.</p>
          <img src="https://cdn.example.com/images/google-pixel-10.jpg" alt="Pixel 10" />
          <img src="https://tracker.example.com/pixel.gif" alt="tracker" />
        </div>
        <div class="ad-banner">Buy now!</div>
      </main>
    </body></html>"#;

    let extracted = extract_readable_article(html, "https://news.example.com/pixel-10").unwrap();
    assert!(extracted.content_text.contains("Google announced the Pixel 10"));
    assert!(!extracted.content_text.contains("Buy now!"));
    assert!(
        extracted
            .inline_image_urls
            .iter()
            .any(|u| u.contains("google-pixel-10.jpg"))
    );
    assert!(
        !extracted
            .inline_image_urls
            .iter()
            .any(|u| u.contains("pixel.gif"))
    );

    assert!(is_safe_public_url(&Url::parse("https://example.com/rss").unwrap()));
    assert!(!is_safe_public_url(&Url::parse("http://localhost:8080/rss").unwrap()));
    assert!(!is_safe_public_url(&Url::parse("http://127.0.0.1/secret").unwrap()));
    assert!(!is_safe_public_url(&Url::parse("http://169.254.169.254/latest/meta-data").unwrap()));
    assert!(!is_safe_public_url(&Url::parse("http://192.168.1.1/admin").unwrap()));
    assert!(!is_safe_public_url(&Url::parse("http://10.0.0.5/internal").unwrap()));
    assert!(!is_safe_public_url(&Url::parse("http://[::1]/local").unwrap()));
}

#[test]
fn signals_left_word_boundary_and_top_stories_respect_mutes_and_global_scope() {
    use chrono::Utc;
    use omafeeds::config::UserSettings;
    use omafeeds::feeds::ParsedArticle;
    use omafeeds::signals::matches_keyword;
    use omafeeds::top_stories::build_top_stories_snapshot_with_settings;

    assert!(!matches_keyword("He had trust and felt frustrated", "rust"));
    assert!(matches_keyword("Rust 1.90 ships today", "rust"));
    assert!(matches_keyword("Cryptocurrency markets slide", "crypto"));
    assert!(!matches_keyword("Miranda visited the park", "iran"));

    let db = Storage::open_in_memory().unwrap();
    let feed = db
        .add_feed("Wire", "https://wire.example/rss", "", "Tech", "", None)
        .unwrap();
    db.upsert_articles(
        feed,
        &[
            ParsedArticle {
                guid: "m1".into(),
                title: "Sponsored Crypto Promo".into(),
                url: "https://wire.example/m1".into(),
                author: None,
                summary: "Buy coins now".into(),
                content_html: String::new(),
                content_text: String::new(),
                image_url: None,
                published_at: Utc::now(),
            },
            ParsedArticle {
                guid: "k1".into(),
                title: "Linux 6.18 scheduler overhaul".into(),
                url: "https://wire.example/k1".into(),
                author: None,
                summary: "Lower latency under heavy desktop load".into(),
                content_html: String::new(),
                content_text: String::new(),
                image_url: None,
                published_at: Utc::now(),
            },
        ],
    )
    .unwrap();

    let settings = UserSettings {
        mute_keywords: vec!["crypto".into()],
        ..Default::default()
    };
    let snap = build_top_stories_snapshot_with_settings(&db, &settings).unwrap();
    assert_eq!(snap.stories.len(), 1);
    assert!(snap.stories[0].headline.contains("Linux 6.18"));
    assert_eq!(snap.unread_count, 1);
}

#[test]
fn triage_idempotent_flags_and_bar_plugin_qml_invariants() {
    use chrono::Utc;
    use omafeeds::feeds::ParsedArticle;
    use omafeeds::ui::triage::{TriageDecision, TriageSession};

    let db = Storage::open_in_memory().unwrap();
    let feed = db
        .add_feed("Desk", "https://desk.example/rss", "", "Tech", "", None)
        .unwrap();
    db.upsert_articles(
        feed,
        &[ParsedArticle {
            guid: "t1".into(),
            title: "Already Starred Item".into(),
            url: "https://desk.example/t1".into(),
            author: None,
            summary: String::new(),
            content_html: String::new(),
            content_text: String::new(),
            image_url: None,
            published_at: Utc::now(),
        }],
    )
    .unwrap();
    let art_id = db
        .query_articles(&omafeeds::models::NavTarget::AllArticles, false, "", omafeeds::models::SortOrder::NewestFirst, 10)
        .unwrap()[0]
        .id;

    db.set_article_starred(art_id, true).unwrap();
    db.set_article_starred(art_id, true).unwrap();
    assert!(db.get_article_by_id(art_id).unwrap().unwrap().is_starred);

    let mut session = TriageSession::new(vec![art_id]);
    assert_eq!(
        session.record_with_prev(TriageDecision::Starred, false, true, false),
        Some(art_id)
    );
    let undone = session.undo().unwrap();
    assert!(undone.prev_is_starred);
    assert!(!undone.prev_is_read);

    // Bar plugin QML must expose storyRepeater for keyboard scrolling and bind active to effectiveBreaking.
    let qml = include_str!("../plugins/omarchy-omafeeds/BarWidget.qml");
    assert!(qml.contains("property alias storyRepeater: storyRepeater"));
    assert!(qml.contains("active: root.effectiveBreaking"));
}

#[test]
fn daily_brief_diverse_sample_and_concept_synonyms_work() {
    use chrono::Utc;
    use omafeeds::agent::select_diverse_brief_sample;
    use omafeeds::graph::extract_concepts;
    use omafeeds::models::Article;

    let make_art = |id: i64, feed_id: i64| Article {
        id,
        feed_id,
        feed_title: format!("Feed {feed_id}"),
        feed_category: "Tech".into(),
        guid: format!("g{id}"),
        title: format!("Story {id}"),
        url: format!("https://example.com/{id}"),
        author: None,
        summary: String::new(),
        content_html: String::new(),
        content_text: String::new(),
        image_url: None,
        published_at: Utc::now(),
        is_read: false,
        is_starred: false,
        is_read_later: false,
        ai_summary: None,
        ai_takeaways: None,
        full_content_html: None,
        full_content_text: None,
        full_image_url: None,
        full_fetched_at: None,
    };

    let mut articles: Vec<Article> = (1..=30).map(|i| make_art(i, 1)).collect();
    for i in 31..=45 {
        articles.push(make_art(i, 2 + (i % 5)));
    }
    let sample = select_diverse_brief_sample(&articles, 20);
    assert_eq!(sample.len(), 20);
    let feed1_count = sample.iter().filter(|a| a.feed_id == 1).count();
    assert!(feed1_count <= 10, "noisy feed should not monopolize the brief sample");
    assert!(sample.iter().any(|a| a.feed_id != 1));

    let pg = extract_concepts("PostgreSQL 18 query planner", "Using WebAssembly inside PostgreSQL");
    assert!(pg.iter().any(|c| c.norm == "postgres"));
    assert!(pg.iter().any(|c| c.norm == "wasm"));
}

#[test]
fn focused_topic_research_preserves_project_living_summary() {
    use omafeeds::research::{SubjectSeed, TopicFinding, TopicResearch};

    let db = Storage::open_in_memory().unwrap();
    let project_id = db.create_research_project("Systems Survey").unwrap();
    db.set_project_summary(project_id, "Whole-project overview across three themes.")
        .unwrap();
    db.add_research_seeds(
        project_id,
        None,
        &[SubjectSeed {
            norm: "wayland".into(),
            display: "Wayland".into(),
            kind: "technology".into(),
            span: String::new(),
        }],
    )
    .unwrap();

    let single_topic = TopicResearch {
        summary: "Narrow Wayland blurb only.".into(),
        findings: vec![TopicFinding {
            topic: "Wayland".into(),
            context: "Compositor protocol details.".into(),
            sources: Vec::new(),
        }],
        links: Vec::new(),
    };
    db.apply_topic_research_scoped(project_id, &single_topic, false)
        .unwrap();

    let view = db.load_research_project(project_id).unwrap();
    assert_eq!(view.summary, "Whole-project overview across three themes.");
    assert_eq!(view.subjects[0].note, "Compositor protocol details.");
}
