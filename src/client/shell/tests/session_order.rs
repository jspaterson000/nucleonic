//! Session sorting, naming, context menu, and model badges.
use super::*;
use crossterm::event::{KeyModifiers, MouseButton, MouseEventKind};

fn state_with_sessions(titles: &[&str]) -> ClientShellState {
    let (mut state, _) = super::endpoints::state_with_remote();
    state.config.agent_first_sidebar = true;
    state.config.agent_panel_sort = crate::config::AgentPanelSortConfig::Priority;
    state.sidebar_section_split = 0.2;
    let mut snapshot = snapshot();
    snapshot.agents.clear();
    for (index, title) in titles.iter().enumerate() {
        let ws = format!("ws_s{index}");
        let mut workspace = snapshot.workspaces[0].clone();
        workspace.workspace_id = ws.clone();
        workspace.focused = false;
        snapshot.workspaces.push(workspace);
        let mut tab = snapshot.tabs[0].clone();
        tab.tab_id = format!("tab_s{index}");
        tab.workspace_id = ws.clone();
        snapshot.tabs.push(tab);
        snapshot.agents.push(ClientShellAgent {
            pane_id: format!("pane_s{index}"),
            workspace_id: ws,
            tab_id: format!("tab_s{index}"),
            name: None,
            display_agent: None,
            agent: Some("claude".into()),
            title: Some((*title).into()),
            terminal_title: None,
            terminal_title_stripped: None,
            agent_status: AgentStatus::Idle,
            state_change_seq: (titles.len() - index) as u64,
            state_labels: vec![],
            tokens: vec![
                ("session_key".into(), format!("k{index}")),
                ("session_title".into(), (*title).into()),
            ],
            focused: false,
        });
    }
    state.set_snapshot(Box::new(snapshot));
    state.compose(100, 50).expect("frame");
    state
}

fn order(state: &ClientShellState) -> Vec<String> {
    let snap = state.snapshot.as_deref().unwrap();
    state
        .hits
        .endpoint_agents
        .iter()
        .filter_map(|(_, ep, pane_id)| {
            if *ep != ClientEndpointId::Local {
                return None;
            }
            snap.agents
                .iter()
                .find(|a| a.pane_id == *pane_id)
                .map(|a| super::super::triage::TriageState::key_for(ep, a))
        })
        .filter(|key| key.starts_with("session:"))
        .collect()
}

fn mouse(state: &mut ClientShellState, kind: MouseEventKind, column: u16, row: u16) {
    state.handle_raw_events(vec![RawInputEvent::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::empty(),
    })]);
}

#[test]
fn right_clicking_another_session_while_menu_is_open_switches_to_it() {
    let mut state = state_with_sessions(&["alpha", "beta"]);
    let first_rect = state
        .hits
        .endpoint_agents
        .iter()
        .find(|(_, _, pid)| pid == "pane_s0")
        .unwrap()
        .0;
    let second_rect = state
        .hits
        .endpoint_agents
        .iter()
        .find(|(_, _, pid)| pid == "pane_s1")
        .unwrap()
        .0;
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Right),
        first_rect.x + 2,
        first_rect.y,
    );
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Agent { ref pane_id, .. },
            ..
        })) if pane_id == "pane_s0"
    ));
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Right),
        second_rect.x + 2,
        second_rect.y,
    );
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Agent { ref pane_id, .. },
            ..
        })) if pane_id == "pane_s1"
    ));
}

#[test]
fn claude_keeps_brand_colour_and_shows_spaced_tinted_model_name() {
    let mut state = state_with_sessions(&["alpha"]);
    let config: Config = toml::from_str(
        r#"
[ui.sidebar.agents]
rows = [["state_icon", "$session_title"], ["state_text", "$agent_icon"]]
"#,
    )
    .unwrap();
    let mut shell = ClientShellConfig::from_config(&config);
    shell.agent_first_sidebar = true;
    shell.agent_panel_sort = crate::config::AgentPanelSortConfig::Priority;
    state.config = shell;
    let mut next = state.snapshot.as_deref().unwrap().clone();
    next.agents[0].tokens.extend([
        ("agent_icon".into(), "\u{f5003}".into()),
        ("model".into(), "sonnet".into()),
    ]);
    state.set_snapshot(Box::new(next));
    let frame = state.compose(100, 50).expect("frame");
    let lines: Vec<String> = frame
        .cells
        .chunks(frame.width as usize)
        .map(|row| row.iter().take(40).map(|c| c.symbol.as_str()).collect())
        .collect();
    let alpha = lines.iter().position(|l| l.contains("alpha")).unwrap();
    let detail = &lines[alpha + 1];
    assert!(
        detail.contains("\u{f5003} sonnet"),
        "expected spaced 󵀃 sonnet: {detail:?}"
    );
    let row_cells = &frame.cells[(alpha + 1) * frame.width as usize..(alpha + 2) * frame.width as usize];
    let icon_pos = row_cells.iter().position(|c| c.symbol == "\u{f5003}").unwrap();
    // Claude orange RGB(218, 119, 86) = 0xda7756.
    assert_eq!(row_cells[icon_pos].fg & 0xFF_FF_FF, 0xda_77_56);
    // Model word "sonnet" starts 2 cells after the icon, tinted in soft Claude orange.
    assert_eq!(row_cells[icon_pos + 2].symbol, "s");
    assert_eq!(row_cells[icon_pos + 2].fg & 0xFF_FF_FF, 0xb3_62_47);
}

#[test]
fn rapid_next_agent_steps_through_rows_without_waiting_for_snapshot() {
    let mut state = state_with_sessions(&["alpha", "beta", "gamma"]);
    let mut next = state.snapshot.as_deref().unwrap().clone();
    next.focused_pane_id = Some("pane_s0".into());
    state.set_snapshot(Box::new(next));
    state.compose(100, 50).expect("frame");

    let mut out1 = ClientShellInput::default();
    assert!(state.handle_endpoint_navigation(crate::input::KeybindAction::NextAgent, &mut out1));
    assert_eq!(
        state.pending_agent_focus.as_ref().map(|(_, p, _)| p.as_str()),
        Some("pane_s1")
    );
    // Second Option+Down before server snapshot confirms pane_s1 advances to pane_s2.
    let mut out2 = ClientShellInput::default();
    assert!(state.handle_endpoint_navigation(crate::input::KeybindAction::NextAgent, &mut out2));
    assert_eq!(
        state.pending_agent_focus.as_ref().map(|(_, p, _)| p.as_str()),
        Some("pane_s2")
    );
}

#[test]
fn a_session_name_replaces_the_auto_title_and_blank_restores_it() {
    let mut state = state_with_sessions(&["alpha"]);
    let key = order(&state)[0].clone();
    let agent = state.snapshot.as_deref().unwrap().agents[0].clone();
    let base = state.triage.resolve(&ClientEndpointId::Local, &agent);
    state.triage.set_name(
        key.clone(),
        "pane:local:pane_s0".into(),
        base.clone(),
        Some("  Release notes  ".into()),
    );
    let rows = super::super::agent_sidebar::agent_rows(
        state.snapshot.as_deref().unwrap(),
        &state.config,
        None,
        &ClientEndpointId::Local,
        &state.triage,
    );
    let row = rows.iter().find(|row| row.triage_key == key).unwrap();
    assert_eq!(row.compact_title, "Release notes");
    let base = state.triage.resolve(&ClientEndpointId::Local, &agent);
    state.triage.set_name(
        key.clone(),
        "pane:local:pane_s0".into(),
        base,
        Some(" ".into()),
    );
    assert!(!state.triage.items.contains_key(&key));
}

fn triage_agent(pane: &str, status: AgentStatus, focused: bool, seq: u64) -> ClientShellAgent {
    ClientShellAgent {
        pane_id: pane.into(),
        workspace_id: "ws".into(),
        // Each pane is its own session unless a test puts two in one tab.
        tab_id: format!("tab-{pane}"),
        name: None,
        display_agent: None,
        agent: Some("claude".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: status,
        state_change_seq: seq,
        state_labels: vec![],
        tokens: vec![("session_key".into(), format!("k-{pane}"))],
        focused,
    }
}

fn observe(triage: &mut super::super::triage::TriageState, agents: &[ClientShellAgent]) {
    triage.observe_agents(&ClientEndpointId::Local, agents);
    triage.observe_viewing(&ClientEndpointId::Local, agents, true);
}

#[test]
fn a_finished_session_is_marked_seen_after_you_look_and_leave_and_cleared_when_it_works() {
    let local = ClientEndpointId::Local;
    let mut triage = super::super::triage::TriageState::default();
    triage.observe_agents(&local, &[triage_agent("a", AgentStatus::Working, false, 1)]);
    let viewing = [
        triage_agent("a", AgentStatus::Done, true, 2),
        triage_agent("b", AgentStatus::Idle, false, 1),
    ];
    observe(&mut triage, &viewing);
    assert!(!triage.resolve(&local, &viewing[0]).seen);

    let left = [
        triage_agent("a", AgentStatus::Idle, false, 2),
        triage_agent("b", AgentStatus::Idle, true, 1),
    ];
    observe(&mut triage, &left);
    let entry = triage.resolve(&local, &left[0]);
    assert!(entry.seen);
    assert_eq!(entry.lane, super::super::triage::AgentLane::Now);

    let working = [triage_agent("a", AgentStatus::Working, false, 3)];
    observe(&mut triage, &working);
    assert!(!triage.resolve(&local, &working[0]).seen);
}

#[test]
fn replying_to_a_finished_session_before_leaving_does_not_mark_it_seen() {
    let local = ClientEndpointId::Local;
    let mut triage = super::super::triage::TriageState::default();
    triage.observe_agents(&local, &[triage_agent("a", AgentStatus::Working, false, 1)]);
    for status in [AgentStatus::Done, AgentStatus::Working] {
        observe(&mut triage, &[triage_agent("a", status, true, 2)]);
    }
    let left = [triage_agent("a", AgentStatus::Working, false, 3)];
    observe(&mut triage, &left);
    assert!(!triage.resolve(&local, &left[0]).seen);
}

#[test]
fn sessions_sort_by_status_group_within_a_lane() {
    // Needs you, done, working, seen, background, idle.
    let mut state =
        state_with_sessions(&["done", "idle", "background", "seen", "working", "blocked"]);
    let mut next = state.snapshot.as_deref().unwrap().clone();
    let set = |agents: &mut Vec<ClientShellAgent>, title: &str, status: AgentStatus| {
        let agent = agents
            .iter_mut()
            .find(|agent| agent.title.as_deref() == Some(title))
            .unwrap();
        agent.agent_status = status;
    };
    set(&mut next.agents, "blocked", AgentStatus::Blocked);
    set(&mut next.agents, "working", AgentStatus::Working);
    set(&mut next.agents, "background", AgentStatus::Working);
    next.agents
        .iter_mut()
        .find(|agent| agent.title.as_deref() == Some("background"))
        .unwrap()
        .tokens
        .push(("activity".into(), "background".into()));
    let seen = next
        .agents
        .iter()
        .find(|agent| agent.title.as_deref() == Some("seen"))
        .unwrap()
        .clone();
    let mut entry = state.triage.resolve(&ClientEndpointId::Local, &seen);
    entry.seen = true;
    state.triage.items.insert(
        super::super::triage::TriageState::key_for(&ClientEndpointId::Local, &seen),
        entry,
    );
    // A finish the client saw: the ready latch shows it as done.
    let done = next
        .agents
        .iter()
        .find(|agent| agent.title.as_deref() == Some("done"))
        .unwrap()
        .clone();
    state.triage.items.insert(
        super::super::triage::TriageState::key_for(&ClientEndpointId::Local, &done),
        super::super::triage::TriageEntry {
            ready: true,
            ..Default::default()
        },
    );
    state.set_snapshot(Box::new(next));
    state.compose(100, 50).expect("frame");
    let titles = state
        .hits
        .endpoint_agents
        .iter()
        .filter(|(_, ep, _)| *ep == ClientEndpointId::Local)
        .filter_map(|(_, _, pane_id)| {
            state
                .snapshot
                .as_deref()
                .unwrap()
                .agents
                .iter()
                .find(|agent| agent.pane_id == *pane_id)
                .and_then(|agent| agent.title.clone())
        })
        .collect::<Vec<_>>();
    assert_eq!(
        titles,
        ["blocked", "done", "working", "seen", "background", "idle"]
    );
}

#[test]
fn typing_into_a_later_session_brings_it_back_to_now() {
    use super::super::triage::{AgentLane, TriageState};
    let local = ClientEndpointId::Local;
    let mut triage = TriageState::default();
    let parked = triage_agent("a", AgentStatus::Idle, false, 1);
    triage.set_lane(
        TriageState::key_for(&local, &parked),
        TriageState::fallback_key(&local, "a"),
        AgentLane::Later,
    );
    // Opening it alone does not move it.
    observe(
        &mut triage,
        &[triage_agent("a", AgentStatus::Idle, true, 1)],
    );
    assert_eq!(triage.resolve(&local, &parked).lane, AgentLane::Later);
    // You type: it starts working while focused.
    observe(
        &mut triage,
        &[triage_agent("a", AgentStatus::Working, true, 2)],
    );
    assert_eq!(triage.resolve(&local, &parked).lane, AgentLane::Now);
}

fn in_tab(mut agent: ClientShellAgent, tab: &str) -> ClientShellAgent {
    agent.tab_id = tab.into();
    agent
}

/// Two sessions, then a second agent split beside the first one ("alpha").
fn state_with_split(alpha: AgentStatus, beside: AgentStatus) -> ClientShellState {
    let mut state = state_with_sessions(&["alpha", "beta"]);
    // Agent-first row layout: title on top, then state and the provider logo.
    let config: Config = toml::from_str(
        r#"
[ui.sidebar.agents]
rows = [["state_icon", "$session_title"], ["state_text", "$agent_icon"]]
"#,
    )
    .unwrap();
    let mut shell = ClientShellConfig::from_config(&config);
    shell.agent_first_sidebar = true;
    shell.agent_panel_sort = crate::config::AgentPanelSortConfig::Priority;
    state.config = shell;
    let mut next = state.snapshot.as_deref().unwrap().clone();
    for (agent, icon) in next.agents.iter_mut().zip(["\u{f5005}", "\u{f5003}"]) {
        agent.tokens.push(("agent_icon".into(), icon.into()));
    }
    next.agents[0].agent_status = alpha;
    let mut split = next.agents[0].clone();
    split.pane_id = "pane_s0b".into();
    split.agent = Some("codex".into());
    split.agent_status = beside;
    split.title = Some("beside".into());
    split.tokens = vec![
        ("session_key".into(), "k-beside".into()),
        ("session_title".into(), "beside".into()),
        ("agent_icon".into(), "\u{f5002}".into()),
    ];
    next.agents.push(split);
    state.set_snapshot(Box::new(next));
    state
}

fn sidebar_lines(state: &mut ClientShellState) -> Vec<String> {
    let frame = state.compose(100, 50).expect("frame");
    frame
        .cells
        .chunks(frame.width as usize)
        .map(|row| {
            row.iter()
                .take(40)
                .map(|cell| cell.symbol.as_str())
                .collect()
        })
        .collect()
}

#[test]
fn a_split_tab_is_one_session_with_every_logo_and_the_most_urgent_state() {
    let mut state = state_with_split(AgentStatus::Idle, AgentStatus::Working);
    let lines = sidebar_lines(&mut state);
    // One row each for the split tab and "beta". The split row keeps the first
    // pane's key and sorts as working, above idle "beta".
    assert_eq!(
        order(&state),
        ["session:k0", "session:k1"].map(String::from)
    );
    let alpha = lines
        .iter()
        .position(|line| line.contains("alpha"))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(!lines.iter().any(|line| line.contains("beside")));
    let details = &lines[alpha + 1];
    assert!(details.contains("working"), "{details:?}");
    assert!(
        details.contains("\u{f5005} / \u{f5002}"),
        "both logos, first pane first: {details:?}"
    );
}

#[test]
fn a_split_session_sorts_by_its_most_urgent_pane_and_a_click_goes_to_it() {
    let mut state = state_with_split(AgentStatus::Idle, AgentStatus::Blocked);
    state.compose(100, 50).expect("frame");
    assert_eq!(order(&state)[0], "session:k0");
    let target = state.session_click_target_for_test(&ClientEndpointId::Local, "pane_s0".into());
    assert_eq!(target, "pane_s0b");
}

#[test]
fn leaving_a_split_tab_marks_every_finished_pane_seen() {
    let local = ClientEndpointId::Local;
    let mut triage = super::super::triage::TriageState::default();
    let working = [
        in_tab(triage_agent("a", AgentStatus::Working, false, 1), "split"),
        in_tab(triage_agent("b", AgentStatus::Working, false, 1), "split"),
    ];
    triage.observe_agents(&local, &working);
    // You look at the split tab: both panes have finished; "a" has focus.
    let viewing = [
        in_tab(triage_agent("a", AgentStatus::Done, true, 2), "split"),
        in_tab(triage_agent("b", AgentStatus::Done, false, 2), "split"),
        triage_agent("c", AgentStatus::Idle, false, 1),
    ];
    observe(&mut triage, &viewing);
    // Moving focus inside the tab is still looking at it.
    let inside = [
        in_tab(triage_agent("a", AgentStatus::Idle, false, 2), "split"),
        in_tab(triage_agent("b", AgentStatus::Idle, true, 2), "split"),
        triage_agent("c", AgentStatus::Idle, false, 1),
    ];
    observe(&mut triage, &inside);
    assert!(!triage.resolve(&local, &inside[0]).seen);
    let left = [
        in_tab(triage_agent("a", AgentStatus::Idle, false, 2), "split"),
        in_tab(triage_agent("b", AgentStatus::Idle, false, 2), "split"),
        triage_agent("c", AgentStatus::Idle, true, 1),
    ];
    observe(&mut triage, &left);
    assert!(triage.resolve(&local, &left[0]).seen);
    assert!(triage.resolve(&local, &left[1]).seen);
}

#[test]
fn typing_into_the_second_pane_of_a_parked_split_brings_the_session_back_to_now() {
    use super::super::triage::{AgentLane, TriageState};
    let local = ClientEndpointId::Local;
    let mut triage = TriageState::default();
    let lead = in_tab(triage_agent("a", AgentStatus::Idle, false, 1), "split");
    triage.set_lane(
        TriageState::key_for(&local, &lead),
        TriageState::fallback_key(&local, "a"),
        AgentLane::Next,
    );
    observe(
        &mut triage,
        &[
            lead.clone(),
            in_tab(triage_agent("b", AgentStatus::Working, true, 2), "split"),
        ],
    );
    assert_eq!(triage.resolve(&local, &lead).lane, AgentLane::Now);
}

fn menu_offers_worktree_removal(state: &mut ClientShellState) -> bool {
    state.open_agent_context_menu(ClientEndpointId::Local, "pane_s0".into(), 4, 4);
    let Some(ClientShellOverlay::ContextMenu(menu)) = state.overlay.take() else {
        panic!("menu did not open");
    };
    menu.items()
        .iter()
        .any(|item| item.action == ClientContextMenuAction::AgentRemoveWorktree)
}

#[test]
fn a_landed_worktree_is_offered_for_removal_only_while_the_session_is_quiet() {
    let mut state = state_with_sessions(&["alpha"]);
    let set = |state: &mut ClientShellState, pr_state: &str, status: AgentStatus| {
        let mut next = state.snapshot.as_deref().unwrap().clone();
        let agent = &mut next.agents[0];
        agent.agent_status = status;
        agent
            .tokens
            .retain(|(key, _)| key == "session_key" || key == "session_title");
        agent.tokens.extend([
            ("pr_state".into(), pr_state.into()),
            ("branch".into(), "fix/x".into()),
            ("worktree".into(), "/repo/worktrees/fix/x".into()),
        ]);
        state.set_snapshot(Box::new(next));
    };
    set(&mut state, "landed", AgentStatus::Idle);
    assert!(menu_offers_worktree_removal(&mut state));
    set(&mut state, "open", AgentStatus::Idle);
    assert!(!menu_offers_worktree_removal(&mut state));
    set(&mut state, "landed", AgentStatus::Working);
    assert!(!menu_offers_worktree_removal(&mut state));
}
