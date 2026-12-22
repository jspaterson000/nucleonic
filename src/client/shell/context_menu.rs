use super::*;

impl ClientContextMenuOverlay {
    pub(super) fn items(&self) -> Vec<ClientContextMenuItem> {
        use ClientContextMenuAction as Action;

        let item = |label, action| ClientContextMenuItem { label, action };
        match &self.target {
            ClientContextMenuTarget::Workspace { is_git: false, .. } => {
                vec![item("Rename", Action::Rename), item("Close", Action::Close)]
            }
            ClientContextMenuTarget::Workspace {
                is_linked_worktree: false,
                has_worktree_children: false,
                ..
            } => vec![
                item("Rename", Action::Rename),
                item("Close", Action::Close),
                item("New worktree", Action::NewWorktree),
                item("Open worktree...", Action::OpenWorktree),
            ],
            ClientContextMenuTarget::Workspace {
                is_linked_worktree: true,
                ..
            } => vec![
                item("Rename", Action::Rename),
                item("Close", Action::Close),
                item("Delete worktree checkout...", Action::RemoveWorktree),
            ],
            ClientContextMenuTarget::Workspace {
                has_worktree_children: true,
                close_group,
                collapsed,
                ..
            } => vec![
                item("Rename", Action::Rename),
                item(
                    if *close_group { "Close group" } else { "Close" },
                    Action::Close,
                ),
                item("New worktree", Action::NewWorktree),
                item("Open worktree...", Action::OpenWorktree),
                item(
                    if *collapsed { "Expand" } else { "Collapse" },
                    Action::ToggleGroup,
                ),
            ],
            ClientContextMenuTarget::Tab { .. } => vec![
                item("New tab", Action::NewTab),
                item("Rename", Action::Rename),
                item("Close", Action::Close),
            ],
            ClientContextMenuTarget::Pane {
                source_pane_id,
                has_manual_label,
                right_click_passthrough,
                ..
            } => {
                let mut items = vec![item("Rename pane", Action::RenamePane)];
                if *has_manual_label {
                    items.push(item("Clear pane name", Action::ClearPaneName));
                }
                if source_pane_id.is_some() {
                    items.push(item("Swap with focused pane", Action::SwapWithFocusedPane));
                }
                items.extend([
                    item("Split right", Action::SplitRight),
                    item("Split down", Action::SplitDown),
                    item("Zoom", Action::Zoom),
                    item(
                        if *right_click_passthrough {
                            "Use Herdr right-click menu"
                        } else {
                            "Send right-clicks to pane"
                        },
                        Action::ToggleRightClickPassthrough,
                    ),
                    item("Close pane", Action::ClosePane),
                ]);
                items
            }
            ClientContextMenuTarget::Agent {
                session_key,
                has_note,
                lane,
                is_done,
                retire,
                ..
            } => {
                use super::triage::AgentLane;
                let mut items = vec![item("Rename", Action::Rename)];
                if session_key.is_some() {
                    items.push(item("Re-title", Action::AgentRetitle));
                }
                items.push(item(
                    if *has_note { "Edit note" } else { "Add note" },
                    Action::AgentNote,
                ));
                if *has_note {
                    items.push(item("Clear note", Action::AgentClearNote));
                }
                if *is_done {
                    items.push(item("Mark handled", Action::AgentMarkHandled));
                }
                if retire.is_some() {
                    items.push(item("Remove merged worktree", Action::AgentRemoveWorktree));
                }
                if *lane != AgentLane::Now {
                    items.push(item("Move to Now", Action::AgentMoveNow));
                }
                if *lane != AgentLane::Next {
                    items.push(item("Move to Next", Action::AgentMoveNext));
                }
                if *lane != AgentLane::Later {
                    items.push(item("Move to Later", Action::AgentMoveLater));
                }
                items.push(item("Close session", Action::AgentClose));
                items
            }
        }
    }
}

impl ClientShellState {
    pub(super) fn open_workspace_context_menu(&mut self, workspace_id: String, x: u16, y: u16) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let Some(workspace) = snapshot
            .workspaces
            .iter()
            .find(|workspace| workspace.workspace_id == workspace_id)
        else {
            return;
        };
        let worktree = workspace.worktree.as_ref();
        let has_worktree_children = worktree.is_some_and(|worktree| {
            !worktree.is_linked_worktree
                && snapshot.workspaces.iter().any(|candidate| {
                    candidate.worktree.as_ref().is_some_and(|candidate| {
                        candidate.key == worktree.key && candidate.is_linked_worktree
                    })
                })
        });
        let close_group = super::sidebar::workspace_close_is_group(snapshot, workspace);
        let collapsed = worktree.is_some_and(|worktree| {
            self.group_is_collapsed(&self.active_endpoint_id, &worktree.key)
        });
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Workspace {
                workspace_id,
                is_git: worktree.is_some() || workspace.branch.is_some(),
                is_linked_worktree: worktree.is_some_and(|worktree| worktree.is_linked_worktree),
                has_worktree_children,
                close_group,
                collapsed,
            },
            x,
            y,
            highlighted: 0,
        }));
    }

    pub(super) fn open_tab_context_menu(&mut self, tab_id: String, x: u16, y: u16) {
        let Some(tab) = self
            .snapshot
            .as_deref()
            .and_then(|snapshot| snapshot.tabs.iter().find(|tab| tab.tab_id == tab_id))
        else {
            return;
        };
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Tab {
                tab_id,
                workspace_id: tab.workspace_id.clone(),
            },
            x,
            y,
            highlighted: 0,
        }));
    }

    pub(super) fn open_agent_context_menu(
        &mut self,
        endpoint_id: ClientEndpointId,
        pane_id: String,
        x: u16,
        y: u16,
    ) {
        let Some(agent) = self.find_endpoint_agent(&endpoint_id, &pane_id) else {
            return;
        };
        let triage_key = super::triage::TriageState::key_for(&endpoint_id, agent);
        let fallback_key = super::triage::TriageState::fallback_key(&endpoint_id, &pane_id);
        let entry = self.triage.resolve(&endpoint_id, agent);
        let merge = self.config.agent_first_sidebar;
        let members = self
            .endpoints
            .iter()
            .find(|endpoint| endpoint.endpoint_id == endpoint_id)
            .and_then(|endpoint| endpoint.snapshot.as_deref())
            .map(|snapshot| super::tab_sessions::members(snapshot, &pane_id, merge))
            .unwrap_or_default();
        let effective = self
            .triage
            .session_state(&endpoint_id, &members)
            .map_or_else(
                || self.triage.effective_status(&endpoint_id, agent, &entry),
                |state| state.status,
            );
        let is_done = effective == crate::api::schema::AgentStatus::Done;
        // Offer to remove the worktree of a landed PR: this machine only, and
        // only while no pane of the session is working or waiting on you.
        let busy = members.iter().any(|member| {
            matches!(
                self.triage.row_state(&endpoint_id, member).status,
                crate::api::schema::AgentStatus::Working | crate::api::schema::AgentStatus::Blocked
            )
        });
        let token = |name: &str| super::triage::token_value(&agent.tokens, name);
        let session_key = token("session_key")
            .filter(|v| !v.is_empty())
            .map(str::to_owned);
        let retire = (endpoint_id == ClientEndpointId::Local
            && !busy
            && token("pr_state") == Some("landed"))
        .then(|| token("worktree").zip(token("branch")))
        .flatten()
        .map(|(worktree, branch)| (worktree.to_owned(), branch.to_owned()));
        let state_change_seq = agent.state_change_seq;
        let workspace_id = agent.workspace_id.clone();
        self.hovered_agent_note = None;
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Agent {
                endpoint_id,
                pane_id,
                workspace_id,
                triage_key,
                fallback_key,
                session_key,
                has_note: entry.note.is_some(),
                lane: entry.lane,
                is_done,
                state_change_seq,
                retire,
            },
            x,
            y,
            highlighted: 0,
        }));
    }

    /// Run `herdr-retire` for a landed worktree, off the UI thread. The script
    /// owns every safety check (refusing uncommitted work) and logs to
    /// `~/.local/state/herdr/retire.log`.
    fn retire_worktree(worktree: String, branch: String) {
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        let script = std::path::Path::new(&home).join(".local/bin/herdr-retire");
        if !script.is_file() {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("herdr-retire".into())
            .spawn(move || {
                let _ = std::process::Command::new(script)
                    .arg(worktree)
                    .arg(branch)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            });
    }

    /// The focused pane's session, named by its lead pane (see `tab_sessions`).
    fn focused_session_pane_id(&self) -> Option<String> {
        let pane_id = self.focused_pane_id()?;
        let merge = self.config.agent_first_sidebar;
        Some(
            self.snapshot
                .as_deref()
                .map_or(pane_id.clone(), |snapshot| {
                    super::tab_sessions::lead_pane_id(snapshot, &pane_id, merge)
                }),
        )
    }

    /// Mark every finished pane of the lead's session handled, so a split
    /// session drops to Idle as one.
    fn mark_session_companions_handled(&mut self, endpoint_id: &ClientEndpointId, lead: &str) {
        let merge = self.config.agent_first_sidebar;
        let companions = self
            .endpoints
            .iter()
            .find(|endpoint| &endpoint.endpoint_id == endpoint_id)
            .and_then(|endpoint| endpoint.snapshot.as_deref())
            .map(|snapshot| {
                super::tab_sessions::members(snapshot, lead, merge)
                    .into_iter()
                    .filter(|agent| agent.pane_id != lead && agent.agent.is_some())
                    .map(|agent| {
                        (
                            super::triage::TriageState::key_for(endpoint_id, agent),
                            super::triage::TriageState::fallback_key(endpoint_id, &agent.pane_id),
                            agent.state_change_seq,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for (key, fallback, seq) in companions {
            self.triage.mark_handled(key, fallback, seq);
        }
    }

    pub(super) fn open_focused_agent_triage_menu(&mut self) {
        let Some(pane_id) = self.focused_session_pane_id() else {
            return;
        };
        let endpoint_id = self.active_endpoint_id.clone();
        let (x, y) = self
            .hits
            .endpoint_agents
            .iter()
            .find(|(_, ep, pid)| ep == &endpoint_id && pid == &pane_id)
            .map(|(rect, _, _)| (rect.x.saturating_add(4), rect.y.saturating_add(1)))
            .or_else(|| {
                self.hits
                    .agents
                    .iter()
                    .find(|(_, pid)| pid == &pane_id)
                    .map(|(rect, _)| (rect.x.saturating_add(4), rect.y.saturating_add(1)))
            })
            .unwrap_or((4, 4));
        self.open_agent_context_menu(endpoint_id, pane_id, x, y);
    }

    pub(super) fn mark_focused_agent_handled(&mut self, outcome: &mut ClientShellInput) {
        let Some(pane_id) = self.focused_session_pane_id() else {
            return;
        };
        let endpoint_id = self.active_endpoint_id.clone();
        let Some(agent) = self.find_endpoint_agent(&endpoint_id, &pane_id) else {
            return;
        };
        let key = super::triage::TriageState::key_for(&endpoint_id, agent);
        let fb = super::triage::TriageState::fallback_key(&endpoint_id, &pane_id);
        let seq = agent.state_change_seq;
        let entry = self.triage.mark_handled(key, fb, seq);
        self.mark_session_companions_handled(&endpoint_id, &pane_id);
        self.sync_triage_metadata(&endpoint_id, &pane_id, &entry, outcome);
        self.focus_next_attention_agent_if_other(&endpoint_id, &pane_id, outcome);
    }

    /// Jump to the highest-priority `Blocked` or un-seen `Done` session across all
    /// online machines. If none need attention (or we're already on the only one),
    /// bounce back to the session we jumped from.
    pub(super) fn jump_next_attention_or_bounce(&mut self, outcome: &mut ClientShellInput) {
        let current_ep = self.active_endpoint_id.clone();
        let current_pane = self.focused_session_pane_id();
        if let Some((next_ep, next_pane)) =
            self.find_next_attention_agent(&current_ep, current_pane.as_deref())
        {
            if let Some(pane) = current_pane {
                self.last_attention_origin = Some((current_ep, pane));
            }
            let target_pane = self.session_click_target(&next_ep, next_pane);
            self.focus_or_activate(
                next_ep,
                ClientEndpointFocusTarget::Pane(target_pane),
                outcome,
            );
            return;
        }
        if let Some((origin_ep, origin_pane)) = self.last_attention_origin.take() {
            let is_other =
                origin_ep != current_ep || Some(origin_pane.as_str()) != current_pane.as_deref();
            if is_other && self.find_endpoint_agent(&origin_ep, &origin_pane).is_some() {
                self.focus_or_activate(
                    origin_ep,
                    ClientEndpointFocusTarget::Pane(origin_pane),
                    outcome,
                );
            }
        }
    }

    fn find_next_attention_agent(
        &self,
        exclude_endpoint: &ClientEndpointId,
        exclude_pane: Option<&str>,
    ) -> Option<(ClientEndpointId, String)> {
        use crate::api::schema::AgentStatus;
        let targets = super::aggregate_navigation::online_agent_targets_triaged(
            &self.endpoints,
            &self.active_endpoint_id,
            self.config.agent_panel_sort,
            &self.triage,
            self.config.agent_first_sidebar,
        );
        targets.into_iter().find_map(|target| {
            if &target.endpoint_id == exclude_endpoint
                && exclude_pane == Some(target.pane_id.as_str())
            {
                return None;
            }
            let agent = self.find_endpoint_agent(&target.endpoint_id, &target.pane_id)?;
            let row_state = self.triage.row_state(&target.endpoint_id, agent);
            let needs_attention = row_state.status == AgentStatus::Blocked
                || (row_state.status == AgentStatus::Done && !row_state.seen);
            needs_attention.then_some((target.endpoint_id, target.pane_id))
        })
    }

    fn focus_next_attention_agent_if_other(
        &mut self,
        handled_endpoint: &ClientEndpointId,
        handled_pane: &str,
        outcome: &mut ClientShellInput,
    ) {
        if let Some((next_ep, next_pane)) =
            self.find_next_attention_agent(handled_endpoint, Some(handled_pane))
        {
            let target_pane = self.session_click_target(&next_ep, next_pane);
            self.focus_or_activate(
                next_ep,
                ClientEndpointFocusTarget::Pane(target_pane),
                outcome,
            );
        }
    }

    pub(super) fn toggle_focused_agent_lane(
        &mut self,
        target_lane: super::triage::AgentLane,
        outcome: &mut ClientShellInput,
    ) {
        let Some(pane_id) = self.focused_session_pane_id() else {
            return;
        };
        let endpoint_id = self.active_endpoint_id.clone();
        let Some(agent) = self.find_endpoint_agent(&endpoint_id, &pane_id) else {
            return;
        };
        let key = super::triage::TriageState::key_for(&endpoint_id, agent);
        let fb = super::triage::TriageState::fallback_key(&endpoint_id, &pane_id);
        let current = self.triage.resolve(&endpoint_id, agent);
        let next_lane = if current.lane == target_lane {
            super::triage::AgentLane::Now
        } else {
            target_lane
        };
        let entry = self.triage.set_lane(key, fb, next_lane);
        self.sync_triage_metadata(&endpoint_id, &pane_id, &entry, outcome);
        if next_lane == super::triage::AgentLane::Later {
            self.focus_first_now_agent_if_other(&endpoint_id, &pane_id, outcome);
        }
    }

    pub(super) fn find_endpoint_agent(
        &self,
        endpoint_id: &ClientEndpointId,
        pane_id: &str,
    ) -> Option<&crate::protocol::ClientShellAgent> {
        if let Some(ep) = self
            .endpoints
            .iter()
            .find(|ep| &ep.endpoint_id == endpoint_id)
        {
            if let Some(snapshot) = ep.snapshot.as_deref() {
                if let Some(agent) = snapshot.agents.iter().find(|a| a.pane_id == pane_id) {
                    return Some(agent);
                }
            }
        }
        if endpoint_id == &self.active_endpoint_id {
            return self
                .snapshot
                .as_deref()
                .and_then(|s| s.agents.iter().find(|a| a.pane_id == pane_id));
        }
        None
    }

    /// Mirror a local manual rename (or blank reset) into `herdr-name` off the UI
    /// thread so auto-naming respects the user's title and stops nagging the agent.
    pub(super) fn sync_herdr_name_local(session_key: String, name: Option<String>) {
        if cfg!(test) {
            return;
        }
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        let script = std::path::Path::new(&home).join(".local/bin/herdr-name");
        if !script.is_file() {
            return;
        }
        let _ = std::thread::Builder::new()
            .name("herdr-name-sync".into())
            .spawn(move || {
                let mut cmd = std::process::Command::new(script);
                match name {
                    Some(name) => {
                        cmd.arg("set-id").arg(session_key).arg(name);
                    }
                    None => {
                        cmd.arg("clear-user").arg(session_key);
                    }
                }
                let _ = cmd
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
            });
    }

    pub(super) fn sync_triage_metadata(
        &mut self,
        endpoint_id: &ClientEndpointId,
        pane_id: &str,
        entry: &super::triage::TriageEntry,
        outcome: &mut ClientShellInput,
    ) {
        self.sync_triage_metadata_with_retitle(endpoint_id, pane_id, entry, None, outcome);
    }

    fn sync_triage_metadata_with_retitle(
        &mut self,
        endpoint_id: &ClientEndpointId,
        pane_id: &str,
        entry: &super::triage::TriageEntry,
        retitle_nonce: Option<String>,
        outcome: &mut ClientShellInput,
    ) {
        let mut tokens = HashMap::new();
        tokens.insert(
            "triage_lane".to_owned(),
            entry.lane.as_token().map(str::to_owned),
        );
        tokens.insert(
            "triage_status".to_owned(),
            entry.status.map(|s| s.as_token().to_owned()),
        );
        tokens.insert("triage_name".to_owned(), entry.name.clone());
        tokens.insert("triage_note".to_owned(), entry.note.clone());
        if let Some(nonce) = retitle_nonce {
            tokens.insert("triage_retitle".to_owned(), Some(nonce));
        }
        self.push_method_for_endpoint(
            endpoint_id,
            crate::api::schema::Method::PaneReportMetadata(
                crate::api::schema::PaneReportMetadataParams {
                    pane_id: pane_id.to_owned(),
                    source: "herdr-triage".to_owned(),
                    agent: None,
                    applies_to_source: None,
                    title: None,
                    display_agent: None,
                    state_labels: HashMap::new(),
                    tokens,
                    clear_title: false,
                    clear_display_agent: false,
                    clear_state_labels: false,
                    seq: None,
                    ttl_ms: None,
                },
            ),
            outcome,
        );
    }

    fn focus_first_now_agent_if_other(
        &mut self,
        moved_endpoint: &ClientEndpointId,
        moved_pane: &str,
        outcome: &mut ClientShellInput,
    ) {
        let targets = super::aggregate_navigation::online_agent_targets_triaged(
            &self.endpoints,
            &self.active_endpoint_id,
            self.config.agent_panel_sort,
            &self.triage,
            self.config.agent_first_sidebar,
        );
        if let Some(next) = targets
            .into_iter()
            .find(|t| &t.endpoint_id != moved_endpoint || t.pane_id != moved_pane)
        {
            self.focus_or_activate(
                next.endpoint_id,
                ClientEndpointFocusTarget::Pane(next.pane_id),
                outcome,
            );
        }
    }

    pub(super) fn open_pane_context_menu(&mut self, pane_id: String, x: u16, y: u16) {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return;
        };
        let Some(pane) = snapshot.panes.iter().find(|pane| pane.pane_id == pane_id) else {
            return;
        };
        let source_pane_id = snapshot
            .focused_pane_id
            .clone()
            .filter(|focused| focused != &pane_id);
        self.overlay = Some(ClientShellOverlay::ContextMenu(ClientContextMenuOverlay {
            target: ClientContextMenuTarget::Pane {
                pane_id,
                workspace_id: pane.workspace_id.clone(),
                source_pane_id,
                has_manual_label: pane.label.is_some(),
                right_click_passthrough: pane.right_click_passthrough,
            },
            x,
            y,
            highlighted: 0,
        }));
    }

    pub(super) fn move_context_menu_selection(&mut self, delta: isize) {
        let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.as_mut() else {
            return;
        };
        let item_count = menu.items().len();
        if item_count == 0 {
            return;
        }
        menu.highlighted = (menu.highlighted as isize + delta)
            .clamp(0, item_count.saturating_sub(1) as isize) as usize;
    }

    pub(super) fn activate_context_menu_item(
        &mut self,
        index: usize,
        outcome: &mut ClientShellInput,
    ) {
        let Some(ClientShellOverlay::ContextMenu(menu)) = self.overlay.take() else {
            return;
        };
        let Some(action) = menu.items().get(index).map(|item| item.action) else {
            outcome.repaint = true;
            return;
        };
        match menu.target {
            ClientContextMenuTarget::Workspace {
                workspace_id,
                close_group,
                ..
            } => self.activate_workspace_context_action(workspace_id, close_group, action, outcome),
            ClientContextMenuTarget::Tab {
                tab_id,
                workspace_id,
            } => self.activate_tab_context_action(tab_id, workspace_id, action, outcome),
            ClientContextMenuTarget::Pane {
                pane_id,
                workspace_id,
                source_pane_id,
                right_click_passthrough,
                ..
            } => self.activate_pane_context_action(
                pane_id,
                workspace_id,
                source_pane_id,
                right_click_passthrough,
                action,
                outcome,
            ),
            ClientContextMenuTarget::Agent {
                retire: Some((worktree, branch)),
                ..
            } if action == ClientContextMenuAction::AgentRemoveWorktree => {
                Self::retire_worktree(worktree, branch);
            }
            ClientContextMenuTarget::Agent {
                endpoint_id,
                pane_id,
                workspace_id,
                triage_key,
                fallback_key,
                session_key,
                state_change_seq,
                ..
            } => self.activate_agent_context_action(
                endpoint_id,
                pane_id,
                workspace_id,
                triage_key,
                fallback_key,
                session_key,
                state_change_seq,
                action,
                outcome,
            ),
        }
        outcome.repaint = true;
    }

    #[allow(clippy::too_many_arguments)]
    fn activate_agent_context_action(
        &mut self,
        endpoint_id: ClientEndpointId,
        pane_id: String,
        workspace_id: String,
        triage_key: String,
        fallback_key: String,
        session_key: Option<String>,
        state_change_seq: u64,
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        use super::triage::AgentLane;
        match action {
            ClientContextMenuAction::Rename => {
                let current = self
                    .find_endpoint_agent(&endpoint_id, &pane_id)
                    .map(|agent| {
                        let entry = self.triage.resolve(&endpoint_id, agent);
                        entry.name.unwrap_or_else(|| {
                            super::triage::token_value(&agent.tokens, "session_title")
                                .map(str::to_owned)
                                .or_else(|| agent.title.clone())
                                .unwrap_or_default()
                        })
                    })
                    .unwrap_or_default();
                self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
                    title: "rename session (blank = auto)",
                    input: TextEditor::new(&current, true),
                    target: ClientRenameTarget::Session {
                        endpoint_id,
                        pane_id,
                        triage_key,
                        fallback_key,
                        session_key,
                    },
                }));
            }
            ClientContextMenuAction::AgentRetitle => {
                let base = self
                    .find_endpoint_agent(&endpoint_id, &pane_id)
                    .map(|agent| self.triage.resolve(&endpoint_id, agent))
                    .unwrap_or_default();
                let entry = self.triage.set_name(triage_key, fallback_key, base, None);
                let nonce = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(1, |d| d.as_millis())
                    .to_string();
                self.sync_triage_metadata_with_retitle(
                    &endpoint_id,
                    &pane_id,
                    &entry,
                    Some(nonce),
                    outcome,
                );
            }
            ClientContextMenuAction::AgentNote => {
                let current = self
                    .find_endpoint_agent(&endpoint_id, &pane_id)
                    .and_then(|agent| self.triage.resolve(&endpoint_id, agent).note)
                    .unwrap_or_default();
                let title = if current.is_empty() {
                    "add note"
                } else {
                    "edit note (blank = clear)"
                };
                self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
                    title,
                    input: TextEditor::new(&current, false),
                    target: ClientRenameTarget::SessionNote {
                        endpoint_id,
                        pane_id,
                        triage_key,
                        fallback_key,
                    },
                }));
            }
            ClientContextMenuAction::AgentClearNote => {
                let base = self
                    .find_endpoint_agent(&endpoint_id, &pane_id)
                    .map(|agent| self.triage.resolve(&endpoint_id, agent))
                    .unwrap_or_default();
                let entry = self.triage.set_note(triage_key, fallback_key, base, None);
                if self
                    .hovered_agent_note
                    .as_ref()
                    .is_some_and(|(ep, pid)| ep == &endpoint_id && pid == &pane_id)
                {
                    self.hovered_agent_note = None;
                }
                self.sync_triage_metadata(&endpoint_id, &pane_id, &entry, outcome);
            }
            ClientContextMenuAction::AgentMarkHandled => {
                let entry = self
                    .triage
                    .mark_handled(triage_key, fallback_key, state_change_seq);
                self.mark_session_companions_handled(&endpoint_id, &pane_id);
                self.sync_triage_metadata(&endpoint_id, &pane_id, &entry, outcome);
            }
            ClientContextMenuAction::AgentMoveNow => {
                let entry = self
                    .triage
                    .set_lane(triage_key, fallback_key, AgentLane::Now);
                self.sync_triage_metadata(&endpoint_id, &pane_id, &entry, outcome);
            }
            ClientContextMenuAction::AgentMoveNext => {
                let entry = self
                    .triage
                    .set_lane(triage_key, fallback_key, AgentLane::Next);
                self.sync_triage_metadata(&endpoint_id, &pane_id, &entry, outcome);
            }
            ClientContextMenuAction::AgentMoveLater => {
                let was_focused = endpoint_id == self.active_endpoint_id
                    && self.focused_pane_id().as_deref() == Some(pane_id.as_str());
                let entry = self
                    .triage
                    .set_lane(triage_key, fallback_key, AgentLane::Later);
                self.sync_triage_metadata(&endpoint_id, &pane_id, &entry, outcome);
                if was_focused {
                    self.focus_first_now_agent_if_other(&endpoint_id, &pane_id, outcome);
                }
            }
            ClientContextMenuAction::AgentClose => {
                self.request_workspace_close_on_endpoint(
                    endpoint_id,
                    workspace_id,
                    None,
                    outcome,
                );
            }
            _ => {}
        }
    }

    fn activate_workspace_context_action(
        &mut self,
        workspace_id: String,
        close_group: bool,
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        use crate::input::KeybindAction;

        match action {
            ClientContextMenuAction::Rename => {
                let label = self
                    .snapshot
                    .as_deref()
                    .and_then(|snapshot| {
                        snapshot
                            .workspaces
                            .iter()
                            .find(|workspace| workspace.workspace_id == workspace_id)
                    })
                    .map(|workspace| workspace.label.clone());
                if let Some(label) = label {
                    self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
                        title: "rename workspace",
                        input: TextEditor::new(&label, false),
                        target: ClientRenameTarget::Workspace { workspace_id },
                    }));
                }
            }
            ClientContextMenuAction::Close => {
                self.request_workspace_close(workspace_id, Some(close_group), outcome);
            }
            ClientContextMenuAction::NewWorktree => {
                self.begin_worktree_action_for(KeybindAction::NewWorktree, workspace_id, outcome)
            }
            ClientContextMenuAction::OpenWorktree => {
                self.begin_worktree_action_for(KeybindAction::OpenWorktree, workspace_id, outcome)
            }
            ClientContextMenuAction::RemoveWorktree => {
                self.begin_worktree_action_for(KeybindAction::RemoveWorktree, workspace_id, outcome)
            }
            ClientContextMenuAction::ToggleGroup => {
                let key = self.snapshot.as_deref().and_then(|snapshot| {
                    snapshot
                        .workspaces
                        .iter()
                        .find(|workspace| workspace.workspace_id == workspace_id)
                        .and_then(|workspace| workspace.worktree.as_ref())
                        .map(|worktree| worktree.key.clone())
                });
                if let Some(key) = key {
                    let endpoint_id = self.active_endpoint_id.clone();
                    self.toggle_collapsed_group(&endpoint_id, key);
                    self.persist_chrome_preferences(outcome);
                }
            }
            _ => {}
        }
    }

    fn activate_tab_context_action(
        &mut self,
        tab_id: String,
        workspace_id: String,
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        use crate::api::schema::{Method, TabTarget};

        self.push_endpoint_method(
            Method::TabFocus(TabTarget {
                tab_id: tab_id.clone(),
            }),
            outcome,
        );
        match action {
            ClientContextMenuAction::NewTab => {
                if self.config.prompt_new_tab_name {
                    let default_name = (self
                        .snapshot
                        .as_deref()
                        .map(|snapshot| {
                            snapshot
                                .tabs
                                .iter()
                                .filter(|tab| tab.workspace_id == workspace_id)
                                .count()
                        })
                        .unwrap_or(0)
                        + 1)
                    .to_string();
                    self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
                        title: "new tab",
                        input: TextEditor::new(&default_name, true),
                        target: ClientRenameTarget::NewTab {
                            workspace_id,
                            default_name,
                        },
                    }));
                } else {
                    self.push_endpoint_method(
                        Method::TabCreate(crate::api::schema::TabCreateParams {
                            workspace_id: Some(workspace_id),
                            cwd: None,
                            focus: true,
                            label: None,
                            env: Default::default(),
                        }),
                        outcome,
                    );
                }
            }
            ClientContextMenuAction::Rename => {
                let tab = self
                    .snapshot
                    .as_deref()
                    .and_then(|snapshot| snapshot.tabs.iter().find(|tab| tab.tab_id == tab_id));
                if let Some(tab) = tab {
                    self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
                        title: "rename tab",
                        input: TextEditor::new(&tab.label, false),
                        target: ClientRenameTarget::Tab {
                            tab_id,
                            auto_name: !tab.custom_label,
                            original_name: tab.label.clone(),
                        },
                    }));
                }
            }
            ClientContextMenuAction::Close => {
                self.request_tab_close(tab_id, outcome);
            }
            _ => {}
        }
    }

    fn activate_pane_context_action(
        &mut self,
        pane_id: String,
        workspace_id: String,
        source_pane_id: Option<String>,
        right_click_passthrough: bool,
        action: ClientContextMenuAction,
        outcome: &mut ClientShellInput,
    ) {
        use crate::api::schema::{
            Method, PaneInputSetParams, PaneRenameParams, PaneRightClickTarget, PaneSplitParams,
            PaneSwapParams, PaneTarget, PaneZoomMode, PaneZoomParams, SplitDirection,
        };

        match action {
            ClientContextMenuAction::RenamePane => {
                let label = self.snapshot.as_deref().and_then(|snapshot| {
                    snapshot
                        .panes
                        .iter()
                        .find(|pane| pane.pane_id == pane_id)
                        .and_then(|pane| pane.label.clone())
                });
                self.overlay = Some(ClientShellOverlay::Rename(ClientRenameOverlay {
                    title: "rename pane",
                    input: TextEditor::new(label.as_deref().unwrap_or_default(), label.is_none()),
                    target: ClientRenameTarget::Pane { pane_id },
                }));
            }
            ClientContextMenuAction::ClearPaneName => self.push_endpoint_method(
                Method::PaneRename(PaneRenameParams {
                    pane_id,
                    label: None,
                }),
                outcome,
            ),
            ClientContextMenuAction::SwapWithFocusedPane => {
                if let Some(source_pane_id) = source_pane_id {
                    self.push_endpoint_method(
                        Method::PaneSwap(PaneSwapParams {
                            pane_id: None,
                            direction: None,
                            source_pane_id: Some(source_pane_id.clone()),
                            target_pane_id: Some(pane_id),
                        }),
                        outcome,
                    );
                    self.push_endpoint_method(
                        Method::PaneFocus(PaneTarget {
                            pane_id: source_pane_id,
                        }),
                        outcome,
                    );
                }
            }
            ClientContextMenuAction::SplitRight | ClientContextMenuAction::SplitDown => {
                self.push_endpoint_method(
                    Method::PaneSplit(PaneSplitParams {
                        workspace_id: Some(workspace_id),
                        target_pane_id: Some(pane_id),
                        direction: if action == ClientContextMenuAction::SplitRight {
                            SplitDirection::Right
                        } else {
                            SplitDirection::Down
                        },
                        ratio: None,
                        cwd: None,
                        focus: true,
                        right_click: Default::default(),
                        env: Default::default(),
                    }),
                    outcome,
                );
            }
            ClientContextMenuAction::Zoom => self.push_endpoint_method(
                Method::PaneZoom(PaneZoomParams {
                    pane_id: Some(pane_id),
                    mode: PaneZoomMode::Toggle,
                }),
                outcome,
            ),
            ClientContextMenuAction::ToggleRightClickPassthrough => self.push_endpoint_method(
                Method::PaneInputSet(PaneInputSetParams {
                    pane_id,
                    right_click: if right_click_passthrough {
                        PaneRightClickTarget::Herdr
                    } else {
                        PaneRightClickTarget::Pane
                    },
                }),
                outcome,
            ),
            ClientContextMenuAction::ClosePane => self.request_pane_close(pane_id, outcome),
            _ => {}
        }
    }
}
