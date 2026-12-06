//! Interactive terminal setup wizard for Nucleonic (built on Herdr).
//!
//! Launches a sharp pure-black TUI with a live sidebar preview so new users can
//! configure theme, layout, prefix key, notifications, and usage tracking in seconds.

use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::buffer::Buffer;
use ratatui::layout::{Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Widget};
use ratatui::Terminal;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ThemePreset {
    PureBlack,
    TerminalNative,
}

impl ThemePreset {
    fn label(self) -> &'static str {
        match self {
            Self::PureBlack => "Pure Black (Nucleonic)",
            Self::TerminalNative => "Terminal Native",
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
            Self::CtrlSpace => "Ctrl+Space (keeps Ctrl+B free)",
            Self::CtrlB => "Ctrl+B (tmux default)",
            Self::CtrlA => "Ctrl+A (screen style)",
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
    Compact,
}

impl SidebarWidthPreset {
    fn label(self) -> &'static str {
        match self {
            Self::Roomy => "48 cols (roomy task titles)",
            Self::Compact => "36 cols (compact)",
        }
    }

    fn cols(self) -> u16 {
        match self {
            Self::Roomy => 48,
            Self::Compact => 36,
        }
    }

    fn toggle(self) -> Self {
        match self {
            Self::Roomy => Self::Compact,
            Self::Compact => Self::Roomy,
        }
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
            out.push(("◆", "claude", Color::Rgb(218, 119, 86)));
        }
        if self.codex {
            out.push(("◇", "codex", Color::Rgb(242, 242, 240)));
        }
        if self.antigravity {
            out.push(("✦", "agy", Color::Rgb(92, 158, 255)));
        }
        if self.opencode {
            out.push(("◈", "opencode", Color::Rgb(207, 207, 207)));
        }
        if self.cursor {
            out.push(("▸", "cursor", Color::Rgb(127, 181, 181)));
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
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|dir| dir.join(name).is_file())
    })
}

#[derive(Clone, Debug)]
struct SetupOptions {
    theme: ThemePreset,
    agent_first: bool,
    prefix: PrefixPreset,
    usage_panel: bool,
    usage_claude: bool,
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
        let any_usage = detected.claude || detected.codex || detected.antigravity || detected.opencode;
        Self {
            theme: ThemePreset::PureBlack,
            agent_first: true,
            prefix: PrefixPreset::CtrlSpace,
            usage_panel: true,
            usage_claude: detected.claude || !any_usage,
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
        out.push_str("zoom = \"prefix+z\"\n");
        out.push_str("last_pane = \"prefix+;\"\n");
        out.push_str("previous_agent = \"alt+up\"\n");
        out.push_str("next_agent = \"alt+down\"\n");
        out.push_str("focus_agent = \"alt+1..9\"\n\n");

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

    #[cfg(any(unix, test))]
    fn render_wrapper_script(&self, binary: &Path) -> String {
        let mut out = String::new();
        out.push_str("#!/bin/sh\n");
        out.push_str("# Nucleonic launcher wrapper (generated by `nucleonic setup`)\n");
        if self.agent_first {
            out.push_str("export NUCLEONIC_AGENT_FIRST_SIDEBAR=1\n");
        }
        if self.usage_panel {
            let providers = self.selected_usage_providers().join(",");
            if !providers.is_empty() {
                out.push_str(&format!("export NUCLEONIC_USAGE_PROVIDERS='{providers}'\n"));
            }
            out.push_str(
                "if [ -z \"${NUCLEONIC_USAGE_COMMAND:-}\" ] && [ -x \"$HOME/.local/bin/nucleonic-usage\" ]; then\n",
            );
            out.push_str("  export NUCLEONIC_USAGE_COMMAND=\"$HOME/.local/bin/nucleonic-usage\"\n");
            out.push_str("fi\n");
        }
        let quoted_bin = shell_single_quote(&binary.to_string_lossy());
        out.push_str(&format!("exec {quoted_bin} \"$@\"\n"));
        out
    }
}

#[cfg(any(unix, test))]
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
enum SettingRow {
    Theme,
    Sidebar,
    Prefix,
    UsagePanel,
    UsageClaude,
    UsageCodex,
    UsageAntigravity,
    UsageOpenCode,
    DesktopToasts,
    ConfirmClose,
    SidebarWidth,
}

impl SettingRow {
    const ALL: &[Self] = &[
        Self::Theme,
        Self::Sidebar,
        Self::Prefix,
        Self::UsagePanel,
        Self::UsageClaude,
        Self::UsageCodex,
        Self::UsageAntigravity,
        Self::UsageOpenCode,
        Self::DesktopToasts,
        Self::ConfirmClose,
        Self::SidebarWidth,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Theme => "Theme",
            Self::Sidebar => "Sidebar layout",
            Self::Prefix => "Prefix key",
            Self::UsagePanel => "Usage panel",
            Self::UsageClaude => "  ├─ Claude",
            Self::UsageCodex => "  ├─ Codex",
            Self::UsageAntigravity => "  ├─ Antigravity",
            Self::UsageOpenCode => "  └─ OpenCode",
            Self::DesktopToasts => "Desktop toasts",
            Self::ConfirmClose => "Confirm close",
            Self::SidebarWidth => "Sidebar width",
        }
    }

    fn help(self) -> &'static str {
        match self {
            Self::Theme => "Pure black canvas puts colour exclusively on status and provider icons.",
            Self::Sidebar => "Agent-first surfaces active/blocked sessions at the top with Now/Next/Later lanes.",
            Self::Prefix => "Ctrl+Space avoids conflicting with Claude Code's Ctrl+B background shortcut.",
            Self::UsagePanel => "Shows live weekly & 5h limit bars at the bottom of the sidebar.",
            Self::UsageClaude => "Track Claude Code usage via statusLine hook or custom collector.",
            Self::UsageCodex => "Track Codex CLI rate limits via `codex app-server`.",
            Self::UsageAntigravity => "Track Antigravity / Gemini CLI quota when installed.",
            Self::UsageOpenCode => "Include OpenCode provider slot in the usage panel.",
            Self::DesktopToasts => "Clickable OS notifications when a background agent finishes or needs input.",
            Self::ConfirmClose => "Prompt before closing a workspace so running agents aren't killed by mistake.",
            Self::SidebarWidth => "48 columns fits full 2–4 word task titles cleanly without truncation.",
        }
    }

    fn value(self, opt: &SetupOptions) -> String {
        match self {
            Self::Theme => opt.theme.label().to_string(),
            Self::Sidebar => if opt.agent_first {
                "Agent-first triage"
            } else {
                "Classic workspaces"
            }
            .to_string(),
            Self::Prefix => opt.prefix.label().to_string(),
            Self::UsagePanel => if opt.usage_panel { "Enabled" } else { "Off" }.to_string(),
            Self::UsageClaude => toggle_badge(opt.usage_claude, opt.detected.claude),
            Self::UsageCodex => toggle_badge(opt.usage_codex, opt.detected.codex),
            Self::UsageAntigravity => toggle_badge(opt.usage_antigravity, opt.detected.antigravity),
            Self::UsageOpenCode => toggle_badge(opt.usage_opencode, opt.detected.opencode),
            Self::DesktopToasts => if opt.desktop_toasts {
                "System (clickable)"
            } else {
                "Off"
            }
            .to_string(),
            Self::ConfirmClose => if opt.confirm_close {
                "Ask first"
            } else {
                "Instant"
            }
            .to_string(),
            Self::SidebarWidth => opt.sidebar_width.label().to_string(),
        }
    }

    fn step(self, opt: &mut SetupOptions, forward: bool) {
        match self {
            Self::Theme => opt.theme = opt.theme.toggle(),
            Self::Sidebar => opt.agent_first = !opt.agent_first,
            Self::Prefix => {
                opt.prefix = if forward {
                    opt.prefix.next()
                } else {
                    opt.prefix.prev()
                }
            }
            Self::UsagePanel => opt.usage_panel = !opt.usage_panel,
            Self::UsageClaude => opt.usage_claude = !opt.usage_claude,
            Self::UsageCodex => opt.usage_codex = !opt.usage_codex,
            Self::UsageAntigravity => opt.usage_antigravity = !opt.usage_antigravity,
            Self::UsageOpenCode => opt.usage_opencode = !opt.usage_opencode,
            Self::DesktopToasts => opt.desktop_toasts = !opt.desktop_toasts,
            Self::ConfirmClose => opt.confirm_close = !opt.confirm_close,
            Self::SidebarWidth => opt.sidebar_width = opt.sidebar_width.toggle(),
        }
    }
}

fn toggle_badge(enabled: bool, detected: bool) -> String {
    let mark = if enabled { "[●] on " } else { "[ ] off" };
    if detected {
        format!("{mark}  · detected")
    } else {
        mark.to_string()
    }
}

struct ApplySummary {
    config_path: PathBuf,
    backup_path: Option<PathBuf>,
    wrapper_path: Option<PathBuf>,
}

fn apply_setup(opt: &SetupOptions) -> io::Result<ApplySummary> {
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

    Ok(ApplySummary {
        config_path,
        backup_path,
        wrapper_path,
    })
}

struct SetupScreen {
    options: SetupOptions,
    selected: usize,
    done: Option<ApplySummary>,
    error: Option<String>,
}

impl SetupScreen {
    fn new(options: SetupOptions) -> Self {
        Self {
            options,
            selected: 0,
            done: None,
            error: None,
        }
    }

    fn visible_rows(&self) -> Vec<SettingRow> {
        SettingRow::ALL
            .iter()
            .copied()
            .filter(|row| {
                self.options.usage_panel
                    || !matches!(
                        row,
                        SettingRow::UsageClaude
                            | SettingRow::UsageCodex
                            | SettingRow::UsageAntigravity
                            | SettingRow::UsageOpenCode
                    )
            })
            .collect()
    }

    fn render(&self, area: Rect, buf: &mut Buffer) {
        let bg = Color::Rgb(0, 0, 0);
        let border = Color::Rgb(36, 36, 38);
        let text = Color::Rgb(226, 226, 224);
        let subtext = Color::Rgb(182, 182, 180);
        let muted = Color::Rgb(148, 148, 148);
        let accent = Color::Rgb(154, 154, 158);
        let active_bg = Color::Rgb(22, 22, 24);
        let green = Color::Rgb(152, 191, 134);
        let red = Color::Rgb(236, 122, 112);

        Clear.render(area, buf);
        buf.set_style(area, Style::default().bg(bg).fg(text));

        let outer = Layout::default()
            .direction(Direction::Vertical)
            .margin(1)
            .constraints([
                Constraint::Length(4),
                Constraint::Min(12),
                Constraint::Length(2),
            ])
            .split(area);

        // ── Header ──────────────────────────────────────────────────────────
        let header_block = Block::default()
            .borders(Borders::BOTTOM)
            .border_style(Style::default().fg(border));
        let header_inner = header_block.inner(outer[0]);
        header_block.render(outer[0], buf);

        let os_label = if cfg!(target_os = "macos") {
            "macOS"
        } else if cfg!(target_os = "linux") {
            "Linux"
        } else {
            "Desktop"
        };
        let detected = self.options.detected.summary();
        let mut right_spans = vec![Span::styled(
            format!("{os_label}  ·  "),
            Style::default().fg(muted),
        )];
        if detected.is_empty() {
            right_spans.push(Span::styled("no agent CLIs detected", Style::default().fg(muted)));
        } else {
            for (i, (glyph, name, col)) in detected.iter().enumerate() {
                if i > 0 {
                    right_spans.push(Span::raw("  "));
                }
                right_spans.push(Span::styled(*glyph, Style::default().fg(*col)));
                right_spans.push(Span::styled(format!(" {name}"), Style::default().fg(subtext)));
            }
        }

        let header_lines = vec![
            Line::from(vec![
                Span::styled("◈ ", Style::default().fg(Color::Rgb(218, 119, 86))),
                Span::styled(
                    "N U C L E O N I C",
                    Style::default().fg(text).add_modifier(Modifier::BOLD),
                ),
                Span::styled("   setup", Style::default().fg(muted)),
            ]),
            Line::from(vec![Span::styled(
                "  calm agent-first terminal workspace · built on herdr",
                Style::default().fg(muted),
            )]),
            Line::from(
                std::iter::once(Span::raw("  "))
                    .chain(right_spans)
                    .collect::<Vec<_>>(),
            ),
        ];
        Paragraph::new(header_lines).render(header_inner, buf);

        // ── Body: Done confirmation OR split Config + Live Preview ──────────
        if let Some(summary) = &self.done {
            let mut lines = vec![
                Line::raw(""),
                Line::from(vec![
                    Span::styled("  ✓ ", Style::default().fg(green).add_modifier(Modifier::BOLD)),
                    Span::styled(
                        "Nucleonic is configured and ready.",
                        Style::default().fg(text).add_modifier(Modifier::BOLD),
                    ),
                ]),
                Line::raw(""),
                Line::from(vec![
                    Span::styled("    config   ", Style::default().fg(muted)),
                    Span::styled(summary.config_path.display().to_string(), Style::default().fg(text)),
                ]),
            ];
            if let Some(backup) = &summary.backup_path {
                lines.push(Line::from(vec![
                    Span::styled("    backup   ", Style::default().fg(muted)),
                    Span::styled(backup.display().to_string(), Style::default().fg(subtext)),
                ]));
            }
            if let Some(wrapper) = &summary.wrapper_path {
                lines.push(Line::from(vec![
                    Span::styled("    launcher ", Style::default().fg(muted)),
                    Span::styled(wrapper.display().to_string(), Style::default().fg(text)),
                ]));
            }
            lines.extend([
                Line::raw(""),
                Line::from(vec![
                    Span::styled("    next     ", Style::default().fg(muted)),
                    Span::styled(
                        "run `nucleonic` to attach (or `Ctrl+Space q` to reload an active session)",
                        Style::default().fg(subtext),
                    ),
                ]),
                Line::from(vec![
                    Span::styled("    usage    ", Style::default().fg(muted)),
                    Span::styled(
                        "optional: copy `contrib/nucleonic-usage` to `~/.local/bin/nucleonic-usage`",
                        Style::default().fg(muted),
                    ),
                ]),
            ]);
            Paragraph::new(lines).render(outer[1], buf);
            Paragraph::new(Line::from(vec![
                Span::styled("  ↵ / esc ", Style::default().fg(text).add_modifier(Modifier::BOLD)),
                Span::styled("exit", Style::default().fg(muted)),
            ]))
            .render(outer[2], buf);
            return;
        }

        let wide = outer[1].width >= 88;
        let columns = if wide {
            Layout::default()
                .direction(Direction::Horizontal)
                .constraints([Constraint::Percentage(56), Constraint::Percentage(44)])
                .split(outer[1])
        } else {
            Layout::default()
                .direction(Direction::Vertical)
                .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
                .split(outer[1])
        };

        // Left: Options
        let left_block = Block::default()
            .title(Span::styled(" configuration ", Style::default().fg(subtext)))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border));
        let left_inner = left_block.inner(columns[0]);
        left_block.render(columns[0], buf);

        let rows = self.visible_rows();
        let selected = self.selected.min(rows.len().saturating_sub(1));
        let mut opt_lines = Vec::with_capacity(rows.len() + 4);
        opt_lines.push(Line::raw(""));
        for (idx, row) in rows.iter().enumerate() {
            let is_sel = idx == selected;
            let rail = if is_sel {
                Span::styled(" ▎ ", Style::default().fg(Color::Rgb(218, 119, 86)))
            } else {
                Span::raw("   ")
            };
            let key_style = if is_sel {
                Style::default().fg(text).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(subtext)
            };
            let val_style = if is_sel {
                Style::default().fg(text)
            } else {
                Style::default().fg(muted)
            };
            let line = Line::from(vec![
                rail,
                Span::styled(format!("{:<18}", row.label()), key_style),
                Span::styled(row.value(&self.options), val_style),
            ]);
            opt_lines.push(if is_sel {
                line.style(Style::default().bg(active_bg))
            } else {
                line
            });
        }
        opt_lines.push(Line::raw(""));
        if let Some(current_row) = rows.get(selected) {
            opt_lines.push(Line::from(vec![
                Span::raw("   "),
                Span::styled(current_row.help(), Style::default().fg(muted)),
            ]));
        }
        if let Some(err) = &self.error {
            opt_lines.push(Line::from(vec![
                Span::raw("   "),
                Span::styled(err.as_str(), Style::default().fg(red)),
            ]));
        }
        Paragraph::new(opt_lines).render(left_inner, buf);

        // Right: Live Sidebar Preview
        let preview_bg = match self.options.theme {
            ThemePreset::PureBlack => Color::Rgb(0, 0, 0),
            ThemePreset::TerminalNative => Color::Reset,
        };
        let right_block = Block::default()
            .title(Span::styled(" live preview ", Style::default().fg(subtext)))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border))
            .style(Style::default().bg(preview_bg));
        let right_inner = right_block.inner(columns[1]);
        right_block.render(columns[1], buf);
        self.render_live_preview(right_inner, buf, preview_bg, accent, text, subtext, muted, green, red);

        // ── Footer Action Bar ───────────────────────────────────────────────
        let footer = Line::from(vec![
            Span::styled("  ↑↓ ", Style::default().fg(text).add_modifier(Modifier::BOLD)),
            Span::styled("move   ", Style::default().fg(muted)),
            Span::styled("←→ / space ", Style::default().fg(text).add_modifier(Modifier::BOLD)),
            Span::styled("change   ", Style::default().fg(muted)),
            Span::styled("↵ ", Style::default().fg(green).add_modifier(Modifier::BOLD)),
            Span::styled("apply & save   ", Style::default().fg(subtext)),
            Span::styled("esc ", Style::default().fg(text).add_modifier(Modifier::BOLD)),
            Span::styled("cancel", Style::default().fg(muted)),
        ]);
        Paragraph::new(footer).render(outer[2], buf);
    }

    #[allow(clippy::too_many_arguments)]
    fn render_live_preview(
        &self,
        area: Rect,
        buf: &mut Buffer,
        bg: Color,
        accent: Color,
        text: Color,
        subtext: Color,
        muted: Color,
        green: Color,
        red: Color,
    ) {
        let claude = Color::Rgb(218, 119, 86);
        let claude_soft = Color::Rgb(179, 98, 71);
        let codex = Color::Rgb(242, 242, 240);
        let codex_soft = Color::Rgb(198, 198, 197);
        let agy = Color::Rgb(92, 158, 255);
        let agy_soft = Color::Rgb(75, 130, 209);
        let opencode = Color::Rgb(207, 207, 207);
        let surface = Color::Rgb(36, 36, 38);
        let active_bg = Color::Rgb(22, 22, 24);

        let mut lines: Vec<Line<'_>> = Vec::new();
        if self.options.agent_first {
            lines.push(Line::from(vec![
                Span::styled("  Sessions", Style::default().fg(text).add_modifier(Modifier::BOLD)),
                Span::styled("                     priority", Style::default().fg(muted)),
            ]));
            lines.push(Line::from(Span::styled("  Now 3", Style::default().fg(subtext))));
            lines.push(Line::from(vec![
                Span::styled("▎ ", Style::default().fg(red)),
                Span::styled("● ", Style::default().fg(red)),
                Span::styled("Fix PDF export totals", Style::default().fg(text).add_modifier(Modifier::BOLD)),
                Span::styled("      4m", Style::default().fg(muted)),
            ]));
            lines.push(Line::from(vec![
                Span::styled("▎   ", Style::default().fg(red)),
                Span::styled("needs me  ", Style::default().fg(red)),
                Span::styled("◆ ", Style::default().fg(claude)),
                Span::styled("opus", Style::default().fg(claude_soft)),
            ]));
            lines.push(Line::raw(""));
            lines.push(
                Line::from(vec![
                    Span::styled("▎ ", Style::default().fg(accent)),
                    Span::styled("◐ ", Style::default().fg(text)),
                    Span::styled("Calm sidebar polish", Style::default().fg(text)),
                    Span::styled("        2m", Style::default().fg(muted)),
                ])
                .style(Style::default().bg(active_bg)),
            );
            lines.push(
                Line::from(vec![
                    Span::styled("▎   ", Style::default().fg(accent)),
                    Span::styled("working  ", Style::default().fg(subtext)),
                    Span::styled("◆ ", Style::default().fg(claude)),
                    Span::styled("sonnet", Style::default().fg(claude_soft)),
                    Span::styled(" / ", Style::default().fg(muted)),
                    Span::styled("✦ ", Style::default().fg(agy)),
                    Span::styled("pro", Style::default().fg(agy_soft)),
                ])
                .style(Style::default().bg(active_bg)),
            );
            lines.push(Line::raw(""));
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled("✓ ", Style::default().fg(green)),
                Span::styled("Review webhook retries", Style::default().fg(text).add_modifier(Modifier::BOLD)),
            ]));
            lines.push(Line::from(vec![
                Span::raw("    "),
                Span::styled("done  ", Style::default().fg(green)),
                Span::styled("◇ ", Style::default().fg(codex)),
                Span::styled("codex", Style::default().fg(codex_soft)),
            ]));
            lines.push(Line::raw(""));
            lines.push(Line::from(Span::styled("  Later ▸ 2", Style::default().fg(subtext))));
        } else {
            lines.push(Line::from(Span::styled(
                "  Workspaces",
                Style::default().fg(text).add_modifier(Modifier::BOLD),
            )));
            lines.push(Line::from(vec![
                Span::styled("▎ ", Style::default().fg(accent)),
                Span::styled("● ", Style::default().fg(red)),
                Span::styled("acme-app", Style::default().fg(text)),
            ]));
            lines.push(Line::from(vec![
                Span::raw("  "),
                Span::styled("✓ ", Style::default().fg(green)),
                Span::styled("website", Style::default().fg(subtext)),
            ]));
        }

        // Bottom machines + optional usage panel
        let rule = "─".repeat(area.width.min(44) as usize);
        lines.push(Line::raw(""));
        lines.push(Line::from(Span::styled(rule.clone(), Style::default().fg(surface))));
        lines.push(Line::from(vec![
            Span::styled("  ● ", Style::default().fg(green)),
            Span::styled("Local   ", Style::default().fg(text)),
            Span::styled("1 needs me", Style::default().fg(red)),
            Span::styled(" · 3 sessions", Style::default().fg(muted)),
        ]));

        if self.options.usage_panel {
            lines.push(Line::from(Span::styled(
                format!("─ usage {} 7d  reset", "─".repeat(area.width.saturating_sub(19).min(24) as usize)),
                Style::default().fg(muted),
            )));
            if self.options.usage_claude {
                lines.push(Line::from(vec![
                    Span::styled(" ◆ ", Style::default().fg(claude)),
                    Span::styled("━━━━━━━━━", Style::default().fg(claude)),
                    Span::styled("┃", Style::default().fg(Color::Rgb(178, 160, 240))),
                    Span::styled("───────", Style::default().fg(surface)),
                    Span::styled(" 52%  3d12h", Style::default().fg(text)),
                ]));
            }
            if self.options.usage_codex {
                lines.push(Line::from(vec![
                    Span::styled(" ◇ ", Style::default().fg(codex)),
                    Span::styled("━━━", Style::default().fg(Color::Rgb(196, 196, 194))),
                    Span::styled("──────────────", Style::default().fg(surface)),
                    Span::styled(" 18%  4d18h", Style::default().fg(text)),
                ]));
            }
            if self.options.usage_antigravity {
                lines.push(Line::from(vec![
                    Span::styled(" ✦ ", Style::default().fg(agy)),
                    Span::styled("━━", Style::default().fg(agy)),
                    Span::styled("───────────────", Style::default().fg(surface)),
                    Span::styled("  9%  6d04h", Style::default().fg(text)),
                ]));
            }
            if self.options.usage_opencode {
                lines.push(Line::from(vec![
                    Span::styled(" ◈ ", Style::default().fg(opencode)),
                    Span::styled("━━━━", Style::default().fg(opencode)),
                    Span::styled("─────────────", Style::default().fg(surface)),
                    Span::styled(" 24%  5d09h", Style::default().fg(text)),
                ]));
            }
        }

        Paragraph::new(lines)
            .style(Style::default().bg(bg))
            .render(area, buf);
    }
}

pub(super) fn run_setup_command(args: &[String]) -> io::Result<i32> {
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help" | "help")) {
        println!(
            "nucleonic setup — interactive terminal setup wizard\n\n\
             Usage:\n  \
               nucleonic setup                 Launch interactive setup TUI\n  \
               nucleonic setup --defaults      Write recommended config non-interactively\n  \
               nucleonic setup --print-config  Print generated config.toml to stdout\n"
        );
        return Ok(0);
    }

    let options = SetupOptions::from_detected(DetectedAgents::detect());

    if args.iter().any(|a| a == "--print-config") {
        print!("{}", options.render_config_toml());
        return Ok(0);
    }

    if args.iter().any(|a| a == "--defaults") {
        let summary = apply_setup(&options)?;
        println!("Nucleonic configured:");
        println!("  config:   {}", summary.config_path.display());
        if let Some(backup) = summary.backup_path {
            println!("  backup:   {}", backup.display());
        }
        if let Some(wrapper) = summary.wrapper_path {
            println!("  launcher: {}", wrapper.display());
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

    run_interactive_tui(options)
}

fn run_interactive_tui(options: SetupOptions) -> io::Result<i32> {
    let mut stdout = io::stdout();
    enable_raw_mode()?;
    if let Err(err) = execute!(stdout, EnterAlternateScreen) {
        let _ = disable_raw_mode();
        return Err(err);
    }
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = match Terminal::new(backend) {
        Ok(terminal) => terminal,
        Err(err) => {
            let _ = disable_raw_mode();
            let _ = execute!(io::stdout(), LeaveAlternateScreen);
            return Err(err);
        }
    };
    let mut screen = SetupScreen::new(options);

    let result = (|| -> io::Result<i32> {
        loop {
            terminal.draw(|frame| {
                let area = frame.area();
                screen.render(area, frame.buffer_mut());
            })?;
            if !event::poll(Duration::from_millis(200))? {
                continue;
            }
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }
                if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
                    return Ok(0);
                }
                if screen.done.is_some() {
                    if matches!(key.code, KeyCode::Enter | KeyCode::Esc | KeyCode::Char('q')) {
                        return Ok(0);
                    }
                    continue;
                }
                let rows = screen.visible_rows();
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') => return Ok(0),
                    KeyCode::Up | KeyCode::Char('k') => {
                        screen.selected = if screen.selected == 0 {
                            rows.len().saturating_sub(1)
                        } else {
                            screen.selected - 1
                        };
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        screen.selected = (screen.selected + 1) % rows.len().max(1);
                    }
                    KeyCode::Right | KeyCode::Char(' ') | KeyCode::Char('l') => {
                        if let Some(row) = rows.get(screen.selected).copied() {
                            row.step(&mut screen.options, true);
                            screen.error = None;
                        }
                    }
                    KeyCode::Left | KeyCode::Char('h') => {
                        if let Some(row) = rows.get(screen.selected).copied() {
                            row.step(&mut screen.options, false);
                            screen.error = None;
                        }
                    }
                    KeyCode::Enter => match apply_setup(&screen.options) {
                        Ok(summary) => {
                            screen.done = Some(summary);
                            screen.error = None;
                        }
                        Err(err) => {
                            screen.error = Some(format!("could not write config: {err}"));
                        }
                    },
                    _ => {}
                }
            }
        }
    })();

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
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
    fn setup_screen_renders_header_options_and_live_preview() {
        let detected = DetectedAgents {
            claude: true,
            codex: true,
            antigravity: false,
            opencode: false,
            cursor: false,
        };
        let screen = SetupScreen::new(SetupOptions::from_detected(detected));
        let area = Rect::new(0, 0, 110, 32);
        let mut buf = Buffer::empty(area);
        screen.render(area, &mut buf);
        let text: String = buf.content.iter().map(|c| c.symbol()).collect();
        assert!(text.contains("N U C L E O N I C"));
        assert!(text.contains("configuration"));
        assert!(text.contains("live preview"));
        assert!(text.contains("Pure Black (Nucleonic)"));
        assert!(text.contains("Fix PDF export totals"));
    }
}
