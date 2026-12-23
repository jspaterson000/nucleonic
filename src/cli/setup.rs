//! Interactive terminal setup wizard for Nucleonic (built on Herdr).
//!
//! Launches a calm pure-black TUI so new users can accept smart defaults in one
//! keypress — or tune canvas, prefix key, usage accounts (auto-linking Claude
//! Code's `statusLine` hook, Codex, and drop-ins), and remote SSH machines.

use std::collections::HashSet;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
    MouseButton, MouseEventKind,
};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph, Widget};
use ratatui::Terminal;

use crate::client::endpoint::{EndpointCatalog, SavedSshEndpoint};

const BG: Color = Color::Rgb(0, 0, 0);
const HAIRLINE: Color = Color::Rgb(34, 34, 38);
const ACTIVE_BG: Color = Color::Rgb(20, 22, 21);
const TEXT: Color = Color::Rgb(226, 226, 224);
const SUBTEXT: Color = Color::Rgb(166, 168, 165);
const MUTED: Color = Color::Rgb(110, 112, 114);
const SAGE: Color = Color::Rgb(152, 191, 134);
const SAGE_DIM: Color = Color::Rgb(84, 116, 78);
const YELLOW: Color = Color::Rgb(226, 185, 100);
const RED: Color = Color::Rgb(236, 122, 112);

const CLAUDE_COL: Color = Color::Rgb(218, 119, 86);
const CODEX_COL: Color = Color::Rgb(242, 242, 240);
const AGY_COL: Color = Color::Rgb(92, 158, 255);
const OPENCODE_COL: Color = Color::Rgb(207, 207, 207);
const CURSOR_COL: Color = Color::Rgb(127, 181, 181);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ThemePreset {
    PureBlack,
    TerminalNative,
}

impl ThemePreset {
    fn label(self) -> &'static str {
        match self {
            Self::PureBlack => "Pure black",
            Self::TerminalNative => "Terminal native",
        }
    }

    fn toggle(self) -> Self {
        match self {
            Self::PureBlack => Self::TerminalNative,
            Self::TerminalNative => Self::PureBlack,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PrefixPreset {
    CtrlSpace,
    CtrlB,
    CtrlA,
}

impl PrefixPreset {
    fn label(self) -> &'static str {
        match self {
            Self::CtrlSpace => "Ctrl+Space",
            Self::CtrlB => "Ctrl+B",
            Self::CtrlA => "Ctrl+A",
        }
    }

    fn config_value(self) -> &'static str {
        match self {
            Self::CtrlSpace => "ctrl+space",
            Self::CtrlB => "ctrl+b",
            Self::CtrlA => "ctrl+a",
        }
    }

    fn next(self) -> Self {
        match self {
            Self::CtrlSpace => Self::CtrlB,
            Self::CtrlB => Self::CtrlA,
            Self::CtrlA => Self::CtrlSpace,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::CtrlSpace => Self::CtrlA,
            Self::CtrlB => Self::CtrlSpace,
            Self::CtrlA => Self::CtrlB,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarWidthPreset {
    Roomy,
    #[allow(dead_code)] // Retained for preset parity and config tests.
    Compact,
}

impl SidebarWidthPreset {
    fn cols(self) -> u16 {
        match self {
            Self::Roomy => 48,
            Self::Compact => 36,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClaudeHookStatus {
    Linked,
    HasCustomStatusLine,
    NotLinked,
    NoConfigDir,
}

impl ClaudeHookStatus {
    fn inspect(config_dir: &Path) -> Self {
        let settings = config_dir.join("settings.json");
        if !settings.is_file() {
            return if config_dir.is_dir() {
                Self::NotLinked
            } else {
                Self::NoConfigDir
            };
        }
        let Ok(raw) = std::fs::read_to_string(&settings) else {
            return Self::NotLinked;
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return Self::NotLinked;
        };
        let Some(cmd) = extract_statusline_command(&json) else {
            return Self::NotLinked;
        };
        if cmd.contains("nucleonic-usage") || cmd.contains("herdr-usage") {
            Self::Linked
        } else {
            Self::HasCustomStatusLine
        }
    }

    fn short_label(self, will_link: bool) -> &'static str {
        match self {
            Self::Linked => "linked",
            Self::HasCustomStatusLine if will_link => "chains existing statusLine",
            Self::HasCustomStatusLine => "custom statusLine",
            Self::NotLinked | Self::NoConfigDir if will_link => "auto-link on save",
            Self::NotLinked | Self::NoConfigDir => "not linked",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ClaudeLinkOutcome {
    AlreadyLinked(PathBuf),
    Linked(PathBuf),
    Chained(PathBuf),
    Skipped(String),
}

impl ClaudeLinkOutcome {
    fn label(&self) -> String {
        match self {
            Self::AlreadyLinked(_) => "already linked".to_owned(),
            Self::Linked(_) => "linked statusLine hook".to_owned(),
            Self::Chained(_) => "chained with existing statusLine".to_owned(),
            Self::Skipped(reason) => format!("skipped ({reason})"),
        }
    }
}

fn extract_statusline_command(json: &serde_json::Value) -> Option<String> {
    let sl = json.get("statusLine")?;
    if let Some(s) = sl.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    sl.get("command")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn claude_status_hook_command(tag: Option<&str>) -> String {
    let usage_cmd = "\"$HOME/.local/bin/nucleonic-usage\"";
    match tag.map(str::trim).filter(|t| !t.is_empty()) {
        Some(tag) => {
            let safe: String = tag
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .take(8)
                .collect();
            if safe.is_empty() {
                format!("{usage_cmd} --claude-status")
            } else {
                format!("{usage_cmd} --claude-status {safe}")
            }
        }
        None => format!("{usage_cmd} --claude-status"),
    }
}

/// Safely install or chain `nucleonic-usage --claude-status` into `<config_dir>/settings.json`.
/// Always preserves unrelated keys and creates a timestamped backup before modifying.
fn link_claude_status_line_in_dir(
    config_dir: &Path,
    tag: Option<&str>,
) -> io::Result<ClaudeLinkOutcome> {
    let settings_path = config_dir.join("settings.json");
    let existed = settings_path.is_file();
    let mut root = if existed {
        let raw = std::fs::read_to_string(&settings_path)?;
        match serde_json::from_str::<serde_json::Value>(&raw) {
            Ok(serde_json::Value::Object(map)) => serde_json::Value::Object(map),
            Ok(_) | Err(_) => {
                return Ok(ClaudeLinkOutcome::Skipped(format!(
                    "{} is not a JSON object",
                    settings_path.display()
                )));
            }
        }
    } else {
        std::fs::create_dir_all(config_dir)?;
        serde_json::json!({})
    };

    let hook_cmd = claude_status_hook_command(tag);
    let existing = extract_statusline_command(&root);
    if let Some(cmd) = existing.as_deref() {
        if cmd.contains("nucleonic-usage") || cmd.contains("herdr-usage") {
            return Ok(ClaudeLinkOutcome::AlreadyLinked(settings_path));
        }
    }

    let (final_cmd, chained) = match existing {
        Some(prev) => {
            let inner = format!(
                "in=$(cat); printf '%s' \"$in\" | {hook_cmd}; printf '%s' \"$in\" | {prev}"
            );
            (format!("sh -c {}", shell_single_quote(&inner)), true)
        }
        None => (hook_cmd, false),
    };

    if existed {
        let _ = std::fs::copy(&settings_path, unique_backup_path(&settings_path));
    }
    if let Some(obj) = root.as_object_mut() {
        obj.insert(
            "statusLine".to_owned(),
            serde_json::json!({
                "type": "command",
                "command": final_cmd,
            }),
        );
    }
    let formatted = serde_json::to_string_pretty(&root).map_err(io::Error::other)?;
    let tmp = settings_path.with_extension(format!("json.tmp-{}", std::process::id()));
    std::fs::write(&tmp, format!("{formatted}\n"))?;
    std::fs::rename(&tmp, &settings_path)?;
    Ok(if chained {
        ClaudeLinkOutcome::Chained(settings_path)
    } else {
        ClaudeLinkOutcome::Linked(settings_path)
    })
}

fn default_claude_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".claude"))
}

fn detect_secondary_claude_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    for name in [".claude-2", ".claude2", ".claude-work", ".claude-personal"] {
        let cand = home.join(name);
        if cand.is_dir() {
            return Some(cand);
        }
    }
    None
}

fn expand_tilde_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(trimmed)
}

fn usage_dropin_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("NUCLEONIC_USAGE_CACHE_DIR") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed).join("usage.d"));
        }
    }
    std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/nucleonic/usage.d"))
}

fn write_sample_usage_dropin(provider: &str) -> io::Result<PathBuf> {
    let dir = usage_dropin_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "HOME is not set"))?;
    std::fs::create_dir_all(&dir)?;
    let safe: String = provider
        .trim()
        .to_ascii_lowercase()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    let name = if safe.is_empty() {
        "custom".to_owned()
    } else {
        safe
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let sample = serde_json::json!({
        "provider": name,
        "status": "ok",
        "checked_at": now,
        "windows": [
            { "minutes": 300, "used_percent": 25.0, "resets_at": now + 9000 },
            { "minutes": 10080, "used_percent": 40.0, "resets_at": now + 345_600 }
        ]
    });
    let target = dir.join(format!("{name}.json"));
    let body = serde_json::to_string_pretty(&sample).map_err(io::Error::other)?;
    std::fs::write(&target, format!("{body}\n"))?;
    Ok(target)
}

fn parse_ssh_config_hosts(content: &str, saved_targets: &[SavedSshEndpoint]) -> Vec<String> {
    let mut seen: HashSet<String> = saved_targets
        .iter()
        .flat_map(|ep| {
            let mut keys = vec![
                ep.target.to_ascii_lowercase(),
                ep.label.to_ascii_lowercase(),
            ];
            if let Some((_, host)) = ep.target.rsplit_once('@') {
                keys.push(host.to_ascii_lowercase());
            }
            keys
        })
        .collect();
    let mut hosts = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        let mut parts = line.split_whitespace();
        let Some(keyword) = parts.next() else {
            continue;
        };
        if !keyword.eq_ignore_ascii_case("host") {
            continue;
        }
        for alias in parts {
            let lower = alias.to_ascii_lowercase();
            if alias.is_empty()
                || alias.starts_with('!')
                || alias.starts_with('-')
                || alias.contains('*')
                || alias.contains('?')
                || matches!(
                    lower.as_str(),
                    "github.com"
                        | "ssh.github.com"
                        | "gitlab.com"
                        | "bitbucket.org"
                        | "codeberg.org"
                        | "git.sr.ht"
                        | "localhost"
                )
            {
                continue;
            }
            if seen.insert(lower) {
                hosts.push(alias.to_owned());
            }
        }
    }
    hosts
}

fn discover_ssh_config_hosts(saved: &[SavedSshEndpoint]) -> Vec<String> {
    let Some(home) = std::env::var_os("HOME") else {
        return Vec::new();
    };
    let path = PathBuf::from(home).join(".ssh/config");
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_ssh_config_hosts(&content, saved)
}

fn suggest_machine_label(target: &str) -> String {
    let host = target
        .strip_prefix("ssh://")
        .unwrap_or(target)
        .rsplit_once('@')
        .map_or(target, |(_, h)| h)
        .split(':')
        .next()
        .unwrap_or(target)
        .split('.')
        .next()
        .unwrap_or(target)
        .trim();
    if host.is_empty() {
        return "Remote".to_owned();
    }
    let mut chars = host.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() => {
            format!("{}{}", first.to_ascii_uppercase(), chars.as_str())
        }
        _ => host.to_owned(),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DetectedAgents {
    claude: bool,
    codex: bool,
    antigravity: bool,
    opencode: bool,
    cursor: bool,
}

impl DetectedAgents {
    fn detect() -> Self {
        Self {
            claude: has_cli("claude"),
            codex: has_cli("codex"),
            antigravity: has_cli("agy"),
            opencode: has_cli("opencode"),
            cursor: has_cli("cursor-agent") || has_cli("cursor"),
        }
    }

    fn summary(&self) -> Vec<(&'static str, &'static str, Color)> {
        let mut out = Vec::new();
        if self.claude {
            out.push(("◆", "claude", CLAUDE_COL));
        }
        if self.codex {
            out.push(("◇", "codex", CODEX_COL));
        }
        if self.antigravity {
            out.push(("✦", "agy", AGY_COL));
        }
        if self.opencode {
            out.push(("◈", "opencode", OPENCODE_COL));
        }
        if self.cursor {
            out.push(("▸", "cursor", CURSOR_COL));
        }
        out
    }
}

fn has_cli(name: &str) -> bool {
    if let Some(home) = std::env::var_os("HOME") {
        let local = Path::new(&home).join(".local/bin").join(name);
        if local.is_file() {
            return true;
        }
    }
    std::env::var_os("PATH")
        .is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(name).is_file()))
}

#[derive(Clone, Debug)]
struct SetupOptions {
    theme: ThemePreset,
    agent_first: bool,
    prefix: PrefixPreset,
    usage_panel: bool,
    usage_claude: bool,
    link_claude_hook: bool,
    claude_hook_status: ClaudeHookStatus,
    claude_second_enabled: bool,
    claude_second_dir: String,
    usage_codex: bool,
    usage_antigravity: bool,
    usage_opencode: bool,
    desktop_toasts: bool,
    confirm_close: bool,
    sidebar_width: SidebarWidthPreset,
    detected: DetectedAgents,
}

impl SetupOptions {
    fn from_detected(detected: DetectedAgents) -> Self {
        let any_usage =
            detected.claude || detected.codex || detected.antigravity || detected.opencode;
        let claude_status = if cfg!(test) {
            ClaudeHookStatus::NotLinked
        } else {
            default_claude_dir()
                .map(|dir| ClaudeHookStatus::inspect(&dir))
                .unwrap_or(ClaudeHookStatus::NoConfigDir)
        };
        let second_dir = if cfg!(test) {
            None
        } else {
            detect_secondary_claude_dir()
        };
        let claude_enabled = detected.claude || !any_usage;
        let link_claude_hook = detected.claude
            || matches!(
                claude_status,
                ClaudeHookStatus::Linked
                    | ClaudeHookStatus::HasCustomStatusLine
                    | ClaudeHookStatus::NotLinked
            );
        Self {
            theme: ThemePreset::PureBlack,
            agent_first: true,
            prefix: PrefixPreset::CtrlSpace,
            usage_panel: true,
            usage_claude: claude_enabled,
            link_claude_hook,
            claude_hook_status: claude_status,
            claude_second_enabled: second_dir.is_some(),
            claude_second_dir: second_dir
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| "~/.claude-2".to_owned()),
            usage_codex: detected.codex || !any_usage,
            usage_antigravity: detected.antigravity,
            usage_opencode: detected.opencode,
            desktop_toasts: true,
            confirm_close: true,
            sidebar_width: SidebarWidthPreset::Roomy,
            detected,
        }
    }

    fn selected_usage_providers(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.usage_claude {
            out.push("claude");
        }
        if self.usage_codex {
            out.push("codex");
        }
        if self.usage_antigravity {
            out.push("antigravity");
        }
        if self.usage_opencode {
            out.push("opencode");
        }
        out
    }

    fn render_config_toml(&self) -> String {
        let mut out = String::new();
        out.push_str("# Nucleonic configuration (built on Herdr)\n");
        out.push_str("# Generated by `nucleonic setup`. Edit freely.\n\n");
        out.push_str("onboarding = false\n\n");

        out.push_str("[theme]\n");
        out.push_str("name = \"terminal\"\n\n");
        if self.theme == ThemePreset::PureBlack {
            out.push_str("[theme.custom]\n");
            out.push_str("# Pure-black canvas: colour belongs to status and provider icons.\n");
            out.push_str("panel_bg = \"#000000\"\n");
            out.push_str("sidebar_bg = \"#000000\"\n");
            out.push_str("active_row_bg = \"#161618\"\n");
            out.push_str("selection_bg = \"#26262a\"\n");
            out.push_str("surface0 = \"#1b1b1d\"\n");
            out.push_str("surface1 = \"#29292c\"\n");
            out.push_str("surface_dim = \"#242426\"\n");
            out.push_str("mauve = \"#b6b6b4\"\n");
            out.push_str("accent = \"#9a9a9e\"\n");
            out.push_str("text = \"#e2e2e0\"\n");
            out.push_str("subtext0 = \"#b6b6b4\"\n");
            out.push_str("overlay0 = \"#949494\"\n");
            out.push_str("overlay1 = \"#bcbcbc\"\n");
            out.push_str("blue = \"#e2e2e0\"\n");
            out.push_str("green = \"#98bf86\"\n");
            out.push_str("yellow = \"#e2b964\"\n");
            out.push_str("red = \"#ec7a70\"\n");
            out.push_str("teal = \"#7fb5b5\"\n");
            out.push_str("peach = \"#da987b\"\n\n");
        }

        out.push_str("[terminal]\n");
        out.push_str("new_cwd = \"follow\"\n\n");

        out.push_str("[keys]\n");
        out.push_str(&format!("prefix = \"{}\"\n", self.prefix.config_value()));
        out.push_str("reload_config = \"prefix+q\"\n");
        out.push_str("help = \"prefix+?\"\n");
        out.push_str("detach = \"prefix+d\"\n");
        out.push_str("copy_mode = \"prefix+[\"\n");
        out.push_str("split_horizontal = [\"prefix+h\", \"alt+enter\"]\n");
        out.push_str("split_vertical = [\"prefix+v\", \"alt+shift+enter\"]\n");
        out.push_str("close_pane = [\"prefix+x\", \"alt+esc\"]\n");
        out.push_str("close_workspace = [\"prefix+shift+k\", \"alt+w\"]\n");
        out.push_str("zoom = \"prefix+z\"\n");
        out.push_str("last_pane = \"prefix+;\"\n");
        out.push_str("previous_agent = \"alt+up\"\n");
        out.push_str("next_agent = \"alt+down\"\n");
        out.push_str("focus_agent = \"alt+1..9\"\n");
        out.push_str("goto = [\"prefix+g\", \"alt+k\"]\n");
        out.push_str("toggle_sidebar = [\"prefix+b\", \"alt+backslash\"]\n\n");

        out.push_str("[[keys.command]]\n");
        out.push_str("key = [\"ctrl+n\", \"alt+n\"]\n");
        out.push_str("type = \"popup\"\n");
        out.push_str("command = \"$HOME/.local/bin/nucleonic-launch\"\n");
        out.push_str("width = \"54%\"\n");
        out.push_str("height = \"44%\"\n\n");

        out.push_str("[[keys.command]]\n");
        out.push_str("key = [\"alt+u\"]\n");
        out.push_str("type = \"popup\"\n");
        out.push_str("command = \"$HOME/.local/bin/nucleonic-telemetry\"\n");
        out.push_str("width = \"98%\"\n");
        out.push_str("height = \"96%\"\n\n");

        out.push_str("[ui]\n");
        out.push_str("hide_tab_bar_when_single_tab = true\n");
        out.push_str("accent = \"#9a9a9e\"\n");
        out.push_str("agent_panel_sort = \"priority\"\n");
        out.push_str("agent_panel_scope = \"all\"\n");
        out.push_str("status_indicators = \"symbols\"\n");
        out.push_str("pane_gaps = false\n");
        out.push_str("pane_outer_borders = false\n");
        out.push_str("pane_scrollbars = false\n");
        out.push_str(&format!("confirm_close = {}\n", self.confirm_close));
        out.push_str("prompt_new_tab_name = false\n");
        out.push_str("mouse_capture = true\n");
        out.push_str(&format!("sidebar_width = {}\n", self.sidebar_width.cols()));
        out.push_str("sidebar_max_width = 60\n\n");

        out.push_str("[ui.sidebar.spaces]\n");
        out.push_str("rows = [[\"state_icon\", \"workspace\"]]\n\n");

        out.push_str("[ui.sidebar.agents]\n");
        out.push_str("row_gap = 1\n");
        out.push_str("rows = [\n");
        out.push_str("  [\"state_icon\", \"$session_title\"],\n");
        out.push_str("  [\n");
        out.push_str("    { token = \"state_text\", bold = false, rules = [{ equals = \"needs me\", fg = \"#ec7a70\", bold = false }, { equals = \"done\", fg = \"#98bf86\" }, { equals = \"working\", fg = \"#b6b6b4\" }, { equals = \"idle\", hide = true }, { equals = \"unknown\", hide = true }] },\n");
        out.push_str("    { token = \"$agent_icon\", fg = \"#b6b6b4\" },\n");
        out.push_str("  ],\n");
        out.push_str("  [\n");
        out.push_str("    { token = \"$pr\", fg = \"#ec7a70\", bold = false },\n");
        out.push_str("  ],\n");
        out.push_str("]\n\n");

        out.push_str("[ui.toast]\n");
        out.push_str(&format!(
            "delivery = \"{}\"\n",
            if self.desktop_toasts { "system" } else { "off" }
        ));
        out.push_str("delay_seconds = 3\n");
        out
    }

    #[cfg(unix)]
    fn render_wrapper_script(&self, binary: &Path) -> String {
        let mut settings = String::new();
        if self.agent_first {
            settings.push_str("export NUCLEONIC_AGENT_FIRST_SIDEBAR=1\n");
        }
        if self.usage_panel {
            let providers = self.selected_usage_providers().join(",");
            if !providers.is_empty() {
                settings.push_str(&format!("export NUCLEONIC_USAGE_PROVIDERS='{providers}'\n"));
            }
        }
        super::nucleonic_install::render_wrapper(
            &settings,
            &shell_single_quote(&binary.to_string_lossy()),
        )
    }
}

#[cfg(unix)]
fn shell_single_quote(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('\'');
    for ch in raw.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn unique_backup_path(path: &Path) -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "backup".to_string());
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let base = parent.join(format!("{file_name}.bak-{stamp}"));
    if !base.exists() {
        return base;
    }
    for n in 1u32..=9999 {
        let candidate = parent.join(format!("{file_name}.bak-{stamp}-{n}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    base
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SetupStep {
    Welcome,
    Customize,
    Accounts,
    Machines,
    Preview,
    Ready,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TuneRow {
    Canvas,
    Prefix,
    UsagePanel,
    Accounts,
    Machines,
    DesktopToasts,
}

impl TuneRow {
    fn label(self) -> &'static str {
        match self {
            Self::Canvas => "Canvas",
            Self::Prefix => "Prefix key",
            Self::UsagePanel => "Usage bar",
            Self::Accounts => "Usage accounts",
            Self::Machines => "Machines",
            Self::DesktopToasts => "Desktop toasts",
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::Canvas => "Pure black puts colour exclusively on agent status and brand glyphs.",
            Self::Prefix => "Ctrl+Space avoids conflicting with Claude Code's Ctrl+B shortcut.",
            Self::UsagePanel => {
                "Shows calm 5h & 7-day quota bars with pacing ticks in the sidebar."
            }
            Self::Accounts => {
                "Press Enter to link Claude Code, a 2nd Claude account, Codex, or custom drop-ins."
            }
            Self::Machines => {
                "Press Enter to link remote Linux/Mac SSH hosts into the same unified sidebar."
            }
            Self::DesktopToasts => {
                "Clickable OS notifications when a background agent finishes or needs you."
            }
        }
    }

    fn step(self, opt: &mut SetupOptions, forward: bool) {
        match self {
            Self::Canvas => opt.theme = opt.theme.toggle(),
            Self::Prefix => {
                opt.prefix = if forward {
                    opt.prefix.next()
                } else {
                    opt.prefix.prev()
                };
            }
            Self::UsagePanel => opt.usage_panel = !opt.usage_panel,
            Self::Accounts | Self::Machines => {}
            Self::DesktopToasts => opt.desktop_toasts = !opt.desktop_toasts,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AccountRow {
    ClaudePrimary,
    ClaudeHook,
    ClaudeSecond,
    Codex,
    Antigravity,
    OpenCode,
}

impl AccountRow {
    const ALL: &[Self] = &[
        Self::ClaudePrimary,
        Self::ClaudeHook,
        Self::ClaudeSecond,
        Self::Codex,
        Self::Antigravity,
        Self::OpenCode,
    ];
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MachineEntry {
    Saved(SavedSshEndpoint),
    SshHost(String),
    AddManual,
}

#[derive(Clone, Debug, Default)]
struct ManualMachineForm {
    active: bool,
    target: String,
    label: String,
    /// `0` = target input, `1` = label input.
    field: usize,
}

struct PendingMachineAdd {
    target: String,
    label: String,
}

struct ApplySummary {
    config_path: PathBuf,
    backup_path: Option<PathBuf>,
    wrapper_path: Option<PathBuf>,
    claude_primary: Option<ClaudeLinkOutcome>,
    claude_secondary: Option<ClaudeLinkOutcome>,
    saved_machines: usize,
    #[cfg(unix)]
    steps: Vec<super::nucleonic_install::StepReport>,
}

fn apply_setup(opt: &SetupOptions, saved_machines: usize) -> io::Result<ApplySummary> {
    let config_path = crate::config::config_path();
    if let Some(parent) = config_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let backup_path = if config_path.exists() {
        let backup = unique_backup_path(&config_path);
        std::fs::copy(&config_path, &backup)?;
        Some(backup)
    } else {
        None
    };
    std::fs::write(&config_path, opt.render_config_toml())?;

    let mut claude_primary = None;
    let mut claude_secondary = None;
    if opt.usage_panel && opt.usage_claude && opt.link_claude_hook {
        let primary_tag = opt.claude_second_enabled.then_some("1");
        if let Some(dir) = default_claude_dir() {
            claude_primary = Some(link_claude_status_line_in_dir(&dir, primary_tag)?);
        }
        if opt.claude_second_enabled && !opt.claude_second_dir.trim().is_empty() {
            let dir2 = expand_tilde_path(&opt.claude_second_dir);
            claude_secondary = Some(link_claude_status_line_in_dir(&dir2, Some("2"))?);
        }
    }

    #[cfg(unix)]
    let mut wrapper_path = None;
    #[cfg(not(unix))]
    let wrapper_path = None;
    #[cfg(unix)]
    if let Some(home) = std::env::var_os("HOME") {
        let bin_dir = Path::new(&home).join(".local/bin");
        if std::fs::create_dir_all(&bin_dir).is_ok() {
            let wrapper = bin_dir.join("nucleonic");
            if wrapper.exists() {
                let _ = std::fs::copy(&wrapper, unique_backup_path(&wrapper));
            }
            let current_exe = std::env::current_exe().unwrap_or_else(|_| bin_dir.join("herdr"));
            if std::fs::write(&wrapper, opt.render_wrapper_script(&current_exe)).is_ok() {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755));
                wrapper_path = Some(wrapper);
            }
        }
    }

    #[cfg(unix)]
    let steps = super::nucleonic_install::install_all(
        &super::nucleonic_install::InstallPaths::from_env()?,
        (
            opt.detected.claude,
            opt.detected.codex,
            opt.detected.antigravity,
            opt.detected.opencode,
        ),
        has_cli("ghostty") || Path::new("/Applications/Ghostty.app").is_dir(),
        unique_backup_path,
    );

    Ok(ApplySummary {
        config_path,
        backup_path,
        wrapper_path,
        claude_primary,
        claude_secondary,
        saved_machines,
        #[cfg(unix)]
        steps,
    })
}

#[derive(Default)]
struct HitTargets {
    welcome_start: Rect,
    welcome_customize: Rect,
    welcome_machines: Rect,
    tune_rows: Vec<(Rect, TuneRow)>,
    tune_apply: Rect,
    tune_preview: Rect,
    account_rows: Vec<(Rect, usize)>,
    machine_rows: Vec<(Rect, usize)>,
}

struct SetupScreen {
    options: SetupOptions,
    step: SetupStep,
    return_step: SetupStep,
    welcome_choice: usize,
    tune_selected: usize,
    account_selected: usize,
    editing_second_claude: bool,
    saved_machines: Vec<SavedSshEndpoint>,
    ssh_hosts: Vec<String>,
    machine_selected: usize,
    manual_machine: ManualMachineForm,
    pending_machine_add: Option<PendingMachineAdd>,
    status_note: Option<String>,
    done: Option<ApplySummary>,
    error: Option<String>,
    hits: HitTargets,
}

impl SetupScreen {
    fn new(
        options: SetupOptions,
        saved_machines: Vec<SavedSshEndpoint>,
        ssh_hosts: Vec<String>,
    ) -> Self {
        Self {
            options,
            step: SetupStep::Welcome,
            return_step: SetupStep::Customize,
            welcome_choice: 0,
            tune_selected: 0,
            account_selected: 0,
            editing_second_claude: false,
            saved_machines,
            ssh_hosts,
            machine_selected: 0,
            manual_machine: ManualMachineForm::default(),
            pending_machine_add: None,
            status_note: None,
            done: None,
            error: None,
            hits: HitTargets::default(),
        }
    }

    fn reload_machines(&mut self) {
        self.saved_machines = EndpointCatalog::load_profiles().unwrap_or_default();
        self.ssh_hosts = discover_ssh_config_hosts(&self.saved_machines);
        let max_idx = self.machine_entries().len().saturating_sub(1);
        self.machine_selected = self.machine_selected.min(max_idx);
        if let Some(done) = self.done.as_mut() {
            done.saved_machines = self.saved_machines.len();
        }
    }

    fn tune_rows(&self) -> Vec<TuneRow> {
        let mut rows = vec![TuneRow::Canvas, TuneRow::Prefix, TuneRow::UsagePanel];
        if self.options.usage_panel {
            rows.push(TuneRow::Accounts);
        }
        rows.push(TuneRow::Machines);
        rows.push(TuneRow::DesktopToasts);
        rows
    }

    fn machine_entries(&self) -> Vec<MachineEntry> {
        let mut entries = Vec::new();
        for profile in &self.saved_machines {
            entries.push(MachineEntry::Saved(profile.clone()));
        }
        for alias in &self.ssh_hosts {
            entries.push(MachineEntry::SshHost(alias.clone()));
        }
        entries.push(MachineEntry::AddManual);
        entries
    }

    fn apply_now(&mut self) {
        match apply_setup(&self.options, self.saved_machines.len()) {
            Ok(summary) => {
                if let Some(dir) = default_claude_dir() {
                    self.options.claude_hook_status = ClaudeHookStatus::inspect(&dir);
                }
                self.done = Some(summary);
                self.step = SetupStep::Ready;
                self.error = None;
            }
            Err(err) => {
                self.error = Some(format!("could not write config: {err}"));
            }
        }
    }

    fn centered_column(area: Rect, max_width: u16) -> Rect {
        let w = area
            .width
            .saturating_sub(4)
            .min(max_width)
            .max(20.min(area.width));
        let x = area.x + area.width.saturating_sub(w) / 2;
        Rect::new(x, area.y, w, area.height)
    }

    fn render(&mut self, area: Rect, buf: &mut Buffer) {
        self.hits = HitTargets::default();
        Clear.render(area, buf);
        buf.set_style(area, Style::default().bg(BG).fg(TEXT));

        match self.step {
            SetupStep::Welcome => self.render_welcome(area, buf),
            SetupStep::Customize => self.render_customize(area, buf),
            SetupStep::Accounts => self.render_accounts(area, buf),
            SetupStep::Machines => self.render_machines(area, buf),
            SetupStep::Preview => self.render_preview(area, buf),
            SetupStep::Ready => self.render_ready(area, buf),
        }
    }

    fn render_welcome(&mut self, area: Rect, buf: &mut Buffer) {
        let col = Self::centered_column(area, 68);

        let content_h = 16;
        let top_pad = area
            .height
            .saturating_sub(content_h + 2)
            .checked_div(2)
            .unwrap_or(0);
        let mut y = area.y + top_pad;

        Paragraph::new(Line::from(Span::styled(
            "N U C L E O N I C",
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
        )))
        .alignment(Alignment::Center)
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 1;

        Paragraph::new(Line::from(Span::styled(
            "calm terminal cockpit for coding agents",
            Style::default().fg(MUTED),
        )))
        .alignment(Alignment::Center)
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 2;

        let rule_w = col.width.saturating_sub(8).min(52) as usize;
        Paragraph::new(Line::from(Span::styled(
            "─".repeat(rule_w),
            Style::default().fg(HAIRLINE),
        )))
        .alignment(Alignment::Center)
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 1;

        let env_line = self.detected_summary_line();
        Paragraph::new(env_line)
            .alignment(Alignment::Center)
            .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 2;

        let action_w = col.width.min(56);
        let action_x = col.x + col.width.saturating_sub(action_w) / 2;

        // 0. Start with recommended defaults
        let start_rect = Rect::new(action_x, y, action_w, 2);
        self.hits.welcome_start = start_rect;
        let start_sel = self.welcome_choice == 0;
        if start_sel {
            buf.set_style(start_rect, Style::default().bg(ACTIVE_BG));
        }
        let defaults_sub = if self.options.link_claude_hook && self.options.usage_claude {
            "   pure black · ctrl+space · usage & Claude hook linked"
        } else {
            "   pure black · agent-first · ctrl+space · usage"
        };
        let start_lines = vec![
            Line::from(vec![
                Span::styled(
                    if start_sel { " ▎ " } else { "   " },
                    Style::default().fg(SAGE),
                ),
                Span::styled(
                    "↵  ",
                    Style::default()
                        .fg(if start_sel { SAGE } else { MUTED })
                        .add_modifier(Modifier::BOLD),
                ),
                Span::styled(
                    "Start with recommended defaults",
                    Style::default()
                        .fg(if start_sel { TEXT } else { SUBTEXT })
                        .add_modifier(if start_sel {
                            Modifier::BOLD
                        } else {
                            Modifier::empty()
                        }),
                ),
            ]),
            Line::from(vec![
                Span::styled(
                    if start_sel { " ▎ " } else { "   " },
                    Style::default().fg(SAGE_DIM),
                ),
                Span::styled(defaults_sub, Style::default().fg(MUTED)),
            ]),
        ];
        Paragraph::new(start_lines).render(start_rect, buf);
        y += 3;

        // 1. Customize
        let cust_rect = Rect::new(action_x, y, action_w, 1);
        self.hits.welcome_customize = cust_rect;
        let cust_sel = self.welcome_choice == 1;
        if cust_sel {
            buf.set_style(cust_rect, Style::default().bg(ACTIVE_BG));
        }
        Paragraph::new(Line::from(vec![
            Span::styled(
                if cust_sel { " ▎ " } else { "   " },
                Style::default().fg(SAGE),
            ),
            Span::styled(
                "⇥  ",
                Style::default().fg(if cust_sel { TEXT } else { MUTED }),
            ),
            Span::styled(
                "Customize",
                Style::default()
                    .fg(if cust_sel { TEXT } else { SUBTEXT })
                    .add_modifier(if cust_sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
            Span::styled(
                "   canvas, prefix, usage accounts & toasts",
                Style::default().fg(MUTED),
            ),
        ]))
        .render(cust_rect, buf);
        y += 2;

        // 2. Link remote machines
        let mach_rect = Rect::new(action_x, y, action_w, 1);
        self.hits.welcome_machines = mach_rect;
        let mach_sel = self.welcome_choice == 2;
        if mach_sel {
            buf.set_style(mach_rect, Style::default().bg(ACTIVE_BG));
        }
        let mach_hint = if !self.saved_machines.is_empty() {
            format!(
                "   {} linked · add or manage SSH hosts",
                self.saved_machines.len()
            )
        } else if !self.ssh_hosts.is_empty() {
            format!(
                "   {} SSH {} found in ~/.ssh/config",
                self.ssh_hosts.len(),
                if self.ssh_hosts.len() == 1 {
                    "host"
                } else {
                    "hosts"
                }
            )
        } else {
            "   connect Linux/Mac SSH workers (optional)".to_owned()
        };
        Paragraph::new(Line::from(vec![
            Span::styled(
                if mach_sel { " ▎ " } else { "   " },
                Style::default().fg(SAGE),
            ),
            Span::styled(
                "m  ",
                Style::default().fg(if mach_sel { TEXT } else { MUTED }),
            ),
            Span::styled(
                "Machines",
                Style::default()
                    .fg(if mach_sel { TEXT } else { SUBTEXT })
                    .add_modifier(if mach_sel {
                        Modifier::BOLD
                    } else {
                        Modifier::empty()
                    }),
            ),
            Span::styled(mach_hint, Style::default().fg(MUTED)),
        ]))
        .render(mach_rect, buf);
        y += 2;

        if let Some(err) = &self.error {
            Paragraph::new(Line::from(Span::styled(
                err.as_str(),
                Style::default().fg(RED),
            )))
            .alignment(Alignment::Center)
            .render(Rect::new(col.x, y, col.width, 1), buf);
        }

        if area.height >= 4 {
            let footer_y = area.bottom().saturating_sub(2);
            let footer = Line::from(vec![
                Span::styled("↵ ", Style::default().fg(SAGE).add_modifier(Modifier::BOLD)),
                Span::styled("start   ", Style::default().fg(MUTED)),
                Span::styled("tab ", Style::default().fg(SUBTEXT)),
                Span::styled("customize   ", Style::default().fg(MUTED)),
                Span::styled("m ", Style::default().fg(SUBTEXT)),
                Span::styled("machines   ", Style::default().fg(MUTED)),
                Span::styled("esc ", Style::default().fg(SUBTEXT)),
                Span::styled("quit", Style::default().fg(MUTED)),
            ]);
            Paragraph::new(footer)
                .alignment(Alignment::Center)
                .render(Rect::new(col.x, footer_y, col.width, 1), buf);
        }
    }

    fn render_customize(&mut self, area: Rect, buf: &mut Buffer) {
        let col = Self::centered_column(area, 68);
        let rows = self.tune_rows();
        let selected = self.tune_selected.min(rows.len().saturating_sub(1));

        let content_h = (rows.len() as u16) * 2 + 10;
        let top_pad = area
            .height
            .saturating_sub(content_h + 2)
            .checked_div(2)
            .unwrap_or(0);
        let mut y = area.y + top_pad;

        let left_hdr = Line::from(vec![
            Span::styled(
                "N U C L E O N I C",
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
            Span::styled("   setup", Style::default().fg(MUTED)),
        ]);
        let right_hdr = Line::from(vec![
            Span::styled("○ ", Style::default().fg(HAIRLINE)),
            Span::styled("● ", Style::default().fg(SAGE)),
            Span::styled("○", Style::default().fg(HAIRLINE)),
        ]);
        Paragraph::new(left_hdr).render(Rect::new(col.x, y, col.width, 1), buf);
        Paragraph::new(right_hdr)
            .alignment(Alignment::Right)
            .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 1;

        Paragraph::new(Line::from(Span::styled(
            "─".repeat(col.width as usize),
            Style::default().fg(HAIRLINE),
        )))
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 2;

        for (idx, row) in rows.iter().copied().enumerate() {
            let is_sel = idx == selected;
            let row_rect = Rect::new(col.x, y, col.width, 1);
            self.hits.tune_rows.push((row_rect, row));
            if is_sel {
                buf.set_style(row_rect, Style::default().bg(ACTIVE_BG));
            }
            let rail = if is_sel {
                Span::styled(" ▎ ", Style::default().fg(SAGE))
            } else {
                Span::raw("   ")
            };
            let label_style = if is_sel {
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(SUBTEXT)
            };

            let mut spans = vec![
                rail,
                Span::styled(format!("{:<16}", row.label()), label_style),
            ];
            spans.extend(self.tune_row_value_spans(row, is_sel));
            Paragraph::new(Line::from(spans)).render(row_rect, buf);
            y += 2;
        }

        if let Some(current) = rows.get(selected).copied() {
            Paragraph::new(Line::from(vec![
                Span::raw("   "),
                Span::styled(current.help(), Style::default().fg(MUTED)),
            ]))
            .render(Rect::new(col.x, y, col.width, 1), buf);
            y += 2;
        }

        let apply_rect = Rect::new(col.x, y, 22.min(col.width), 1);
        let preview_rect = Rect::new(col.x + 24, y, 18.min(col.width.saturating_sub(24)), 1);
        self.hits.tune_apply = apply_rect;
        self.hits.tune_preview = preview_rect;

        Paragraph::new(Line::from(vec![
            Span::raw("   "),
            Span::styled("s ", Style::default().fg(SAGE).add_modifier(Modifier::BOLD)),
            Span::styled(
                "Apply & save",
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
        ]))
        .render(apply_rect, buf);

        if preview_rect.width >= 10 {
            Paragraph::new(Line::from(vec![
                Span::styled(
                    "p ",
                    Style::default().fg(SUBTEXT).add_modifier(Modifier::BOLD),
                ),
                Span::styled("live preview", Style::default().fg(MUTED)),
            ]))
            .render(preview_rect, buf);
        }
        y += 1;

        if let Some(err) = &self.error {
            Paragraph::new(Line::from(vec![
                Span::raw("   "),
                Span::styled(err.as_str(), Style::default().fg(RED)),
            ]))
            .render(Rect::new(col.x, y + 1, col.width, 1), buf);
        }

        if area.height >= 4 {
            let footer_y = area.bottom().saturating_sub(2);
            let footer = Line::from(vec![
                Span::styled("↑↓ ", Style::default().fg(SUBTEXT)),
                Span::styled("move   ", Style::default().fg(MUTED)),
                Span::styled("←→ / space ", Style::default().fg(SUBTEXT)),
                Span::styled("change   ", Style::default().fg(MUTED)),
                Span::styled("p ", Style::default().fg(SUBTEXT)),
                Span::styled("preview   ", Style::default().fg(MUTED)),
                Span::styled(
                    "s / ↵ ",
                    Style::default().fg(SAGE).add_modifier(Modifier::BOLD),
                ),
                Span::styled("save   ", Style::default().fg(MUTED)),
                Span::styled("esc ", Style::default().fg(SUBTEXT)),
                Span::styled("back", Style::default().fg(MUTED)),
            ]);
            Paragraph::new(footer)
                .alignment(Alignment::Center)
                .render(Rect::new(col.x, footer_y, col.width, 1), buf);
        }
    }

    fn tune_row_value_spans(&self, row: TuneRow, is_sel: bool) -> Vec<Span<'static>> {
        let on_style = Style::default()
            .fg(if is_sel { TEXT } else { SUBTEXT })
            .add_modifier(if is_sel {
                Modifier::BOLD
            } else {
                Modifier::empty()
            });
        let off_style = Style::default().fg(MUTED);
        let sep = Span::styled("  ·  ", Style::default().fg(HAIRLINE));

        match row {
            TuneRow::Canvas => {
                let pb = self.options.theme == ThemePreset::PureBlack;
                vec![
                    Span::styled(
                        if pb {
                            "● Pure black"
                        } else {
                            "○ Pure black"
                        },
                        if pb { on_style } else { off_style },
                    ),
                    sep,
                    Span::styled(
                        if !pb { "● Terminal" } else { "○ Terminal" },
                        if !pb { on_style } else { off_style },
                    ),
                ]
            }
            TuneRow::Prefix => {
                let presets = [
                    PrefixPreset::CtrlSpace,
                    PrefixPreset::CtrlB,
                    PrefixPreset::CtrlA,
                ];
                let mut out = Vec::new();
                for (i, preset) in presets.iter().copied().enumerate() {
                    if i > 0 {
                        out.push(Span::styled("  ", Style::default()));
                    }
                    let active = self.options.prefix == preset;
                    let prefix_dot = if active { "● " } else { "○ " };
                    out.push(Span::styled(
                        format!("{prefix_dot}{}", preset.label()),
                        if active { on_style } else { off_style },
                    ));
                }
                out
            }
            TuneRow::UsagePanel => {
                let on = self.options.usage_panel;
                vec![
                    Span::styled(
                        if on { "● On" } else { "○ On" },
                        if on {
                            Style::default().fg(SAGE).add_modifier(Modifier::BOLD)
                        } else {
                            off_style
                        },
                    ),
                    sep,
                    Span::styled(
                        if !on { "● Off" } else { "○ Off" },
                        if !on { on_style } else { off_style },
                    ),
                ]
            }
            TuneRow::Accounts => {
                let mut out = Vec::new();
                let mut any = false;
                let chips = [
                    (
                        "◆",
                        if self.options.claude_second_enabled {
                            "claude×2"
                        } else {
                            "claude"
                        },
                        CLAUDE_COL,
                        self.options.usage_claude,
                    ),
                    ("◇", "codex", CODEX_COL, self.options.usage_codex),
                    ("✦", "agy", AGY_COL, self.options.usage_antigravity),
                    ("◈", "opencode", OPENCODE_COL, self.options.usage_opencode),
                ];
                for (glyph, name, color, enabled) in chips {
                    if !enabled {
                        continue;
                    }
                    if any {
                        out.push(Span::raw("  "));
                    }
                    any = true;
                    out.push(Span::styled(glyph, Style::default().fg(color)));
                    out.push(Span::styled(format!(" {name}"), on_style));
                }
                if !any {
                    out.push(Span::styled("none selected", off_style));
                }
                out.push(Span::styled("   ▸ configure", Style::default().fg(MUTED)));
                out
            }
            TuneRow::Machines => {
                if !self.saved_machines.is_empty() {
                    let names: Vec<&str> = self
                        .saved_machines
                        .iter()
                        .take(3)
                        .map(|m| m.label.as_str())
                        .collect();
                    let extra = if self.saved_machines.len() > 3 {
                        format!(" +{}", self.saved_machines.len() - 3)
                    } else {
                        String::new()
                    };
                    vec![
                        Span::styled("● ", Style::default().fg(SAGE)),
                        Span::styled(format!("Local + {}{extra}", names.join(", ")), on_style),
                        Span::styled("   ▸ manage", Style::default().fg(MUTED)),
                    ]
                } else if !self.ssh_hosts.is_empty() {
                    vec![
                        Span::styled("Local only", on_style),
                        Span::styled(
                            format!(
                                "  ·  {} SSH {} found   ▸ link",
                                self.ssh_hosts.len(),
                                if self.ssh_hosts.len() == 1 {
                                    "host"
                                } else {
                                    "hosts"
                                }
                            ),
                            Style::default().fg(MUTED),
                        ),
                    ]
                } else {
                    vec![
                        Span::styled("Local only", on_style),
                        Span::styled("   ▸ add SSH host", Style::default().fg(MUTED)),
                    ]
                }
            }
            TuneRow::DesktopToasts => {
                let on = self.options.desktop_toasts;
                vec![
                    Span::styled(
                        if on { "● On" } else { "○ On" },
                        if on {
                            Style::default().fg(SAGE).add_modifier(Modifier::BOLD)
                        } else {
                            off_style
                        },
                    ),
                    sep,
                    Span::styled(
                        if !on { "● Off" } else { "○ Off" },
                        if !on { on_style } else { off_style },
                    ),
                ]
            }
        }
    }

    fn render_accounts(&mut self, area: Rect, buf: &mut Buffer) {
        let col = Self::centered_column(area, 72);
        let content_h = 18;
        let top_pad = area
            .height
            .saturating_sub(content_h + 2)
            .checked_div(2)
            .unwrap_or(0);
        let mut y = area.y + top_pad;

        Paragraph::new(Line::from(vec![
            Span::styled(
                "usage accounts",
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "   link your CLIs to the sidebar usage bar",
                Style::default().fg(MUTED),
            ),
        ]))
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 1;

        Paragraph::new(Line::from(Span::styled(
            "─".repeat(col.width as usize),
            Style::default().fg(HAIRLINE),
        )))
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 2;

        let rows = AccountRow::ALL;
        let selected = self.account_selected.min(rows.len().saturating_sub(1));
        for (idx, row) in rows.iter().copied().enumerate() {
            let is_sel = idx == selected;
            let row_rect = Rect::new(col.x, y, col.width, 1);
            self.hits.account_rows.push((row_rect, idx));
            if is_sel {
                buf.set_style(row_rect, Style::default().bg(ACTIVE_BG));
            }
            let rail = if is_sel {
                Span::styled(" ▎ ", Style::default().fg(SAGE))
            } else {
                Span::raw("   ")
            };
            let line = self.account_row_line(rail, row, is_sel);
            Paragraph::new(line).render(row_rect, buf);
            y += 2;
        }

        if let Some(note) = &self.status_note {
            Paragraph::new(Line::from(vec![
                Span::raw("   "),
                Span::styled(note.as_str(), Style::default().fg(SAGE)),
            ]))
            .render(Rect::new(col.x, y, col.width, 1), buf);
        } else if let Some(err) = &self.error {
            Paragraph::new(Line::from(vec![
                Span::raw("   "),
                Span::styled(err.as_str(), Style::default().fg(RED)),
            ]))
            .render(Rect::new(col.x, y, col.width, 1), buf);
        } else {
            let hint = if self.editing_second_claude {
                "Type the 2nd Claude config directory (e.g. ~/.claude-2), then press Enter."
            } else {
                "Claude links safely via statusLine (backs up settings.json); Codex works automatically."
            };
            Paragraph::new(Line::from(vec![
                Span::raw("   "),
                Span::styled(hint, Style::default().fg(MUTED)),
            ]))
            .render(Rect::new(col.x, y, col.width, 1), buf);
        }

        if area.height >= 4 {
            let footer_y = area.bottom().saturating_sub(2);
            let footer = if self.editing_second_claude {
                Line::from(vec![
                    Span::styled("↵ ", Style::default().fg(SAGE).add_modifier(Modifier::BOLD)),
                    Span::styled("confirm path   ", Style::default().fg(MUTED)),
                    Span::styled("esc ", Style::default().fg(SUBTEXT)),
                    Span::styled("cancel", Style::default().fg(MUTED)),
                ])
            } else {
                Line::from(vec![
                    Span::styled("↑↓ ", Style::default().fg(SUBTEXT)),
                    Span::styled("move   ", Style::default().fg(MUTED)),
                    Span::styled("space ", Style::default().fg(SUBTEXT)),
                    Span::styled("toggle   ", Style::default().fg(MUTED)),
                    Span::styled("e ", Style::default().fg(SUBTEXT)),
                    Span::styled("edit 2nd path   ", Style::default().fg(MUTED)),
                    Span::styled("s ", Style::default().fg(SUBTEXT)),
                    Span::styled("sample drop-in   ", Style::default().fg(MUTED)),
                    Span::styled(
                        "↵ / esc ",
                        Style::default().fg(SAGE).add_modifier(Modifier::BOLD),
                    ),
                    Span::styled("done", Style::default().fg(MUTED)),
                ])
            };
            Paragraph::new(footer)
                .alignment(Alignment::Center)
                .render(Rect::new(col.x, footer_y, col.width, 1), buf);
        }
    }

    fn account_row_line(
        &self,
        rail: Span<'static>,
        row: AccountRow,
        is_sel: bool,
    ) -> Line<'static> {
        let name_style = if is_sel {
            Style::default().fg(TEXT).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(SUBTEXT)
        };
        let state_span = |on: bool| {
            if on {
                Span::styled(
                    "● On   ",
                    Style::default().fg(SAGE).add_modifier(Modifier::BOLD),
                )
            } else {
                Span::styled("○ Off  ", Style::default().fg(MUTED))
            }
        };

        match row {
            AccountRow::ClaudePrimary => Line::from(vec![
                rail,
                Span::styled("◆ ", Style::default().fg(CLAUDE_COL)),
                Span::styled(format!("{:<18}", "Claude Code"), name_style),
                state_span(self.options.usage_claude),
                Span::styled(
                    if self.options.detected.claude {
                        "CLI detected"
                    } else {
                        "enable for Claude Code"
                    },
                    Style::default().fg(MUTED),
                ),
            ]),
            AccountRow::ClaudeHook => {
                let status = self
                    .options
                    .claude_hook_status
                    .short_label(self.options.link_claude_hook && self.options.usage_claude);
                let status_col = match self.options.claude_hook_status {
                    ClaudeHookStatus::Linked => SAGE,
                    ClaudeHookStatus::HasCustomStatusLine if self.options.link_claude_hook => {
                        YELLOW
                    }
                    _ => MUTED,
                };
                Line::from(vec![
                    rail,
                    Span::styled("  ", Style::default()),
                    Span::styled(format!("{:<18}", "Claude hook"), name_style),
                    state_span(self.options.link_claude_hook && self.options.usage_claude),
                    Span::styled(status, Style::default().fg(status_col)),
                ])
            }
            AccountRow::ClaudeSecond => {
                let dir_display = if self.editing_second_claude {
                    format!("{}▏", self.options.claude_second_dir)
                } else {
                    self.options.claude_second_dir.clone()
                };
                Line::from(vec![
                    rail,
                    Span::styled("  ", Style::default()),
                    Span::styled(format!("{:<18}", "Claude #2 (opt)"), name_style),
                    state_span(self.options.claude_second_enabled && self.options.usage_claude),
                    Span::styled(
                        dir_display,
                        Style::default().fg(if self.editing_second_claude {
                            TEXT
                        } else {
                            MUTED
                        }),
                    ),
                ])
            }
            AccountRow::Codex => Line::from(vec![
                rail,
                Span::styled("◇ ", Style::default().fg(CODEX_COL)),
                Span::styled(format!("{:<18}", "Codex CLI"), name_style),
                state_span(self.options.usage_codex),
                Span::styled(
                    if self.options.detected.codex {
                        "auto via codex app-server"
                    } else {
                        "auto once codex CLI is installed"
                    },
                    Style::default().fg(MUTED),
                ),
            ]),
            AccountRow::Antigravity => Line::from(vec![
                rail,
                Span::styled("✦ ", Style::default().fg(AGY_COL)),
                Span::styled(format!("{:<18}", "Antigravity"), name_style),
                state_span(self.options.usage_antigravity),
                Span::styled(
                    "drop-in ~/.cache/nucleonic/usage.d",
                    Style::default().fg(MUTED),
                ),
            ]),
            AccountRow::OpenCode => Line::from(vec![
                rail,
                Span::styled("◈ ", Style::default().fg(OPENCODE_COL)),
                Span::styled(format!("{:<18}", "OpenCode"), name_style),
                state_span(self.options.usage_opencode),
                Span::styled(
                    "drop-in ~/.cache/nucleonic/usage.d",
                    Style::default().fg(MUTED),
                ),
            ]),
        }
    }

    fn render_machines(&mut self, area: Rect, buf: &mut Buffer) {
        let col = Self::centered_column(area, 72);
        let entries = self.machine_entries();
        let selected = self.machine_selected.min(entries.len().saturating_sub(1));

        let top_pad = area.height.saturating_sub(20).checked_div(2).unwrap_or(1);
        let mut y = area.y + top_pad;

        Paragraph::new(Line::from(vec![
            Span::styled(
                "remote machines",
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "   federate Linux/Mac SSH hosts into one sidebar",
                Style::default().fg(MUTED),
            ),
        ]))
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 1;

        Paragraph::new(Line::from(Span::styled(
            "─".repeat(col.width as usize),
            Style::default().fg(HAIRLINE),
        )))
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 2;

        // Always show this machine first (calm context).
        Paragraph::new(Line::from(vec![
            Span::raw("   "),
            Span::styled("● ", Style::default().fg(SAGE)),
            Span::styled(
                format!(
                    "{:<16}",
                    if cfg!(target_os = "macos") {
                        "Mac"
                    } else {
                        "Local"
                    }
                ),
                Style::default().fg(TEXT),
            ),
            Span::styled("this machine (always included)", Style::default().fg(MUTED)),
        ]))
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 2;

        if self.manual_machine.active {
            let target_sel = self.manual_machine.field == 0;
            let label_sel = self.manual_machine.field == 1;
            let target_rect = Rect::new(col.x, y, col.width, 1);
            if target_sel {
                buf.set_style(target_rect, Style::default().bg(ACTIVE_BG));
            }
            Paragraph::new(Line::from(vec![
                Span::styled(
                    if target_sel { " ▎ " } else { "   " },
                    Style::default().fg(SAGE),
                ),
                Span::styled(
                    format!("{:<14}", "SSH target"),
                    Style::default().fg(SUBTEXT),
                ),
                Span::styled(
                    if self.manual_machine.target.is_empty() && !target_sel {
                        "user@host or SSH alias".to_owned()
                    } else if target_sel {
                        format!("{}▏", self.manual_machine.target)
                    } else {
                        self.manual_machine.target.clone()
                    },
                    Style::default().fg(if target_sel { TEXT } else { MUTED }),
                ),
            ]))
            .render(target_rect, buf);
            y += 2;

            let label_rect = Rect::new(col.x, y, col.width, 1);
            if label_sel {
                buf.set_style(label_rect, Style::default().bg(ACTIVE_BG));
            }
            let placeholder = if self.manual_machine.target.is_empty() {
                "optional display name (e.g. Linux)".to_owned()
            } else {
                format!(
                    "auto: {}",
                    suggest_machine_label(&self.manual_machine.target)
                )
            };
            Paragraph::new(Line::from(vec![
                Span::styled(
                    if label_sel { " ▎ " } else { "   " },
                    Style::default().fg(SAGE),
                ),
                Span::styled(format!("{:<14}", "Label"), Style::default().fg(SUBTEXT)),
                Span::styled(
                    if self.manual_machine.label.is_empty() && !label_sel {
                        placeholder
                    } else if label_sel {
                        format!("{}▏", self.manual_machine.label)
                    } else {
                        self.manual_machine.label.clone()
                    },
                    Style::default().fg(if label_sel { TEXT } else { MUTED }),
                ),
            ]))
            .render(label_rect, buf);
            y += 2;

            Paragraph::new(Line::from(vec![
                Span::raw("   "),
                Span::styled(
                    "Connects via your existing OpenSSH keys & installs/starts remote Herdr.",
                    Style::default().fg(MUTED),
                ),
            ]))
            .render(Rect::new(col.x, y, col.width, 1), buf);
        } else {
            let max_visible = area.bottom().saturating_sub(y + 5).max(1) as usize;
            for (idx, entry) in entries.iter().take(max_visible).enumerate() {
                let is_sel = idx == selected;
                let row_rect = Rect::new(col.x, y, col.width, 1);
                self.hits.machine_rows.push((row_rect, idx));
                if is_sel {
                    buf.set_style(row_rect, Style::default().bg(ACTIVE_BG));
                }
                let rail = if is_sel {
                    Span::styled(" ▎ ", Style::default().fg(SAGE))
                } else {
                    Span::raw("   ")
                };
                let name_style = if is_sel {
                    Style::default().fg(TEXT).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(SUBTEXT)
                };
                let line = match entry {
                    MachineEntry::Saved(profile) => Line::from(vec![
                        rail,
                        Span::styled(
                            if profile.enabled { "● " } else { "○ " },
                            Style::default().fg(if profile.enabled { SAGE } else { MUTED }),
                        ),
                        Span::styled(format!("{:<16}", profile.label), name_style),
                        Span::styled(profile.target.clone(), Style::default().fg(MUTED)),
                        Span::styled(
                            if profile.enabled {
                                "   linked"
                            } else {
                                "   disabled"
                            },
                            Style::default().fg(if profile.enabled { SAGE } else { MUTED }),
                        ),
                    ]),
                    MachineEntry::SshHost(alias) => Line::from(vec![
                        rail,
                        Span::styled("+ ", Style::default().fg(SAGE)),
                        Span::styled(format!("{:<16}", alias), name_style),
                        Span::styled("from ~/.ssh/config   ↵ link", Style::default().fg(MUTED)),
                    ]),
                    MachineEntry::AddManual => Line::from(vec![
                        rail,
                        Span::styled("+ ", Style::default().fg(SAGE)),
                        Span::styled("Add SSH host manually…", name_style),
                        Span::styled("   user@host or alias", Style::default().fg(MUTED)),
                    ]),
                };
                Paragraph::new(line).render(row_rect, buf);
                y += 1;
            }
            y += 1;
            if let Some(note) = &self.status_note {
                Paragraph::new(Line::from(vec![
                    Span::raw("   "),
                    Span::styled(note.as_str(), Style::default().fg(SAGE)),
                ]))
                .render(Rect::new(col.x, y, col.width, 1), buf);
            } else if let Some(err) = &self.error {
                Paragraph::new(Line::from(vec![
                    Span::raw("   "),
                    Span::styled(err.as_str(), Style::default().fg(RED)),
                ]))
                .render(Rect::new(col.x, y, col.width, 1), buf);
            }
        }

        if area.height >= 4 {
            let footer_y = area.bottom().saturating_sub(2);
            let footer = if self.manual_machine.active {
                Line::from(vec![
                    Span::styled("tab ", Style::default().fg(SUBTEXT)),
                    Span::styled("next field   ", Style::default().fg(MUTED)),
                    Span::styled("↵ ", Style::default().fg(SAGE).add_modifier(Modifier::BOLD)),
                    Span::styled("connect & link   ", Style::default().fg(MUTED)),
                    Span::styled("esc ", Style::default().fg(SUBTEXT)),
                    Span::styled("cancel", Style::default().fg(MUTED)),
                ])
            } else {
                Line::from(vec![
                    Span::styled("↑↓ ", Style::default().fg(SUBTEXT)),
                    Span::styled("move   ", Style::default().fg(MUTED)),
                    Span::styled("↵ ", Style::default().fg(SAGE).add_modifier(Modifier::BOLD)),
                    Span::styled("link host   ", Style::default().fg(MUTED)),
                    Span::styled("d ", Style::default().fg(SUBTEXT)),
                    Span::styled("remove   ", Style::default().fg(MUTED)),
                    Span::styled("esc ", Style::default().fg(SUBTEXT)),
                    Span::styled("back", Style::default().fg(MUTED)),
                ])
            };
            Paragraph::new(footer)
                .alignment(Alignment::Center)
                .render(Rect::new(col.x, footer_y, col.width, 1), buf);
        }
    }

    fn render_preview(&self, area: Rect, buf: &mut Buffer) {
        let col = Self::centered_column(area, 52);
        let preview_bg = match self.options.theme {
            ThemePreset::PureBlack => BG,
            ThemePreset::TerminalNative => Color::Reset,
        };
        let top_pad = area.height.saturating_sub(24).checked_div(2).unwrap_or(1);
        let mut y = area.y + top_pad;

        Paragraph::new(Line::from(vec![
            Span::styled(
                "sidebar preview",
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                format!(
                    "   {} · {}",
                    self.options.theme.label(),
                    self.options.prefix.label()
                ),
                Style::default().fg(MUTED),
            ),
        ]))
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 1;

        Paragraph::new(Line::from(Span::styled(
            "─".repeat(col.width as usize),
            Style::default().fg(HAIRLINE),
        )))
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 1;

        let preview_h = area.bottom().saturating_sub(y + 3);
        let preview_area = Rect::new(col.x, y, col.width, preview_h);
        self.render_live_preview(preview_area, buf, preview_bg);

        if area.height >= 4 {
            let footer_y = area.bottom().saturating_sub(2);
            Paragraph::new(Line::from(vec![
                Span::styled("p / esc ", Style::default().fg(SUBTEXT)),
                Span::styled("back to customize   ", Style::default().fg(MUTED)),
                Span::styled("↵ ", Style::default().fg(SAGE).add_modifier(Modifier::BOLD)),
                Span::styled("apply & save", Style::default().fg(MUTED)),
            ]))
            .alignment(Alignment::Center)
            .render(Rect::new(col.x, footer_y, col.width, 1), buf);
        }
    }

    fn render_live_preview(&self, area: Rect, buf: &mut Buffer, bg: Color) {
        let claude_soft = Color::Rgb(179, 98, 71);
        let codex_soft = Color::Rgb(198, 198, 197);
        let agy_soft = Color::Rgb(75, 130, 209);
        let surface = Color::Rgb(36, 36, 38);
        let active_bg = Color::Rgb(22, 22, 24);
        let accent = Color::Rgb(154, 154, 158);

        let mut lines: Vec<Line<'_>> = vec![
            Line::from(vec![
                Span::styled(
                    "  Sessions",
                    Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
                ),
                Span::styled("                     1 needs me", Style::default().fg(RED)),
            ]),
            Line::from(Span::styled("  Now 3", Style::default().fg(SUBTEXT))),
            Line::from(vec![
                Span::styled("▎ ", Style::default().fg(RED)),
                Span::styled("● ", Style::default().fg(RED)),
                Span::styled(
                    "Fix PDF export totals",
                    Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
                ),
                Span::styled("      4m", Style::default().fg(MUTED)),
            ]),
            Line::from(vec![
                Span::styled("▎   ", Style::default().fg(RED)),
                Span::styled("needs me  ", Style::default().fg(RED)),
                Span::styled("◆ ", Style::default().fg(CLAUDE_COL)),
                Span::styled("opus", Style::default().fg(claude_soft)),
            ]),
            Line::from(vec![
                Span::styled("▎ ", Style::default().fg(RED)),
                Span::styled("› ", Style::default().fg(MUTED)),
                Span::styled("Approve running tax test suite", Style::default().fg(MUTED)),
            ]),
            Line::raw(""),
            Line::from(vec![
                Span::styled("▎ ", Style::default().fg(accent)),
                Span::styled("◐ ", Style::default().fg(TEXT)),
                Span::styled("Calm sidebar polish", Style::default().fg(TEXT)),
                Span::styled("        2m", Style::default().fg(MUTED)),
            ])
            .style(Style::default().bg(active_bg)),
            Line::from(vec![
                Span::styled("▎   ", Style::default().fg(accent)),
                Span::styled("working  ", Style::default().fg(SUBTEXT)),
                Span::styled("◆ ", Style::default().fg(CLAUDE_COL)),
                Span::styled("sonnet", Style::default().fg(claude_soft)),
                Span::styled(" / ", Style::default().fg(MUTED)),
                Span::styled("✦ ", Style::default().fg(AGY_COL)),
                Span::styled("pro", Style::default().fg(agy_soft)),
            ])
            .style(Style::default().bg(active_bg)),
            Line::raw(""),
            Line::from(vec![
                Span::raw("  "),
                Span::styled("✓ ", Style::default().fg(SAGE)),
                Span::styled(
                    "Review webhook retries",
                    Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
                ),
            ]),
            Line::from(vec![
                Span::raw("    "),
                Span::styled("done  ", Style::default().fg(SAGE)),
                Span::styled("◇ ", Style::default().fg(CODEX_COL)),
                Span::styled("codex", Style::default().fg(codex_soft)),
            ]),
            Line::from(vec![
                Span::raw("  "),
                Span::styled("↳ ", Style::default().fg(SUBTEXT)),
                Span::styled(
                    "Wait for CI then verify staging…",
                    Style::default().fg(SUBTEXT).add_modifier(Modifier::ITALIC),
                ),
            ]),
        ];

        let rule = "─".repeat(area.width.min(44) as usize);
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(rule, Style::default().fg(surface))));
        lines.push(Line::from(vec![
            Span::styled("  ● ", Style::default().fg(SAGE)),
            Span::styled("Local   ", Style::default().fg(TEXT)),
            Span::styled("1 needs me", Style::default().fg(RED)),
            Span::styled(" · 3 sessions", Style::default().fg(MUTED)),
        ]));
        for m in self.saved_machines.iter().take(2) {
            lines.push(Line::from(vec![
                Span::styled("  ● ", Style::default().fg(SAGE)),
                Span::styled(format!("{:<8}", m.label), Style::default().fg(SUBTEXT)),
                Span::styled(m.target.clone(), Style::default().fg(MUTED)),
            ]));
        }

        if self.options.usage_panel {
            lines.push(Line::from(Span::styled(
                format!(
                    "─ usage {} 7d  reset",
                    "─".repeat(area.width.saturating_sub(19).min(24) as usize)
                ),
                Style::default().fg(MUTED),
            )));
            if self.options.usage_claude {
                lines.push(Line::from(vec![
                    Span::styled(" ◆ ", Style::default().fg(CLAUDE_COL)),
                    Span::styled("━━━━━━━━━", Style::default().fg(CLAUDE_COL)),
                    Span::styled("┃", Style::default().fg(Color::Rgb(178, 160, 240))),
                    Span::styled("───────", Style::default().fg(surface)),
                    Span::styled(" 52%  3d12h", Style::default().fg(TEXT)),
                ]));
            }
            if self.options.usage_codex {
                lines.push(Line::from(vec![
                    Span::styled(" ◇ ", Style::default().fg(CODEX_COL)),
                    Span::styled("━━━", Style::default().fg(Color::Rgb(196, 196, 194))),
                    Span::styled("──────────────", Style::default().fg(surface)),
                    Span::styled(" 18%  4d18h", Style::default().fg(TEXT)),
                ]));
            }
            if self.options.usage_antigravity {
                lines.push(Line::from(vec![
                    Span::styled(" ✦ ", Style::default().fg(AGY_COL)),
                    Span::styled("━━", Style::default().fg(AGY_COL)),
                    Span::styled("───────────────", Style::default().fg(surface)),
                    Span::styled("  9%  6d04h", Style::default().fg(TEXT)),
                ]));
            }
            if self.options.usage_opencode {
                lines.push(Line::from(vec![
                    Span::styled(" ◈ ", Style::default().fg(OPENCODE_COL)),
                    Span::styled("━━━━", Style::default().fg(OPENCODE_COL)),
                    Span::styled("─────────────", Style::default().fg(surface)),
                    Span::styled(" 24%  5d09h", Style::default().fg(TEXT)),
                ]));
            }
        }

        Paragraph::new(lines)
            .style(Style::default().bg(bg))
            .render(area, buf);
    }

    fn render_ready(&mut self, area: Rect, buf: &mut Buffer) {
        let col = Self::centered_column(area, 72);
        let top_pad = area.height.saturating_sub(23).checked_div(2).unwrap_or(0);
        let mut y = area.y + top_pad;

        Paragraph::new(Line::from(vec![
            Span::styled(
                "✓  ",
                Style::default().fg(SAGE).add_modifier(Modifier::BOLD),
            ),
            Span::styled(
                "Nucleonic is ready",
                Style::default().fg(TEXT).add_modifier(Modifier::BOLD),
            ),
        ]))
        .alignment(Alignment::Center)
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 2;

        let rule_w = col.width.saturating_sub(8).min(52) as usize;
        Paragraph::new(Line::from(Span::styled(
            "─".repeat(rule_w),
            Style::default().fg(HAIRLINE),
        )))
        .alignment(Alignment::Center)
        .render(Rect::new(col.x, y, col.width, 1), buf);
        y += 2;

        if let Some(summary) = &self.done {
            let mut lines = vec![Line::from(vec![
                Span::styled("   config    ", Style::default().fg(MUTED)),
                Span::styled(
                    summary.config_path.display().to_string(),
                    Style::default().fg(TEXT),
                ),
            ])];
            if let Some(backup) = &summary.backup_path {
                lines.push(Line::from(vec![
                    Span::styled("   backup    ", Style::default().fg(MUTED)),
                    Span::styled(backup.display().to_string(), Style::default().fg(SUBTEXT)),
                ]));
            }
            if let Some(wrapper) = &summary.wrapper_path {
                lines.push(Line::from(vec![
                    Span::styled("   launcher  ", Style::default().fg(MUTED)),
                    Span::styled(wrapper.display().to_string(), Style::default().fg(TEXT)),
                ]));
            }
            if let Some(claude) = &summary.claude_primary {
                lines.push(Line::from(vec![
                    Span::styled("   claude    ", Style::default().fg(MUTED)),
                    Span::styled(claude.label(), Style::default().fg(SAGE)),
                ]));
            }
            if let Some(claude2) = &summary.claude_secondary {
                lines.push(Line::from(vec![
                    Span::styled("   claude #2 ", Style::default().fg(MUTED)),
                    Span::styled(claude2.label(), Style::default().fg(SAGE)),
                ]));
            }
            let machine_desc = if summary.saved_machines == 0 {
                "Local only (press m to link an SSH host anytime)".to_owned()
            } else {
                format!(
                    "Local + {} remote SSH {} linked",
                    summary.saved_machines,
                    if summary.saved_machines == 1 {
                        "machine"
                    } else {
                        "machines"
                    }
                )
            };
            lines.push(Line::from(vec![
                Span::styled("   machines  ", Style::default().fg(MUTED)),
                Span::styled(machine_desc, Style::default().fg(SUBTEXT)),
            ]));
            #[cfg(unix)]
            for step in &summary.steps {
                let color = if step.outcome.is_ok() {
                    SUBTEXT
                } else {
                    YELLOW
                };
                lines.push(Line::from(vec![
                    Span::styled(format!("   {:<10}", step.name), Style::default().fg(MUTED)),
                    Span::styled(step.text(), Style::default().fg(color)),
                ]));
            }
            lines.push(Line::raw(""));
            lines.push(Line::from(vec![
                Span::styled("   next      ", Style::default().fg(MUTED)),
                Span::styled(
                    "run `nucleonic` to open your workspace",
                    Style::default().fg(TEXT),
                ),
            ]));
            Paragraph::new(lines).render(
                Rect::new(col.x, y, col.width, area.bottom().saturating_sub(y + 2)),
                buf,
            );
        }

        if area.height >= 4 {
            let footer_y = area.bottom().saturating_sub(2);
            Paragraph::new(Line::from(vec![
                Span::styled("m ", Style::default().fg(SUBTEXT)),
                Span::styled("link a machine   ", Style::default().fg(MUTED)),
                Span::styled(
                    "↵ / esc ",
                    Style::default().fg(SAGE).add_modifier(Modifier::BOLD),
                ),
                Span::styled("exit", Style::default().fg(MUTED)),
            ]))
            .alignment(Alignment::Center)
            .render(Rect::new(col.x, footer_y, col.width, 1), buf);
        }
    }

    fn detected_summary_line(&self) -> Line<'static> {
        let os_label = if cfg!(target_os = "macos") {
            "macOS"
        } else if cfg!(target_os = "linux") {
            "Linux"
        } else {
            "Desktop"
        };
        let detected = self.options.detected.summary();
        let mut spans = vec![Span::styled(
            format!("{os_label}  ·  "),
            Style::default().fg(MUTED),
        )];
        if detected.is_empty() {
            spans.push(Span::styled(
                "claude · codex · gemini · opencode",
                Style::default().fg(MUTED),
            ));
        } else {
            for (i, (glyph, name, col)) in detected.iter().enumerate() {
                if i > 0 {
                    spans.push(Span::raw("  "));
                }
                spans.push(Span::styled(*glyph, Style::default().fg(*col)));
                spans.push(Span::styled(
                    format!(" {name}"),
                    Style::default().fg(SUBTEXT),
                ));
            }
        }
        if !self.saved_machines.is_empty() {
            spans.push(Span::styled(
                format!("  ·  {} remote", self.saved_machines.len()),
                Style::default().fg(SAGE),
            ));
        }
        Line::from(spans)
    }

    fn toggle_account_row(&mut self, row: AccountRow) {
        self.status_note = None;
        self.error = None;
        match row {
            AccountRow::ClaudePrimary => self.options.usage_claude = !self.options.usage_claude,
            AccountRow::ClaudeHook => {
                self.options.link_claude_hook = !self.options.link_claude_hook;
            }
            AccountRow::ClaudeSecond => {
                self.options.claude_second_enabled = !self.options.claude_second_enabled;
            }
            AccountRow::Codex => self.options.usage_codex = !self.options.usage_codex,
            AccountRow::Antigravity => {
                self.options.usage_antigravity = !self.options.usage_antigravity;
            }
            AccountRow::OpenCode => self.options.usage_opencode = !self.options.usage_opencode,
        }
    }

    fn activate_machine_entry(&mut self, idx: usize) {
        self.status_note = None;
        self.error = None;
        let entries = self.machine_entries();
        let Some(entry) = entries.get(idx) else {
            return;
        };
        match entry {
            MachineEntry::Saved(profile) => {
                self.status_note = Some(format!(
                    "{} ({}) is already linked — press d to remove",
                    profile.label, profile.target
                ));
            }
            MachineEntry::SshHost(alias) => {
                self.pending_machine_add = Some(PendingMachineAdd {
                    target: alias.clone(),
                    label: suggest_machine_label(alias),
                });
            }
            MachineEntry::AddManual => {
                self.manual_machine = ManualMachineForm {
                    active: true,
                    target: String::new(),
                    label: String::new(),
                    field: 0,
                };
            }
        }
    }

    fn remove_selected_machine(&mut self) {
        let entries = self.machine_entries();
        let Some(MachineEntry::Saved(profile)) = entries.get(self.machine_selected).cloned() else {
            return;
        };
        match EndpointCatalog::load() {
            Ok(mut catalog) => {
                if catalog.remove_ssh(&profile.id) {
                    if let Err(err) = catalog.store_profiles() {
                        self.error = Some(format!("could not save machines: {err}"));
                        return;
                    }
                    self.status_note = Some(format!(
                        "removed {} (remote sessions untouched)",
                        profile.label
                    ));
                    self.error = None;
                    self.reload_machines();
                }
            }
            Err(err) => {
                self.error = Some(format!("could not load machines: {err}"));
            }
        }
    }
}

fn rect_contains(r: Rect, x: u16, y: u16) -> bool {
    r.width > 0 && r.height > 0 && x >= r.x && x < r.right() && y >= r.y && y < r.bottom()
}

pub(super) fn run_setup_command(args: &[String]) -> io::Result<i32> {
    if args
        .iter()
        .any(|a| matches!(a.as_str(), "-h" | "--help" | "help"))
    {
        println!(
            "nucleonic setup — calm interactive setup wizard\n\n\
             Usage:\n  \
               nucleonic setup                 Launch interactive setup TUI\n  \
               nucleonic setup --defaults      Write recommended config non-interactively\n  \
               nucleonic setup --print-config  Print generated config.toml to stdout\n  \
               nucleonic setup --refresh       Update helpers, logos and hooks; keep your config\n"
        );
        return Ok(0);
    }

    #[cfg(unix)]
    if args.iter().any(|a| a == "--refresh") {
        let steps =
            super::nucleonic_install::refresh(&super::nucleonic_install::InstallPaths::from_env()?);
        for step in &steps {
            println!("  {}: {}", step.name, step.text());
        }
        return Ok(i32::from(steps.iter().any(|step| step.outcome.is_err())));
    }

    let options = SetupOptions::from_detected(DetectedAgents::detect());

    if args.iter().any(|a| a == "--print-config") {
        print!("{}", options.render_config_toml());
        return Ok(0);
    }

    let saved_machines = EndpointCatalog::load_profiles().unwrap_or_default();

    if args.iter().any(|a| a == "--defaults") {
        let summary = apply_setup(&options, saved_machines.len())?;
        println!("Nucleonic configured:");
        println!("  config:   {}", summary.config_path.display());
        if let Some(backup) = summary.backup_path {
            println!("  backup:   {}", backup.display());
        }
        if let Some(wrapper) = summary.wrapper_path {
            println!("  launcher: {}", wrapper.display());
        }
        if let Some(claude) = summary.claude_primary {
            println!("  claude:   {}", claude.label());
        }
        if let Some(claude2) = summary.claude_secondary {
            println!("  claude #2: {}", claude2.label());
        }
        #[cfg(unix)]
        for step in &summary.steps {
            println!("  {}: {}", step.name, step.text());
        }
        return Ok(0);
    }

    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        eprintln!(
            "nucleonic setup requires an interactive terminal.\n\
             Pass --defaults to write recommended settings, or --print-config to preview."
        );
        return Ok(2);
    }

    let ssh_hosts = discover_ssh_config_hosts(&saved_machines);
    run_interactive_tui(options, saved_machines, ssh_hosts)
}

fn run_machine_add_interactive(
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    pending: PendingMachineAdd,
) -> io::Result<Result<String, String>> {
    let _ = disable_raw_mode();
    let _ = execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    );
    let _ = terminal.show_cursor();

    println!(
        "\nLinking remote machine '{}' ({})…\n",
        pending.label, pending.target
    );
    let add_args = vec![
        "add".to_owned(),
        pending.target.clone(),
        "--label".to_owned(),
        pending.label.clone(),
    ];
    let outcome = match super::machine::run_machine_command(&add_args) {
        Ok(0) => Ok(format!("linked {} ({})", pending.label, pending.target)),
        Ok(code) => Err(format!(
            "machine add exited with status {code} — check SSH reachability and retry"
        )),
        Err(err) => Err(format!("could not link {}: {err}", pending.target)),
    };

    print!("\nPress Enter to return to Nucleonic setup…");
    let _ = io::stdout().flush();
    let mut line = String::new();
    let _ = io::stdin().read_line(&mut line);

    enable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        EnterAlternateScreen,
        EnableMouseCapture
    )?;
    terminal.clear()?;
    Ok(outcome)
}

fn run_interactive_tui(
    options: SetupOptions,
    saved_machines: Vec<SavedSshEndpoint>,
    ssh_hosts: Vec<String>,
) -> io::Result<i32> {
    let mut stdout = io::stdout();
    enable_raw_mode()?;
    if let Err(err) = execute!(stdout, EnterAlternateScreen, EnableMouseCapture) {
        let _ = disable_raw_mode();
        return Err(err);
    }
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = match Terminal::new(backend) {
        Ok(terminal) => terminal,
        Err(err) => {
            let _ = disable_raw_mode();
            let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
            return Err(err);
        }
    };
    let mut screen = SetupScreen::new(options, saved_machines, ssh_hosts);

    let result = (|| -> io::Result<i32> {
        loop {
            if let Some(pending) = screen.pending_machine_add.take() {
                match run_machine_add_interactive(&mut terminal, pending)? {
                    Ok(msg) => {
                        screen.status_note = Some(msg);
                        screen.error = None;
                    }
                    Err(err) => {
                        screen.error = Some(err);
                        screen.status_note = None;
                    }
                }
                screen.reload_machines();
            }

            terminal.draw(|frame| {
                let area = frame.area();
                screen.render(area, frame.buffer_mut());
            })?;
            match event::read()? {
                Event::Mouse(mouse) => {
                    if mouse.kind != MouseEventKind::Down(MouseButton::Left) {
                        continue;
                    }
                    let (mx, my) = (mouse.column, mouse.row);
                    match screen.step {
                        SetupStep::Welcome => {
                            if rect_contains(screen.hits.welcome_start, mx, my) {
                                screen.welcome_choice = 0;
                                screen.apply_now();
                            } else if rect_contains(screen.hits.welcome_customize, mx, my) {
                                screen.welcome_choice = 1;
                                screen.step = SetupStep::Customize;
                            } else if rect_contains(screen.hits.welcome_machines, mx, my) {
                                screen.welcome_choice = 2;
                                screen.return_step = SetupStep::Welcome;
                                screen.step = SetupStep::Machines;
                            }
                        }
                        SetupStep::Customize => {
                            if rect_contains(screen.hits.tune_apply, mx, my) {
                                screen.apply_now();
                            } else if rect_contains(screen.hits.tune_preview, mx, my) {
                                screen.step = SetupStep::Preview;
                            } else if let Some((idx, (_, row))) = screen
                                .hits
                                .tune_rows
                                .iter()
                                .enumerate()
                                .find(|(_, (r, _))| rect_contains(*r, mx, my))
                            {
                                screen.tune_selected = idx;
                                let row = *row;
                                match row {
                                    TuneRow::Accounts => screen.step = SetupStep::Accounts,
                                    TuneRow::Machines => {
                                        screen.return_step = SetupStep::Customize;
                                        screen.step = SetupStep::Machines;
                                    }
                                    _ => row.step(&mut screen.options, true),
                                }
                                screen.error = None;
                            }
                        }
                        SetupStep::Accounts => {
                            if let Some((_, idx)) = screen
                                .hits
                                .account_rows
                                .iter()
                                .find(|(r, _)| rect_contains(*r, mx, my))
                                .copied()
                            {
                                screen.account_selected = idx;
                                if let Some(row) = AccountRow::ALL.get(idx).copied() {
                                    screen.toggle_account_row(row);
                                }
                            }
                        }
                        SetupStep::Machines if !screen.manual_machine.active => {
                            if let Some((_, idx)) = screen
                                .hits
                                .machine_rows
                                .iter()
                                .find(|(r, _)| rect_contains(*r, mx, my))
                                .copied()
                            {
                                screen.machine_selected = idx;
                                screen.activate_machine_entry(idx);
                            }
                        }
                        SetupStep::Machines => {}
                        SetupStep::Preview => {
                            screen.step = SetupStep::Customize;
                        }
                        SetupStep::Ready => return Ok(0),
                    }
                }
                Event::Key(key) => {
                    if key.kind != KeyEventKind::Press {
                        continue;
                    }
                    if key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        return Ok(0);
                    }
                    match screen.step {
                        SetupStep::Ready => match key.code {
                            KeyCode::Char('m') => {
                                screen.return_step = SetupStep::Ready;
                                screen.step = SetupStep::Machines;
                            }
                            KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q') => return Ok(0),
                            _ => {}
                        },
                        SetupStep::Welcome => match key.code {
                            KeyCode::Esc | KeyCode::Char('q') => return Ok(0),
                            KeyCode::Up | KeyCode::Char('k') => {
                                screen.welcome_choice = (screen.welcome_choice + 2) % 3;
                            }
                            KeyCode::Down | KeyCode::Char('j') => {
                                screen.welcome_choice = (screen.welcome_choice + 1) % 3;
                            }
                            KeyCode::Tab | KeyCode::Char('c') | KeyCode::Char(' ') => {
                                screen.step = SetupStep::Customize;
                            }
                            KeyCode::Char('m') => {
                                screen.return_step = SetupStep::Welcome;
                                screen.step = SetupStep::Machines;
                            }
                            KeyCode::Enter => match screen.welcome_choice {
                                0 => screen.apply_now(),
                                1 => screen.step = SetupStep::Customize,
                                _ => {
                                    screen.return_step = SetupStep::Welcome;
                                    screen.step = SetupStep::Machines;
                                }
                            },
                            _ => {}
                        },
                        SetupStep::Preview => match key.code {
                            KeyCode::Esc | KeyCode::Char('p') | KeyCode::Char('q') => {
                                screen.step = SetupStep::Customize;
                            }
                            KeyCode::Enter => screen.apply_now(),
                            _ => {}
                        },
                        SetupStep::Accounts => {
                            if screen.editing_second_claude {
                                match key.code {
                                    KeyCode::Esc | KeyCode::Enter => {
                                        screen.editing_second_claude = false;
                                        if !screen.options.claude_second_dir.trim().is_empty() {
                                            screen.options.claude_second_enabled = true;
                                        }
                                    }
                                    KeyCode::Backspace => {
                                        screen.options.claude_second_dir.pop();
                                    }
                                    KeyCode::Char(ch)
                                        if !key.modifiers.contains(KeyModifiers::CONTROL) =>
                                    {
                                        screen.options.claude_second_dir.push(ch);
                                    }
                                    _ => {}
                                }
                            } else {
                                let len = AccountRow::ALL.len();
                                match key.code {
                                    KeyCode::Esc | KeyCode::Enter | KeyCode::Char('b') => {
                                        screen.status_note = None;
                                        screen.step = SetupStep::Customize;
                                    }
                                    KeyCode::Up | KeyCode::Char('k') => {
                                        screen.account_selected =
                                            (screen.account_selected + len - 1) % len;
                                    }
                                    KeyCode::Down | KeyCode::Char('j') => {
                                        screen.account_selected =
                                            (screen.account_selected + 1) % len;
                                    }
                                    KeyCode::Char(' ') | KeyCode::Left | KeyCode::Right => {
                                        if let Some(row) =
                                            AccountRow::ALL.get(screen.account_selected).copied()
                                        {
                                            screen.toggle_account_row(row);
                                        }
                                    }
                                    KeyCode::Char('e') => {
                                        screen.account_selected = 2;
                                        screen.editing_second_claude = true;
                                    }
                                    KeyCode::Char('s') => {
                                        let provider = match AccountRow::ALL
                                            .get(screen.account_selected)
                                            .copied()
                                        {
                                            Some(AccountRow::OpenCode) => "opencode",
                                            _ => "antigravity",
                                        };
                                        match write_sample_usage_dropin(provider) {
                                            Ok(path) => {
                                                screen.status_note = Some(format!(
                                                    "wrote sample drop-in: {}",
                                                    path.display()
                                                ));
                                                screen.error = None;
                                            }
                                            Err(err) => {
                                                screen.error =
                                                    Some(format!("could not write drop-in: {err}"));
                                            }
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                        SetupStep::Machines => {
                            if screen.manual_machine.active {
                                match key.code {
                                    KeyCode::Esc => {
                                        screen.manual_machine.active = false;
                                    }
                                    KeyCode::Tab | KeyCode::Down | KeyCode::Up => {
                                        screen.manual_machine.field =
                                            1 - screen.manual_machine.field;
                                    }
                                    KeyCode::Backspace => {
                                        if screen.manual_machine.field == 0 {
                                            screen.manual_machine.target.pop();
                                        } else {
                                            screen.manual_machine.label.pop();
                                        }
                                    }
                                    KeyCode::Enter => {
                                        let target = screen.manual_machine.target.trim().to_owned();
                                        if target.is_empty() {
                                            screen.error =
                                                Some("enter an SSH target (e.g. user@host)".into());
                                            screen.manual_machine.active = false;
                                        } else {
                                            let label = screen.manual_machine.label.trim();
                                            let label = if label.is_empty() {
                                                suggest_machine_label(&target)
                                            } else {
                                                label.to_owned()
                                            };
                                            screen.manual_machine.active = false;
                                            screen.pending_machine_add =
                                                Some(PendingMachineAdd { target, label });
                                        }
                                    }
                                    KeyCode::Char(ch)
                                        if !key.modifiers.contains(KeyModifiers::CONTROL) =>
                                    {
                                        if screen.manual_machine.field == 0 {
                                            screen.manual_machine.target.push(ch);
                                        } else {
                                            screen.manual_machine.label.push(ch);
                                        }
                                    }
                                    _ => {}
                                }
                            } else {
                                let len = screen.machine_entries().len().max(1);
                                match key.code {
                                    KeyCode::Esc | KeyCode::Char('b') | KeyCode::Char('q') => {
                                        screen.status_note = None;
                                        screen.step = screen.return_step;
                                    }
                                    KeyCode::Up | KeyCode::Char('k') => {
                                        screen.machine_selected =
                                            (screen.machine_selected + len - 1) % len;
                                    }
                                    KeyCode::Down | KeyCode::Char('j') => {
                                        screen.machine_selected =
                                            (screen.machine_selected + 1) % len;
                                    }
                                    KeyCode::Enter | KeyCode::Char(' ') => {
                                        let idx = screen.machine_selected;
                                        screen.activate_machine_entry(idx);
                                    }
                                    KeyCode::Char('d') | KeyCode::Backspace | KeyCode::Delete => {
                                        screen.remove_selected_machine();
                                    }
                                    _ => {}
                                }
                            }
                        }
                        SetupStep::Customize => {
                            let rows = screen.tune_rows();
                            screen.tune_selected =
                                screen.tune_selected.min(rows.len().saturating_sub(1));
                            match key.code {
                                KeyCode::Esc | KeyCode::Char('b') => {
                                    screen.step = SetupStep::Welcome;
                                }
                                KeyCode::Char('q') => return Ok(0),
                                KeyCode::Char('p') => {
                                    screen.step = SetupStep::Preview;
                                }
                                KeyCode::Char('s') => screen.apply_now(),
                                KeyCode::Up | KeyCode::Char('k') => {
                                    screen.tune_selected = if screen.tune_selected == 0 {
                                        rows.len().saturating_sub(1)
                                    } else {
                                        screen.tune_selected - 1
                                    };
                                }
                                KeyCode::Down | KeyCode::Char('j') => {
                                    screen.tune_selected =
                                        (screen.tune_selected + 1) % rows.len().max(1);
                                }
                                KeyCode::Right | KeyCode::Char('l') => {
                                    if let Some(row) = rows.get(screen.tune_selected).copied() {
                                        match row {
                                            TuneRow::Accounts => screen.step = SetupStep::Accounts,
                                            TuneRow::Machines => {
                                                screen.return_step = SetupStep::Customize;
                                                screen.step = SetupStep::Machines;
                                            }
                                            _ => row.step(&mut screen.options, true),
                                        }
                                        screen.error = None;
                                    }
                                }
                                KeyCode::Left | KeyCode::Char('h') => {
                                    if let Some(row) = rows.get(screen.tune_selected).copied() {
                                        row.step(&mut screen.options, false);
                                        screen.error = None;
                                    }
                                }
                                KeyCode::Char(' ') => {
                                    if let Some(row) = rows.get(screen.tune_selected).copied() {
                                        match row {
                                            TuneRow::Accounts => screen.step = SetupStep::Accounts,
                                            TuneRow::Machines => {
                                                screen.return_step = SetupStep::Customize;
                                                screen.step = SetupStep::Machines;
                                            }
                                            _ => row.step(&mut screen.options, true),
                                        }
                                        screen.error = None;
                                    }
                                }
                                KeyCode::Enter => match rows.get(screen.tune_selected).copied() {
                                    Some(TuneRow::Accounts) => {
                                        screen.step = SetupStep::Accounts;
                                    }
                                    Some(TuneRow::Machines) => {
                                        screen.return_step = SetupStep::Customize;
                                        screen.step = SetupStep::Machines;
                                    }
                                    _ => screen.apply_now(),
                                },
                                _ => {}
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    })();

    let _ = disable_raw_mode();
    let _ = execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    );
    let _ = terminal.show_cursor();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_config_parses_cleanly_as_valid_herdr_config() {
        let detected = DetectedAgents {
            claude: true,
            codex: true,
            antigravity: true,
            opencode: false,
            cursor: false,
        };
        for theme in [ThemePreset::PureBlack, ThemePreset::TerminalNative] {
            for desktop_toasts in [true, false] {
                let mut opt = SetupOptions::from_detected(detected.clone());
                opt.theme = theme;
                opt.desktop_toasts = desktop_toasts;
                let toml_text = opt.render_config_toml();
                assert!(toml_text.contains("nucleonic-launch"));
                assert!(toml_text.contains("nucleonic-telemetry"));
                assert!(toml_text.contains("alt+k"));
                assert!(toml_text.contains("alt+backslash"));
                let parsed: crate::config::Config =
                    toml::from_str(&toml_text).expect("generated config must be valid TOML");
                assert_eq!(parsed.onboarding, Some(false));
                assert_eq!(parsed.ui.sidebar_width, 48);
                assert!(
                    parsed.collect_diagnostics().is_empty(),
                    "unexpected config diagnostics: {:?}",
                    parsed.collect_diagnostics()
                );
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn wrapper_script_single_quotes_special_binary_paths() {
        let opt = SetupOptions::from_detected(DetectedAgents {
            claude: true,
            codex: false,
            antigravity: false,
            opencode: false,
            cursor: false,
        });
        let script = opt.render_wrapper_script(Path::new("/tmp/it's $HOME/`bin`/herdr"));
        assert!(script.contains("exec '/tmp/it'\\''s $HOME/`bin`/herdr' \"$@\""));
    }

    #[test]
    fn claude_status_line_links_chains_and_stays_idempotent() {
        let dir = std::env::temp_dir().join(format!("nucleonic-setup-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // 1. Fresh settings.json with unrelated keys preserved.
        let settings_path = dir.join("settings.json");
        std::fs::write(&settings_path, r#"{"model":"opus","customFlag":true}"#).unwrap();
        let outcome = link_claude_status_line_in_dir(&dir, Some("1")).unwrap();
        assert!(matches!(outcome, ClaudeLinkOutcome::Linked(_)));
        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&settings_path).unwrap()).unwrap();
        assert_eq!(parsed["model"], "opus");
        assert_eq!(parsed["customFlag"], true);
        let cmd = extract_statusline_command(&parsed).unwrap();
        assert!(cmd.contains("nucleonic-usage"));
        assert!(cmd.contains("--claude-status 1"));

        // 2. Running again is an idempotent no-op.
        let again = link_claude_status_line_in_dir(&dir, Some("1")).unwrap();
        assert!(matches!(again, ClaudeLinkOutcome::AlreadyLinked(_)));

        // 3. Pre-existing custom statusLine is safely chained via sh -c.
        std::fs::write(
            &settings_path,
            r#"{"statusLine":{"type":"command","command":"my-custom-status --color"}}"#,
        )
        .unwrap();
        let chained = link_claude_status_line_in_dir(&dir, None).unwrap();
        assert!(matches!(chained, ClaudeLinkOutcome::Chained(_)));
        let parsed: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&settings_path).unwrap()).unwrap();
        let cmd = extract_statusline_command(&parsed).unwrap();
        assert!(cmd.starts_with("sh -c "));
        assert!(cmd.contains("nucleonic-usage"));
        assert!(cmd.contains("my-custom-status --color"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ssh_config_parser_filters_wildcards_git_forges_and_saved_hosts() {
        let ssh_cfg = r#"
# Comment
Host *
    ServerAliveInterval 60

Host github.com gitlab.com
    User git

Host workstation gpu-box *.internal !excluded
    User alice

Host cloud-dev
    HostName 10.0.0.5
"#;
        let saved = vec![SavedSshEndpoint::new("Workstation", "workstation", "default").unwrap()];
        let hosts = parse_ssh_config_hosts(ssh_cfg, &saved);
        assert_eq!(hosts, vec!["gpu-box", "cloud-dev"]);
    }

    #[test]
    fn setup_welcome_customize_accounts_machines_and_preview_render_calmly() {
        let detected = DetectedAgents {
            claude: true,
            codex: true,
            antigravity: false,
            opencode: false,
            cursor: false,
        };
        let mut screen = SetupScreen::new(
            SetupOptions::from_detected(detected),
            Vec::new(),
            vec!["workstation".into()],
        );
        let area = Rect::new(0, 0, 100, 32);

        let mut buf = Buffer::empty(area);
        screen.render(area, &mut buf);
        let welcome: String = buf.content.iter().map(|c| c.symbol()).collect();
        assert!(welcome.contains("N U C L E O N I C"));
        assert!(welcome.contains("Start with recommended defaults"));
        assert!(welcome.contains("Customize"));
        assert!(welcome.contains("Machines"));

        screen.step = SetupStep::Customize;
        let mut buf = Buffer::empty(area);
        screen.render(area, &mut buf);
        let customize: String = buf.content.iter().map(|c| c.symbol()).collect();
        assert!(customize.contains("Canvas"));
        assert!(customize.contains("Prefix key"));
        assert!(customize.contains("Usage bar"));
        assert!(customize.contains("Usage accounts"));
        assert!(customize.contains("Machines"));
        assert!(customize.contains("Desktop toasts"));

        screen.step = SetupStep::Accounts;
        let mut buf = Buffer::empty(area);
        screen.render(area, &mut buf);
        let accounts: String = buf.content.iter().map(|c| c.symbol()).collect();
        assert!(accounts.contains("usage accounts"));
        assert!(accounts.contains("Claude Code"));
        assert!(accounts.contains("Codex CLI"));

        screen.step = SetupStep::Machines;
        let mut buf = Buffer::empty(area);
        screen.render(area, &mut buf);
        let machines: String = buf.content.iter().map(|c| c.symbol()).collect();
        assert!(machines.contains("remote machines"));
        assert!(machines.contains("workstation"));
        assert!(machines.contains("Add SSH host manually"));

        screen.step = SetupStep::Preview;
        let mut buf = Buffer::empty(area);
        screen.render(area, &mut buf);
        let preview: String = buf.content.iter().map(|c| c.symbol()).collect();
        assert!(preview.contains("sidebar preview"));
        assert!(preview.contains("Fix PDF export totals"));
    }
}
