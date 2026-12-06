//! Local sidebar preview: renders the agent-first sidebar with the user's
//! config and sample sessions into an HTML file, so a style change can be
//! looked at in a browser. Run with:
//! HERDR_PREVIEW_HTML=/tmp/x.html cargo test calm_preview -- --ignored
use super::*;

fn session(
    snapshot: &mut ClientShellSnapshot,
    index: usize,
    title: &str,
    folder: &str,
    agent_kind: &str,
    status: AgentStatus,
    host: &str,
    extra: &[(&str, &str)],
) {
    let ws = format!("ws_p{index}");
    let tab = format!("tab_p{index}");
    let pane = format!("pane_p{index}");
    let mut workspace = snapshot.workspaces[0].clone();
    workspace.workspace_id = ws.clone();
    workspace.label = folder.into();
    workspace.focused = false;
    snapshot.workspaces.push(workspace);
    let mut t = snapshot.tabs[0].clone();
    t.tab_id = tab.clone();
    t.workspace_id = ws.clone();
    t.focused = false;
    snapshot.tabs.push(t);
    let mut p = snapshot.panes[0].clone();
    p.pane_id = pane.clone();
    p.workspace_id = ws.clone();
    p.tab_id = tab.clone();
    p.focused = false;
    snapshot.panes.push(p);
    let icon = match agent_kind {
        "claude" => "\u{f5003}",
        "codex" => "\u{f5002}",
        "opencode" => "\u{f5004}",
        _ => "\u{f5005}",
    };
    let mut tokens = vec![
        ("session_title".to_string(), title.to_string()),
        ("folder".to_string(), folder.to_string()),
        ("host".to_string(), host.to_string()),
        ("agent_icon".to_string(), icon.to_string()),
        ("session_key".to_string(), format!("preview-{index}")),
        (
            "model".to_string(),
            match agent_kind {
                "claude" if index % 3 == 2 => "sonnet",
                "claude" => "opus",
                "codex" if index == 9 => "mini",
                "codex" => "codex",
                _ => "pro",
            }
            .to_string(),
        ),
    ];
    if matches!(status, AgentStatus::Working | AgentStatus::Blocked) {
        tokens.push(("age".into(), format!("{}m", 3 + index * 4)));
    }
    for (k, v) in extra {
        tokens.push(((*k).into(), (*v).into()));
    }
    snapshot.agents.push(ClientShellAgent {
        pane_id: pane,
        workspace_id: ws,
        tab_id: tab,
        name: None,
        display_agent: None,
        agent: Some(agent_kind.into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: status,
        state_change_seq: index as u64 + 1,
        state_labels: vec![],
        tokens,
        focused: index == 2,
    });
}

/// A second agent split beside session `index`, in the same tab.
fn split_beside(snapshot: &mut ClientShellSnapshot, index: usize, kind: &str, status: AgentStatus) {
    let lead = snapshot
        .agents
        .iter()
        .find(|agent| agent.pane_id == format!("pane_p{index}"))
        .unwrap()
        .clone();
    let icon = match kind {
        "claude" => "\u{f5003}",
        "codex" => "\u{f5002}",
        _ => "\u{f5005}",
    };
    let mut beside = lead;
    beside.pane_id = format!("pane_p{index}b");
    beside.agent = Some(kind.into());
    beside.agent_status = status;
    beside.focused = false;
    beside
        .tokens
        .retain(|(key, _)| key == "host" || key == "folder");
    beside.tokens.extend([
        ("agent_icon".to_string(), icon.to_string()),
        ("session_key".to_string(), format!("preview-{index}b")),
        ("session_title".to_string(), "beside".to_string()),
        ("model".to_string(), String::new()),
        ("age".to_string(), "2m".to_string()),
    ]);
    snapshot.agents.push(beside);
}

fn hex(value: u32, fallback: &str) -> String {
    match value >> 24 {
        0x02 => format!("#{:06x}", value & 0xFF_FF_FF),
        _ => fallback.to_string(),
    }
}

#[test]
#[ignore]
fn calm_preview() {
    let Some(out) = std::env::var_os("HERDR_PREVIEW_HTML") else {
        return;
    };
    let home = std::env::var("HOME").unwrap();
    // HERDR_PREVIEW_CONFIG tries a config before it goes live.
    let path = std::env::var("HERDR_PREVIEW_CONFIG")
        .unwrap_or_else(|_| format!("{home}/.config/herdr/config.toml"));
    let text = std::fs::read_to_string(path).unwrap();
    let config: Config = toml::from_str(&text).unwrap();
    let (mut state, remote) = super::endpoints::state_with_remote();
    state.config = ClientShellConfig::from_config(&config);
    state.config.agent_first_sidebar = true;
    state.sidebar_width = 48;
    state.sidebar_section_split = 0.22;

    let mut local = snapshot();
    local.agents.clear();
    session(
        &mut local,
        1,
        "Fix PDF export totals",
        "acme-app",
        "claude",
        AgentStatus::Blocked,
        "\u{f179}",
        &[],
    );
    session(
        &mut local,
        2,
        "Herdr calm sidebar",
        "herdr",
        "claude",
        AgentStatus::Working,
        "\u{f179}",
        &[("pr", "#3650 · checks failing"), ("pr_state", "failing")],
    );
    session(
        &mut local,
        3,
        "Review webhook retries",
        "acme-app",
        "codex",
        AgentStatus::Done,
        "\u{f179}",
        &[("pr", "#3652 · landed"), ("pr_state", "landed")],
    );
    session(
        &mut local,
        4,
        "Update onboarding copy",
        "acme-app",
        "claude",
        AgentStatus::Idle,
        "\u{f179}",
        &[("triage_status", "review")],
    );
    // Split: Antigravity working beside an idle Claude session.
    split_beside(&mut local, 4, "agy", AgentStatus::Working);
    session(
        &mut local,
        5,
        "Usage forecast spread",
        "herdr",
        "claude",
        AgentStatus::Idle,
        "\u{f179}",
        &[("triage_lane", "next")],
    );
    session(
        &mut local,
        6,
        "Audit logging cleanup",
        "acme-docs",
        "codex",
        AgentStatus::Idle,
        "\u{f179}",
        &[("triage_lane", "later")],
    );
    split_beside(&mut local, 6, "claude", AgentStatus::Idle);
    session(
        &mut local,
        7,
        "Old landing page tweaks",
        "website",
        "claude",
        AgentStatus::Idle,
        "\u{f179}",
        &[("triage_lane", "later"), ("triage_status", "waiting")],
    );
    state.set_snapshot(Box::new(local));
    let mut workstation = snapshot();
    workstation.boot_id = "remote-boot".into();
    workstation.agents.clear();
    workstation.focused_pane_id = None;
    session(
        &mut workstation,
        8,
        "Scene lighting pass",
        "renderer",
        "claude",
        AgentStatus::Working,
        "\u{e712}",
        &[],
    );
    session(
        &mut workstation,
        9,
        "Staging server logs",
        "ops",
        "codex",
        AgentStatus::Done,
        "\u{e712}",
        &[],
    );
    session(
        &mut workstation,
        10,
        "Optimize CI runner cache",
        "acme-app",
        "claude",
        AgentStatus::Working,
        "\u{e712}",
        &[("activity", "background")],
    );
    state.set_endpoint_snapshot(&remote, Box::new(workstation));
    state.endpoints[0].label = "mac".into();
    if state.endpoints.len() > 1 {
        state.endpoints[1].label = "workstation".into();
    }

    for key in ["session:preview-3", "session:preview-9"] {
        state.triage.items.insert(
            key.into(),
            crate::client::shell::triage::TriageEntry {
                ready: true,
                ..Default::default()
            },
        );
    }
    state.usage = crate::client::shell::usage::Usage::preview(&{
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let week = now + 3 * 86400 + 17 * 3600;
        serde_json::json!({
            "claude": {"checked_at": now, "windows": [{"minutes": 10080, "used_percent": 50.0, "resets_at": week}],
                       "scoped": [{"minutes": 10080, "used_percent": 64.0, "resets_at": week, "label": "Model"}]},
            "claude2": {"checked_at": now, "windows": [{"minutes": 10080, "used_percent": 51.0, "resets_at": week + 5 * 3600}],
                        "scoped": [{"minutes": 10080, "used_percent": 72.0, "resets_at": week + 5 * 3600, "label": "Model"}]},
            "codex": {"checked_at": now, "windows": [{"minutes": 10080, "used_percent": 14.0, "resets_at": week + 86400}]},
            "antigravity": {"checked_at": now, "windows": [
                {"minutes": 300, "used_percent": 8.0, "resets_at": now + 7200},
                {"minutes": 10080, "used_percent": 4.0, "resets_at": now + 6 * 86400}]}
        })
        .to_string()
    });
    state.compose(110, 44).expect("first frame");
    let frame = state.compose(110, 44).expect("frame");
    let mut html = String::from(
        "<!doctype html><meta charset=utf-8><style>@font-face{font-family:NF;src:local('Symbols Nerd Font Mono'),local('SymbolsNerdFontMono-Regular')}body{background:#000;margin:24px}\
         pre{font:14px/1.25 'JetBrainsMono Nerd Font','Symbols Nerd Font Mono',Menlo,monospace;margin:0}\
         span{white-space:pre}</style><pre>",
    );
    for row in frame.cells.chunks(frame.width as usize) {
        for cell in row.iter().take(56) {
            let fg = hex(cell.fg, "#e2e2e0");
            let bg = hex(cell.bg, "#000000");
            let bold = if cell.modifier & 0b1 != 0 {
                "font-weight:700;"
            } else {
                ""
            };
            let dim = if cell.modifier & 0b10 != 0 {
                "opacity:.6;"
            } else {
                ""
            };
            let sym = match cell.symbol.as_str() {
                "" => " ".to_string(),
                "<" => "&lt;".into(),
                ">" => "&gt;".into(),
                "&" => "&amp;".into(),
                s => s.to_string(),
            };
            html.push_str(&format!(
                "<span style=\"color:{fg};background:{bg};{bold}{dim}\">{sym}</span>"
            ));
        }
        html.push('\n');
    }
    html.push_str("</pre>");
    std::fs::write(out, html).unwrap();
}
