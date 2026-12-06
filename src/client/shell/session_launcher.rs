//! Presentation for shell sessions and focus following the local new-session chooser.
use super::*;
use std::time::{Duration, Instant};

pub(super) struct PendingSessionLaunch {
    origin: String,
    existing: HashSet<(ClientEndpointId, String)>,
    deadline: Instant,
}

// Keep server agent detection authoritative. These entries exist only in the
// agent-first client presentation and are replaced by the real agent on its next snapshot.
pub(super) fn include_shell_sessions(snapshot: &mut ClientShellSnapshot, machine: &str) {
    let host = host_glyph(machine);
    let agents = snapshot
        .agents
        .iter()
        .map(|a| a.pane_id.clone())
        .collect::<HashSet<_>>();
    // A pane beside an agent (a split or companion preview pane)
    // belongs to that agent's session; it is not a session of its own.
    let agent_tabs = snapshot
        .agents
        .iter()
        .map(|a| a.tab_id.clone())
        .collect::<HashSet<_>>();
    for pane in &snapshot.panes {
        if agents.contains(&pane.pane_id) || agent_tabs.contains(&pane.tab_id) {
            continue;
        }
        snapshot.agents.push(crate::protocol::ClientShellAgent {
            pane_id: pane.pane_id.clone(),
            workspace_id: pane.workspace_id.clone(),
            tab_id: pane.tab_id.clone(),
            name: None,
            display_agent: None,
            agent: None,
            title: pane.label.clone(),
            terminal_title: None,
            terminal_title_stripped: None,
            agent_status: crate::api::schema::AgentStatus::Unknown,
            state_change_seq: 0,
            state_labels: vec![("unknown".into(), SHELL_LABEL.into())],
            tokens: vec![
                ("session_title".into(), "New session".into()),
                ("host".into(), host.clone()),
            ],
            focused: pane.focused,
        });
    }
}

const SHELL_LABEL: &str = "Shell";

/// Same machine glyphs herdr-titles puts in `$host` for agent rows (Apple / Linux).
fn host_glyph(machine: &str) -> String {
    match machine.to_ascii_lowercase().as_str() {
        "local" if cfg!(target_os = "macos") => "\u{f179}".into(),
        "local" => "\u{e712}".into(),
        "mac" | "macos" => "\u{f179}".into(),
        _ => "\u{e712}".into(),
    }
}

/// Rows added by `include_shell_sessions` (no detected agent behind them).
pub(super) fn is_shell_session(agent: &crate::protocol::ClientShellAgent) -> bool {
    agent.agent.is_none()
        && agent.display_agent.is_none()
        && agent.agent_status == crate::api::schema::AgentStatus::Unknown
        && agent
            .state_labels
            .iter()
            .any(|(state, label)| state == "unknown" && label == SHELL_LABEL)
}

/// Workspace token herdr-launch sets on a shell session opened from the picker.
/// Such a shell is a session in its own right: it stays in the agents list (and out
/// of the herdr-titles reaper) like an agent does, not only while you're in it.
pub(super) const KEPT_SESSION_TOKEN: &str = "session_kind";

pub(super) fn is_kept_session(snapshot: &ClientShellSnapshot, workspace_id: &str) -> bool {
    snapshot
        .workspaces
        .iter()
        .find(|w| w.workspace_id == workspace_id)
        .is_some_and(|w| w.tokens.iter().any(|(key, _)| key == KEPT_SESSION_TOKEN))
}

/// A plain shell the sidebar leaves out: not a picker session and not the one in view.
pub(super) fn is_hidden_shell(
    snapshot: &ClientShellSnapshot,
    agent: &crate::protocol::ClientShellAgent,
    in_view: bool,
) -> bool {
    is_shell_session(agent) && !in_view && !is_kept_session(snapshot, &agent.workspace_id)
}

impl ClientShellState {
    pub(super) fn arm_session_launch(&mut self) {
        let Some(origin) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.focused_pane_id.clone())
        else {
            return;
        };
        self.pending_session_launch = Some(PendingSessionLaunch {
            origin,
            existing: self
                .endpoints
                .iter()
                .flat_map(|e| {
                    e.snapshot.iter().flat_map(|s| {
                        s.workspaces
                            .iter()
                            .map(|w| (e.endpoint_id.clone(), w.workspace_id.clone()))
                    })
                })
                .collect(),
            deadline: Instant::now() + Duration::from_secs(600),
        });
    }

    /// Follow a session made by the new-session picker (herdr-launch).
    ///
    /// The picker's key is resolved by the server, so the client is never told a
    /// launch started. Instead herdr-launch tags the new workspace with
    /// `launch_origin=<pane the picker was opened from>` (30s TTL), and while that
    /// pane is still the one in view we switch to the tagged workspace once. This is
    /// what moves the view when the picker runs on one machine and the session is
    /// created on the other (the server's own --focus only covers its own machine).
    pub(crate) fn tick_session_launch(&mut self, now: Instant, outcome: &mut ClientShellInput) {
        if let Some(pending) = self.pending_session_launch.as_ref() {
            if now >= pending.deadline {
                self.pending_session_launch = None;
            }
        }
        if !self.config.agent_first_sidebar
            || self.popup_pending
            || self.popup_terminal_id.is_some()
        {
            return;
        }
        let Some(origin) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.focused_pane_id.clone())
        else {
            return;
        };
        let target = self
            .endpoints
            .iter()
            .filter(|e| e.status == ClientEndpointStatus::Online)
            .find_map(|e| {
                e.snapshot
                    .as_ref()?
                    .workspaces
                    .iter()
                    .find(|w| {
                        !self
                            .followed_session_launches
                            .contains(&(e.endpoint_id.clone(), w.workspace_id.clone()))
                            && w.tokens
                                .iter()
                                .any(|(key, value)| key == "launch_origin" && value == &origin)
                    })
                    .map(|w| (e.endpoint_id.clone(), w.workspace_id.clone()))
            });
        let Some((endpoint, workspace)) = target else {
            return;
        };
        self.followed_session_launches
            .insert((endpoint.clone(), workspace.clone()));
        self.pending_session_launch = None;
        if self.snapshot.as_ref().is_some_and(|s| {
            endpoint == self.active_endpoint_id
                && s.focused_workspace_id.as_deref() == Some(workspace.as_str())
        }) {
            return; // already there (same-machine launch: the server focused it)
        }
        self.mode = ClientShellMode::Terminal;
        self.focus_or_activate(
            endpoint,
            ClientEndpointFocusTarget::Workspace(workspace),
            outcome,
        );
        outcome.repaint = true;
    }
}
