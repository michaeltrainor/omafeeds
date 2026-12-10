use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result, anyhow};
use serde::Deserialize;

use crate::config::UserSettings;
use crate::feeds::verify_feed_url;
use crate::models::{AgentInfo, AiActionKind, Article, CatalogEntry};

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
    let (agent_id, bin) = resolve_active_agent(settings)?;
    let output_text = invoke_agent_binary(&agent_id, &bin, prompt)?;
    Ok((agent_id, output_text))
}

fn invoke_agent_binary(agent_id: &str, bin: &str, prompt: &str) -> Result<String> {
    let mut cmd = match agent_id {
        "agy" => {
            let mut c = Command::new(bin);
            c.args([
                "--print",
                "--output-format",
                "text",
                "--disable-slash-commands",
                "--print-timeout",
                "90s",
                prompt,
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
            c.args(["-p", prompt]);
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
    let output = cmd
        .output()
        .with_context(|| format!("launching Omarchy agent '{agent_id}' ({bin})"))?;

    let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();

    if !output.status.success() && stdout.is_empty() {
        return Err(anyhow!(
            "Agent '{agent_id}' exited with {}: {}",
            output.status,
            if stderr.is_empty() {
                "no output"
            } else {
                &stderr
            }
        ));
    }

    if stdout.is_empty() {
        return Err(anyhow!(
            "Agent '{agent_id}' returned empty output{}",
            if stderr.is_empty() {
                String::new()
            } else {
                format!(": {stderr}")
            }
        ));
    }

    Ok(stdout)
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
    let body = if article.content_text.chars().count() > 6000 {
        article.content_text.chars().take(6000).collect::<String>()
    } else if !article.content_text.is_empty() {
        article.content_text.clone()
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

pub fn run_daily_digest(
    settings: &UserSettings,
    articles: &[Article],
) -> Result<(String, String)> {
    if articles.is_empty() {
        return Err(anyhow!("No articles available to build a digest."));
    }

    let mut items_text = String::new();
    for (idx, a) in articles.iter().take(25).enumerate() {
        items_text.push_str(&format!(
            "{}. [{}] {} — {}\n",
            idx + 1,
            a.feed_title,
            a.title,
            a.excerpt(180)
        ));
    }

    let prompt = format!(
        "You are an editorial briefing assistant for an RSS reader (like Feedly Leo). \
Create a concise, beautifully structured Daily Briefing from these recent articles:\n\
- Start with 'TOP HEADLINES' (3 most important stories with 1-sentence why-it-matters).\n\
- Then group related stories under 2 to 4 thematic headings (ALL CAPS).\n\
- Finish with 'WORTH A DEEP READ' (2 picks).\n\
Plain clean text, no markdown code fences, no meta-commentary.\n\nArticles:\n{items_text}"
    );

    run_agent_prompt(settings, &prompt)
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

/// Uses the active Omarchy agent to search for high-quality RSS/Atom feeds matching `query`.
pub fn search_feeds_with_agent(
    settings: &UserSettings,
    query: &str,
    limit: usize,
) -> Result<(String, Vec<CatalogEntry>)> {
    let prompt = format!(
        "Find {limit} real, active, well-known RSS or Atom feed URLs for the topic: \"{query}\".\n\
Return ONLY a valid JSON array with no extra text before or after. Each element must have:\n\
{{\"title\": \"Feed Name\", \"url\": \"https://.../rss.xml\", \"site_url\": \"https://...\", \"category\": \"Best matching category\", \"description\": \"One concise sentence\", \"tags\": [\"tag1\", \"tag2\"]}}\n\
Only include genuine, working RSS/Atom/JSON feed URLs you are confident exist."
    );

    let (agent_id, raw) = run_agent_prompt(settings, &prompt)?;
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
Return ONLY a valid JSON array (no markdown fences, no commentary). Each object must have:\n\
{{\"title\": \"Publication Name\", \"url\": \"https://.../feed\", \"site_url\": \"https://...\", \"category\": \"{category}\", \"description\": \"Concise 1-sentence description\", \"tags\": [\"tag1\", \"tag2\"]}}\n\
Only include genuine, reliable RSS/Atom feeds."
    );

    let (agent_id, raw) = run_agent_prompt(settings, &prompt)?;
    let mut parsed = parse_suggested_feeds_json(&raw, category, &agent_id)?;
    parsed.retain(|e| {
        !existing_urls.contains(&e.url.trim_end_matches('/').to_lowercase())
    });
    let verified = maybe_verify_feeds(parsed, settings.auto_verify_agent_feeds);
    Ok((agent_id, verified))
}

fn maybe_verify_feeds(entries: Vec<CatalogEntry>, verify: bool) -> Vec<CatalogEntry> {
    if !verify {
        return entries;
    }
    let mut out = Vec::with_capacity(entries.len());
    for mut entry in entries {
        if let Some(fetched) = verify_feed_url(&entry.url) {
            entry.url = fetched.url;
            if entry.site_url.is_empty() {
                entry.site_url = fetched.site_url;
            }
            if entry.title.is_empty() {
                entry.title = fetched.title;
            }
            entry.verified = true;
            out.push(entry);
        } else {
            // Keep unverified entries marked clearly so users still see agent suggestions
            // even on offline/firewalled networks, while verified feeds sort cleanly.
            entry.verified = false;
            out.push(entry);
        }
    }
    out
}

/// Extracts and parses a JSON array of suggested feeds even when wrapped in prose or ```json fences.
pub fn parse_suggested_feeds_json(
    raw: &str,
    default_category: &str,
    agent_id: &str,
) -> Result<Vec<CatalogEntry>> {
    let json_slice = extract_json_array(raw)
        .ok_or_else(|| anyhow!("Agent response did not contain a valid JSON array of feeds"))?;
    let items: Vec<RawSuggestedFeed> =
        serde_json::from_str(json_slice).context("parsing suggested feeds JSON")?;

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
        out.push(CatalogEntry {
            id: 0,
            title,
            url,
            site_url: item.site_url.trim().to_string(),
            category,
            description: item.description.trim().to_string(),
            tags: item
                .tags
                .into_iter()
                .map(|t| t.trim().to_lowercase())
                .filter(|t| !t.is_empty())
                .collect(),
            source: format!("agent:{agent_id}"),
            verified: false,
        });
    }
    Ok(out)
}

pub fn extract_json_array(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.starts_with('[') && trimmed.ends_with(']') {
        return Some(trimmed);
    }
    let start = raw.find('[')?;
    let end = raw.rfind(']')?;
    if end > start {
        Some(&raw[start..=end])
    } else {
        None
    }
}
