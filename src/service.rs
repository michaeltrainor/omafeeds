use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};

use crate::agent::run_daily_digest;
use crate::config::UserSettings;
use crate::feeds::{FetchedFeed, fetch_and_parse_feed};
use crate::models::{
    DailyBriefEdition, DigestRecord, NavTarget, SortOrder, truncate_clean,
};
use crate::storage::Storage;

pub const SERVICE_UNIT_NAME: &str = "omafeeds-brief.service";
pub const TIMER_UNIT_NAME: &str = "omafeeds-brief.timer";
pub const DEFAULT_BRIEF_SCHEDULE: &str = "07:00";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SyncSummary {
    pub feeds: usize,
    pub new_articles: usize,
    pub failures: usize,
    #[serde(default)]
    pub new_article_ids: Vec<i64>,
}

#[derive(Debug, Clone, Default)]
pub struct BriefOptions {
    pub sync: bool,
    pub notify: bool,
    pub agent_override: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct BriefRunResult {
    pub sync: Option<SyncSummary>,
    pub digest: DigestRecord,
    pub edition: Option<DailyBriefEdition>,
    pub notified: bool,
    pub notification_error: Option<String>,
}

/// Fetches every URL on a bounded worker pool. The database is not touched.
pub fn fetch_feeds_concurrent(urls: &[String]) -> Vec<Result<FetchedFeed, String>> {
    let total = urls.len();
    if total == 0 {
        return Vec::new();
    }
    let worker_count = total.min(8);
    let next_idx = AtomicUsize::new(0);
    let mut results: Vec<Option<Result<FetchedFeed, String>>> = (0..total).map(|_| None).collect();

    std::thread::scope(|s| {
        let mut handles = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let urls_ref = urls;
            let idx_ref = &next_idx;
            handles.push(s.spawn(move || {
                let mut local = Vec::new();
                loop {
                    let i = idx_ref.fetch_add(1, Ordering::Relaxed);
                    if i >= urls_ref.len() {
                        break;
                    }
                    let outcome = fetch_and_parse_feed(&urls_ref[i]).map_err(|e| e.to_string());
                    local.push((i, outcome));
                }
                local
            }));
        }
        for handle in handles {
            if let Ok(batch) = handle.join() {
                for (i, outcome) in batch {
                    results[i] = Some(outcome);
                }
            }
        }
    });

    results
        .into_iter()
        .map(|slot| slot.unwrap_or_else(|| Err("feed worker did not return".into())))
        .collect()
}

/// Writes a concurrent fetch back to SQLite. Call this only after the network work is done.
pub fn persist_feed_fetches(
    db: &Storage,
    feeds: &[crate::models::Feed],
    fetched: Vec<Result<FetchedFeed, String>>,
) -> Result<SyncSummary> {
    let mut new_articles = 0usize;
    let mut failures = 0usize;
    let mut new_article_ids = Vec::new();
    for (feed, outcome) in feeds.iter().zip(fetched) {
        match outcome {
            Ok(fetched) => {
                if let Err(err) = db.record_feed_fetch_success(
                    feed.id,
                    Some(&fetched.title),
                    Some(&fetched.site_url),
                    Some(&fetched.description),
                    fetched.icon_url.as_deref(),
                ) {
                    log::warn!("failed to record feed fetch success for {}: {err}", feed.url);
                }
                match db.upsert_articles_returning_new_ids(feed.id, &fetched.articles) {
                    Ok(ids) => {
                        new_articles += ids.len();
                        new_article_ids.extend(ids);
                    }
                    Err(err) => {
                        failures += 1;
                        log::warn!("failed to persist articles for {}: {err}", feed.url);
                        let _ = db.record_feed_fetch_error(feed.id, &format!("storage error: {err}"));
                    }
                }
            }
            Err(err) => {
                failures += 1;
                if let Err(db_err) = db.record_feed_fetch_error(feed.id, &err) {
                    log::warn!("failed to record feed fetch error for {}: {db_err}", feed.url);
                }
            }
        }
    }
    Ok(SyncSummary {
        feeds: feeds.len(),
        new_articles,
        failures,
        new_article_ids,
    })
}

/// Refreshes all subscribed feeds concurrently (bounded worker pool) and persists
/// updates to SQLite in short, WAL-friendly transactions.
pub fn sync_all_feeds(db: &Storage) -> Result<SyncSummary> {
    let feeds = db.list_feeds()?;
    if feeds.is_empty() {
        return Ok(SyncSummary {
            feeds: 0,
            new_articles: 0,
            failures: 0,
            new_article_ids: Vec::new(),
        });
    }
    let urls: Vec<String> = feeds.iter().map(|feed| feed.url.clone()).collect();
    let fetched = fetch_feeds_concurrent(&urls);
    persist_feed_fetches(db, &feeds, fetched)
}

/// Runs the headless Morning Brief workflow: optional feed sync, article selection,
/// deduplicated AI DailyBriefEdition generation, SQLite persistence, and optional
/// desktop notification.
pub fn run_headless_brief(
    db: &Storage,
    settings: &UserSettings,
    opts: &BriefOptions,
) -> Result<BriefRunResult> {
    let sync = if opts.sync {
        Some(sync_all_feeds(db)?)
    } else {
        None
    };

    let unread = db.query_articles_filtered(
        &NavTarget::Unread,
        true,
        "",
        &settings.mute_keywords,
        SortOrder::NewestFirst,
        50,
    )?;
    let articles = if unread.len() >= 8 {
        unread
    } else {
        db.query_articles_filtered(
            &NavTarget::AllArticles,
            false,
            "",
            &settings.mute_keywords,
            SortOrder::NewestFirst,
            50,
        )?
    };

    if articles.is_empty() {
        return Err(anyhow!(
            "No articles available to build a morning brief. Run with `--sync` to fetch your feeds first."
        ));
    }

    let mut effective_settings = settings.clone();
    if let Some(agent) = opts.agent_override.as_deref()
        && !agent.trim().is_empty()
    {
        effective_settings.preferred_agent = agent.trim().to_string();
    }

    let (agent_id, content) = run_daily_digest(&effective_settings, &articles)?;
    let edition = DailyBriefEdition::from_digest_content(&content);
    let title = format!(
        "Morning Brief · {}",
        chrono::Local::now().format("%b %d, %H:%M")
    );
    let digest = db.save_digest(&title, &content, &agent_id)?;

    let (notified, notification_error) = if opts.notify {
        let (summary, body) = format_brief_notification(edition.as_ref(), &digest);
        match send_desktop_notification(&summary, &body) {
            Ok(()) => (true, None),
            Err(err) => (false, Some(err.to_string())),
        }
    } else {
        (false, None)
    };

    Ok(BriefRunResult {
        sync,
        digest,
        edition,
        notified,
        notification_error,
    })
}

/// Counts the total curated stories in a structured `DailyBriefEdition`.
pub fn edition_story_count(edition: &DailyBriefEdition) -> usize {
    let lead = usize::from(edition.lead_story.is_some());
    let sections: usize = edition.sections.iter().map(|s| s.stories.len()).sum();
    lead + edition.top_stories.len() + sections + edition.deep_reads.len()
}

/// Formats a crisp desktop notification `(summary, body)` with the lead headline
/// and merged duplicate count.
pub fn format_brief_notification(
    edition: Option<&DailyBriefEdition>,
    record: &DigestRecord,
) -> (String, String) {
    let summary = "Omafeeds Morning Brief".to_string();
    let Some(edition) = edition else {
        let first_line = record
            .content
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or(&record.title);
        return (summary, truncate_clean(first_line, 140));
    };

    let lead_raw = edition
        .lead_story
        .as_ref()
        .or_else(|| edition.top_stories.first())
        .map(|s| s.headline.as_str())
        .filter(|h| !h.trim().is_empty())
        .or_else(|| {
            let s = edition.edition_summary.trim();
            if s.is_empty() { None } else { Some(s) }
        })
        .unwrap_or(&record.title);

    let lead = truncate_clean(lead_raw, 120);
    let dups = edition.duplicates_filtered;
    let dup_label = if dups == 1 {
        "1 duplicate merged".to_string()
    } else {
        format!("{dups} duplicates merged")
    };

    let stories = edition_story_count(edition);
    let story_label = if stories == 1 {
        "1 story".to_string()
    } else {
        format!("{stories} stories")
    };

    let body = format!("{lead}\n{dup_label} · {story_label}");
    (summary, body)
}

/// Sends a desktop notification via `notify-send`.
pub fn send_desktop_notification(summary: &str, body: &str) -> Result<()> {
    let output = Command::new("notify-send")
        .args([
            "--app-name=Omafeeds",
            "--icon=omafeeds",
            "--urgency=normal",
            "--",
            summary,
            body,
        ])
        .output()
        .context("launching notify-send (is libnotify installed?)")?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(anyhow!(
            "notify-send exited with {}{}",
            output.status,
            if stderr.is_empty() {
                String::new()
            } else {
                format!(": {stderr}")
            }
        ));
    }
    Ok(())
}

// --- User Systemd Service & Timer ---

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceUnitConfig {
    pub exec_path: PathBuf,
    pub schedule: String,
    pub notify: bool,
    pub agent_override: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ServiceStatus {
    pub service_path: String,
    pub timer_path: String,
    pub installed: bool,
    pub enabled: bool,
    pub active: bool,
    pub schedule: Option<String>,
    pub exec_start: Option<String>,
    pub next_trigger: Option<String>,
    pub last_trigger: Option<String>,
    pub systemd_available: bool,
}

pub fn systemd_user_dir() -> Result<PathBuf> {
    let base = dirs::config_dir()
        .ok_or_else(|| anyhow!("Could not determine XDG config directory for systemd user units"))?;
    Ok(base.join("systemd").join("user"))
}

/// Normalizes a shorthand time like `"07:00"` or `"7:30"` into a valid systemd
/// `OnCalendar` expression (`"*-*-* 07:00:00"`), while passing full systemd
/// calendar specs (such as `"Mon..Fri 07:30"` or `"daily"`) through untouched.
pub fn normalize_calendar_spec(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Schedule cannot be empty"));
    }
    if trimmed.contains('\n') || trimmed.contains('\r') {
        return Err(anyhow!("Schedule must be a single line"));
    }

    let parts: Vec<&str> = trimmed.split(':').collect();
    if (parts.len() == 2 || parts.len() == 3)
        && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
    {
        let hour: u32 = parts[0]
            .parse()
            .with_context(|| format!("invalid hour in schedule '{trimmed}'"))?;
        let minute: u32 = parts[1]
            .parse()
            .with_context(|| format!("invalid minute in schedule '{trimmed}'"))?;
        let second: u32 = if parts.len() == 3 {
            parts[2]
                .parse()
                .with_context(|| format!("invalid second in schedule '{trimmed}'"))?
        } else {
            0
        };
        if hour > 23 || minute > 59 || second > 59 {
            return Err(anyhow!(
                "Invalid time '{trimmed}': expected HH:MM (00:00–23:59)"
            ));
        }
        return Ok(format!("*-*-* {hour:02}:{minute:02}:{second:02}"));
    }

    Ok(trimmed.to_string())
}

fn quote_systemd_arg(arg: &str) -> String {
    let clean: String = arg
        .chars()
        .filter(|c| !matches!(c, '\n' | '\r' | '\0'))
        .collect();
    if clean
        .chars()
        .any(|c| c.is_whitespace() || c == '"' || c == '\\')
    {
        let escaped = clean.replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{escaped}\"")
    } else {
        clean
    }
}

pub fn render_service_unit(cfg: &ServiceUnitConfig) -> String {
    let mut exec_parts = vec![
        quote_systemd_arg(&cfg.exec_path.to_string_lossy()),
        "brief".to_string(),
        "--sync".to_string(),
    ];
    if cfg.notify {
        exec_parts.push("--notify".to_string());
    }
    if let Some(agent) = cfg.agent_override.as_deref()
        && !agent.trim().is_empty()
    {
        exec_parts.push("--agent".to_string());
        exec_parts.push(quote_systemd_arg(agent.trim()));
    }
    let exec_start = exec_parts.join(" ");

    format!(
        "[Unit]\n\
Description=Omafeeds Pre-Baked Morning Brief\n\
After=network-online.target\n\
Wants=network-online.target\n\
\n\
[Service]\n\
Type=oneshot\n\
Environment=\"PATH=%h/.local/bin:%h/.local/state/omarchy/agent-accounts/bin:/usr/local/bin:/usr/bin:/bin\"\n\
ExecStart={exec_start}\n"
    )
}

pub fn render_timer_unit(cfg: &ServiceUnitConfig) -> String {
    format!(
        "[Unit]\n\
Description=Run Omafeeds Morning Brief on schedule\n\
\n\
[Timer]\n\
OnCalendar={}\n\
Persistent=true\n\
RandomizedDelaySec=2m\n\
\n\
[Install]\n\
WantedBy=timers.target\n",
        cfg.schedule
    )
}

pub fn install_unit_files(dir: &Path, cfg: &ServiceUnitConfig) -> Result<(PathBuf, PathBuf)> {
    fs::create_dir_all(dir)
        .with_context(|| format!("creating systemd user directory {}", dir.display()))?;

    let service_path = dir.join(SERVICE_UNIT_NAME);
    let timer_path = dir.join(TIMER_UNIT_NAME);

    write_atomic(&service_path, &render_service_unit(cfg))?;
    write_atomic(&timer_path, &render_timer_unit(cfg))?;

    Ok((service_path, timer_path))
}

pub fn remove_unit_files(dir: &Path) -> Result<bool> {
    let mut removed = false;
    for name in [TIMER_UNIT_NAME, SERVICE_UNIT_NAME] {
        let path = dir.join(name);
        if path.exists() {
            fs::remove_file(&path)
                .with_context(|| format!("removing systemd unit {}", path.display()))?;
            removed = true;
        }
    }
    Ok(removed)
}

fn write_atomic(path: &Path, content: &str) -> Result<()> {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("unit");
    let tmp = path.with_file_name(format!(".{file_name}.{}.{nonce}.tmp", std::process::id()));
    fs::write(&tmp, content)
        .with_context(|| format!("writing temp unit file {}", tmp.display()))?;
    fs::rename(&tmp, path)
        .with_context(|| format!("installing unit file {}", path.display()))?;
    Ok(())
}

pub fn enable_user_service(cfg: &ServiceUnitConfig) -> Result<ServiceStatus> {
    let dir = systemd_user_dir()?;
    install_unit_files(&dir, cfg)?;
    run_systemctl(&["--user", "daemon-reload"])?;
    run_systemctl(&["--user", "enable", "--now", TIMER_UNIT_NAME])?;
    Ok(query_service_status_in(&dir))
}

pub fn disable_user_service() -> Result<ServiceStatus> {
    let dir = systemd_user_dir()?;
    // Ignore errors when the timer is already disabled or not yet loaded.
    let _ = run_systemctl(&["--user", "disable", "--now", TIMER_UNIT_NAME]);
    remove_unit_files(&dir)?;
    let _ = run_systemctl(&["--user", "daemon-reload"]);
    Ok(query_service_status_in(&dir))
}

pub fn query_service_status() -> Result<ServiceStatus> {
    let dir = systemd_user_dir()?;
    Ok(query_service_status_in(&dir))
}

pub fn query_service_status_in(dir: &Path) -> ServiceStatus {
    let service_path = dir.join(SERVICE_UNIT_NAME);
    let timer_path = dir.join(TIMER_UNIT_NAME);
    let installed = service_path.is_file() && timer_path.is_file();

    let exec_start = fs::read_to_string(&service_path)
        .ok()
        .and_then(|s| extract_unit_key(&s, "ExecStart"));
    let schedule = fs::read_to_string(&timer_path)
        .ok()
        .and_then(|s| extract_unit_key(&s, "OnCalendar"));

    let (systemd_available, enabled) = match Command::new("systemctl")
        .args(["--user", "is-enabled", TIMER_UNIT_NAME])
        .output()
    {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            (true, out.status.success() && stdout == "enabled")
        }
        Err(_) => (false, false),
    };

    let active = if systemd_available {
        Command::new("systemctl")
            .args(["--user", "is-active", TIMER_UNIT_NAME])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    } else {
        false
    };

    let (next_trigger, last_trigger) = if systemd_available && (installed || active) {
        query_timer_timestamps()
    } else {
        (None, None)
    };

    ServiceStatus {
        service_path: service_path.to_string_lossy().into_owned(),
        timer_path: timer_path.to_string_lossy().into_owned(),
        installed,
        enabled,
        active,
        schedule,
        exec_start,
        next_trigger,
        last_trigger,
        systemd_available,
    }
}

fn extract_unit_key(content: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}=");
    content
        .lines()
        .map(str::trim)
        .find_map(|line| line.strip_prefix(&prefix))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn query_timer_timestamps() -> (Option<String>, Option<String>) {
    let Ok(out) = Command::new("systemctl")
        .args([
            "--user",
            "show",
            TIMER_UNIT_NAME,
            "--property=NextElapseUSecRealtime,LastTriggerUSec",
        ])
        .output()
    else {
        return (None, None);
    };
    if !out.status.success() {
        return (None, None);
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let clean = |val: Option<String>| {
        val.filter(|s| !s.is_empty() && s != "n/a" && s != "0")
    };
    let next = clean(extract_unit_key(&text, "NextElapseUSecRealtime"));
    let last = clean(extract_unit_key(&text, "LastTriggerUSec"));
    (next, last)
}

fn run_systemctl(args: &[&str]) -> Result<()> {
    let output = Command::new("systemctl")
        .args(args)
        .output()
        .with_context(|| format!("running systemctl {}", args.join(" ")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(anyhow!(
            "systemctl {} failed ({}){}",
            args.join(" "),
            output.status,
            if stderr.is_empty() {
                String::new()
            } else {
                format!(": {stderr}")
            }
        ));
    }
    Ok(())
}
