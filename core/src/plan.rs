//! Task plans: the model planner's JSON format and the built-in offline
//! planner that turns direct English commands into tool steps without an AI
//! model.

use crate::error::NexusError;
use crate::tool::ToolRegistry;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::LazyLock;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanStep {
    pub tool: String,
    #[serde(default)]
    pub args: Value,
    #[serde(default)]
    pub description: String,
}

impl PlanStep {
    pub fn new(tool: &str, args: Value, description: impl Into<String>) -> Self {
        Self {
            tool: tool.to_string(),
            args,
            description: description.into(),
        }
    }

    pub fn label(&self) -> String {
        if self.description.trim().is_empty() {
            format!("Run {}", self.tool)
        } else {
            self.description.clone()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanSource {
    Model,
    Offline,
    Recovery,
}

impl PlanSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            PlanSource::Model => "model",
            PlanSource::Offline => "offline",
            PlanSource::Recovery => "recovery",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskPlan {
    pub goal: String,
    #[serde(default)]
    pub steps: Vec<PlanStep>,
    pub source: PlanSource,
    /// Direct answer when no steps are needed.
    #[serde(default)]
    pub reply: Option<String>,
    /// Things the user should know (skipped parts, limits, fallbacks).
    #[serde(default)]
    pub notes: Vec<String>,
}

/// Truncate to `max` characters (not bytes) and add an ellipsis.
pub fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

// ---------------------------------------------------------------------------
// Model plan parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct RawPlan {
    #[serde(default)]
    goal: Option<String>,
    #[serde(default)]
    reply: Option<String>,
    #[serde(default)]
    steps: Vec<RawStep>,
}

#[derive(Debug, Deserialize)]
struct RawStep {
    tool: String,
    #[serde(default)]
    args: Value,
    #[serde(default)]
    description: Option<String>,
}

fn strip_code_fence(text: &str) -> String {
    let trimmed = text.trim();
    if !trimmed.starts_with("```") {
        return trimmed.to_string();
    }
    let without_first = trimmed.split_once('\n').map(|(_, rest)| rest).unwrap_or("");
    let without_last = without_first.trim_end();
    let without_last = without_last.strip_suffix("```").unwrap_or(without_last);
    without_last.trim().to_string()
}

/// Find the first balanced JSON object in `text`.
fn extract_json_object(text: &str) -> Option<Value> {
    let start = text.find('{')?;
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for (i, b) in bytes.iter().enumerate().skip(start) {
        if in_string {
            if escaped {
                escaped = false;
            } else if *b == b'\\' {
                escaped = true;
            } else if *b == b'"' {
                in_string = false;
            }
            continue;
        }
        match *b {
            b'"' => in_string = true,
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    let slice = &text[start..=i];
                    if let Ok(value) = serde_json::from_str::<Value>(slice) {
                        return Some(value);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// Parse a model reply into a [`TaskPlan`]. Unknown tools and malformed JSON
/// are errors, so a bad model answer can never run random tools.
pub fn parse_plan_json(text: &str, registry: &ToolRegistry, instruction: &str) -> Result<TaskPlan, String> {
    let cleaned = strip_code_fence(text);
    let value =
        extract_json_object(&cleaned).ok_or_else(|| "The AI response did not contain a JSON object.".to_string())?;
    let raw: RawPlan = serde_json::from_value(value).map_err(|e| format!("The AI plan has an invalid format: {e}"))?;
    if raw.steps.len() > 60 {
        return Err("The AI plan has too many steps (60 at most).".to_string());
    }
    let mut steps = Vec::with_capacity(raw.steps.len());
    for (i, step) in raw.steps.into_iter().enumerate() {
        let tool = step.tool.trim();
        let Some(registered) = registry.get(tool) else {
            return Err(format!("The AI plan uses an unknown tool \"{}\" (step {}).", tool, i + 1));
        };
        let args = match step.args {
            Value::Null => json!({}),
            Value::Object(map) => Value::Object(map),
            other => {
                return Err(format!(
                    "The arguments for step {} ({}) must be a JSON object, got {}.",
                    i + 1,
                    tool,
                    other
                ))
            }
        };
        let description = step
            .description
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| format!("Run {}", registered.spec().name));
        steps.push(PlanStep {
            tool: tool.to_string(),
            args,
            description,
        });
    }
    let reply = raw.reply.map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
    if steps.is_empty() && reply.is_none() {
        return Err("The AI response had no steps and no reply.".to_string());
    }
    let goal = raw
        .goal
        .map(|g| g.trim().to_string())
        .filter(|g| !g.is_empty())
        .unwrap_or_else(|| truncate_chars(instruction.trim(), 90));
    Ok(TaskPlan {
        goal,
        steps,
        source: PlanSource::Model,
        reply,
        notes: Vec::new(),
    })
}

/// Parse a model reply that should only contain plain text.
pub fn clean_text_reply(text: &str) -> String {
    let cleaned = strip_code_fence(text);
    cleaned.trim().trim_matches('"').trim().to_string()
}

// ---------------------------------------------------------------------------
// Offline planner
// ---------------------------------------------------------------------------

static RE_PLEASE_PREFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^please\s+").unwrap());
static RE_PLEASE_SUFFIX: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s*,?\s*please$").unwrap());
static RE_SPLIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:;|\r?\n|\.\s+|\s*,?\s*\band\s+then\b\s+|\s*,?\s*\bthen\b\s+)").unwrap()
});
/// A separator (comma or "and", with optional "please") followed by a known
/// action verb. The verb is captured so a clause can start at it. The regex
/// crate has no look-ahead, so the verb is matched and then skipped by its
/// span instead.
static RE_VERB_SPLIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:,\s+(?:and\s+)?(?:please\s+)?|\s+and\s+(?:please\s+)?)(open|launch|start|run|go|visit|navigate|browse|search|google|look\s+up|type|enter|click|double|press|scroll|focus|switch|close|quit|exit|minimize|maximize|restore|take|capture|read|show|write|create|make|delete|remove|copy|wait|list|remember|find|locate|save|tell|summarize|give)\b").unwrap()
});
/// "Message John in email saying …", "Send an email to a@b.com about … saying …".
static RE_EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?is)^(?:nexus[,\s]+)?(?:(?:please|can\s+you|could\s+you|i\s+(?:want|need)(?:\s+you)?\s+to)\s+)*",
        r"(?:(?:send|write|compose|draft|type|make|create)\s+(?:an?\s+|the\s+)?(?:new\s+)?(?:e-?mail|gmail)(?:\s+message)?(?:\s+to\s+(?P<a>.+?))?",
        r"|(?:message|write(?:\s+to)?|send\s+a\s+message\s+to)\s+(?P<b>.+?)\s+(?:in|on|by|via|through|using|with)\s+(?:my\s+|an?\s+)?(?:e-?mail|gmail)",
        r"|e-?mail\s+(?:to\s+)?(?P<c>.+?))",
        r"(?:\s+(?:in|on|with|using)\s+(?:my\s+)?gmail)?(?:\s+about\s+(?P<subject>.+?))?",
        r"(?:(?:[\s,.:]+(?:and\s+|then\s+)*(?:saying|says?|that\s+says|tell(?:ing)?\s+(?:him|her|them)|with\s+the\s+message)(?:\s+that)?[\s,:]+|\s+that\s+|[,:]\s+)(?P<body>.+)|[\s.!?]*)$",
    ))
    .unwrap()
});
static RE_EMAIL_ADDRESS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z0-9._%+-]+@[a-z0-9-]+(?:\.[a-z0-9-]+)*\.[a-z]{2,}$").unwrap());
static RE_LEAD_AND: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:and|then)\s+").unwrap());
static RE_READ_PAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:read|extract|summarize|show)\s+(?:me\s+)?(?:the\s+|this\s+)?(?:page|webpage|web\s+page|website|site|article)(?:\s+(?:text|content|title))?$").unwrap()
});

static RE_SCREENSHOT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(?:take|grab|capture|get|make)\s+(?:a\s+|an\s+|the\s+|me\s+a\s+)?(?:screenshot|screen\s*shot|screen\s+capture)(?:\s+of\s+(?:the\s+|my\s+)?screen)?|(?:capture|grab|take|get)\s+(?:the\s+|my\s+)?screen|screenshot|screen\s*shot)$").unwrap()
});
static RE_DOUBLE_CLICK_AT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^double[- ]click\s+(?:at\s+)?(\d{1,5})\s*[, ]\s*(\d{1,5})$").unwrap());
static RE_CLICK_AT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^click\s+(?:at\s+)?(\d{1,5})\s*[, ]\s*(\d{1,5})$").unwrap());
static RE_FIND_SCREEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:find|locate|look\s+for)\s+(.+?)\s+on\s+(?:the\s+|my\s+)?screen$").unwrap());
static RE_DRAW_AT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:draw\s+an?\s+(circle|box|arrow)\s+(?:around|to|at|on)|(circle|highlight|point\s+(?:to|at)|show\s+me\s+where))\s+(?:the\s+|my\s+)?(.+?)(?:\s+(?:button|link|icon|tab|menu|field))?(?:\s+(?:is|are))?(?:\s+on\s+(?:the|my)\s+screen)?$").unwrap()
});
static RE_DRAW_TEXT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:write|show|put|display)\s+(?:the\s+(?:text|words?)\s+)?(.+?)\s+on\s+(?:the|my)\s+screen$").unwrap()
});
static RE_DRAW_CLEAR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:clear|remove|erase|delete|hide)\s+(?:(?:the|my|all)\s+)*(?:screen|drawings?)(?:\s+(?:on|from)\s+(?:the|my)\s+screen)?$").unwrap()
});
static RE_CREATE_FOLDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:create|make|new)\s+(?:a\s+)?(?:new\s+)?folder(?:\s+(?:called|named))?\s+(.+?)(?:\s+(?:on|in)\s+(?:my\s+|the\s+)?(desktop|documents?|downloads?))?$").unwrap()
});
static RE_WRITE_FILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:create|make|write|save)\s+(?:a\s+)?(?:new\s+)?(?:text\s+)?file(?:\s+(?:called|named))?\s+(.+?)(?:\s+(?:on|in)\s+(?:my\s+|the\s+)?(desktop|documents?|downloads?))?(?:\s+with\s+(?:the\s+)?(?:content|text|contents)\s+(.+))?$").unwrap()
});
static RE_LIST_FILES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:list|show)\s+(?:the\s+)?(?:files|folder|directory)\s*(?:in|at|of|inside)?\s*(.*)$").unwrap()
});
static RE_READ_FILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:read|show)\s+(?:the\s+)?(?:file|contents\s+of(?:\s+the\s+file)?)\s+(.+)$").unwrap()
});
static RE_DELETE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:delete|remove)\s+(?:the\s+)?(?:file|folder|directory)\s+(.+)$").unwrap()
});
static RE_OPEN_FOLDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^open\s+(?:the\s+)?(?:file\s+explorer|explorer|folder)\s+(?:at\s+|in\s+|to\s+)?(.+)$").unwrap()
});
static RE_OPEN_KNOWN_FOLDER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^open\s+(?:my\s+|the\s+)?(desktop|documents?|downloads?)(?:\s+folder)?$").unwrap()
});
static RE_OPEN_FILE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^open\s+(?:the\s+)?file\s+(.+)$").unwrap());
static RE_COPY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^copy\s+(.+?)\s+to\s+(?:the\s+)?clipboard$").unwrap());
static RE_CLIP_READ: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:read|show|get)\s+(?:me\s+)?(?:the\s+|my\s+)?clipboard$|^what(?:'s| is)\s+(?:in\s+)?(?:the\s+|my\s+)?clipboard\??$").unwrap()
});
static RE_REMEMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^remember(?:\s+that)?\s+(.+)$").unwrap());
static RE_RECALL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:what\s+do\s+you\s+remember\??|(?:list|show)\s+(?:my\s+)?(?:preferences|notes|memories))$").unwrap()
});
static RE_BROWSE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:go\s+to|visit|navigate\s+to|browse\s+to|browse|open\s+(?:the\s+)?(?:website|web\s+site|site|page|url))\s+(.+)$").unwrap()
});
static RE_DOWNLOAD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^download\s+(?:the\s+)?(?:file\s+)?(?:from\s+)?(\S+)(?:\s+(?:to|on|in|into)\s+(?:my\s+|the\s+)?(desktop|documents?|downloads?|workspace)(?:\s+folder)?)?$").unwrap()
});
static RE_SEARCH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:search(?:\s+the\s+web)?(?:\s+online)?\s+for|search|google|look\s+up|find\s+online)\s+(.+)$").unwrap()
});
static RE_WAIT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^wait(?:\s+for)?\s+(\d+(?:\.\d+)?)\s*(?:s|sec|secs|seconds?)$").unwrap());
static RE_LIST_WINDOWS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:list|show)\s+(?:the\s+)?(?:open\s+)?windows$|^what\s+windows\s+are\s+open\??$").unwrap()
});
static RE_LIST_PROCESSES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:list|show)\s+(?:the\s+)?(?:running\s+)?(?:processes|programs)$|^what(?:'s| is)\s+running\??$").unwrap()
});
static RE_SYSINFO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:(?:(?:show|what\s+is|what's)\s+)?(?:my\s+)?system\s+info(?:rmation)?|system\s+details|what\s+time\s+is\s+it\??|what\s+is\s+the\s+time\??)$").unwrap()
});
static RE_FOCUS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:focus|switch\s+to|switch|activate|bring\s+up)\s+(?:the\s+)?(.+?)(?:\s+window)?$").unwrap()
});
static RE_CLOSE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:close|quit|exit)\s+(?:the\s+)?(.+?)(?:\s+window|\s+app)?$").unwrap()
});
static RE_MINMAX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(minimize|maximize|restore)\s+(?:the\s+)?(.+?)(?:\s+window)?$").unwrap()
});
static RE_OPEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:open|launch|start|run)\s+(?:the\s+)?(.+?)(?:\s+(?:app|application|program))?$").unwrap()
});
static RE_CLICK_ELEMENT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:click|press|tap)(?:\s+on)?\s+(.+?)(?:\s+(?:button|link|icon|tab|menu\s+item|item|option|checkbox|field|menu))?$").unwrap()
});
static RE_TYPE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:type|enter|input)\s+(.+)$").unwrap());
static RE_SCROLL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^scroll\s+(up|down)(?:\s+(?:by\s+)?(\d{1,3}))?(?:\s+(?:notches?|ticks?|clicks?|lines?))?$").unwrap()
});
static RE_DOMAIN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?:[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?\.)+(?:com|org|net|io|dev|ai|edu|gov|co|uk|de|fr|app|info|me|tv|xyz|cloud|gg|us|ca|local|test)(?::\d{1,5})?(?:/\S*)?$").unwrap()
});

/// Split at " and open…", ", click…", ", and then…" style boundaries where
/// the next word is a known action verb. Text is preserved from the verb on.
/// Remove separators left at the end of a clause by a split, such as the
/// "and" in "Open Notepad, and" or the trailing comma in "type Hello,".
fn clean_clause_tail(raw: &str) -> &str {
    let mut t = raw.trim().trim_matches(|c: char| matches!(c, ',' | ';' | ':'));
    loop {
        let lower = t.to_ascii_lowercase();
        let mut changed = false;
        for suffix in [" and", " then", " please", ", please", " and please"] {
            if lower.ends_with(suffix) && t.len() >= suffix.len() && t.is_char_boundary(t.len() - suffix.len()) {
                t = t[..t.len() - suffix.len()].trim_end().trim_end_matches([',', ';']).trim_end();
                changed = true;
                break;
            }
        }
        if !changed {
            break;
        }
    }
    t
}

/// Split at " and open…", ", click…", ", and then…" style boundaries where
/// the next word is a known action verb. Text is preserved from the verb on.
fn split_before_verbs(part: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut start = 0usize;
    for caps in RE_VERB_SPLIT.captures_iter(part) {
        let Some(verb) = caps.get(1) else { continue };
        let split_at = verb.start();
        if split_at <= start {
            continue;
        }
        let before = clean_clause_tail(&part[start..split_at]);
        if !before.is_empty() {
            out.push(before.to_string());
            start = split_at;
        }
    }
    let tail = clean_clause_tail(&part[start..]);
    if !tail.is_empty() {
        out.push(tail.to_string());
    }
    out
}

fn split_clauses(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in RE_SPLIT.split(text) {
        for piece in split_before_verbs(part) {
            let s = piece.trim().trim_matches(|c: char| c == ',' || c == ';').trim();
            if !s.is_empty() {
                out.push(s.to_string());
            }
        }
    }
    out
}

fn normalize_clause(raw: &str) -> String {
    let s = raw
        .trim()
        .trim_matches(|ch: char| matches!(ch, ',' | ';' | '!' | '?' | '.'))
        .trim();
    let s = RE_LEAD_AND.replace(s, "");
    let s = RE_PLEASE_PREFIX.replace(&s, "");
    let s = RE_PLEASE_SUFFIX.replace(&s, "");
    let s = RE_LEAD_AND.replace(s.trim(), "");
    s.trim().to_string()
}

fn strip_quotes(raw: &str) -> String {
    let mut s = raw.trim();
    loop {
        let mut changed = false;
        for (open, close) in [('"', '"'), ('\'', '\''), ('“', '”'), ('‘', '’'), ('`', '`')] {
            if s.len() >= 2 && s.starts_with(open) && s.ends_with(close) {
                s = &s[open.len_utf8()..s.len() - close.len_utf8()];
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    s.trim().to_string()
}

fn clean_target(raw: &str) -> String {
    let s = strip_quotes(raw);
    let s = s.trim();
    if s.len() > 4 && s[..4].eq_ignore_ascii_case("the ") {
        s[4..].trim().to_string()
    } else {
        s.to_string()
    }
}

fn capitalize(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    }
}

fn folder_token(raw: Option<&str>) -> &'static str {
    let Some(raw) = raw else {
        return "{desktop}";
    };
    let lower = raw.trim().to_lowercase();
    let lower = lower.strip_prefix("my ").unwrap_or(&lower).trim();
    if lower.starts_with("document") {
        "{documents}"
    } else if lower.starts_with("download") {
        "{downloads}"
    } else if lower.starts_with("workspace") {
        "{workspace}"
    } else {
        "{desktop}"
    }
}

fn join_token(token: &str, name: &str) -> String {
    let n = name.trim();
    if n.starts_with('{') || n.starts_with('~') || n.contains(":/") || n.contains(":\\") || n.starts_with('/') {
        n.to_string()
    } else {
        format!("{token}/{n}")
    }
}

/// Map words such as "my documents" or "notes.txt" to a path token.
fn location_to_path(raw: &str) -> String {
    let s = strip_quotes(raw.trim());
    let lower = s.to_lowercase();
    let lower_trim = lower.trim();
    if lower_trim.is_empty() {
        return "{desktop}".to_string();
    }
    if lower_trim.starts_with('{')
        || lower_trim.starts_with('~')
        || lower_trim.starts_with('/')
        || lower_trim.contains(":/")
        || lower_trim.contains(":\\")
    {
        return s;
    }
    let (folder, rest) = match lower_trim.find('/') {
        Some(i) => (lower_trim[..i].trim().to_string(), s[i + 1..].trim().to_string()),
        None => (lower_trim.to_string(), String::new()),
    };
    let folder_clean = folder.strip_prefix("my ").unwrap_or(&folder).trim();
    let known = matches!(
        folder_clean,
        "desktop" | "documents" | "document" | "downloads" | "download" | "workspace"
    );
    if known {
        let token = folder_token(Some(folder_clean));
        if rest.is_empty() {
            token.to_string()
        } else {
            format!("{token}/{rest}")
        }
    } else {
        format!("{{documents}}/{s}")
    }
}

fn extract_url(token: &str) -> Option<String> {
    let t = token.trim().trim_matches(|c: char| matches!(c, '.' | ',' | '!' | '?' | ')' | '(' | '"' | '\''));
    if t.is_empty() || t.chars().any(char::is_whitespace) {
        return None;
    }
    let lower = t.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return Some(t.to_string());
    }
    if lower.starts_with("www.") {
        return Some(format!("https://{t}"));
    }
    if RE_DOMAIN.is_match(&lower) {
        return Some(format!("https://{t}"));
    }
    None
}

fn is_key_combo(raw: &str) -> bool {
    let s = raw.trim().to_lowercase();
    let s = s.strip_suffix(" key").unwrap_or(&s).trim();
    let parts: Vec<&str> = s.split('+').map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
    if parts.is_empty() || parts.len() > 4 {
        return false;
    }
    let mods = ["ctrl", "control", "alt", "shift"];
    let keys = [
        "enter", "return", "tab", "esc", "escape", "space", "spacebar", "backspace", "back", "delete", "del",
        "insert", "ins", "home", "end", "pageup", "pgup", "pagedown", "pgdn", "up", "down", "left", "right",
        "printscreen", "prtsc",
    ];
    for (i, part) in parts.iter().enumerate() {
        let is_last = i == parts.len() - 1;
        let is_key = mods.contains(part)
            || keys.contains(part)
            || (part.len() == 1 && part.chars().all(|c| c.is_ascii_alphanumeric()))
            || (part.len() >= 2 && part.len() <= 3 && part.starts_with('f') && part[1..].chars().all(|c| c.is_ascii_digit()));
        if is_last {
            return is_key;
        }
        if !mods.contains(part) {
            return false;
        }
    }
    false
}

fn normalize_app_name(target: &str) -> String {
    let t = clean_target(target);
    let lower = t.to_lowercase();
    let t = lower.strip_prefix("the ").map(|_| t[4..].to_string()).unwrap_or(t);
    t.trim().to_string()
}

fn clause_to_step(raw: &str) -> Option<PlanStep> {
    let clause = normalize_clause(raw);
    if clause.is_empty() {
        return None;
    }
    let lower = clause.to_lowercase();

    // -- screen ------------------------------------------------------------
    if RE_SCREENSHOT.is_match(&clause) {
        return Some(PlanStep::new("screenshot", json!({}), "Take a screenshot"));
    }
    if matches!(
        lower.as_str(),
        "read the screen" | "read screen" | "read my screen" | "describe the screen" | "describe my screen"
    ) || lower == "what's on my screen"
        || lower == "what is on my screen"
        || lower == "what's on the screen"
        || lower == "what is on the screen"
    {
        return Some(PlanStep::new(
            "read_screen",
            json!({"include_ocr": true}),
            "Read the screen",
        ));
    }
    if RE_READ_PAGE.is_match(&clause) {
        return Some(PlanStep::new("browser_read", json!({}), "Read the browser page"));
    }

    // -- raw clicks --------------------------------------------------------
    if let Some(c) = RE_DOUBLE_CLICK_AT.captures(&clause) {
        let x: i32 = c[1].parse().ok()?;
        let y: i32 = c[2].parse().ok()?;
        return Some(PlanStep::new(
            "click",
            json!({"x": x, "y": y, "double": true}),
            format!("Double-click at {x}, {y}"),
        ));
    }
    if let Some(c) = RE_CLICK_AT.captures(&clause) {
        let x: i32 = c[1].parse().ok()?;
        let y: i32 = c[2].parse().ok()?;
        return Some(PlanStep::new("click", json!({"x": x, "y": y}), format!("Click at {x}, {y}")));
    }
    if let Some(c) = RE_FIND_SCREEN.captures(&clause) {
        let q = clean_target(&c[1]);
        return Some(PlanStep::new(
            "find_elements",
            json!({"query": q}),
            format!("Find \"{q}\" on the screen"),
        ));
    }

    // -- drawing -----------------------------------------------------------
    if RE_DRAW_CLEAR.is_match(&clause) {
        return Some(PlanStep::new("draw_on_screen", json!({"clear": true}), "Remove the drawings"));
    }
    if let Some(c) = RE_DRAW_AT.captures(&clause) {
        let shape = match c.get(1).or(c.get(2))?.as_str().to_lowercase().as_str() {
            "box" | "highlight" => "box",
            "circle" => "circle",
            _ => "arrow",
        };
        let target = strip_quotes(&c[3]);
        if target.eq_ignore_ascii_case("screen") {
            return Some(PlanStep::new("draw_on_screen", json!({"shape": shape}), format!("Draw a {shape}")));
        }
        return Some(PlanStep::new(
            "draw_on_screen",
            json!({"shape": shape, "target": target, "text": target}),
            format!("Show \"{}\" on the screen", truncate_chars(&target, 50)),
        ));
    }
    if let Some(c) = RE_DRAW_TEXT.captures(&clause) {
        let text = strip_quotes(&c[1]);
        return Some(PlanStep::new(
            "draw_on_screen",
            json!({"shape": "text", "text": text}),
            format!("Show \"{}\" on the screen", truncate_chars(&text, 50)),
        ));
    }

    // -- files -------------------------------------------------------------
    if let Some(c) = RE_CREATE_FOLDER.captures(&clause) {
        let name = strip_quotes(&clean_target(&c[1]));
        let path = join_token(folder_token(c.get(2).map(|m| m.as_str())), &name);
        return Some(PlanStep::new(
            "create_folder",
            json!({"path": path}),
            format!("Create the folder {name}"),
        ));
    }
    if let Some(c) = RE_WRITE_FILE.captures(&clause) {
        let name = strip_quotes(&clean_target(&c[1]));
        let path = join_token(folder_token(c.get(2).map(|m| m.as_str())), &name);
        let content = c.get(3).map(|m| strip_quotes(m.as_str())).unwrap_or_default();
        return Some(PlanStep::new(
            "write_file",
            json!({"path": path, "content": content}),
            format!("Write the file {name}"),
        ));
    }
    if let Some(c) = RE_LIST_FILES.captures(&clause) {
        let loc = c.get(1).map(|m| m.as_str().trim()).unwrap_or("");
        let path = if loc.is_empty() {
            "{desktop}".to_string()
        } else {
            location_to_path(loc)
        };
        return Some(PlanStep::new("list_files", json!({"path": path}), format!("List files in {path}")));
    }
    if let Some(c) = RE_READ_FILE.captures(&clause) {
        let path = location_to_path(&clean_target(&c[1]));
        return Some(PlanStep::new("read_file", json!({"path": path}), format!("Read {path}")));
    }
    if let Some(c) = RE_DELETE.captures(&clause) {
        let path = location_to_path(&clean_target(&c[1]));
        return Some(PlanStep::new("delete_path", json!({"path": path}), format!("Delete {path}")));
    }
    if let Some(c) = RE_OPEN_FILE.captures(&clause) {
        let path = location_to_path(&clean_target(&c[1]));
        return Some(PlanStep::new("read_file", json!({"path": path}), format!("Read {path}")));
    }
    if let Some(c) = RE_OPEN_FOLDER.captures(&clause) {
        let path = location_to_path(&clean_target(&c[1]));
        return Some(PlanStep::new("open_folder", json!({"path": path}), format!("Open the folder {path}")));
    }
    if let Some(c) = RE_OPEN_KNOWN_FOLDER.captures(&clause) {
        let path = location_to_path(&c[1]);
        return Some(PlanStep::new("open_folder", json!({"path": path}), format!("Open the folder {path}")));
    }

    // -- clipboard and memory ----------------------------------------------
    if let Some(c) = RE_COPY.captures(&clause) {
        let text = strip_quotes(&c[1]);
        return Some(PlanStep::new(
            "clipboard",
            json!({"action": "write", "text": text}),
            "Copy text to the clipboard",
        ));
    }
    if RE_CLIP_READ.is_match(&clause) {
        return Some(PlanStep::new("clipboard", json!({"action": "read"}), "Read the clipboard"));
    }
    if let Some(c) = RE_REMEMBER.captures(&clause) {
        let text = strip_quotes(&c[1]);
        return Some(PlanStep::new(
            "remember",
            json!({"text": text}),
            format!("Remember: {}", truncate_chars(&text, 50)),
        ));
    }
    if RE_RECALL.is_match(&clause) {
        return Some(PlanStep::new("recall", json!({}), "List saved preferences"));
    }

    // -- info --------------------------------------------------------------
    if RE_LIST_WINDOWS.is_match(&clause) {
        return Some(PlanStep::new("list_windows", json!({}), "List open windows"));
    }
    if RE_LIST_PROCESSES.is_match(&clause) {
        return Some(PlanStep::new("list_processes", json!({}), "List running processes"));
    }
    if RE_SYSINFO.is_match(&clause) {
        return Some(PlanStep::new("system_info", json!({}), "Read system info"));
    }
    if let Some(c) = RE_WAIT.captures(&clause) {
        let seconds: f64 = c[1].parse().ok()?;
        let seconds = seconds.clamp(0.1, 120.0);
        return Some(PlanStep::new(
            "wait",
            json!({"seconds": seconds}),
            format!("Wait {seconds} seconds"),
        ));
    }

    // -- browser -----------------------------------------------------------
    if let Some(c) = RE_BROWSE.captures(&clause) {
        let target = clean_target(&c[1]);
        if let Some(url) = extract_url(&target) {
            return Some(PlanStep::new(
                "browser_open",
                json!({"url": url}),
                format!("Open {url} in the browser"),
            ));
        }
        if target.contains(' ') {
            return Some(PlanStep::new(
                "browser_search",
                json!({"query": target}),
                format!("Search the web for \"{}\"", truncate_chars(&target, 60)),
            ));
        }
        let url = if target.contains('.') {
            format!("https://{target}")
        } else {
            format!("https://{target}.com")
        };
        return Some(PlanStep::new(
            "browser_open",
            json!({"url": url}),
            format!("Open {url} in the browser"),
        ));
    }
    if let Some(c) = RE_DOWNLOAD.captures(&clause) {
        let url = extract_url(&c[1])?;
        let folder = folder_token(Some(c.get(2).map_or("downloads", |m| m.as_str())));
        return Some(PlanStep::new(
            "browser_download",
            json!({"url": url, "path": folder}),
            format!("Download {url}"),
        ));
    }
    if let Some(c) = RE_SEARCH.captures(&clause) {
        let query = strip_quotes(&clean_target(&c[1]));
        return Some(PlanStep::new(
            "browser_search",
            json!({"query": query}),
            format!("Search the web for \"{}\"", truncate_chars(&query, 60)),
        ));
    }

    // -- keyboard and mouse ------------------------------------------------
    if let Some(rest) = lower.strip_prefix("press ") {
        if is_key_combo(rest) {
            let keys = rest.trim().trim_end_matches(" key").trim().to_string();
            return Some(PlanStep::new("press_keys", json!({"keys": keys}), format!("Press {keys}")));
        }
    }
    if let Some(c) = RE_CLICK_ELEMENT.captures(&clause) {
        let q = clean_target(&c[1]);
        return Some(PlanStep::new(
            "click_element",
            json!({"query": q}),
            format!("Click \"{}\"", truncate_chars(&q, 50)),
        ));
    }
    if let Some(c) = RE_TYPE.captures(&clause) {
        let text = strip_quotes(&c[1]);
        return Some(PlanStep::new(
            "type_text",
            json!({"text": text}),
            format!("Type \"{}\"", truncate_chars(&text, 40)),
        ));
    }
    if let Some(c) = RE_SCROLL.captures(&clause) {
        let direction = c[1].to_lowercase();
        let amount: u32 = c
            .get(2)
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(3)
            .clamp(1, 50);
        return Some(PlanStep::new(
            "scroll",
            json!({"direction": direction, "amount": amount}),
            format!("Scroll {direction}"),
        ));
    }

    // -- window control ----------------------------------------------------
    if let Some(c) = RE_CLOSE.captures(&clause) {
        let title = clean_target(&c[1]);
        return Some(PlanStep::new(
            "window_action",
            json!({"title": title, "action": "close"}),
            format!("Close the {} window", capitalize(&title)),
        ));
    }
    if let Some(c) = RE_MINMAX.captures(&clause) {
        let action = c[1].to_lowercase();
        let title = clean_target(&c[2]);
        return Some(PlanStep::new(
            "window_action",
            json!({"title": title, "action": action}),
            format!("{} the {} window", capitalize(&action), capitalize(&title)),
        ));
    }
    if let Some(c) = RE_FOCUS.captures(&clause) {
        let title = clean_target(&c[1]);
        return Some(PlanStep::new(
            "focus_window",
            json!({"title": title}),
            format!("Focus the {} window", capitalize(&title)),
        ));
    }

    // -- open app, folder or URL -------------------------------------------
    if let Some(c) = RE_OPEN.captures(&clause) {
        let target = clean_target(&c[1]);
        let target = strip_quotes(&target);
        if let Some(url) = extract_url(&target) {
            return Some(PlanStep::new(
                "open_url",
                json!({"url": url}),
                format!("Open {url} in your default browser"),
            ));
        }
        let target_lower = target.to_lowercase();
        if target_lower.ends_with(" folder") || target_lower.ends_with(" directory") {
            let loc = target_lower
                .trim_end_matches(" folder")
                .trim_end_matches(" directory")
                .trim();
            let path = location_to_path(loc);
            return Some(PlanStep::new(
                "open_folder",
                json!({"path": path}),
                format!("Open the folder {path}"),
            ));
        }
        if matches!(
            target_lower.as_str(),
            "desktop" | "my desktop" | "documents" | "my documents" | "downloads" | "my downloads"
        ) {
            let path = location_to_path(&target_lower);
            return Some(PlanStep::new(
                "open_folder",
                json!({"path": path}),
                format!("Open the folder {path}"),
            ));
        }
        let app = normalize_app_name(&target);
        if app.is_empty() {
            return None;
        }
        return Some(PlanStep::new(
            "launch_app",
            json!({"app": app}),
            format!("Open {}", capitalize(&app)),
        ));
    }

    None
}

/// Opens a filled-in Gmail message in the default browser. NEXUS never sends it: speech is often
/// misheard, so the user checks it and presses Send.
fn plan_email(text: &str) -> Option<TaskPlan> {
    let c = RE_EMAIL.captures(text)?;
    let part = |name: &str| c.name(name).map_or("", |m| m.as_str().trim());
    let person = [part("a"), part("b"), part("c")].concat();
    // Spoken addresses arrive as "john at gmail dot com".
    let address: String = format!(" {} ", person.to_lowercase())
        .replace(" at ", "@")
        .replace(" dot ", ".")
        .split_whitespace()
        .collect();
    let known = RE_EMAIL_ADDRESS.is_match(&address);
    let body = capitalize(&strip_quotes(part("body")));

    // shortcut: the whole message is in the link, and Windows accepts about 2,000 characters.
    let mut url = url::Url::parse("https://mail.google.com/mail/?view=cm&fs=1").ok()?;
    for (key, value) in [("to", if known { &address } else { "" }), ("su", &capitalize(part("subject"))), ("body", &body)] {
        if !value.is_empty() {
            url.query_pairs_mut().append_pair(key, value);
        }
    }
    let mut notes = vec!["Check the message in Gmail, then press Send yourself.".to_string()];
    if !known {
        notes.push("Choose the person in the \"To\" box.".to_string());
    }
    if body.is_empty() {
        notes.push("Click the message box, then say \"type\" and your message.".to_string());
    }
    Some(TaskPlan {
        goal: truncate_chars(text, 90),
        steps: vec![PlanStep::new("open_url", json!({"url": url.as_str()}), "Write the email in Gmail")],
        source: PlanSource::Offline,
        reply: None,
        notes,
    })
}

/// Built-in planner: turns direct commands into steps without any AI model.
/// Returns `None` when no step can be recognized (the caller then answers
/// with [`offline_reply`]).
pub fn plan_offline(instruction: &str) -> Option<TaskPlan> {
    let text = instruction.trim();
    if text.is_empty() {
        return None;
    }
    // Before splitting: the message itself may contain "and", "then" or several sentences.
    if let Some(plan) = plan_email(text) {
        return Some(plan);
    }
    let mut steps = Vec::new();
    let mut notes = Vec::new();
    for clause in split_clauses(text) {
        match clause_to_step(&clause) {
            Some(step) => steps.push(step),
            None => {
                let c = clause.trim();
                if !c.is_empty() {
                    notes.push(format!(
                        "Skipped \"{}\": this part needs an AI model.",
                        truncate_chars(c, 80)
                    ));
                }
            }
        }
    }
    if steps.is_empty() {
        return None;
    }
    Some(TaskPlan {
        goal: truncate_chars(&text.split_whitespace().collect::<Vec<_>>().join(" "), 90),
        steps,
        source: PlanSource::Offline,
        reply: None,
        notes,
    })
}

/// Offline answer for input that is not a direct command.
pub fn offline_reply(instruction: &str) -> String {
    let lower = instruction.trim().to_lowercase();
    let starts = |words: &[&str]| {
        words.iter().any(|w| {
            lower == *w
                || lower.starts_with(&format!("{w} "))
                || lower.starts_with(&format!("{w},"))
                || lower.starts_with(&format!("{w}!"))
        })
    };
    if starts(&["hi", "hello", "hey", "good morning", "good afternoon", "good evening"]) {
        return "Hello. I am NEXUS, your computer assistant. Tell me what to do, or press the microphone and speak. Type \"help\" to see examples.".to_string();
    }
    if lower.contains("who are you")
        || lower.contains("your name")
        || lower.contains("what is nexus")
        || lower.contains("what's nexus")
    {
        return "I am NEXUS, your personal AI computer assistant. I run on this PC. I can open apps, control the mouse and keyboard, read the screen, use the browser, work with files and remember what you ask me to remember.".to_string();
    }
    if lower.contains("api")
        || lower.contains("model")
        || lower.contains("provider")
        || lower.contains("llm")
        || lower.contains("ai engine")
        || lower.contains("ollama")
        || lower.contains("offline")
    {
        return "No AI model is connected right now, so I use my built-in offline planner. The offline planner runs direct commands such as \"Open Notepad and type Hello\", \"Take a screenshot\" and \"Search the web for Rust\". For free-form questions, summaries and harder multi-step tasks, open Settings > AI Engine and connect a local model (LM Studio, llama.cpp, Ollama) or a remote provider. Everything stays on this PC unless you choose a remote provider.".to_string();
    }
    if lower.contains("help") || lower.contains("what can you do") || lower.contains("command") || lower.contains("example") {
        return "Here are things you can say:\n- Open Notepad and type Hello world\n- Take a screenshot\n- Read the screen\n- Search the web for Rust tutorials\n- Go to example.com and read the page\n- Create a folder called Projects on my desktop\n- Write a file called plan.txt with content Buy milk\n- Copy hello to the clipboard\n- Remember that I prefer short answers\n- List open windows\n- Message John in email saying I will be late\nConnect an AI model in Settings > AI Engine for open questions and summaries.".to_string();
    }
    if lower.starts_with("thank") {
        return "You are welcome.".to_string();
    }
    "I did not find a computer action in that request. I can run direct commands offline, for example \"Take a screenshot\" or \"Open Notepad and type Hello\". For questions and free-form tasks, connect an AI model in Settings > AI Engine.".to_string()
}

/// Convert a plan error into a core error.
pub fn plan_error(message: String) -> NexusError {
    NexusError::ai(message)
}
