use super::*;

#[test]
fn blank_shell_session_is_visible_and_real_agent_replaces_it() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.config.agent_first_sidebar = true;
    state.set_snapshot(Box::new(snapshot()));
    assert_eq!(state.snapshot.as_ref().unwrap().agents.len(), 1);
    assert_eq!(state.snapshot.as_ref().unwrap().agents[0].agent, None);
    let rows = super::super::agent_sidebar::agent_rows(
        state.snapshot.as_ref().unwrap(),
        &state.config,
        None,
        &ClientEndpointId::Local,
        &state.triage,
    );
    assert_eq!(rows.len(), 1);
    assert!(rows[0].focused);
    let mut next = snapshot();
    next.revision += 1;
    next.agents.push(ClientShellAgent {
        pane_id: "pane_1".into(),
        workspace_id: "ws_1".into(),
        tab_id: "tab_1".into(),
        name: None,
        display_agent: None,
        agent: Some("codex".into()),
        title: None,
        terminal_title: None,
        terminal_title_stripped: None,
        agent_status: AgentStatus::Working,
        state_change_seq: 1,
        state_labels: vec![],
        tokens: vec![],
        focused: true,
    });
    state.set_snapshot(Box::new(next));
    let agents = &state.snapshot.as_ref().unwrap().agents;
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].agent.as_deref(), Some("codex"));
}

#[test]
fn session_launcher_follows_only_new_marked_workspace_on_either_machine_after_popup_closes() {
    for remote_target in [false, true] {
        let (mut state, remote) = super::endpoints::state_with_remote();
        state.config.agent_first_sidebar = true;
        state.arm_session_launch();
        let endpoint = if remote_target {
            remote
        } else {
            ClientEndpointId::Local
        };
        let mut next = snapshot();
        next.revision += 1;
        if remote_target {
            next.boot_id = "remote-boot".into();
        }
        let mut workspace = next.workspaces[0].clone();
        workspace.workspace_id = "new-workspace".into();
        workspace.tokens = vec![("launch_origin".into(), "pane_1".into())];
        next.workspaces.push(workspace);
        state.set_endpoint_snapshot(&endpoint, Box::new(next));
        state.popup_terminal_id = Some("chooser".into());
        let mut outcome = ClientShellInput::default();
        state.tick_session_launch(std::time::Instant::now(), &mut outcome);
        assert!(outcome.actions.is_empty());
        state.popup_terminal_id = None;
        state.tick_session_launch(std::time::Instant::now(), &mut outcome);
        assert!(state.pending_session_launch.is_none());
        assert_eq!(outcome.actions.len(), 1);
        match &outcome.actions[0] {
            ClientShellAction::ActivateEndpoint {
                endpoint_id,
                target: Some(ClientEndpointFocusTarget::Workspace(id)),
            } => {
                assert_eq!(endpoint_id, &endpoint);
                assert_eq!(id, "new-workspace");
            }
            ClientShellAction::Endpoint {
                endpoint_id,
                request,
                ..
            } => {
                assert_eq!(endpoint_id, &endpoint);
                assert!(
                    matches!(&request.method, crate::api::schema::Method::WorkspaceFocus(p) if p.workspace_id == "new-workspace")
                );
            }
            _ => panic!("expected workspace focus"),
        }
    }
}

#[test]
fn session_launcher_ignores_unrelated_creation_and_expires_cancelled_chooser() {
    let (mut state, remote) = super::endpoints::state_with_remote();
    state.arm_session_launch();
    let mut next = snapshot();
    next.boot_id = "remote-boot".into();
    next.revision += 1;
    let mut workspace = next.workspaces[0].clone();
    workspace.workspace_id = "unrelated".into();
    workspace.tokens = vec![("launch_origin".into(), "another-pane".into())];
    next.workspaces.push(workspace);
    state.set_endpoint_snapshot(&remote, Box::new(next));
    let mut outcome = ClientShellInput::default();
    state.tick_session_launch(std::time::Instant::now(), &mut outcome);
    assert!(outcome.actions.is_empty());
    assert!(state.pending_session_launch.is_some());
    state.tick_session_launch(
        std::time::Instant::now() + std::time::Duration::from_secs(601),
        &mut outcome,
    );
    assert!(state.pending_session_launch.is_none());
    assert!(outcome.actions.is_empty());
}

#[test]
fn picker_shell_stays_listed_when_you_leave_it_but_stray_shells_do_not() {
    let mut state = ClientShellState::new(ClientShellConfig::from_config(&Config::default()));
    state.config.agent_first_sidebar = true;
    let mut snap = snapshot();
    for pane in &mut snap.panes {
        pane.focused = false;
    }
    state.set_snapshot(Box::new(snap.clone()));
    let rows = |state: &ClientShellState| {
        super::super::agent_sidebar::agent_rows(
            state.snapshot.as_ref().unwrap(),
            &state.config,
            None,
            &ClientEndpointId::Local,
            &state.triage,
        )
        .len()
    };
    assert_eq!(rows(&state), 0, "an unfocused stray shell stays hidden");
    snap.revision += 1;
    snap.workspaces[0].tokens = vec![("session_kind".into(), "shell".into())];
    state.set_snapshot(Box::new(snap));
    assert_eq!(
        rows(&state),
        1,
        "a picker shell is listed even when not in view"
    );
}
