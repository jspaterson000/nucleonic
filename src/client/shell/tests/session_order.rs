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
    let row_cells =
        &frame.cells[(alpha + 1) * frame.width as usize..(alpha + 2) * frame.width as usize];
    let icon_pos = row_cells
        .iter()
        .position(|c| c.symbol == "\u{f5003}")
        .unwrap();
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
        state
            .pending_agent_focus
            .as_ref()
            .map(|(_, p, _)| p.as_str()),
        Some("pane_s1")
    );
    // Second Option+Down before server snapshot confirms pane_s1 advances to pane_s2.
    let mut out2 = ClientShellInput::default();
    assert!(state.handle_endpoint_navigation(crate::input::KeybindAction::NextAgent, &mut out2));
    assert_eq!(
        state
            .pending_agent_focus
            .as_ref()
            .map(|(_, p, _)| p.as_str()),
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

#[test]
fn right_click_add_note_renders_line_and_hover_shows_full_note_card() {
    use crossterm::event::KeyCode;

    let mut state = state_with_sessions(&["alpha", "beta"]);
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
    state.sidebar_width = 36;
    state.compose(110, 40).expect("initial frame");

    let first_rect_before = state
        .hits
        .endpoint_agents
        .iter()
        .find(|(_, _, pid)| pid == "pane_s0")
        .unwrap()
        .0;
    assert_eq!(first_rect_before.height, 2);
    assert!(state.hits.agent_note_rows.is_empty());

    // 1. Right-click session -> offers "Add note" (not Edit/Clear).
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Right),
        first_rect_before.x + 2,
        first_rect_before.y,
    );
    let add_idx = match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(menu)) => {
            let items = menu.items();
            assert!(!items
                .iter()
                .any(|item| item.action == ClientContextMenuAction::AgentClearNote));
            items
                .iter()
                .position(|item| {
                    item.label == "Add note" && item.action == ClientContextMenuAction::AgentNote
                })
                .expect("Add note menu item")
        }
        other => panic!("expected context menu, got {other:?}"),
    };

    // 2. Activate "Add note", type a long note that overflows the sidebar line, and save.
    let mut out = ClientShellInput::default();
    state.activate_context_menu_item(add_idx, &mut out);
    assert!(matches!(
        state.overlay,
        Some(ClientShellOverlay::Rename(ClientRenameOverlay {
            title: "add note",
            target: ClientRenameTarget::SessionNote { ref pane_id, .. },
            ..
        })) if pane_id == "pane_s0"
    ));

    let full_note =
        "Reviewed PR #412 carefully; wait for CI green then verify webhook retry counts on staging";
    assert!(state.insert_overlay_text(full_note));
    let save = state.handle_raw_events(vec![RawInputEvent::Key(crate::input::TerminalKey::new(
        KeyCode::Enter,
        KeyModifiers::NONE,
    ))]);
    assert!(state.overlay.is_none());
    assert!(
        save.actions.iter().any(|action| matches!(
            action,
            ClientShellAction::Endpoint { request, .. }
                if matches!(
                    &request.method,
                    crate::api::schema::Method::PaneReportMetadata(params)
                        if params.tokens.get("triage_note").and_then(|v| v.as_deref()) == Some(full_note)
                )
        )),
        "expected triage_note metadata sync"
    );

    // 3. Sidebar now renders 3 rows for pane_s0: title, status, and 1-line truncated note.
    let frame = state.compose(110, 40).expect("frame with note");
    let first_rect_after = state
        .hits
        .endpoint_agents
        .iter()
        .find(|(_, _, pid)| pid == "pane_s0")
        .unwrap()
        .0;
    assert_eq!(first_rect_after.height, 3);
    let note_rect = state
        .hits
        .agent_note_rows
        .iter()
        .find(|(_, ep, pid)| *ep == ClientEndpointId::Local && pid == "pane_s0")
        .expect("note line hit rect")
        .0;
    assert_eq!(note_rect.height, 1);
    assert_eq!(note_rect.y, first_rect_after.y + 2);

    let frame_text = |f: &FrameData| -> String {
        f.cells
            .chunks(f.width as usize)
            .map(|row| row.iter().map(|c| c.symbol.as_str()).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    };
    let sidebar_note_line: String = frame.cells[usize::from(note_rect.y) * usize::from(frame.width)
        ..usize::from(note_rect.y) * usize::from(frame.width) + 36]
        .iter()
        .map(|c| c.symbol.as_str())
        .collect();
    assert!(
        sidebar_note_line.contains("↳ Reviewed PR #412"),
        "{sidebar_note_line:?}"
    );
    assert!(sidebar_note_line.contains('…'), "{sidebar_note_line:?}");
    assert!(!frame_text(&frame).contains("counts on staging"));

    // 4. Hovering the title line does NOT open the hover card.
    mouse(
        &mut state,
        MouseEventKind::Moved,
        first_rect_after.x + 4,
        first_rect_after.y,
    );
    assert_eq!(state.hovered_agent_note, None);
    let no_card = state.compose(110, 40).expect("frame without tooltip");
    assert!(!frame_text(&no_card).contains("counts on staging"));

    // 5. Hovering the note line opens the floating full-note card beside the sidebar.
    mouse(
        &mut state,
        MouseEventKind::Moved,
        note_rect.x + 4,
        note_rect.y,
    );
    assert_eq!(
        state.hovered_agent_note,
        Some((ClientEndpointId::Local, "pane_s0".into()))
    );
    let hovered_frame = state.compose(110, 40).expect("frame with tooltip");
    let full_text = frame_text(&hovered_frame);
    assert!(full_text.contains("note"), "{full_text}");
    assert!(full_text.contains("Reviewed PR #412"), "{full_text}");
    assert!(full_text.contains("counts on staging"), "{full_text}");

    // 5b. Live pane surface patches fall back while the note card is visible so
    // streaming terminal output cannot overwrite the floating tooltip.
    let current_surface = state.pane_surface.as_ref().unwrap().clone();
    let patch_while_hovered = crate::protocol::PaneSurfacePatch {
        boot_id: current_surface.boot_id.clone(),
        projection_revision: current_surface.projection_revision,
        base_surface_revision: current_surface.surface_revision,
        surface_revision: current_surface.surface_revision + 1,
        panes: current_surface.panes.clone(),
        rows: vec![],
        cursor: current_surface.frame.cursor.clone(),
    };
    assert!(matches!(
        state.apply_pane_surface_patch(patch_while_hovered),
        crate::client::shell::ClientPaneSurfacePatchOutcome::Applied(None)
    ));

    // 6. Moving the pointer away hides the tooltip.
    mouse(&mut state, MouseEventKind::Moved, 70, 5);
    assert_eq!(state.hovered_agent_note, None);
    let cleared_hover = state.compose(110, 40).expect("frame after hover exit");
    assert!(!frame_text(&cleared_hover).contains("counts on staging"));

    // 7. OuterFocusLost and key presses also dismiss an active note hover card.
    mouse(
        &mut state,
        MouseEventKind::Moved,
        note_rect.x + 4,
        note_rect.y,
    );
    assert!(state.hovered_agent_note.is_some());
    state.handle_raw_events(vec![RawInputEvent::OuterFocusLost]);
    assert_eq!(state.hovered_agent_note, None);

    mouse(
        &mut state,
        MouseEventKind::Moved,
        note_rect.x + 4,
        note_rect.y,
    );
    assert!(state.hovered_agent_note.is_some());
    state.handle_raw_events(vec![RawInputEvent::Key(crate::input::TerminalKey::new(
        KeyCode::Char('a'),
        KeyModifiers::NONE,
    ))]);
    assert_eq!(state.hovered_agent_note, None);

    // 8. Right-click now offers "Edit note" and "Clear note"; clearing removes the line.
    mouse(
        &mut state,
        MouseEventKind::Down(MouseButton::Right),
        note_rect.x + 4,
        note_rect.y,
    );
    let clear_idx = match state.overlay.as_ref() {
        Some(ClientShellOverlay::ContextMenu(menu)) => {
            let items = menu.items();
            assert!(items.iter().any(|item| item.label == "Edit note"
                && item.action == ClientContextMenuAction::AgentNote));
            items
                .iter()
                .position(|item| {
                    item.label == "Clear note"
                        && item.action == ClientContextMenuAction::AgentClearNote
                })
                .expect("Clear note menu item")
        }
        other => panic!("expected context menu, got {other:?}"),
    };
    let mut clear_out = ClientShellInput::default();
    state.activate_context_menu_item(clear_idx, &mut clear_out);
    state.compose(110, 40).expect("frame after clear");
    let first_rect_cleared = state
        .hits
        .endpoint_agents
        .iter()
        .find(|(_, _, pid)| pid == "pane_s0")
        .unwrap()
        .0;
    assert_eq!(first_rect_cleared.height, 2);
    assert!(state.hits.agent_note_rows.is_empty());
}

#[test]
fn compact_later_session_with_note_shows_marker_and_hover_tooltip() {
    let mut state = state_with_sessions(&["alpha", "beta"]);
    state.sidebar_width = 36;
    let agent = state.snapshot.as_deref().unwrap().agents[1].clone();
    let key = super::super::triage::TriageState::key_for(&ClientEndpointId::Local, &agent);
    let fb =
        super::super::triage::TriageState::fallback_key(&ClientEndpointId::Local, &agent.pane_id);
    state.triage.set_lane(
        key.clone(),
        fb.clone(),
        super::super::triage::AgentLane::Later,
    );
    let base = state.triage.resolve(&ClientEndpointId::Local, &agent);
    state.triage.set_note(
        key,
        fb,
        base,
        Some("Revisit after release cut next Tuesday".into()),
    );
    let frame = state.compose(110, 40).expect("frame");
    let note_rect = state
        .hits
        .agent_note_rows
        .iter()
        .find(|(_, ep, pid)| *ep == ClientEndpointId::Local && pid == "pane_s1")
        .expect("compact later note hit")
        .0;
    assert_eq!(note_rect.height, 1);
    let compact_line: String = frame.cells[usize::from(note_rect.y) * usize::from(frame.width)
        ..usize::from(note_rect.y) * usize::from(frame.width) + 36]
        .iter()
        .map(|c| c.symbol.as_str())
        .collect();
    assert!(compact_line.contains('↳'), "{compact_line:?}");

    mouse(
        &mut state,
        MouseEventKind::Moved,
        note_rect.x + 6,
        note_rect.y,
    );
    let hovered = state.compose(110, 40).expect("hovered later frame");
    let full_text: String = hovered
        .cells
        .chunks(hovered.width as usize)
        .map(|row| row.iter().map(|c| c.symbol.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        full_text.contains("Revisit after release cut"),
        "{full_text}"
    );
    assert!(full_text.contains("next Tuesday"), "{full_text}");
}

#[test]
fn auto_focus_stays_visible_on_focus_and_manual_note_overrides_it() {
    let mut state = state_with_sessions(&["alpha", "beta"]);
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
    state.sidebar_width = 36;

    // Both focused and unfocused sessions keep their status line steady (no clearing on click).
    let auto_text = "Doing a prod release — waiting for canary metrics";
    let mut next = state.snapshot.as_deref().unwrap().clone();
    next.agents[0].focused = true;
    next.agents[0].agent_status = AgentStatus::Working;
    next.agents[0]
        .tokens
        .push(("session_focus".into(), "Polishing sidebar layout".into()));
    next.agents[1].focused = false;
    next.agents[1].agent_status = AgentStatus::Working;
    next.agents[1]
        .tokens
        .push(("session_focus".into(), auto_text.into()));
    state.set_snapshot(Box::new(next));

    let frame = state.compose(110, 40).expect("frame with auto focus");
    assert!(
        state
            .hits
            .agent_note_rows
            .iter()
            .any(|(_, ep, pid)| *ep == ClientEndpointId::Local && pid == "pane_s0"),
        "focused session should keep its status line steady"
    );
    let focus_rect = state
        .hits
        .agent_note_rows
        .iter()
        .find(|(_, ep, pid)| *ep == ClientEndpointId::Local && pid == "pane_s1")
        .expect("auto focus line hit")
        .0;
    let line: String = frame.cells[usize::from(focus_rect.y) * usize::from(frame.width)
        ..usize::from(focus_rect.y) * usize::from(frame.width) + 36]
        .iter()
        .map(|c| c.symbol.as_str())
        .collect();
    assert!(line.starts_with("    Doing a prod release"), "{line:?}");

    // Hovering auto-focus shows floating "focus" card with the full untruncated text.
    mouse(
        &mut state,
        MouseEventKind::Moved,
        focus_rect.x + 6,
        focus_rect.y,
    );
    let hovered = state.compose(110, 40).expect("hovered focus frame");
    let hovered_text: String = hovered
        .cells
        .chunks(hovered.width as usize)
        .map(|row| row.iter().map(|c| c.symbol.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(hovered_text.contains(" focus "), "{hovered_text}");
    assert!(hovered_text.contains("canary metrics"), "{hovered_text}");

    // Adding a manual note overrides the auto-focus line and switches marker/card to "note".
    let agent = state.snapshot.as_deref().unwrap().agents[1].clone();
    let key = super::super::triage::TriageState::key_for(&ClientEndpointId::Local, &agent);
    let fb =
        super::super::triage::TriageState::fallback_key(&ClientEndpointId::Local, &agent.pane_id);
    let base = state.triage.resolve(&ClientEndpointId::Local, &agent);
    state.triage.set_note(
        key.clone(),
        fb.clone(),
        base,
        Some("Pinned manual reminder after review".into()),
    );
    let pinned = state.compose(110, 40).expect("pinned note frame");
    let pinned_line: String = pinned.cells[usize::from(focus_rect.y) * usize::from(pinned.width)
        ..usize::from(focus_rect.y) * usize::from(pinned.width) + 36]
        .iter()
        .map(|c| c.symbol.as_str())
        .collect();
    assert!(
        pinned_line.starts_with("    ↳ Pinned manual reminder"),
        "{pinned_line:?}"
    );
    let pinned_full: String = pinned
        .cells
        .chunks(pinned.width as usize)
        .map(|row| row.iter().map(|c| c.symbol.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(pinned_full.contains(" note "), "{pinned_full}");

    // Clearing the manual note falls right back to live auto-focus.
    let base = state.triage.resolve(&ClientEndpointId::Local, &agent);
    state.triage.set_note(key, fb, base, None);
    let restored = state.compose(110, 40).expect("restored focus frame");
    let restored_line: String = restored.cells[usize::from(focus_rect.y)
        * usize::from(restored.width)
        ..usize::from(focus_rect.y) * usize::from(restored.width) + 36]
        .iter()
        .map(|c| c.symbol.as_str())
        .collect();
    assert!(
        restored_line.starts_with("    Doing a prod release"),
        "{restored_line:?}"
    );
}

#[test]
fn clicking_and_leaving_a_done_session_holds_its_position_instead_of_teleporting() {
    let mut state = state_with_sessions(&["done_a", "working_b"]);
    // Transition done_a through Working -> Idle so EndpointAgentPresentation projects Done.
    let mut next = state.snapshot.as_deref().unwrap().clone();
    next.agents[0].agent_status = AgentStatus::Working;
    next.agents[0].state_change_seq = 9;
    next.agents[1].agent_status = AgentStatus::Working;
    next.agents[1].state_change_seq = 5;
    state.set_snapshot(Box::new(next.clone()));

    next.agents[0].agent_status = AgentStatus::Idle;
    next.agents[0].state_change_seq = 10;
    state.set_snapshot(Box::new(next.clone()));
    state.compose(100, 50).expect("initial frame");
    assert_eq!(order(&state), ["session:k0", "session:k1"]);

    // Click onto done_a (server acknowledges focus as Done -> Idle with new seq).
    next.agents[0].focused = true;
    next.agents[0].agent_status = AgentStatus::Idle;
    next.agents[0].state_change_seq = 11;
    state.set_snapshot(Box::new(next.clone()));
    state.compose(100, 50).expect("focused done_a");
    assert_eq!(order(&state), ["session:k0", "session:k1"]);

    // Click away onto working_b: done_a turns seen in place without instantly teleporting.
    next.agents[0].focused = false;
    next.agents[1].focused = true;
    state.set_snapshot(Box::new(next));
    state.compose(100, 50).expect("left done_a");
    assert!(
        state
            .triage
            .resolve(
                &ClientEndpointId::Local,
                &state.snapshot.as_deref().unwrap().agents[0]
            )
            .seen
    );
    assert_eq!(
        order(&state),
        ["session:k0", "session:k1"],
        "newly seen session should stay in place briefly instead of teleporting on click"
    );

    // Once the brief sort hold expires, seen settles cleanly below working.
    state.triage.expire_seen_sort_hold();
    state.compose(100, 50).expect("settled after hold");
    assert_eq!(order(&state), ["session:k1", "session:k0"]);
}
