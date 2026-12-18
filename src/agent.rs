use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow};
use serde::Deserialize;

use crate::catalog::all_catalog_categories;
use crate::config::UserSettings;
use crate::feeds::verify_feed_url;
use crate::models::{
    AgentInfo, AiActionKind, Article, BriefCoverage, BriefScope, BriefSection, BriefStory,
    BriefWindow, CatalogEntry, CoverageComparison, DailyBriefEdition, FramingDifference,
    SourceAngle, SourceUniqueDetails,
};

struct KnownAgentSpec {
    id: &'static str,
    name: &'static str,
    binary: &'static str,
    description: &'static str,
}

const KNOWN_AGENTS: &[KnownAgentSpec] = &[
    KnownAgentSpec {
        id: "agy",
        name: "Antigravity (agy)",
        binary: "agy",
        description: "Google Antigravity CLI agent",
    },
    KnownAgentSpec {
        id: "claude",
        name: "Claude Code",
        binary: "claude",
        description: "Anthropic Claude CLI agent",
    },
    KnownAgentSpec {
        id: "codex",
        name: "OpenAI Codex",
        binary: "codex",
        description: "OpenAI Codex CLI agent",
    },
    KnownAgentSpec {
        id: "grok",
        name: "Grok",
        binary: "grok",
        description: "xAI Grok CLI agent",
    },
    KnownAgentSpec {
        id: "opencode",
        name: "OpenCode",
        binary: "opencode",
        description: "OpenCode multi-provider CLI agent",
    },
    KnownAgentSpec {
        id: "pi",
        name: "Pi",
        binary: "pi",
        description: "Pi coding & local-model agent",
    },
    KnownAgentSpec {
        id: "copilot",
        name: "GitHub Copilot",
        binary: "copilot",
        description: "GitHub Copilot CLI agent",
    },
    KnownAgentSpec {
        id: "crush",
        name: "Crush",
        binary: "crush",
        description: "Charm Crush AI agent",
    },
    KnownAgentSpec {
        id: "kimi",
        name: "Kimi",
        binary: "kimi",
        description: "Moonshot Kimi CLI agent",
    },
    KnownAgentSpec {
        id: "qwen",
        name: "Qwen Code",
        binary: "qwen",
        description: "Alibaba Qwen CLI agent",
    },
    KnownAgentSpec {
        id: "hermes",
        name: "Hermes",
        binary: "hermes",
        description: "Hermes CLI agent",
    },
    KnownAgentSpec {
        id: "ollama",
        name: "Ollama (Local)",
        binary: "ollama",
        description: "Local LLM via Ollama",
    },
];

pub fn detect_omarchy_default_agent() -> Option<String> {
    if let Ok(out) = Command::new("omarchy-default-agent").output()
        && out.status.success()
    {
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !s.is_empty() {
            return Some(s);
        }
    }
    let fallback = dirs::config_dir()?.join("omarchy/defaults/agent");
    std::fs::read_to_string(fallback)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Discovers every Omarchy-supported agent installed on this system.
pub fn discover_agents() -> Vec<AgentInfo> {
    let default_id = detect_omarchy_default_agent();
    let extra_dirs = extra_agent_bin_dirs();

    let mut result = Vec::new();
    for spec in KNOWN_AGENTS {
        let bin_path = find_executable(spec.binary, &extra_dirs);
        let available = bin_path.is_some();
        let is_default = default_id.as_deref() == Some(spec.id)
            || (default_id.as_deref() == Some("local") && spec.id == "pi");
        result.push(AgentInfo {
            id: spec.id.to_string(),
            name: spec.name.to_string(),
            binary: bin_path
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| spec.binary.to_string()),
            available,
            is_omarchy_default: is_default,
            description: spec.description.to_string(),
        });
    }

    // Sort: Omarchy default first, then available agents, then unavailable.
    result.sort_by(|a, b| {
        b.is_omarchy_default
            .cmp(&a.is_omarchy_default)
            .then(b.available.cmp(&a.available))
            .then(a.name.cmp(&b.name))
    });
    result
}

pub fn resolve_active_agent(settings: &UserSettings) -> Result<(String, String)> {
    if settings.preferred_agent == "custom" {
        let cmd = settings.custom_agent_command.trim();
        if cmd.is_empty() {
            return Err(anyhow!(
                "Custom agent selected, but no custom command is configured in Settings."
            ));
        }
        return Ok(("custom".into(), cmd.to_string()));
    }

    let agents = discover_agents();
    if settings.preferred_agent == "default" || settings.preferred_agent.is_empty() {
        if let Some(def) = agents.iter().find(|a| a.is_omarchy_default && a.available) {
            return Ok((def.id.clone(), def.binary.clone()));
        }
        if let Some(first) = agents.iter().find(|a| a.available) {
            return Ok((first.id.clone(), first.binary.clone()));
        }
        return Err(anyhow!(
            "No Omarchy AI agents found on PATH. Install or sign in to an agent via `omarchy agent`."
        ));
    }

    if let Some(chosen) = agents
        .iter()
        .find(|a| a.id == settings.preferred_agent && a.available)
    {
        return Ok((chosen.id.clone(), chosen.binary.clone()));
    }

    Err(anyhow!(
        "Selected agent '{}' is not available. Choose another installed agent in Settings.",
        settings.preferred_agent
    ))
}

fn extra_agent_bin_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local/state/omarchy/agent-accounts/bin"));
        dirs.push(home.join(".local/bin"));
    }
    dirs
}

fn find_executable(bin: &str, extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in extra_dirs {
        let candidate = dir.join(bin);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(bin);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.is_file()
        && path
            .metadata()
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
}

/// Invokes the chosen Omarchy agent non-interactively with `prompt` and returns its text output.
pub fn run_agent_prompt(settings: &UserSettings, prompt: &str) -> Result<(String, String)> {
    run_agent_prompt_with_schema(settings, prompt, None)
}

pub(crate) fn run_agent_prompt_with_schema(
    settings: &UserSettings,
    prompt: &str,
    json_schema: Option<&str>,
) -> Result<(String, String)> {
    let (agent_id, bin) = resolve_active_agent(settings)?;
    let output_text = invoke_agent_binary(&agent_id, &bin, prompt, json_schema, false)?;
    Ok((agent_id, output_text))
}

/// Research may search the web. Shell and file tools stay blocked.
pub fn run_research_prompt(settings: &UserSettings, prompt: &str) -> Result<(String, String)> {
    run_research_prompt_with_schema(settings, prompt, None)
}

/// Web research that must come back as JSON. Shell and file tools stay blocked.
pub fn run_research_prompt_with_schema(
    settings: &UserSettings,
    prompt: &str,
    json_schema: Option<&str>,
) -> Result<(String, String)> {
    let (agent_id, bin) = resolve_active_agent(settings)?;
    let output_text = invoke_agent_binary(&agent_id, &bin, prompt, json_schema, true)?;
    Ok((agent_id, output_text))
}

const GROK_BLOCKED_TOOLS: &str = "run_terminal_cmd,web_search,web_fetch,write,search_replace,CallMcpTool,GenerateImage,GenerateVideo,Shell,StrReplace,Delete,Execute,Agent";
const GROK_RESEARCH_BLOCKED_TOOLS: &str = "run_terminal_cmd,write,search_replace,CallMcpTool,GenerateImage,GenerateVideo,Shell,StrReplace,Delete,Execute,Agent";

/// Whether the given Omarchy CLI agent supports live web search during research passes.
pub fn agent_supports_web_search(agent_id: &str) -> bool {
    !matches!(agent_id, "pi" | "ollama")
}

#[cfg(unix)]
fn terminate_process_group(child: &mut std::process::Child) {
    unsafe extern "C" {
        fn kill(pid: std::ffi::c_int, sig: std::ffi::c_int) -> std::ffi::c_int;
    }
    const SIGKILL: std::ffi::c_int = 9;
    let pgid = child.id() as std::ffi::c_int;
    if pgid > 0 {
        unsafe {
            kill(-pgid, SIGKILL);
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(not(unix))]
fn terminate_process_group(child: &mut std::process::Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn run_command_with_timeout(
    mut cmd: Command,
    timeout: std::time::Duration,
    agent_id: &str,
    bin: &str,
) -> Result<std::process::Output> {
    use std::io::Read as _;
    use std::time::{Duration, Instant};

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        // Isolate each agent in its own process group so timeouts reap grandchildren cleanly.
        cmd.process_group(0);
    }

    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    let mut child = cmd
        .spawn()
        .with_context(|| format!("launching Omarchy agent '{agent_id}' ({bin})"))?;

    let mut stdout_pipe = child.stdout.take();
    let mut stderr_pipe = child.stderr.take();
    let stdout_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stdout_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });
    let stderr_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(ref mut pipe) = stderr_pipe {
            let _ = pipe.read_to_end(&mut buf);
        }
        buf
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    terminate_process_group(&mut child);
                    // Detach reader threads on timeout so a stubborn grandchild fd never blocks forever.
                    drop(stdout_handle);
                    drop(stderr_handle);
                    return Err(anyhow!(
                        "Agent '{agent_id}' timed out after {}s",
                        timeout.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(err) => {
                terminate_process_group(&mut child);
                drop(stdout_handle);
                drop(stderr_handle);
                return Err(anyhow!("waiting for Omarchy agent '{agent_id}': {err}"));
            }
        }
    };

    let stdout = stdout_handle.join().unwrap_or_default();
    let stderr = stderr_handle.join().unwrap_or_default();
    Ok(std::process::Output {
        status,
        stdout,
        stderr,
    })
}

fn write_agent_prompt_file(prompt: &str) -> Result<PathBuf> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let path = std::env::temp_dir().join(format!(
        "omafeeds-prompt-{}-{nanos}.txt",
        std::process::id()
    ));
    std::fs::write(&path, prompt)
        .with_context(|| format!("writing agent prompt to {}", path.display()))?;
    Ok(path)
}

fn invoke_agent_binary(
    agent_id: &str,
    bin: &str,
    prompt: &str,
    json_schema: Option<&str>,
    allow_web: bool,
) -> Result<String> {
    let prompt_file = if agent_id == "grok" {
        Some(write_agent_prompt_file(prompt)?)
    } else {
        None
    };
    let mut cmd = match agent_id {
        "agy" => {
            let mut c = Command::new(bin);
            if let Some(schema) = json_schema {
                c.args(["--output-format", "json", "--json-schema", schema]);
            } else {
                c.args(["--output-format", "text"]);
            }
            c.args([
                "--disable-slash-commands",
                "--print-timeout",
                "120s",
                &format!("--print={prompt}"),
            ]);
            c
        }
        "claude" => {
            let mut c = Command::new(bin);
            c.args(["-p", prompt]);
            c
        }
        "codex" => {
            let mut c = Command::new(bin);
            c.args(["exec", prompt]);
            c
        }
        "grok" => {
            let mut c = Command::new(bin);
            c.args(["--no-memory", "--no-subagents", "--no-plan", "--max-turns"]);
            // Web research searches, then writes. One turn would stop after the first search.
            c.arg(if allow_web { "12" } else { "1" });
            if let Some(schema) = json_schema {
                c.args(["--output-format", "json", "--json-schema", schema]);
            } else {
                c.args(["--output-format", "plain"]);
            }
            if let Some(path) = prompt_file.as_ref() {
                // --prompt-file is already a single-turn prompt. Combining it with
                // --single makes current Grok exit 2.
                c.arg("--prompt-file");
                c.arg(path);
            } else {
                c.arg("--single");
            }
            if !allow_web {
                c.arg("--disable-web-search");
            }
            c.arg("--disallowed-tools");
            c.arg(if allow_web {
                GROK_RESEARCH_BLOCKED_TOOLS
            } else {
                GROK_BLOCKED_TOOLS
            });
            c
        }
        "pi" => {
            let mut c = Command::new(bin);
            c.args(["--print", "--no-tools", prompt]);
            c
        }
        "opencode" => {
            let mut c = Command::new(bin);
            c.args(["run", prompt]);
            c
        }
        "copilot" => {
            let mut c = Command::new(bin);
            c.args(["-p", prompt]);
            c
        }
        "crush" => {
            let mut c = Command::new(bin);
            c.args(["run", prompt]);
            c
        }
        "kimi" => {
            let mut c = Command::new(bin);
            c.args(["--prompt", prompt]);
            c
        }
        "qwen" => {
            let mut c = Command::new(bin);
            c.args(["-p", prompt]);
            c
        }
        "hermes" => {
            let mut c = Command::new(bin);
            c.args(["chat", &format!("--query={prompt}")]);
            c
        }
        "ollama" => {
            let model = first_ollama_model(bin).unwrap_or_else(|| "llama3.2".into());
            let mut c = Command::new(bin);
            c.args(["run", &model, prompt]);
            c
        }
        "custom" => {
            let parts: Vec<&str> = bin.split_whitespace().collect();
            let Some((prog, rest)) = parts.split_first() else {
                return Err(anyhow!("Custom agent command is empty"));
            };
            let mut c = Command::new(prog);
            let mut replaced = false;
            for arg in rest {
                if arg.contains("{prompt}") {
                    c.arg(arg.replace("{prompt}", prompt));
                    replaced = true;
                } else {
                    c.arg(arg);
                }
            }
            if !replaced {
                c.arg(prompt);
            }
            c
        }
        _ => {
            let mut c = Command::new(bin);
            c.args(["-p", prompt]);
            c
        }
    };

    // Run in a temporary directory so coding agents never scan or modify the user's repo.
    cmd.current_dir(std::env::temp_dir());
    cmd.stdin(std::process::Stdio::null());
    let timeout = std::time::Duration::from_secs(if allow_web { 210 } else { 120 });
    let output = run_command_with_timeout(cmd, timeout, agent_id, bin);
    if let Some(path) = prompt_file.as_ref() {
        let _ = std::fs::remove_file(path);
    }
    let output = output?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if !output.status.success() {
        let detail = if !stderr.is_empty() {
            agent_error_summary(&stderr)
        } else {
            agent_error_summary(&stdout)
        };
        return Err(anyhow!(
            "Agent '{agent_id}' exited with {}: {detail}",
            output.status
        ));
    }

    if stdout.is_empty() {
        return Err(anyhow!(
            "Agent '{agent_id}' returned empty output{}",
            if stderr.is_empty() {
                String::new()
            } else {
                format!(": {}", agent_error_summary(&stderr))
            }
        ));
    }

    Ok(stdout)
}

/// First useful line of an agent failure. Clap's multi-line usage dump is not an error the UI can show.
fn agent_error_summary(stderr: &str) -> String {
    let mut kept = String::new();
    for line in stderr.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("Usage:") || line.starts_with("For more information") {
            break;
        }
        if !kept.is_empty() {
            kept.push(' ');
        }
        kept.push_str(line);
        if kept.chars().count() >= 240 {
            break;
        }
    }
    if kept.is_empty() {
        return "no output".into();
    }
    if kept.chars().count() > 240 {
        let mut out: String = kept.chars().take(239).collect();
        out.push('…');
        return out;
    }
    kept
}

fn first_ollama_model(bin: &str) -> Option<String> {
    let out = Command::new(bin).arg("list").output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .skip(1)
        .filter_map(|line| line.split_whitespace().next())
        .next()
        .map(str::to_string)
}

// --- High-level RSS AI workflows ---

pub fn run_article_ai_action(
    settings: &UserSettings,
    article: &Article,
    action: &AiActionKind,
) -> Result<(String, String)> {
    let effective_text = article.effective_content_text();
    let body = if effective_text.chars().count() > 12_000 {
        effective_text.chars().take(12_000).collect::<String>()
    } else if !effective_text.is_empty() {
        effective_text.to_string()
    } else {
        article.summary.clone()
    };

    let instruction = match action {
        AiActionKind::Summarize => {
            "Write a crisp, high-signal executive summary of this article in 3 to 4 sentences. Focus on concrete facts, outcomes, and why it matters. Plain text only, no preamble."
                .to_string()
        }
        AiActionKind::KeyTakeaways => {
            "Extract 4 to 6 sharp bullet-point key takeaways from this article (prefix each bullet with '- '). End with one line starting with 'Why it matters: '. Plain text only, no preamble."
                .to_string()
        }
        AiActionKind::ExplainAndCritique => {
            "Give a concise critical analysis of this article: (1) Core thesis, (2) Key assumptions or gaps, (3) Broader context or implications. Keep it tight and scannable in plain text."
                .to_string()
        }
        AiActionKind::Ask(question) => {
            format!(
                "Answer the reader's question directly and concisely based on this article (and note if the article doesn't cover it). Question: {question}"
            )
        }
    };

    let prompt = format!(
        "{instruction}\n\nArticle Title: {}\nSource: {}\nURL: {}\n\nContent:\n{}",
        article.title, article.feed_title, article.url, body
    );

    run_agent_prompt(settings, &prompt)
}

const DAILY_BRIEF_JSON_SCHEMA: &str = r#"{"type":"object","properties":{"edition_summary":{"type":"string"},"lead_story":{"type":"object","properties":{"article_id":{"type":"integer"},"headline":{"type":"string"},"summary":{"type":"string"},"why_it_matters":{"type":"string"},"duplicate_article_ids":{"type":"array","items":{"type":"integer"}}},"required":["article_id","headline","summary","why_it_matters","duplicate_article_ids"],"additionalProperties":false},"top_stories":{"type":"array","items":{"type":"object","properties":{"article_id":{"type":"integer"},"headline":{"type":"string"},"summary":{"type":"string"},"why_it_matters":{"type":"string"},"duplicate_article_ids":{"type":"array","items":{"type":"integer"}}},"required":["article_id","headline","summary","why_it_matters","duplicate_article_ids"],"additionalProperties":false}},"sections":{"type":"array","items":{"type":"object","properties":{"title":{"type":"string"},"stories":{"type":"array","items":{"type":"object","properties":{"article_id":{"type":"integer"},"headline":{"type":"string"},"summary":{"type":"string"},"why_it_matters":{"type":"string"},"duplicate_article_ids":{"type":"array","items":{"type":"integer"}}},"required":["article_id","headline","summary","why_it_matters","duplicate_article_ids"],"additionalProperties":false}}},"required":["title","stories"],"additionalProperties":false}},"deep_reads":{"type":"array","items":{"type":"object","properties":{"article_id":{"type":"integer"},"headline":{"type":"string"},"summary":{"type":"string"},"why_it_matters":{"type":"string"},"duplicate_article_ids":{"type":"array","items":{"type":"integer"}}},"required":["article_id","headline","summary","why_it_matters","duplicate_article_ids"],"additionalProperties":false}}},"required":["edition_summary","lead_story","top_stories","sections","deep_reads"],"additionalProperties":false}"#;

#[derive(Debug, Deserialize)]
struct RawDailyBrief {
    #[serde(default)]
    edition_summary: String,
    lead_story: Option<RawBriefStory>,
    #[serde(default)]
    top_stories: Vec<RawBriefStory>,
    #[serde(default)]
    sections: Vec<RawBriefSection>,
    #[serde(default)]
    deep_reads: Vec<RawBriefStory>,
}

#[derive(Debug, Deserialize)]
struct RawBriefSection {
    title: String,
    #[serde(default)]
    stories: Vec<RawBriefStory>,
}

#[derive(Debug, Deserialize)]
struct RawBriefStory {
    article_id: i64,
    #[serde(default)]
    headline: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    why_it_matters: String,
    #[serde(default)]
    duplicate_article_ids: Vec<i64>,
}

/// Selects up to `limit` articles while preventing any single high-volume feed
/// from monopolizing the Daily Brief prompt budget.
pub fn select_diverse_brief_sample(articles: &[Article], limit: usize) -> Vec<Article> {
    if articles.len() <= limit {
        return articles.to_vec();
    }
    let per_feed_cap = (limit / 10).clamp(3, 6);
    let mut feed_counts: HashMap<i64, usize> = HashMap::new();
    let mut picked = Vec::with_capacity(limit);
    let mut overflow = Vec::new();
    for a in articles {
        let count = feed_counts.entry(a.feed_id).or_insert(0);
        if *count < per_feed_cap {
            *count += 1;
            picked.push(a.clone());
            if picked.len() >= limit {
                return picked;
            }
        } else {
            overflow.push(a);
        }
    }
    for a in overflow {
        if picked.len() >= limit {
            break;
        }
        picked.push(a.clone());
    }
    picked
}

/// Builds the editor prompt for a Daily Brief scoped to `scope` and `window`.
pub fn build_daily_brief_prompt(
    articles: &[Article],
    scope: &BriefScope,
    window: BriefWindow,
) -> String {
    let sample = select_diverse_brief_sample(articles, window.sample_limit());
    let mut items_text = String::new();
    for a in &sample {
        items_text.push_str(&format!(
            "[id={}] [{} | {} | {}] {} — {}\n",
            a.id,
            a.feed_title,
            a.feed_category,
            a.relative_time(),
            a.title,
            a.excerpt(260)
        ));
    }

    let window_role = match window {
        BriefWindow::Today => {
            "building today's Daily Brief covering the past 24 hours (Today)"
        }
        BriefWindow::CatchUp48h => {
            "building a 48-Hour Catch-Up Brief covering the past 48 hours so a returning reader can get up to speed quickly"
        }
        BriefWindow::ThisWeek => {
            "building a Weekly Digest synthesizing the biggest stories, trends, and standout reads from the past 7 days (This Week)"
        }
    };

    let (scope_role, section_hint) = match scope {
        BriefScope::AllFeeds => (
            "from across all of the user's RSS feeds".to_string(),
            "2 to 4 thematic news desks (e.g. \"Technology & AI\", \"Open Source & Systems\", \"World & Policy\") with 2 to 4 deduplicated stories each.".to_string(),
        ),
        BriefScope::Category(cat) => (
            format!(
                "scoped exclusively to the \"{cat}\" category folder. Focus the edition summary, lead story, and sub-topic sections specifically on themes within \"{cat}\""
            ),
            format!(
                "2 to 4 focused sub-topic desks within \"{cat}\" with 2 to 4 deduplicated stories each."
            ),
        ),
    };

    format!(
        "You are the front-page editor of a modern digital newspaper {window_role} {scope_role}.\n\
Do NOT run shell commands, curl, or other tools.\n\
CRITICAL — DEDUPLICATION & CLUSTERING:\n\
- Many RSS feeds cover the exact same underlying news story, announcement, or event.\n\
- Group overlapping/duplicate articles into ONE story card: pick the strongest, most informative article as `article_id`, and list all other overlapping article IDs in `duplicate_article_ids`.\n\
- Never repeat the same `article_id` or the same underlying story across `lead_story`, `top_stories`, `sections`, and `deep_reads`.\n\
- Every `article_id` and every ID in `duplicate_article_ids` MUST come verbatim from the `[id=...]` list below.\n\n\
Return ONLY a valid JSON object matching this shape:\n\
- `edition_summary`: 1-2 crisp sentences summarizing this {} edition.\n\
- `lead_story`: The single biggest story of this time window.\n\
- `top_stories`: 3 to 4 major front-page stories (excluding `lead_story`).\n\
- `sections`: {section_hint}\n\
- `deep_reads`: 2 to 3 standout essays, analyses, or long-form picks.\n\
Each story object has: `article_id`, `headline` (crisp newspaper headline), `summary` (1-2 sharp sentences), `why_it_matters` (1 short sentence), and `duplicate_article_ids` (array of merged duplicate IDs, or `[]`).\n\n\
Articles:\n{items_text}",
        window.prompt_label()
    )
}

pub fn run_daily_digest(
    settings: &UserSettings,
    articles: &[Article],
) -> Result<(String, String)> {
    run_scoped_daily_digest(settings, articles, &BriefScope::AllFeeds, BriefWindow::Today)
}

pub fn run_scoped_daily_digest(
    settings: &UserSettings,
    articles: &[Article],
    scope: &BriefScope,
    window: BriefWindow,
) -> Result<(String, String)> {
    if articles.is_empty() {
        return Err(anyhow!("No articles available to build a digest."));
    }

    let sample = select_diverse_brief_sample(articles, window.sample_limit());
    let prompt = build_daily_brief_prompt(&sample, scope, window);

    let (agent_id, raw) =
        run_agent_prompt_with_schema(settings, &prompt, Some(DAILY_BRIEF_JSON_SCHEMA))?;

    match parse_daily_brief_json_with_meta(&raw, &sample, scope.clone(), window) {
        Ok(edition) => {
            let serialized = serde_json::to_string_pretty(&edition)
                .context("serializing structured daily brief")?;
            Ok((agent_id, serialized))
        }
        Err(err) => Err(err),
    }
}

/// Parses and hydrates a structured `DailyBriefEdition` from an agent response (including Grok's
/// `--output-format json` envelope, direct JSON, or markdown-fenced JSON), deduplicating all
/// article IDs against the real `articles` slice.
pub fn parse_daily_brief_json(raw: &str, articles: &[Article]) -> Result<DailyBriefEdition> {
    parse_daily_brief_json_with_meta(raw, articles, BriefScope::AllFeeds, BriefWindow::Today)
}

/// Parses and hydrates a structured `DailyBriefEdition` with explicit `scope` and `window`
/// metadata.
pub fn parse_daily_brief_json_with_meta(
    raw: &str,
    articles: &[Article],
    scope: BriefScope,
    window: BriefWindow,
) -> Result<DailyBriefEdition> {
    let parsed = extract_raw_daily_brief(raw)?;
    let by_id: HashMap<i64, &Article> = articles.iter().map(|a| (a.id, a)).collect();

    let mut used_ids: HashSet<i64> = HashSet::new();
    let mut duplicates_filtered = 0usize;

    let mut hydrate = |story: RawBriefStory| -> Option<BriefStory> {
        let primary = by_id.get(&story.article_id).copied()?;
        if !used_ids.insert(primary.id) {
            return None;
        }

        let mut also_covered_by = Vec::new();
        let mut seen_sources: HashSet<String> = HashSet::new();
        seen_sources.insert(primary.feed_title.to_lowercase());

        for dup_id in story.duplicate_article_ids {
            if dup_id == primary.id {
                continue;
            }
            if let Some(dup) = by_id.get(&dup_id).copied()
                && used_ids.insert(dup.id)
            {
                duplicates_filtered += 1;
                if seen_sources.insert(dup.feed_title.to_lowercase()) {
                    also_covered_by.push(BriefCoverage {
                        article_id: dup.id,
                        source_name: dup.feed_title.clone(),
                        title: dup.title.clone(),
                        url: dup.url.clone(),
                    });
                }
            }
        }

        let headline = if story.headline.trim().is_empty() {
            primary.title.clone()
        } else {
            story.headline.trim().to_string()
        };
        let summary = if story.summary.trim().is_empty() {
            primary.excerpt(200)
        } else {
            story.summary.trim().to_string()
        };

        Some(BriefStory {
            article_id: primary.id,
            headline,
            summary,
            why_it_matters: story.why_it_matters.trim().to_string(),
            source_name: primary.feed_title.clone(),
            category: primary.feed_category.clone(),
            url: primary.url.clone(),
            image_url: primary.image_url.clone(),
            published_label: primary.relative_time(),
            also_covered_by,
        })
    };

    let mut lead_story = parsed.lead_story.and_then(&mut hydrate);
    let mut top_stories: Vec<BriefStory> = parsed
        .top_stories
        .into_iter()
        .filter_map(&mut hydrate)
        .collect();
    if lead_story.is_none() && !top_stories.is_empty() {
        lead_story = Some(top_stories.remove(0));
    }

    let mut sections = Vec::new();
    for sec in parsed.sections {
        let title = sec.title.trim().to_string();
        let stories: Vec<BriefStory> = sec.stories.into_iter().filter_map(&mut hydrate).collect();
        if !title.is_empty() && !stories.is_empty() {
            sections.push(BriefSection { title, stories });
        }
    }

    let deep_reads: Vec<BriefStory> = parsed
        .deep_reads
        .into_iter()
        .filter_map(&mut hydrate)
        .collect();

    if lead_story.is_none()
        && top_stories.is_empty()
        && sections.is_empty()
        && deep_reads.is_empty()
    {
        return Err(anyhow!(
            "Daily brief response did not reference any valid articles from your feeds"
        ));
    }

    Ok(DailyBriefEdition {
        masthead: scope.masthead(window),
        edition_summary: parsed.edition_summary.trim().to_string(),
        lead_story,
        top_stories,
        sections,
        deep_reads,
        duplicates_filtered,
        total_articles_considered: articles.len(),
        scope,
        window,
    })
}

fn extract_raw_daily_brief(raw: &str) -> Result<RawDailyBrief> {
    let trimmed = raw.trim();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(brief) = extract_brief_from_value(&value)?
    {
        return Ok(brief);
    }

    if let Some(obj_slice) = extract_json_object(trimmed)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(obj_slice)
        && let Some(brief) = extract_brief_from_value(&value)?
    {
        return Ok(brief);
    }

    Err(anyhow!(
        "Agent response did not contain a valid structured Daily Brief JSON object"
    ))
}

fn extract_brief_from_value(value: &serde_json::Value) -> Result<Option<RawDailyBrief>> {
    match value {
        serde_json::Value::Object(map) => {
            if map.get("is_error").and_then(|v| v.as_bool()) == Some(true) {
                let msg = map
                    .get("result")
                    .or_else(|| map.get("text"))
                    .or_else(|| map.get("error"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown agent error");
                return Err(anyhow!("Agent returned an error: {msg}"));
            }
            if map.contains_key("lead_story")
                || map.contains_key("top_stories")
                || map.contains_key("sections")
            {
                let brief: RawDailyBrief =
                    serde_json::from_value(value.clone()).context("parsing daily brief JSON")?;
                return Ok(Some(brief));
            }
            for key in ["structured_output", "structuredOutput"] {
                if let Some(inner) = map.get(key)
                    && !inner.is_null()
                    && let Some(brief) = extract_brief_from_value(inner)?
                {
                    return Ok(Some(brief));
                }
            }
            for key in ["result", "text"] {
                if let Some(text) = map.get(key).and_then(|v| v.as_str())
                    && !text.trim().is_empty()
                    && let Ok(brief) = extract_raw_daily_brief(text)
                {
                    return Ok(Some(brief));
                }
            }
            Ok(None)
        }
        serde_json::Value::String(text) => {
            if text.trim().is_empty() {
                return Ok(None);
            }
            match extract_raw_daily_brief(text) {
                Ok(brief) => Ok(Some(brief)),
                Err(_) => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

const COVERAGE_COMPARISON_JSON_SCHEMA: &str = r#"{"type":"object","properties":{"story_headline":{"type":"string"},"consensus":{"type":"array","items":{"type":"string"}},"unique_details":{"type":"array","items":{"type":"object","properties":{"source_name":{"type":"string"},"details":{"type":"array","items":{"type":"string"}}},"required":["source_name","details"],"additionalProperties":false}},"framing_differences":{"type":"array","items":{"type":"object","properties":{"aspect":{"type":"string"},"comparison":{"type":"string"},"source_angles":{"type":"array","items":{"type":"object","properties":{"source_name":{"type":"string"},"angle":{"type":"string"}},"required":["source_name","angle"],"additionalProperties":false}}},"required":["aspect","comparison","source_angles"],"additionalProperties":false}}},"required":["story_headline","consensus","unique_details","framing_differences"],"additionalProperties":false}"#;

#[derive(Debug, Deserialize)]
struct RawCoverageComparison {
    #[serde(default)]
    story_headline: String,
    #[serde(default)]
    consensus: Vec<String>,
    #[serde(default)]
    unique_details: Vec<RawSourceUniqueDetails>,
    #[serde(default)]
    framing_differences: Vec<RawFramingDifference>,
}

#[derive(Debug, Deserialize)]
struct RawSourceUniqueDetails {
    #[serde(default)]
    source_name: String,
    #[serde(default)]
    details: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct RawFramingDifference {
    #[serde(default)]
    aspect: String,
    #[serde(default)]
    comparison: String,
    #[serde(default)]
    source_angles: Vec<RawSourceAngle>,
}

#[derive(Debug, Deserialize)]
struct RawSourceAngle {
    #[serde(default)]
    source_name: String,
    #[serde(default)]
    angle: String,
}

/// Runs a structured Ground News-style coverage comparison across a clustered story's
/// primary and merged duplicate articles using the active Omarchy agent.
pub fn run_coverage_comparison(
    settings: &UserSettings,
    story_headline: &str,
    articles: &[Article],
) -> Result<(String, CoverageComparison)> {
    if articles.len() < 2 {
        return Err(anyhow!(
            "At least 2 stored articles are required to compare coverage."
        ));
    }

    let sample: &[Article] = &articles[..articles.len().min(8)];
    let mut sources_text = String::new();
    for (idx, a) in sample.iter().enumerate() {
        let effective = a.effective_content_text();
        let raw_body = if !effective.trim().is_empty() {
            effective.trim()
        } else {
            a.summary.trim()
        };
        let body: String = if raw_body.chars().count() > 2500 {
            raw_body.chars().take(2500).collect()
        } else {
            raw_body.to_string()
        };
        sources_text.push_str(&format!(
            "=== Source {}: {} (id={}) ===\nHeadline: {}\nPublished: {}\nURL: {}\nContent:\n{}\n\n",
            idx + 1,
            a.feed_title,
            a.id,
            a.title,
            a.published_at.format("%Y-%m-%d %H:%M UTC"),
            a.url,
            body
        ));
    }

    let prompt = format!(
        "You are an impartial media analyst comparing how multiple publications covered the same news story (similar to Ground News).\n\
Do NOT run shell commands, curl, or other tools.\n\
Story: \"{story_headline}\"\n\n\
Analyze the {count} source articles below and return ONLY a valid JSON object matching this shape:\n\
- `story_headline`: Crisp neutral headline summarizing the underlying event.\n\
- `consensus`: 3 to 5 concise bullet points of concrete facts, figures, or outcomes that all or most sources agree on.\n\
- `unique_details`: Array with one object per source (`source_name` matching the exact source name below, and `details`: 1 to 3 specific facts, quotes, data points, or context reported ONLY by that source).\n\
- `framing_differences`: 2 to 4 objects highlighting meaningful differences in headline emphasis, tone, framing, audience focus, implied causality, or what outlets chose to highlight vs. omit. Each object has `aspect` (short 2-5 word label), `comparison` (1-2 neutral sentences summarizing the contrast), and `source_angles` (array of `{{\"source_name\", \"angle\"}}` showing how each relevant source framed it).\n\
Stay strictly grounded in the provided article text; do not invent facts or quotes.\n\n\
Articles:\n{sources_text}",
        count = sample.len(),
    );

    let (agent_id, raw) =
        run_agent_prompt_with_schema(settings, &prompt, Some(COVERAGE_COMPARISON_JSON_SCHEMA))?;
    let comparison = parse_coverage_comparison_json(&raw, story_headline, sample, &agent_id)?;
    Ok((agent_id, comparison))
}

/// Parses and hydrates a structured `CoverageComparison` from an agent response (including Grok's
/// `--output-format json --json-schema` envelope, direct JSON, or markdown-fenced JSON).
pub fn parse_coverage_comparison_json(
    raw: &str,
    story_headline: &str,
    articles: &[Article],
    agent_name: &str,
) -> Result<CoverageComparison> {
    let parsed = extract_raw_coverage_comparison(raw)?;

    let source_id_by_name: HashMap<String, i64> = articles
        .iter()
        .map(|a| (a.feed_title.trim().to_lowercase(), a.id))
        .collect();

    let consensus: Vec<String> = parsed
        .consensus
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let unique_details: Vec<SourceUniqueDetails> = parsed
        .unique_details
        .into_iter()
        .filter_map(|item| {
            let source_name = item.source_name.trim().to_string();
            let details: Vec<String> = item
                .details
                .into_iter()
                .map(|d| d.trim().to_string())
                .filter(|d| !d.is_empty())
                .collect();
            if source_name.is_empty() || details.is_empty() {
                return None;
            }
            let article_id = source_id_by_name.get(&source_name.to_lowercase()).copied();
            Some(SourceUniqueDetails {
                source_name,
                article_id,
                details,
            })
        })
        .collect();

    let framing_differences: Vec<FramingDifference> = parsed
        .framing_differences
        .into_iter()
        .filter_map(|diff| {
            let aspect = diff.aspect.trim().to_string();
            let comparison = diff.comparison.trim().to_string();
            let source_angles: Vec<SourceAngle> = diff
                .source_angles
                .into_iter()
                .filter_map(|sa| {
                    let source_name = sa.source_name.trim().to_string();
                    let angle = sa.angle.trim().to_string();
                    if source_name.is_empty() || angle.is_empty() {
                        return None;
                    }
                    Some(SourceAngle { source_name, angle })
                })
                .collect();
            if aspect.is_empty() && comparison.is_empty() {
                return None;
            }
            Some(FramingDifference {
                aspect: if aspect.is_empty() {
                    "Angle".into()
                } else {
                    aspect
                },
                comparison,
                source_angles,
            })
        })
        .collect();

    if consensus.is_empty() && unique_details.is_empty() && framing_differences.is_empty() {
        return Err(anyhow!(
            "Coverage comparison response did not contain any analysis items"
        ));
    }

    let headline = if parsed.story_headline.trim().is_empty() {
        story_headline.trim().to_string()
    } else {
        parsed.story_headline.trim().to_string()
    };

    let sources: Vec<BriefCoverage> = articles
        .iter()
        .map(|a| BriefCoverage {
            article_id: a.id,
            source_name: a.feed_title.clone(),
            title: a.title.clone(),
            url: a.url.clone(),
        })
        .collect();

    Ok(CoverageComparison {
        story_headline: headline,
        consensus,
        unique_details,
        framing_differences,
        sources,
        agent_name: agent_name.to_string(),
        generated_at: chrono::Utc::now(),
    })
}

fn extract_raw_coverage_comparison(raw: &str) -> Result<RawCoverageComparison> {
    let trimmed = raw.trim();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(cmp) = extract_coverage_from_value(&value)?
    {
        return Ok(cmp);
    }

    if let Some(obj_slice) = extract_json_object(trimmed)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(obj_slice)
        && let Some(cmp) = extract_coverage_from_value(&value)?
    {
        return Ok(cmp);
    }

    Err(anyhow!(
        "Agent response did not contain a valid structured Coverage Comparison JSON object"
    ))
}

fn extract_coverage_from_value(
    value: &serde_json::Value,
) -> Result<Option<RawCoverageComparison>> {
    match value {
        serde_json::Value::Object(map) => {
            if map.get("is_error").and_then(|v| v.as_bool()) == Some(true) {
                let msg = map
                    .get("result")
                    .or_else(|| map.get("text"))
                    .or_else(|| map.get("error"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown agent error");
                return Err(anyhow!("Agent returned an error: {msg}"));
            }
            if map.contains_key("consensus")
                || map.contains_key("unique_details")
                || map.contains_key("framing_differences")
            {
                let cmp: RawCoverageComparison = serde_json::from_value(value.clone())
                    .context("parsing coverage comparison JSON")?;
                return Ok(Some(cmp));
            }
            for key in ["structured_output", "structuredOutput"] {
                if let Some(inner) = map.get(key)
                    && !inner.is_null()
                    && let Some(cmp) = extract_coverage_from_value(inner)?
                {
                    return Ok(Some(cmp));
                }
            }
            for key in ["result", "text"] {
                if let Some(text) = map.get(key).and_then(|v| v.as_str())
                    && !text.trim().is_empty()
                    && let Ok(cmp) = extract_raw_coverage_comparison(text)
                {
                    return Ok(Some(cmp));
                }
            }
            Ok(None)
        }
        serde_json::Value::String(text) => {
            if text.trim().is_empty() {
                return Ok(None);
            }
            match extract_raw_coverage_comparison(text) {
                Ok(cmp) => Ok(Some(cmp)),
                Err(_) => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

#[derive(Debug, Deserialize)]
struct RawSuggestedFeed {
    title: String,
    url: String,
    #[serde(default)]
    site_url: String,
    #[serde(default)]
    category: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
}

const SUGGESTED_FEEDS_JSON_SCHEMA: &str = r#"{"type":"object","properties":{"feeds":{"type":"array","items":{"type":"object","properties":{"title":{"type":"string"},"url":{"type":"string"},"site_url":{"type":"string"},"category":{"type":"string"},"description":{"type":"string"},"tags":{"type":"array","items":{"type":"string"}}},"required":["title","url","site_url","category","description","tags"],"additionalProperties":false}}},"required":["feeds"],"additionalProperties":false}"#;

/// Uses the active Omarchy agent to search for high-quality RSS/Atom feeds matching `query`.
pub fn search_feeds_with_agent(
    settings: &UserSettings,
    query: &str,
    limit: usize,
) -> Result<(String, Vec<CatalogEntry>)> {
    let categories = all_catalog_categories().join(", ");
    let prompt = format!(
        "Find {limit} real, active, well-known RSS or Atom feed URLs for the topic: \"{query}\".\n\
Do NOT run shell commands, curl, or other tools to verify URLs; the app verifies feed URLs itself.\n\
Prefer one of these catalog categories when it fits: {categories}.\n\
Return ONLY valid JSON with no extra text before or after, as a JSON array (or object with a \"feeds\" array) where each element has:\n\
{{\"title\": \"Feed Name\", \"url\": \"https://.../rss.xml\", \"site_url\": \"https://...\", \"category\": \"Best matching category\", \"description\": \"One concise sentence\", \"tags\": [\"tag1\", \"tag2\"]}}\n\
Only include genuine, working RSS/Atom/JSON feed URLs you are confident exist."
    );

    let (agent_id, raw) =
        run_agent_prompt_with_schema(settings, &prompt, Some(SUGGESTED_FEEDS_JSON_SCHEMA))?;
    let parsed = parse_suggested_feeds_json(&raw, "Discovered", &agent_id)?;
    let verified = maybe_verify_feeds(parsed, settings.auto_verify_agent_feeds);
    Ok((agent_id, verified))
}

/// Uses the active Omarchy agent to populate a catalog category with curated RSS/Atom feeds.
pub fn populate_category_with_agent(
    settings: &UserSettings,
    category: &str,
    existing_urls: &HashSet<String>,
    count: usize,
) -> Result<(String, Vec<CatalogEntry>)> {
    let existing_list: Vec<&str> = existing_urls.iter().take(25).map(String::as_str).collect();
    let exclude_note = if existing_list.is_empty() {
        String::new()
    } else {
        format!(
            "\nDo NOT repeat any of these URLs already in the catalog: {}",
            existing_list.join(", ")
        )
    };

    let prompt = format!(
        "Curate {count} outstanding, real, active RSS or Atom feeds for the category \"{category}\".{exclude_note}\n\
Do NOT run shell commands, curl, or other tools to verify URLs; the app verifies feed URLs itself.\n\
Return ONLY valid JSON (no markdown fences, no commentary) as a JSON array (or object with a \"feeds\" array) where each object has:\n\
{{\"title\": \"Publication Name\", \"url\": \"https://.../feed\", \"site_url\": \"https://...\", \"category\": \"{category}\", \"description\": \"Concise 1-sentence description\", \"tags\": [\"tag1\", \"tag2\"]}}\n\
Only include genuine, reliable RSS/Atom feeds."
    );

    let (agent_id, raw) =
        run_agent_prompt_with_schema(settings, &prompt, Some(SUGGESTED_FEEDS_JSON_SCHEMA))?;
    let mut parsed = parse_suggested_feeds_json(&raw, category, &agent_id)?;
    parsed.retain(|e| {
        !existing_urls.contains(&e.url.trim_end_matches('/').to_lowercase())
    });
    let verified = maybe_verify_feeds(parsed, settings.auto_verify_agent_feeds);
    Ok((agent_id, verified))
}

/// Verifies catalog entries concurrently via HTTP RSS/Atom parsing, returning
/// `(live_verified_entries, dead_urls)`.
pub fn verify_catalog_entries_parallel(
    entries: Vec<CatalogEntry>,
) -> (Vec<CatalogEntry>, Vec<String>) {
    let checked: Vec<(CatalogEntry, Option<crate::feeds::FetchedFeed>)> =
        std::thread::scope(|s| {
            let handles: Vec<_> = entries
                .into_iter()
                .map(|entry| {
                    s.spawn(move || {
                        if entry.verified {
                            return (entry, None);
                        }
                        let fetched = verify_feed_url(&entry.url);
                        (entry, fetched)
                    })
                })
                .collect();
            handles.into_iter().filter_map(|h| h.join().ok()).collect()
        });

    let mut live = Vec::new();
    let mut dead_urls = Vec::new();
    for (mut entry, fetched_opt) in checked {
        if entry.verified {
            live.push(entry);
        } else if let Some(fetched) = fetched_opt {
            entry.url = fetched.url;
            if entry.site_url.is_empty() {
                entry.site_url = fetched.site_url;
            }
            if entry.title.is_empty() {
                entry.title = fetched.title;
            }
            entry.verified = true;
            live.push(entry);
        } else {
            dead_urls.push(entry.url);
        }
    }
    (live, dead_urls)
}

fn maybe_verify_feeds(entries: Vec<CatalogEntry>, verify: bool) -> Vec<CatalogEntry> {
    if !verify || entries.is_empty() {
        return entries;
    }
    let fallback = entries.clone();
    let (live, _dead) = verify_catalog_entries_parallel(entries);
    if !live.is_empty() {
        live
    } else {
        // Offline / firewalled fallback: keep suggestions marked unverified.
        fallback
            .into_iter()
            .map(|mut e| {
                e.verified = false;
                e
            })
            .collect()
    }
}

/// Extracts and parses suggested feeds from a raw JSON array, a `{ "feeds": [...] }` object,
/// a Grok `--output-format json` / `--json-schema` envelope, or prose/markdown-fenced JSON.
pub fn parse_suggested_feeds_json(
    raw: &str,
    default_category: &str,
    agent_id: &str,
) -> Result<Vec<CatalogEntry>> {
    let items = extract_suggested_feeds_items(raw)?;

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let url = item.url.trim().to_string();
        if (!url.starts_with("http://") && !url.starts_with("https://"))
            || !seen.insert(url.to_lowercase())
        {
            continue;
        }
        let title = item.title.trim().to_string();
        if title.is_empty() {
            continue;
        }
        let category = if item.category.trim().is_empty() {
            default_category.to_string()
        } else {
            item.category.trim().to_string()
        };
        let tags: Vec<String> = item
            .tags
            .into_iter()
            .map(|t| t.trim().to_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        let source_kind = crate::models::CatalogSourceKind::infer_from_url(&url, &tags);
        out.push(CatalogEntry {
            id: 0,
            title,
            url,
            site_url: item.site_url.trim().to_string(),
            category,
            description: item.description.trim().to_string(),
            tags,
            source: format!("agent:{agent_id}"),
            verified: false,
            source_kind,
            featured: false,
            popularity: 62,
        });
    }
    Ok(out)
}

fn extract_suggested_feeds_items(raw: &str) -> Result<Vec<RawSuggestedFeed>> {
    let trimmed = raw.trim();
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(items) = extract_feeds_from_value(&value)?
    {
        return Ok(items);
    }

    if let Some(obj_slice) = extract_json_object(trimmed)
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(obj_slice)
        && let Some(items) = extract_feeds_from_value(&value)?
    {
        return Ok(items);
    }

    let json_slice = extract_json_array(trimmed)
        .ok_or_else(|| anyhow!("Agent response did not contain a valid JSON array of feeds"))?;
    serde_json::from_str(json_slice).context("parsing suggested feeds JSON")
}

fn extract_feeds_from_value(value: &serde_json::Value) -> Result<Option<Vec<RawSuggestedFeed>>> {
    match value {
        serde_json::Value::Array(_) => {
            let items: Vec<RawSuggestedFeed> =
                serde_json::from_value(value.clone()).context("parsing suggested feeds JSON")?;
            Ok(Some(items))
        }
        serde_json::Value::Object(map) => {
            if map.get("is_error").and_then(|v| v.as_bool()) == Some(true) {
                let msg = map
                    .get("result")
                    .or_else(|| map.get("text"))
                    .or_else(|| map.get("error"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("unknown agent error");
                return Err(anyhow!("Agent returned an error: {msg}"));
            }
            for key in ["structured_output", "structuredOutput", "feeds", "items", "results"] {
                if let Some(inner) = map.get(key)
                    && !inner.is_null()
                    && let Some(items) = extract_feeds_from_value(inner)?
                {
                    return Ok(Some(items));
                }
            }
            for key in ["result", "text"] {
                if let Some(text) = map.get(key).and_then(|v| v.as_str())
                    && !text.trim().is_empty()
                    && let Ok(items) = extract_suggested_feeds_items(text)
                {
                    return Ok(Some(items));
                }
            }
            Ok(None)
        }
        serde_json::Value::String(text) => {
            if text.trim().is_empty() {
                return Ok(None);
            }
            match extract_suggested_feeds_items(text) {
                Ok(items) => Ok(Some(items)),
                Err(_) => Ok(None),
            }
        }
        _ => Ok(None),
    }
}

/// Extracts a structured JSON payload object from raw agent output, handling
/// direct JSON, markdown-fenced JSON, balanced JSON objects embedded in prose,
/// and CLI wrapper envelopes (`structured_output`, `structuredOutput`, `result`,
/// `text`, and `is_error: true`).
pub(crate) fn extract_structured_json_object(
    raw: &str,
    matches_payload: fn(&serde_json::Map<String, serde_json::Value>) -> bool,
) -> Result<serde_json::Value> {
    fn unwrap_value(
        value: &serde_json::Value,
        matches_payload: fn(&serde_json::Map<String, serde_json::Value>) -> bool,
        depth: u8,
    ) -> Result<Option<serde_json::Value>> {
        if depth > 6 {
            return Ok(None);
        }
        match value {
            serde_json::Value::Object(map) => {
                if map.get("is_error").and_then(|v| v.as_bool()) == Some(true) {
                    let msg = map
                        .get("result")
                        .or_else(|| map.get("text"))
                        .or_else(|| map.get("error"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("unknown agent error");
                    return Err(anyhow!("Agent returned an error: {msg}"));
                }
                if matches_payload(map) {
                    return Ok(Some(value.clone()));
                }
                for key in ["structured_output", "structuredOutput"] {
                    if let Some(inner) = map.get(key)
                        && !inner.is_null()
                        && let Some(found) = unwrap_value(inner, matches_payload, depth + 1)?
                    {
                        return Ok(Some(found));
                    }
                }
                for key in ["result", "text"] {
                    if let Some(text) = map.get(key).and_then(|v| v.as_str())
                        && !text.trim().is_empty()
                        && let Some(found) = extract_from_str(text, matches_payload, depth + 1)?
                    {
                        return Ok(Some(found));
                    }
                }
                Ok(None)
            }
            serde_json::Value::String(text) => {
                if text.trim().is_empty() {
                    return Ok(None);
                }
                extract_from_str(text, matches_payload, depth + 1)
            }
            _ => Ok(None),
        }
    }

    fn extract_from_str(
        raw: &str,
        matches_payload: fn(&serde_json::Map<String, serde_json::Value>) -> bool,
        depth: u8,
    ) -> Result<Option<serde_json::Value>> {
        if depth > 6 {
            return Ok(None);
        }
        let trimmed = raw.trim();
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
            && let Some(found) = unwrap_value(&value, matches_payload, depth + 1)?
        {
            return Ok(Some(found));
        }
        for candidate in balanced_json_slices(trimmed, b'{', b'}') {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(candidate)
                && let Some(found) = unwrap_value(&value, matches_payload, depth + 1)?
            {
                return Ok(Some(found));
            }
        }
        Ok(None)
    }

    extract_from_str(raw, matches_payload, 0)?
        .ok_or_else(|| anyhow!("agent did not return a valid structured JSON object"))
}

fn balanced_json_slices(raw: &str, open: u8, close: u8) -> Vec<&str> {
    let bytes = raw.as_bytes();
    let mut slices = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != open {
            i += 1;
            continue;
        }
        let start = i;
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        let mut j = i;
        let mut matched_end = None;
        while j < bytes.len() {
            let b = bytes[j];
            if in_string {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'"' {
                    in_string = false;
                }
            } else if b == b'"' {
                in_string = true;
            } else if b == open {
                depth += 1;
            } else if b == close {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    matched_end = Some(j);
                    break;
                }
            }
            j += 1;
        }
        if let Some(end) = matched_end {
            slices.push(&raw[start..=end]);
            i = end + 1;
        } else {
            i += 1;
        }
    }
    slices
}

pub(crate) fn extract_json_object(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.starts_with('{')
        && trimmed.ends_with('}')
        && serde_json::from_str::<serde_json::Value>(trimmed).is_ok()
    {
        return Some(trimmed);
    }
    let slices = balanced_json_slices(trimmed, b'{', b'}');
    // Prefer the largest valid JSON object slice (e.g., skipping tiny `{}` mentions in prose).
    if let Some(best) = slices
        .iter()
        .copied()
        .filter(|s| serde_json::from_str::<serde_json::Value>(s).is_ok())
        .max_by_key(|s| s.len())
    {
        return Some(best);
    }
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    if end > start {
        Some(&raw[start..=end])
    } else {
        None
    }
}

pub fn extract_json_array(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.starts_with('[')
        && trimmed.ends_with(']')
        && serde_json::from_str::<serde_json::Value>(trimmed).is_ok()
    {
        return Some(trimmed);
    }
    let slices = balanced_json_slices(trimmed, b'[', b']');
    if let Some(best) = slices
        .iter()
        .copied()
        .filter(|s| serde_json::from_str::<serde_json::Value>(s).is_ok())
        .max_by_key(|s| s.len())
    {
        return Some(best);
    }
    let start = raw.find('[')?;
    let end = raw.rfind(']')?;
    if end > start {
        Some(&raw[start..=end])
    } else {
        None
    }
}
