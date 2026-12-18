use std::collections::HashSet;
use std::env;
use std::process::ExitCode;

use gpui::{
    App, Bounds, TitlebarOptions, WindowBackgroundAppearance, WindowBounds, WindowOptions,
    prelude::*, px, size,
};
use gpui_platform::application;
use omafeeds::agent::{
    discover_agents, populate_category_with_agent, search_feeds_with_agent,
    verify_catalog_entries_parallel,
};
use omafeeds::catalog::fetch_community_directories;
use omafeeds::config::UserSettings;
use omafeeds::ipc::{IpcCommand, try_send_to_running_instance};
use omafeeds::models::{NavTarget, PresentationMode};
use omafeeds::service::{
    BriefOptions, DEFAULT_BRIEF_SCHEDULE, ServiceUnitConfig, disable_user_service,
    edition_story_count, enable_user_service, normalize_calendar_spec, query_service_status,
    run_headless_brief,
};
use omafeeds::storage::Storage;
use omafeeds::top_stories::{default_bar_status_path, refresh_bar_status_file, write_snapshot_atomic};
use omafeeds::ui::app::{ActiveModal, LaunchOptions, OmafeedsApp, bind_app_keys};

fn main() -> ExitCode {
    omafeeds::video::ensure_c_numeric_locale();
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    let args: Vec<String> = env::args().skip(1).collect();
    let mut opts = LaunchOptions::default();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" | "help" => {
                print_help();
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" | "version" => {
                println!("omafeeds {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            "agents" => return cli_agents(&args[i + 1..]),
            "sync" => return cli_sync(&args[i + 1..]),
            "brief" => return cli_brief(&args[i + 1..]),
            "service" => return cli_service(&args[i + 1..]),
            "discover" => return cli_discover(&args[i + 1..]),
            "sync-catalog" => return cli_sync_catalog(&args[i + 1..]),
            "fill-catalog" => return cli_fill_catalog(&args[i + 1..]),
            "export-opml" => return cli_export_opml(&args[i + 1..]),
            "import-opml" => return cli_import_opml(&args[i + 1..]),
            "top-stories" => return cli_top_stories(&args[i + 1..]),
            "open" => {}
            "--article" => {
                let Some(raw) = args.get(i + 1) else {
                    eprintln!("--article requires a positive numeric article ID");
                    return ExitCode::from(2);
                };
                match raw.parse::<i64>() {
                    Ok(id) if id > 0 => {
                        opts.initial_article_id = Some(id);
                        i += 1;
                    }
                    _ => {
                        eprintln!("Invalid article ID: {raw}");
                        return ExitCode::from(2);
                    }
                }
            }
            "--discover" => opts.initial_nav = Some(NavTarget::Discover),
            "--research" => opts.initial_nav = Some(NavTarget::Research),
            "--briefing" => opts.initial_nav = Some(NavTarget::AiBriefing),
            "--settings" => opts.initial_modal = Some(ActiveModal::Settings),
            "--shortcuts" => opts.initial_modal = Some(ActiveModal::Shortcuts),
            "--view" => {
                if let Some(mode) = args.get(i + 1).map(String::as_str) {
                    opts.initial_view = match mode {
                        "list" | "title" => Some(PresentationMode::TitleOnly),
                        "magazine" => Some(PresentationMode::Magazine),
                        "cards" | "card" => Some(PresentationMode::Cards),
                        "post" | "full" => Some(PresentationMode::Post),
                        _ => None,
                    };
                    i += 1;
                }
            }
            other if other.starts_with('-') => {
                eprintln!("Unknown option: {other}\nRun `omafeeds --help` for usage.");
                return ExitCode::from(2);
            }
            other => {
                eprintln!("Unknown command: {other}\nRun `omafeeds --help` for usage.");
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    // Single-instance IPC: if Omafeeds is already running, forward the request and exit.
    let ipc_cmd = if let Some(article_id) = opts.initial_article_id {
        IpcCommand::OpenArticle { article_id }
    } else if let Some(nav) = &opts.initial_nav {
        let nav_name = match nav {
            NavTarget::AiBriefing => "briefing",
            NavTarget::Discover => "discover",
            NavTarget::Research => "research",
            NavTarget::Unread => "unread",
            NavTarget::Starred => "starred",
            NavTarget::ReadLater => "read_later",
            _ => "all",
        };
        IpcCommand::OpenNav {
            nav: nav_name.into(),
        }
    } else {
        IpcCommand::Focus
    };
    if try_send_to_running_instance(&ipc_cmd) {
        return ExitCode::SUCCESS;
    }

    run_gui(opts);
    ExitCode::SUCCESS
}

fn print_help() {
    println!(
        "Omafeeds {} — An RSS reader for Omarchy\n\n\
Usage:\n  \
  omafeeds                              Launch the desktop RSS reader\n  \
  omafeeds open                         Launch the desktop RSS reader\n  \
  omafeeds open --article <id>          Deep-link to an article (uses running instance via IPC)\n  \
  omafeeds top-stories [--json]         Print top 5 stories & unread/breaking status\n  \
  omafeeds agents [--json]              List detected Omarchy AI agents\n  \
  omafeeds sync [--json]                Refresh all subscribed feeds headlessly\n  \
  omafeeds import-opml <file>           Subscribe to feeds from an OPML file\n  \
  omafeeds brief [--sync] [--notify] [--json]\n                                       Generate & save a deduplicated Daily Brief headlessly\n  \
  omafeeds service <enable|disable|status> [--at <time>] [--json]\n                                       Manage the user systemd Morning Brief timer\n  \
  omafeeds discover <topic> [--json]    Search feeds (cache-first, then Omarchy agent)\n  \
  omafeeds sync-catalog [--json]        Cache 1,000+ feeds from free OPML directories\n  \
  omafeeds fill-catalog <cat> [--json]  Populate a catalog category using your Omarchy agent\n  \
  omafeeds export-opml                  Print subscriptions as OPML 2.0 XML\n  \
  omafeeds --version                    Print version\n  \
  omafeeds --help                       Print this help",
        env!("CARGO_PKG_VERSION")
    );
}

fn cli_agents(args: &[String]) -> ExitCode {
    if let Some(unknown) = unknown_flag(args, &["--json"]) {
        eprintln!("Unknown option for `omafeeds agents`: {unknown}\nUsage: omafeeds agents [--json]");
        return ExitCode::from(2);
    }
    let as_json = args.iter().any(|a| a == "--json");
    let agents = discover_agents();
    if as_json {
        let rows: Vec<serde_json::Value> = agents
            .iter()
            .map(|a| {
                serde_json::json!({
                    "id": a.id,
                    "name": a.name,
                    "binary": a.binary,
                    "available": a.available,
                    "is_omarchy_default": a.is_omarchy_default,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&rows).unwrap_or_default());
    } else {
        for a in agents {
            let status = if a.is_omarchy_default && a.available {
                "default, installed"
            } else if a.available {
                "installed"
            } else {
                "not installed"
            };
            println!("{:<12} {:<20} ({status})", a.id, a.name);
        }
    }
    ExitCode::SUCCESS
}

fn unknown_flag<'a>(args: &'a [String], allowed: &[&str]) -> Option<&'a str> {
    args.iter().find_map(|arg| {
        if arg.starts_with('-') && !allowed.contains(&arg.as_str()) {
            Some(arg.as_str())
        } else {
            None
        }
    })
}

fn cli_sync(args: &[String]) -> ExitCode {
    if let Some(unknown) = unknown_flag(args, &["--json"]) {
        eprintln!("Unknown option for `omafeeds sync`: {unknown}\nUsage: omafeeds sync [--json]");
        return ExitCode::from(2);
    }
    let as_json = args.iter().any(|a| a == "--json");
    let db = match Storage::open_default() {
        Ok(db) => db,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let _ = db.seed_defaults_if_first_run();
    let summary = match omafeeds::service::sync_all_feeds(&db) {
        Ok(summary) => summary,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let _ = refresh_bar_status_file(&db);
    if as_json {
        println!("{}", serde_json::to_string_pretty(&summary).unwrap_or_default());
    } else {
        println!(
            "Synced {} feeds: {} new articles ({} failures)",
            summary.feeds, summary.new_articles, summary.failures
        );
    }
    ExitCode::SUCCESS
}

fn cli_sync_catalog(args: &[String]) -> ExitCode {
    if let Some(unknown) = unknown_flag(args, &["--json"]) {
        eprintln!(
            "Unknown option for `omafeeds sync-catalog`: {unknown}\nUsage: omafeeds sync-catalog [--json]"
        );
        return ExitCode::from(2);
    }
    let as_json = args.iter().any(|a| a == "--json");
    let db = match Storage::open_default() {
        Ok(db) => db,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let _ = db.seed_defaults_if_first_run();
    let (entries, ok_sources, fail_sources) = fetch_community_directories();
    let total_fetched = entries.len();
    let inserted = db.upsert_catalog_entries(&entries).unwrap_or(0);
    let catalog_total = db.list_catalog(None, "").map(|v| v.len()).unwrap_or(0);

    if as_json {
        println!(
            "{}",
            serde_json::json!({
                "sources_ok": ok_sources,
                "sources_failed": fail_sources,
                "fetched": total_fetched,
                "inserted": inserted,
                "catalog_total": catalog_total,
            })
        );
    } else {
        println!(
            "Synced {ok_sources} free OPML directories ({fail_sources} failed): {total_fetched} feeds fetched, {inserted} new ({catalog_total} total in catalog)"
        );
    }
    if ok_sources == 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn cli_discover(args: &[String]) -> ExitCode {
    if let Some(unknown) = unknown_flag(args, &["--json", "--force-agent"]) {
        eprintln!(
            "Unknown option for `omafeeds discover`: {unknown}\nUsage: omafeeds discover <topic> [--json] [--force-agent]"
        );
        return ExitCode::from(2);
    }
    let as_json = args.iter().any(|a| a == "--json");
    let force_agent = args.iter().any(|a| a == "--force-agent");
    let topic: Vec<&str> = args
        .iter()
        .filter(|a| *a != "--json" && *a != "--force-agent")
        .map(String::as_str)
        .collect();
    let query = topic.join(" ");
    if query.is_empty() {
        eprintln!("Usage: omafeeds discover <topic> [--json] [--force-agent]");
        return ExitCode::from(2);
    }
    let settings = UserSettings::load();

    // Cache-first lookup: verify matching local directory feeds before invoking Grok.
    if !force_agent
        && let Ok(db) = Storage::open_default()
        && let Ok(cached) = db.list_catalog(None, &query)
        && cached.len() >= 3
    {
        let candidates: Vec<_> = cached.into_iter().take(8).collect();
        let (live, dead) = if settings.auto_verify_agent_feeds {
            verify_catalog_entries_parallel(candidates)
        } else {
            (candidates, Vec::new())
        };
        if !dead.is_empty() {
            let _ = db.delete_catalog_urls(&dead);
        }
        if !live.is_empty() {
            let _ = db.upsert_catalog_entries(&live);
        }
        if live.len() >= 3 {
            let top: Vec<_> = live.into_iter().take(6).collect();
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "agent": "cache",
                        "dead_pruned": dead.len(),
                        "feeds": top,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!(
                    "Found {} live feeds in local catalog cache (0 AI tokens, {} dead pruned):",
                    top.len(),
                    dead.len()
                );
                for e in top {
                    println!(
                        "- {} [{}] ({}) {}",
                        e.title,
                        e.category,
                        if e.verified { "verified" } else { "unverified" },
                        e.url
                    );
                }
            }
            return ExitCode::SUCCESS;
        }
    }

    match search_feeds_with_agent(&settings, &query, 6) {
        Ok((agent_id, entries)) => {
            if let Ok(db) = Storage::open_default() {
                let _ = db.upsert_catalog_entries(&entries);
            }
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "agent": agent_id,
                        "feeds": entries,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!("Discovered {} feeds via {agent_id}:", entries.len());
                for e in entries {
                    println!(
                        "- {} [{}] ({}) {}",
                        e.title,
                        e.category,
                        if e.verified { "verified" } else { "unverified" },
                        e.url
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cli_fill_catalog(args: &[String]) -> ExitCode {
    if let Some(unknown) = unknown_flag(args, &["--json"]) {
        eprintln!(
            "Unknown option for `omafeeds fill-catalog`: {unknown}\nUsage: omafeeds fill-catalog <category> [--json]"
        );
        return ExitCode::from(2);
    }
    let as_json = args.iter().any(|a| a == "--json");
    let cat_parts: Vec<&str> = args
        .iter()
        .filter(|a| *a != "--json")
        .map(String::as_str)
        .collect();
    let category = cat_parts.join(" ");
    if category.is_empty() {
        eprintln!("Usage: omafeeds fill-catalog <category> [--json]");
        return ExitCode::from(2);
    }
    let settings = UserSettings::load();
    let db = match Storage::open_default() {
        Ok(db) => db,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let existing: HashSet<String> = db
        .list_catalog(None, "")
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.url.trim_end_matches('/').to_lowercase())
        .collect();

    match populate_category_with_agent(
        &settings,
        &category,
        &existing,
        settings.catalog_feeds_per_category,
    ) {
        Ok((agent_id, entries)) => {
            let added = db.upsert_catalog_entries(&entries).unwrap_or(0);
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "agent": agent_id,
                        "category": category,
                        "added": added,
                        "feeds": entries,
                    }))
                    .unwrap_or_default()
                );
            } else {
                println!("Added {added} new feeds to \"{category}\" via {agent_id}");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cli_export_opml(args: &[String]) -> ExitCode {
    if let Some(unknown) = args.first() {
        eprintln!("Unknown option for `omafeeds export-opml`: {unknown}\nUsage: omafeeds export-opml");
        return ExitCode::from(2);
    }
    match Storage::open_default().and_then(|db| db.export_opml()) {
        Ok(xml) => {
            println!("{xml}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cli_brief(args: &[String]) -> ExitCode {
    let mut opts = BriefOptions::default();
    let mut as_json = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--sync" => opts.sync = true,
            "--notify" => opts.notify = true,
            "--json" => as_json = true,
            "--agent" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("--agent requires an agent id (e.g. grok, claude, agy)");
                    return ExitCode::from(2);
                };
                opts.agent_override = Some(val.clone());
                i += 1;
            }
            "-h" | "--help" => {
                println!(
                    "Usage: omafeeds brief [--sync] [--notify] [--json] [--agent <id>]\n\n\
Options:\n  \
  --sync         Refresh all subscribed feeds before generating the brief\n  \
  --notify       Send a desktop notification via notify-send\n  \
  --json         Print the generated brief and metadata as JSON\n  \
  --agent <id>   Override the configured AI agent for this run"
                );
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!(
                    "Unknown option for `omafeeds brief`: {other}\n\
Usage: omafeeds brief [--sync] [--notify] [--json] [--agent <id>]"
                );
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let settings = UserSettings::load();
    let db = match Storage::open_default() {
        Ok(db) => db,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let _ = db.seed_defaults_if_first_run();

    match run_headless_brief(&db, &settings, &opts) {
        Ok(res) => {
            let _ = omafeeds::top_stories::refresh_bar_status_file(&db);
            if let Some(ref notify_err) = res.notification_error {
                eprintln!("warning: desktop notification failed: {notify_err}");
            }
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "digest_id": res.digest.id,
                        "title": res.digest.title,
                        "agent": res.digest.agent_name,
                        "created_at": res.digest.created_at,
                        "sync": res.sync,
                        "edition": res.edition,
                        "notified": res.notified,
                        "notification_error": res.notification_error,
                    }))
                    .unwrap_or_default()
                );
            } else {
                if let Some(ref sync) = res.sync {
                    println!(
                        "Synced {} feeds: {} new articles ({} failures)",
                        sync.feeds, sync.new_articles, sync.failures
                    );
                }
                if let Some(ref edition) = res.edition {
                    println!(
                        "{} — {} (agent: {})",
                        edition.masthead, res.digest.title, res.digest.agent_name
                    );
                    if let Some(ref lead) = edition.lead_story {
                        println!("Lead: {}", lead.headline);
                    }
                    if !edition.edition_summary.is_empty() {
                        println!("{}", edition.edition_summary);
                    }
                    println!(
                        "Curated {} stories from {} articles ({} duplicates merged)",
                        edition_story_count(edition),
                        edition.total_articles_considered,
                        edition.duplicates_filtered
                    );
                } else {
                    println!(
                        "Saved {} (agent: {})",
                        res.digest.title, res.digest.agent_name
                    );
                }
                if res.notified {
                    println!("Desktop notification sent.");
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cli_service(args: &[String]) -> ExitCode {
    let Some(action) = args.first().map(String::as_str) else {
        eprintln!(
            "Usage: omafeeds service <enable|disable|status> [--at <time>] [--no-notify] [--agent <id>] [--json]"
        );
        return ExitCode::from(2);
    };

    if matches!(action, "-h" | "--help" | "help") {
        println!(
            "Usage: omafeeds service <enable|disable|status> [options]\n\n\
Actions:\n  \
  enable         Install & enable ~/.config/systemd/user/omafeeds-brief.{{service,timer}}\n  \
  disable        Disable and remove the user systemd service & timer\n  \
  status         Show installation and systemd timer status\n\n\
Options:\n  \
  --at <spec>    Daily time (e.g. 07:00) or systemd OnCalendar spec (default: {DEFAULT_BRIEF_SCHEDULE})\n  \
  --no-notify    Omit --notify from the scheduled service ExecStart\n  \
  --agent <id>   Pin a specific Omarchy AI agent in ExecStart\n  \
  --json         Print status as JSON"
        );
        return ExitCode::SUCCESS;
    }

    let mut schedule_raw = DEFAULT_BRIEF_SCHEDULE.to_string();
    let mut notify = true;
    let mut agent_override: Option<String> = None;
    let mut as_json = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--at" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("--at requires a time or systemd OnCalendar spec (e.g. 07:00)");
                    return ExitCode::from(2);
                };
                schedule_raw = val.clone();
                i += 1;
            }
            "--no-notify" => notify = false,
            "--agent" => {
                let Some(val) = args.get(i + 1) else {
                    eprintln!("--agent requires an agent id");
                    return ExitCode::from(2);
                };
                agent_override = Some(val.clone());
                i += 1;
            }
            "--json" => as_json = true,
            other => {
                eprintln!(
                    "Unknown option for `omafeeds service`: {other}\n\
Usage: omafeeds service <enable|disable|status> [--at <time>] [--no-notify] [--agent <id>] [--json]"
                );
                return ExitCode::from(2);
            }
        }
        i += 1;
    }

    let result = match action {
        "enable" => {
            let schedule = match normalize_calendar_spec(&schedule_raw) {
                Ok(s) => s,
                Err(err) => {
                    eprintln!("error: {err}");
                    return ExitCode::from(2);
                }
            };
            let exec_path = env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("omafeeds"));
            let cfg = ServiceUnitConfig {
                exec_path,
                schedule,
                notify,
                agent_override,
            };
            enable_user_service(&cfg)
        }
        "disable" => disable_user_service(),
        "status" => query_service_status(),
        other => {
            eprintln!(
                "Unknown service action: {other}\n\
Usage: omafeeds service <enable|disable|status> [--at <time>] [--no-notify] [--agent <id>] [--json]"
            );
            return ExitCode::from(2);
        }
    };

    match result {
        Ok(status) => {
            if as_json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&status).unwrap_or_default()
                );
            } else {
                let state = if status.enabled && status.active {
                    "enabled (active)"
                } else if status.enabled {
                    "enabled (inactive)"
                } else if status.installed {
                    "installed (disabled)"
                } else {
                    "not installed"
                };
                println!("Omafeeds Morning Brief service: {state}");
                if let Some(ref sched) = status.schedule {
                    println!("  Schedule:     {sched}");
                }
                if let Some(ref exec) = status.exec_start {
                    println!("  ExecStart:    {exec}");
                }
                if let Some(ref next) = status.next_trigger {
                    println!("  Next trigger: {next}");
                }
                if let Some(ref last) = status.last_trigger {
                    println!("  Last trigger: {last}");
                }
                println!("  Service unit: {}", status.service_path);
                println!("  Timer unit:   {}", status.timer_path);
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cli_import_opml(args: &[String]) -> ExitCode {
    let Some(path) = args.first() else {
        eprintln!("Usage: omafeeds import-opml <file>");
        return ExitCode::from(2);
    };
    if path.starts_with('-') || args.len() != 1 {
        eprintln!("Usage: omafeeds import-opml <file>");
        return ExitCode::from(2);
    }
    let xml = match std::fs::read_to_string(path) {
        Ok(xml) => xml,
        Err(err) => {
            eprintln!("error: reading {path}: {err}");
            return ExitCode::FAILURE;
        }
    };
    let db = match Storage::open_default() {
        Ok(db) => db,
        Err(err) => {
            eprintln!("error: {err}");
            return ExitCode::FAILURE;
        }
    };
    match db.import_opml(&xml) {
        Ok(count) => {
            println!("Imported {count} feeds from {path}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn cli_top_stories(args: &[String]) -> ExitCode {
    if let Some(unknown) = unknown_flag(args, &["--json", "--limit"]) {
        eprintln!(
            "Unknown option for `omafeeds top-stories`: {unknown}\nUsage: omafeeds top-stories [--json] [--limit <1-10>]"
        );
        return ExitCode::from(2);
    }
    let as_json = args.iter().any(|arg| arg == "--json");
    let mut limit_override = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--limit" {
            let Some(raw) = args.get(i + 1) else {
                eprintln!("--limit requires a number from 1 to 10");
                return ExitCode::from(2);
            };
            let Ok(parsed) = raw.parse::<usize>() else {
                eprintln!("Invalid --limit value: {raw}");
                return ExitCode::from(2);
            };
            if !(1..=10).contains(&parsed) {
                eprintln!("--limit must be from 1 to 10");
                return ExitCode::from(2);
            }
            limit_override = Some(parsed);
            i += 1;
        }
        i += 1;
    }

    let db = match Storage::open_default() {
        Ok(db) => db,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let _ = db.seed_defaults_if_first_run();
    let settings = UserSettings::load();
    let snapshot = match limit_override {
        Some(limit) => omafeeds::top_stories::build_top_stories_snapshot_with_settings_and_limit(
            &db, &settings, limit,
        ),
        None => omafeeds::top_stories::build_top_stories_snapshot_with_settings(&db, &settings),
    };
    let snapshot = match snapshot {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let _ = write_snapshot_atomic(&snapshot, &default_bar_status_path());

    if as_json {
        println!(
            "{}",
            serde_json::to_string_pretty(&snapshot).unwrap_or_default()
        );
    } else {
        println!(
            "Omafeeds · {} new · {} breaking",
            snapshot.unread_count, snapshot.breaking_count
        );
        for (idx, s) in snapshot.stories.iter().enumerate() {
            let merged = if s.extra_sources > 0 {
                format!(" (+{} sources)", s.extra_sources)
            } else {
                String::new()
            };
            println!(
                "{}. [id={}] {} — {}{}",
                idx + 1,
                s.article_id,
                s.source_name,
                s.headline,
                merged
            );
        }
    }
    ExitCode::SUCCESS
}

fn run_gui(opts: LaunchOptions) {
    application().run(move |cx: &mut App| {
        bind_app_keys(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1400.0), px(880.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(960.0), px(620.0))),
                window_background: WindowBackgroundAppearance::Blurred,
                titlebar: Some(TitlebarOptions {
                    title: Some("Omafeeds".into()),
                    ..Default::default()
                }),
                app_id: Some("omafeeds".into()),
                ..Default::default()
            },
            move |window, cx| {
                cx.activate(true);
                cx.new(|cx| OmafeedsApp::new(opts, window, cx))
            },
        )
        .detach_and_log_err(cx);
    });
}
