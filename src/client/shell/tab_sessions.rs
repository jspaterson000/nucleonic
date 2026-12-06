//! Panes in one tab are one session in the list. Splitting a pane
//! and starting a second agent beside the first does not add a second row; the
//! row shows both agents' logos ("A / B").
//!
//! The lead is the tab's first pane (lowest pane number). Its triage key holds
//! the session's name, lane and manual order, so the row does not jump when
//! another pane starts or stops work. The row shows the most urgent member's
//! state. Only the agent-first sidebar merges (`on`); the upstream sidebar and
//! a custom agent view list panes one by one, as before.
use crate::protocol::{ClientShellAgent, ClientShellSnapshot};

fn pane_order(agent: &ClientShellAgent) -> (usize, &str) {
    let number = agent
        .pane_id
        .strip_prefix(agent.workspace_id.as_str())
        .and_then(|rest| rest.strip_prefix(":p"))
        .and_then(crate::workspace::decode_public_number)
        .unwrap_or(usize::MAX);
    (number, agent.pane_id.as_str())
}

fn merges(snapshot: &ClientShellSnapshot, on: bool) -> bool {
    on && snapshot.agent_view_label.is_none()
}

/// The session members of the pane's tab, lead first. Only the pane itself
/// when a custom agent view is on.
pub(super) fn members<'a>(
    snapshot: &'a ClientShellSnapshot,
    pane_id: &str,
    on: bool,
) -> Vec<&'a ClientShellAgent> {
    let Some(agent) = snapshot.agents.iter().find(|a| a.pane_id == pane_id) else {
        return Vec::new();
    };
    if !merges(snapshot, on) {
        return vec![agent];
    }
    let mut members = snapshot
        .agents
        .iter()
        .filter(|candidate| candidate.tab_id == agent.tab_id)
        .collect::<Vec<_>>();
    members.sort_by(|left, right| pane_order(left).cmp(&pane_order(right)));
    members
}

/// The lead of the pane's session (the pane itself when it is alone).
pub(super) fn lead<'a>(
    snapshot: &'a ClientShellSnapshot,
    pane_id: &str,
    on: bool,
) -> Option<&'a ClientShellAgent> {
    members(snapshot, pane_id, on).into_iter().next()
}

/// The lead's pane id, or the pane itself when it is not in the snapshot.
pub(super) fn lead_pane_id(snapshot: &ClientShellSnapshot, pane_id: &str, on: bool) -> String {
    lead(snapshot, pane_id, on).map_or_else(|| pane_id.to_owned(), |lead| lead.pane_id.clone())
}

/// A pane beside the lead: its session is listed under the lead.
pub(super) fn is_companion(
    snapshot: &ClientShellSnapshot,
    agent: &ClientShellAgent,
    on: bool,
) -> bool {
    lead(snapshot, &agent.pane_id, on).is_some_and(|lead| lead.pane_id != agent.pane_id)
}

/// Some member of the pane's session is the focused pane.
pub(super) fn any_focused(snapshot: &ClientShellSnapshot, pane_id: &str, on: bool) -> bool {
    members(snapshot, pane_id, on)
        .iter()
        .any(|member| member.focused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::schema::AgentStatus;

    fn agent(pane_id: &str, tab_id: &str) -> ClientShellAgent {
        ClientShellAgent {
            pane_id: pane_id.into(),
            workspace_id: pane_id.split(':').next().unwrap().into(),
            tab_id: tab_id.into(),
            name: None,
            display_agent: None,
            agent: Some("claude".into()),
            title: None,
            terminal_title: None,
            terminal_title_stripped: None,
            agent_status: AgentStatus::Idle,
            state_change_seq: 1,
            state_labels: vec![],
            tokens: vec![],
            focused: false,
        }
    }

    #[test]
    fn the_first_pane_leads_a_split_tab_and_pane_numbers_sort_as_numbers() {
        let mut snapshot = crate::client::shell::tests::snapshot();
        // Pane "A" is number 10 and pane "9" is number 9: a string sort gets this wrong.
        snapshot.agents = vec![
            agent("w1:pA", "w1:t1"),
            agent("w1:p9", "w1:t1"),
            agent("w2:p1", "w2:t1"),
        ];
        assert_eq!(lead_pane_id(&snapshot, "w1:pA", true), "w1:p9");
        assert!(is_companion(&snapshot, &snapshot.agents[0], true));
        assert!(!is_companion(&snapshot, &snapshot.agents[1], true));
        assert!(!is_companion(&snapshot, &snapshot.agents[2], true));
        // The upstream sidebar lists every pane.
        assert!(!is_companion(&snapshot, &snapshot.agents[0], false));

        snapshot.agent_view_label = Some("custom".into());
        assert!(!is_companion(&snapshot, &snapshot.agents[0], true));
    }
}
