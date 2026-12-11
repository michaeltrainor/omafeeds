.pragma library

var MAX_PAYLOAD_BYTES = 131072;
var MAX_STORIES = 10;

function sanitizePlain(value, maxLen) {
  var limit = maxLen > 0 ? maxLen : 160;
  var str = String(value === undefined || value === null ? "" : value);
  // Neutralize any HTML/markup tags so untrusted text is safe even in shared tooltip sinks.
  str = str.replace(/<[^>]*>/g, " ");
  str = str.replace(/[<>]/g, "");
  str = str.replace(/[\u0000-\u001f\u007f]/g, " ");
  str = str.replace(/\s+/g, " ").trim();
  if (str.length > limit) {
    str = str.slice(0, Math.max(1, limit - 1)).trim() + "\u2026";
  }
  return str;
}

function parseArticleId(value) {
  var n = Number(value);
  if (!isFinite(n) || n <= 0) return 0;
  var id = Math.floor(n);
  if (id !== n || id > 9007199254740991) return 0;
  return id;
}

function parseNonNegativeInt(value, cap) {
  var n = Number(value);
  if (!isFinite(n) || n < 0) return 0;
  var out = Math.floor(n);
  if (cap > 0 && out > cap) return cap;
  return out;
}

function defaultDisplay() {
  return {
    showUnreadBadge: true,
    highlightBreaking: true,
    showSummaries: true
  };
}

function emptyStatus() {
  return {
    unreadCount: 0,
    breakingCount: 0,
    hasBreaking: false,
    updatedAt: "",
    briefGeneratedAt: "",
    display: defaultDisplay(),
    stories: []
  };
}

function parseStatusJson(raw) {
  if (typeof raw !== "string") return emptyStatus();
  var trimmed = raw.trim();
  if (!trimmed || trimmed.length > MAX_PAYLOAD_BYTES) return emptyStatus();

  var parsed;
  try {
    parsed = JSON.parse(trimmed);
  } catch (e) {
    return emptyStatus();
  }
  if (!parsed || typeof parsed !== "object") return emptyStatus();

  var unreadCount = parseNonNegativeInt(parsed.unread_count, 99999);
  var breakingCount = parseNonNegativeInt(parsed.breaking_count, 99999);
  var hasBreaking = Boolean(parsed.has_breaking) || breakingCount > 0;
  var updatedAt = sanitizePlain(parsed.updated_at || "", 40);
  var briefGeneratedAt = sanitizePlain(parsed.brief_generated_at || "", 40);

  var rawDisplay = parsed.display && typeof parsed.display === "object" ? parsed.display : null;
  var display = {
    showUnreadBadge: rawDisplay && rawDisplay.show_unread_badge !== undefined
      ? Boolean(rawDisplay.show_unread_badge)
      : true,
    highlightBreaking: rawDisplay && rawDisplay.highlight_breaking !== undefined
      ? Boolean(rawDisplay.highlight_breaking)
      : true,
    showSummaries: rawDisplay && rawDisplay.show_summaries !== undefined
      ? Boolean(rawDisplay.show_summaries)
      : true
  };

  var rawStories = Array.isArray(parsed.stories) ? parsed.stories : [];
  var stories = [];
  for (var i = 0; i < rawStories.length && stories.length < MAX_STORIES; i++) {
    var item = rawStories[i];
    if (!item || typeof item !== "object") continue;
    var articleId = parseArticleId(item.article_id);
    var headline = sanitizePlain(item.headline, 160);
    if (articleId <= 0 || !headline) continue;

    var mergedCount = Math.max(1, parseNonNegativeInt(item.merged_count, 99));
    var extraSources = parseNonNegativeInt(
      item.extra_sources !== undefined ? item.extra_sources : mergedCount - 1,
      98
    );

    stories.push({
      articleId: articleId,
      sourceName: sanitizePlain(item.source_name || "Omafeeds", 48),
      headline: headline,
      summary: sanitizePlain(item.summary || "", 220),
      mergedCount: mergedCount,
      extraSources: extraSources,
      publishedLabel: sanitizePlain(item.published_label || "", 32),
      isUnread: item.is_unread !== false,
      isBreaking: Boolean(item.is_breaking)
    });
  }

  return {
    unreadCount: unreadCount,
    breakingCount: breakingCount,
    hasBreaking: hasBreaking,
    updatedAt: updatedAt,
    briefGeneratedAt: briefGeneratedAt,
    display: display,
    stories: stories
  };
}
