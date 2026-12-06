use std::collections::HashMap;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Paragraph, Widget},
};

use super::triage::{AgentLane, ManualStatus, TriageState};
use super::*;

pub(super) struct AgentRow {
    pub(super) pane_id: String,
    pub(super) triage_key: String,
    /// The turn is over but background shells or tasks still run.
    pub(super) background: bool,
    /// A finished session you have looked at: sorts last, marked "seen".
    pub(super) seen: bool,
    pub(super) status: crate::api::schema::AgentStatus,
    pub(super) focused: bool,
    pub(super) lane: AgentLane,
    pub(super) manual_status: Option<ManualStatus>,
    pub(super) age: Option<String>,
    /// Whisper-quiet host glyph shown only on remote (non-local) sessions.
    pub(super) remote_glyph: Option<String>,
    pub(super) compact_title: String,
    /// Provider logos, lead pane first. Two or more when the tab is split.
    pub(super) agent_icons: Vec<AgentIcon>,
    /// The second-line text for this pane's own logo: "󵀃 opus", "󵀃 sonnet", "󵀅 pro",
    /// or the bare logo when no `model` token is set. The space lets Ghostty render
    /// the PUA logo at full width.
    pub(super) icon_label: Option<String>,
    pub(super) rows: Vec<Vec<crate::ui::ResolvedToken>>,
}

#[derive(Clone, Debug)]
pub(super) struct AgentIcon {
    pub(super) glyph: String,
    pub(super) color: Color,
    pub(super) model_name: Option<String>,
    /// Optional 1-char account tag (e.g. Claude "1" teal / "2" amber).
    pub(super) account_tag: Option<(String, Color)>,
}

pub(super) fn ordered_agent_pane_ids(
    snapshot: &ClientShellSnapshot,
    sort: crate::config::AgentPanelSortConfig,
) -> Vec<String> {
    if snapshot.agent_view_label.is_some() {
        return snapshot
            .agent_order
            .iter()
            .filter(|pane_id| {
                snapshot
                    .agents
                    .iter()
                    .any(|agent| agent.pane_id == pane_id.as_str())
            })
            .cloned()
            .collect();
    }
    let mut agents = snapshot.agents.iter().collect::<Vec<_>>();
    if sort == crate::config::AgentPanelSortConfig::Priority {
        agents.sort_by_key(|agent| {
            (
                std::cmp::Reverse(status_priority(agent.agent_status)),
                std::cmp::Reverse(agent.state_change_seq),
            )
        });
    }
    agents
        .into_iter()
        .map(|agent| agent.pane_id.clone())
        .collect()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_agent_panel(
    buffer: &mut Buffer,
    area: Rect,
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
    triage: &TriageState,
    hovered_pane: Option<&str>,
    agent_scroll: &mut usize,
    hits: &mut ShellHitMap,
) {
    let mut rows = agent_rows(snapshot, config, None, &ClientEndpointId::Local, triage);
    if config.agent_panel_sort == crate::config::AgentPanelSortConfig::Priority {
        rows.sort_by_key(|row| {
            (
                row.lane,
                TriageState::status_group(row.status, row.seen, row.background),
                std::cmp::Reverse(TriageState::lane_priority(row.status, row.manual_status)),
            )
        });
    }
    let summary = attention_summary(rows.iter());
    if !render_agent_panel_header(
        buffer,
        area,
        snapshot.agent_view_label.as_deref(),
        summary,
        config,
        hits,
    ) {
        return;
    }

    render_triaged_agent_list(
        buffer,
        area,
        &rows,
        snapshot
            .agent_view_label
            .as_ref()
            .map(|_| " no matching agents"),
        config,
        triage,
        agent_scroll,
        hits,
        |row| row,
        |buffer, rect, row, compact, slot, hits| {
            hits.agents.push((rect, row.pane_id.clone()));
            let hovered = hovered_pane == Some(row.pane_id.as_str());
            if compact {
                render_compact_later_row(buffer, rect, row, slot, hovered, config);
            } else {
                render_agent_row(buffer, rect, row, slot, hovered, config);
            }
        },
    );
}

pub(super) fn attention_summary<'a>(
    rows: impl Iterator<Item = &'a AgentRow>,
) -> (usize, usize) {
    use crate::api::schema::AgentStatus;
    let mut blocked = 0usize;
    let mut done = 0usize;
    for row in rows {
        if row.status == AgentStatus::Blocked {
            blocked += 1;
        } else if row.status == AgentStatus::Done && !row.seen {
            done += 1;
        }
    }
    (blocked, done)
}

pub(super) fn render_agent_panel_header(
    buffer: &mut Buffer,
    area: Rect,
    agent_view_label: Option<&str>,
    attention: (usize, usize),
    config: &ClientShellConfig,
    hits: &mut ShellHitMap,
) -> bool {
    if area.height == 0 {
        return false;
    }
    put_text(
        buffer,
        area.x,
        area.y,
        area.width,
        &"─".repeat(area.width as usize),
        Style::default().fg(config.palette.surface_dim),
    );
    if area.height < 2 {
        return false;
    }
    put_text(
        buffer,
        area.x,
        area.y + 1,
        area.width,
        "  Sessions",
        Style::default()
            .fg(config.palette.text)
            .add_modifier(Modifier::BOLD),
    );
    // In agent-first mode, hide the "priority" clutter and show a calm attention counter
    // only when something actually needs you (blank when everything is calm).
    if config.agent_first_sidebar && agent_view_label.is_none() {
        hits.agent_sort_toggle = Rect::default();
        let (blocked, done) = attention;
        let badge = if blocked > 0 {
            Some((format!("{blocked} needs me"), config.palette.red))
        } else if done > 0 {
            Some((format!("{done} done"), config.palette.green))
        } else {
            None
        };
        if let Some((text, color)) = badge {
            let w = display_width(&text).min(area.width.saturating_sub(12) as usize) as u16;
            if w > 0 && area.width > w + 2 {
                put_text(
                    buffer,
                    area.right().saturating_sub(w + 2),
                    area.y + 1,
                    w,
                    &text,
                    Style::default().fg(color),
                );
            }
        }
        return true;
    }
    let sort_label = agent_view_label.unwrap_or(match config.agent_panel_sort {
        crate::config::AgentPanelSortConfig::Spaces => "grouped",
        crate::config::AgentPanelSortConfig::Priority => "priority",
    });
    let sort_width = display_width(sort_label).min(area.width as usize) as u16;
    let sort_rect = Rect::new(
        area.right().saturating_sub(sort_width),
        area.y + 1,
        sort_width,
        1,
    );
    hits.agent_sort_toggle = if config.mouse_capture && agent_view_label.is_none() {
        sort_rect
    } else {
        Rect::default()
    };
    put_text(
        buffer,
        sort_rect.x,
        sort_rect.y,
        sort_rect.width,
        sort_label,
        Style::default()
            .fg(if agent_view_label.is_some() {
                config.palette.accent
            } else {
                config.palette.overlay0
            })
            .add_modifier(Modifier::DIM),
    );
    true
}

enum TriagedItem<'a, T> {
    Section {
        lane: AgentLane,
        count: usize,
        collapsed: bool,
    },
    Row {
        item: &'a T,
        compact: bool,
    },
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_triaged_agent_list<T>(
    buffer: &mut Buffer,
    area: Rect,
    rows: &[T],
    empty_message: Option<&str>,
    config: &ClientShellConfig,
    triage: &TriageState,
    agent_scroll: &mut usize,
    hits: &mut ShellHitMap,
    agent_of: impl Fn(&T) -> &AgentRow,
    mut render_row: impl FnMut(&mut Buffer, Rect, &T, bool, Option<usize>, &mut ShellHitMap),
) {
    let body = Rect::new(
        area.x,
        area.y.saturating_add(3),
        area.width,
        area.height.saturating_sub(3),
    );
    hits.agent_body = body;
    hits.later_toggle = Rect::default();
    if body.is_empty() || rows.is_empty() {
        *agent_scroll = 0;
        if let Some(message) = empty_message.filter(|_| !body.is_empty()) {
            put_text(
                buffer,
                body.x,
                body.y,
                body.width,
                message,
                Style::default()
                    .fg(config.palette.overlay0)
                    .add_modifier(Modifier::DIM),
            );
        }
        return;
    }

    let has_triage = config.agent_first_sidebar
        && config.agent_panel_sort == crate::config::AgentPanelSortConfig::Priority
        && rows.iter().any(|r| agent_of(r).lane != AgentLane::Now);

    let mut items: Vec<TriagedItem<'_, T>> = Vec::with_capacity(rows.len() + 3);
    if has_triage {
        for lane in [AgentLane::Now, AgentLane::Next, AgentLane::Later] {
            let group: Vec<&T> = rows.iter().filter(|r| agent_of(r).lane == lane).collect();
            if group.is_empty() {
                continue;
            }
            let collapsed = lane == AgentLane::Later && triage.later_collapsed;
            items.push(TriagedItem::Section {
                lane,
                count: group.len(),
                collapsed,
            });
            if !collapsed {
                let compact = lane == AgentLane::Later;
                for item in group {
                    items.push(TriagedItem::Row { item, compact });
                }
            }
        }
    } else {
        for item in rows {
            items.push(TriagedItem::Row {
                item,
                compact: false,
            });
        }
    }

    let (row_heights, gaps) = triaged_item_metrics(&items, config, &agent_of);

    let metrics =
        super::scroll::list_scroll_metrics(&row_heights, &gaps, body.height, *agent_scroll);
    hits.agent_max_scroll = metrics.max_offset_from_bottom;
    hits.agent_scroll_metrics = Some(metrics);
    *agent_scroll = metrics
        .max_offset_from_bottom
        .saturating_sub(metrics.offset_from_bottom);
    let show_scrollbar = metrics.max_offset_from_bottom > 0 && body.width > 1;
    let content_width = body.width.saturating_sub(u16::from(show_scrollbar));
    let mut row_slot: usize = 0;
    for entry in items.iter().take(*agent_scroll) {
        if matches!(entry, TriagedItem::Row { .. }) {
            row_slot += 1;
        }
    }
    let mut y = body.y;
    for (index, entry) in items.iter().enumerate().skip(*agent_scroll) {
        let height = row_heights[index].min(body.height);
        if y.saturating_add(height) > body.bottom() {
            break;
        }
        let rect = Rect::new(body.x, y, content_width, height);
        match entry {
            TriagedItem::Section {
                lane,
                count,
                collapsed,
            } => {
                render_lane_header(buffer, rect, *lane, *count, *collapsed, &config.palette);
                if *lane == AgentLane::Later && config.mouse_capture {
                    hits.later_toggle = rect;
                }
            }
            TriagedItem::Row { item, compact } => {
                row_slot += 1;
                let slot = (row_slot <= 9).then_some(row_slot);
                render_row(buffer, rect, item, *compact, slot, hits);
            }
        }
        y = y.saturating_add(height).saturating_add(gaps[index]);
    }

    if show_scrollbar {
        let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
        hits.agent_scrollbar = track;
        super::scroll::render_list_scrollbar(buffer, track, metrics, &config.palette);
    }
}

fn triaged_item_metrics<T>(
    items: &[TriagedItem<'_, T>],
    config: &ClientShellConfig,
    agent_of: &impl Fn(&T) -> &AgentRow,
) -> (Vec<u16>, Vec<u16>) {
    let row_heights = items
        .iter()
        .map(|entry| match entry {
            TriagedItem::Section { .. } => 1,
            TriagedItem::Row { item, compact } => {
                if *compact {
                    1
                } else {
                    agent_of(item).rows.len().max(1).min(u16::MAX as usize) as u16
                }
            }
        })
        .collect();
    let gaps = items
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let Some(next) = items.get(index + 1) else {
                return 0;
            };
            match (entry, next) {
                (TriagedItem::Section { .. }, _) => 0,
                (TriagedItem::Row { .. }, TriagedItem::Section { .. }) => 1,
                (
                    TriagedItem::Row { compact: true, .. },
                    TriagedItem::Row { compact: true, .. },
                ) => 0,
                (TriagedItem::Row { .. }, TriagedItem::Row { .. }) => config.agents.row_gap,
            }
        })
        .collect();
    (row_heights, gaps)
}

/// Exact scroll layout (heights, gaps, and item index for a target row) matching
/// `render_triaged_agent_list`, including Now/Next/Later headers and compact Later rows.
pub(super) fn triaged_reveal_metrics<T>(
    rows: &[T],
    config: &ClientShellConfig,
    triage: &TriageState,
    agent_of: impl Fn(&T) -> &AgentRow,
    matches_target: impl Fn(&T) -> bool,
) -> Option<(Vec<u16>, Vec<u16>, usize)> {
    let has_triage = config.agent_first_sidebar
        && config.agent_panel_sort == crate::config::AgentPanelSortConfig::Priority
        && rows.iter().any(|r| agent_of(r).lane != AgentLane::Now);
    let mut items: Vec<TriagedItem<'_, T>> = Vec::with_capacity(rows.len() + 3);
    if has_triage {
        for lane in [AgentLane::Now, AgentLane::Next, AgentLane::Later] {
            let group: Vec<&T> = rows.iter().filter(|r| agent_of(r).lane == lane).collect();
            if group.is_empty() {
                continue;
            }
            let collapsed = lane == AgentLane::Later && triage.later_collapsed;
            items.push(TriagedItem::Section {
                lane,
                count: group.len(),
                collapsed,
            });
            if !collapsed {
                let compact = lane == AgentLane::Later;
                for item in group {
                    items.push(TriagedItem::Row { item, compact });
                }
            }
        }
    } else {
        for item in rows {
            items.push(TriagedItem::Row {
                item,
                compact: false,
            });
        }
    }
    let target = items.iter().position(|entry| match entry {
        TriagedItem::Row { item, .. } => matches_target(item),
        TriagedItem::Section { .. } => false,
    })?;
    let (heights, gaps) = triaged_item_metrics(&items, config, &agent_of);
    Some((heights, gaps, target))
}

fn render_lane_header(
    buffer: &mut Buffer,
    rect: Rect,
    lane: AgentLane,
    count: usize,
    collapsed: bool,
    palette: &Palette,
) {
    let label = match lane {
        AgentLane::Now => "  Now".to_string(),
        AgentLane::Next => "  Next".to_string(),
        AgentLane::Later => {
            let arrow = if collapsed { "▸" } else { "▾" };
            format!("  Later {arrow}")
        }
    };
    put_text(
        buffer,
        rect.x,
        rect.y,
        rect.width,
        &label,
        Style::default().fg(palette.subtext0),
    );
    let count = count.to_string();
    let x = rect.x + display_width(&label) as u16 + 1;
    if x < rect.right() {
        put_text(
            buffer,
            x,
            rect.y,
            rect.right() - x,
            &count,
            Style::default().fg(palette.overlay0),
        );
    }
}

pub(super) fn agent_rows(
    snapshot: &ClientShellSnapshot,
    config: &ClientShellConfig,
    machine: Option<&str>,
    endpoint_id: &ClientEndpointId,
    triage: &TriageState,
) -> Vec<AgentRow> {
    let merge = config.agent_first_sidebar;
    ordered_agent_pane_ids(snapshot, config.agent_panel_sort)
        .into_iter()
        .filter(|pane_id| {
            snapshot.agents.iter().any(|agent| {
                &agent.pane_id == pane_id
                    && !super::tab_sessions::is_companion(snapshot, agent, merge)
                    && !super::session_launcher::is_hidden_shell(
                        snapshot,
                        agent,
                        super::tab_sessions::any_focused(snapshot, pane_id, merge),
                    )
            })
        })
        .filter_map(|pane_id| session_row(snapshot, &pane_id, config, machine, endpoint_id, triage))
        .collect()
}

pub(super) fn agent_row(
    snapshot: &ClientShellSnapshot,
    pane_id: &str,
    config: &ClientShellConfig,
    machine: Option<&str>,
    endpoint_id: &ClientEndpointId,
    triage: &TriageState,
) -> Option<AgentRow> {
    let agent = snapshot
        .agents
        .iter()
        .find(|agent| agent.pane_id == pane_id)?;
    let workspace = snapshot
        .workspaces
        .iter()
        .find(|workspace| workspace.workspace_id == agent.workspace_id)?;
    let tab = snapshot.tabs.iter().find(|tab| tab.tab_id == agent.tab_id);
    let pane = snapshot
        .panes
        .iter()
        .find(|pane| pane.pane_id == agent.pane_id);
    let tab_count = snapshot
        .tabs
        .iter()
        .filter(|candidate| candidate.workspace_id == agent.workspace_id)
        .count();
    let tab_label = tab
        .filter(|tab| tab_count > 1 || tab.custom_label)
        .map(|tab| tab.label.as_str());
    let agent_label = agent
        .display_agent
        .as_deref()
        .or(agent.name.as_deref())
        .or(agent.agent.as_deref())
        .or(agent.title.as_deref());
    let labels = agent
        .state_labels
        .iter()
        .cloned()
        .collect::<HashMap<_, _>>();
    let mut tokens = agent.tokens.iter().cloned().collect::<HashMap<_, _>>();
    let entry = triage.resolve(endpoint_id, agent);
    if let Some(name) = &entry.name {
        tokens.insert("session_title".to_owned(), name.clone());
    }
    let super::triage::RowState {
        status: effective_status,
        seen,
        background,
    } = triage.row_state(endpoint_id, agent);
    let state_text = if background {
        "background"
    } else if seen {
        "seen"
    } else {
        labels
            .get(status_text(effective_status))
            .map(String::as_str)
            .unwrap_or_else(|| sidebar_status_text(effective_status))
    };
    let canonical_agent = agent
        .agent
        .as_deref()
        .and_then(crate::detect::parse_agent_label);
    let lane = TriageState::display_lane(&entry, effective_status);

    let mut rows = crate::ui::sidebar_agent_rows(
        &config.agents,
        crate::ui::AgentTokenContext {
            machine,
            workspace: &workspace.label,
            tab: tab_label,
            pane: agent
                .title
                .as_deref()
                .or_else(|| pane.and_then(|pane| pane.label.as_deref())),
            agent_label,
            terminal_title: agent.terminal_title.as_deref(),
            terminal_title_stripped: agent.terminal_title_stripped.as_deref(),
            canonical_agent,
            tokens: &tokens,
        },
        state_text,
    );

    // Inject manual status badge ("review" / "waiting") onto row 2 when not blocked.
    if effective_status != crate::api::schema::AgentStatus::Blocked {
        if let Some(manual) = entry.status {
            // Review is a to-do for you, so it reads as text; waiting is quiet.
            let color = match manual {
                ManualStatus::Review => crate::config::SidebarTokenColor::rgb(226, 226, 224),
                ManualStatus::Waiting => crate::config::SidebarTokenColor::rgb(110, 110, 114),
            };
            let badge = crate::ui::ResolvedToken {
                kind: crate::ui::ResolvedTokenKind::Custom(manual.label().to_string()),
                style: crate::config::SidebarTokenStyle {
                    fg: Some(color),
                    bold: Some(false),
                    dim: Some(false),
                },
            };
            if rows.len() >= 2 {
                rows[1].retain(|t| !matches!(t.kind, crate::ui::ResolvedTokenKind::StateText(_)));
                rows[1].insert(0, badge);
            } else {
                rows.push(vec![badge]);
            }
        }
    }

    let age = tokens.get("age").filter(|v| !v.is_empty()).cloned();
    let remote_glyph = (config.agent_first_sidebar && !endpoint_id.is_local()).then(|| {
        tokens
            .get("host")
            .filter(|v| !v.is_empty())
            .cloned()
            .unwrap_or_else(|| "\u{e712}".to_owned())
    });
    let compact_title = tokens
        .get("session_title")
        .filter(|v| !v.is_empty())
        .cloned()
        .or_else(|| agent.title.clone())
        .or_else(|| agent.terminal_title_stripped.clone())
        .unwrap_or_else(|| workspace.label.clone());
    // Provider logos always keep their brand colour. A space followed by the model
    // name ("󵀃 opus", "󵀃 sonnet", "󵀅 pro") lets Ghostty draw the icon at full width
    // and tints the model word in a soft version of the logo's brand colour.
    // Falls back to crisp universal Unicode glyphs when no `$agent_icon` token is set.
    let model_name = tokens
        .get("model")
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty());
    let account_tag = tokens
        .get("claude_account")
        .map(|v| v.trim())
        .and_then(|v| match v {
            "1" => Some(("¹".to_owned(), Color::Rgb(110, 150, 148))),
            "2" => Some(("²".to_owned(), Color::Rgb(212, 169, 95))),
            _ => None,
        });
    let default_glyph = agent
        .agent
        .as_deref()
        .and_then(default_agent_glyph)
        .map(str::to_owned);
    let glyph = tokens
        .get("agent_icon")
        .filter(|v| !v.is_empty())
        .cloned()
        .or(default_glyph);
    let agent_icons = glyph.as_ref().map(|glyph| {
        let color = icon_brand_color(glyph, agent.agent.as_deref(), config.palette.subtext0);
        AgentIcon {
            glyph: glyph.clone(),
            color,
            model_name: model_name.clone(),
            account_tag: account_tag.clone(),
        }
    });
    let icon_label = glyph.as_ref().map(|glyph| {
        let mut s = glyph.clone();
        match (&model_name, &account_tag) {
            (Some(model), Some((tag, _))) => {
                s.push(' ');
                s.push_str(model);
                s.push_str(tag);
            }
            (Some(model), None) => {
                s.push(' ');
                s.push_str(model);
            }
            (None, Some((tag, _))) => {
                s.push(' ');
                s.push_str(tag);
            }
            (None, None) => {}
        }
        s
    });
    if let (Some(glyph), Some(label)) = (&glyph, &icon_label) {
        for token in rows.iter_mut().flatten() {
            if let crate::ui::ResolvedTokenKind::Custom(text) = &mut token.kind {
                if text == glyph {
                    *text = label.clone();
                }
            }
        }
    }
    let agent_icons = agent_icons.into_iter().collect();

    Some(AgentRow {
        pane_id: agent.pane_id.clone(),
        triage_key: TriageState::key_for(endpoint_id, agent),
        background,
        seen,
        status: effective_status,
        focused: agent.focused,
        lane,
        manual_status: entry.status,
        age,
        remote_glyph,
        compact_title,
        agent_icons,
        icon_label,
        rows,
    })
}

/// One row for a tab's session: the lead pane's name, lane and order, the most
/// urgent pane's state, and every pane's logo ("A / B"). See `tab_sessions`.
pub(super) fn session_row(
    snapshot: &ClientShellSnapshot,
    pane_id: &str,
    config: &ClientShellConfig,
    machine: Option<&str>,
    endpoint_id: &ClientEndpointId,
    triage: &TriageState,
) -> Option<AgentRow> {
    let mut lead = agent_row(snapshot, pane_id, config, machine, endpoint_id, triage)?;
    let others = super::tab_sessions::members(snapshot, pane_id, config.agent_first_sidebar)
        .into_iter()
        .filter(|member| member.pane_id != pane_id)
        .filter_map(|member| {
            agent_row(
                snapshot,
                &member.pane_id,
                config,
                machine,
                endpoint_id,
                triage,
            )
        })
        .collect::<Vec<_>>();
    if others.is_empty() {
        return Some(lead);
    }
    let group = |row: &AgentRow| TriageState::status_group(row.status, row.seen, row.background);
    lead.focused |= others.iter().any(|row| row.focused);
    if let Some(best) = others
        .iter()
        .filter(|row| group(row) < group(&lead))
        .min_by_key(|row| group(row))
    {
        lead.status = best.status;
        lead.seen = best.seen;
        lead.background = best.background;
        lead.age = best.age.clone();
        if best.status == crate::api::schema::AgentStatus::Blocked {
            lead.lane = AgentLane::Now;
        }
        let state_text = best
            .rows
            .iter()
            .flatten()
            .find(|token| matches!(token.kind, crate::ui::ResolvedTokenKind::StateText(_)))
            .cloned();
        if let Some(state_text) = state_text {
            let mut replaced = false;
            for token in lead.rows.iter_mut().flatten() {
                if matches!(token.kind, crate::ui::ResolvedTokenKind::StateText(_)) {
                    *token = state_text.clone();
                    replaced = true;
                }
            }
            // A manual badge took the lead's state slot; a pane that needs you still shows.
            if !replaced && best.status == crate::api::schema::AgentStatus::Blocked {
                if let Some(row) = lead.rows.get_mut(1) {
                    row.insert(0, state_text);
                }
            }
        }
    }
    let lead_label = lead.icon_label.clone();
    let labels = lead
        .icon_label
        .iter()
        .chain(others.iter().filter_map(|row| row.icon_label.as_ref()))
        .cloned()
        .collect::<Vec<_>>();
    lead.agent_icons
        .extend(others.into_iter().flat_map(|row| row.agent_icons));
    if let Some(lead_label) = lead_label.filter(|_| labels.len() > 1) {
        let joined = labels.join(" / ");
        for token in lead.rows.iter_mut().flatten() {
            if let crate::ui::ResolvedTokenKind::Custom(text) = &mut token.kind {
                if *text == lead_label {
                    *text = joined.clone();
                }
            }
        }
    }
    Some(lead)
}

/// Universal Unicode provider glyph fallback when no custom `$agent_icon` token is set.
fn default_agent_glyph(agent: &str) -> Option<&'static str> {
    match agent.trim().to_ascii_lowercase().as_str() {
        "claude" | "claude-code" => Some("◆"),
        "codex" | "openai-codex" => Some("◇"),
        "agy" | "antigravity" | "antigravity-cli" | "gemini" => Some("✦"),
        "opencode" => Some("◈"),
        "cursor" => Some("▸"),
        _ => None,
    }
}

/// Brand colour for either a custom PUA logo glyph or a universal Unicode provider glyph.
fn icon_brand_color(glyph: &str, agent: Option<&str>, fallback: Color) -> Color {
    if glyph.contains('\u{f5003}') || glyph == "◆" {
        Color::Rgb(218, 119, 86) // Claude
    } else if glyph.contains('\u{f5002}') || glyph == "◇" {
        Color::Rgb(242, 242, 240) // Codex
    } else if glyph.contains('\u{f5004}') || glyph == "◈" {
        Color::Rgb(207, 207, 207) // OpenCode
    } else if glyph.contains('\u{f5005}') || glyph == "✦" {
        Color::Rgb(92, 158, 255) // Antigravity / Gemini
    } else if glyph == "▸" {
        Color::Rgb(127, 181, 181) // Cursor
    } else if let Some(kind) = agent {
        match kind.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude-code" => Color::Rgb(218, 119, 86),
            "codex" | "openai-codex" => Color::Rgb(242, 242, 240),
            "agy" | "antigravity" | "antigravity-cli" | "gemini" => Color::Rgb(92, 158, 255),
            "opencode" => Color::Rgb(207, 207, 207),
            "cursor" => Color::Rgb(127, 181, 181),
            _ => fallback,
        }
    } else {
        fallback
    }
}

/// Soften an RGB colour slightly so the model word reads in the same brand
/// colour as its logo while letting the logo itself remain the crisp focal point.
fn soft_brand(color: Color) -> Color {
    match color {
        Color::Rgb(r, g, b) => Color::Rgb(
            (f32::from(r) * 0.82).round() as u8,
            (f32::from(g) * 0.82).round() as u8,
            (f32::from(b) * 0.82).round() as u8,
        ),
        other => other,
    }
}

/// Give each logo its own brand colour, tint its following model word in a
/// softened version of that brand colour, and keep the "/" between split logos muted.
fn recolour_session_icons(buffer: &mut Buffer, rect: Rect, row: &AgentRow, muted: Color) {
    if row.agent_icons.is_empty() {
        return;
    }
    for y in rect.top()..rect.bottom() {
        let mut first = None;
        let mut last = None;
        let mut next = 0;
        for x in rect.left()..rect.right() {
            let symbol = match buffer.cell((x, y)) {
                Some(cell) => cell.symbol().to_owned(),
                None => continue,
            };
            let at = (next..row.agent_icons.len())
                .chain(0..row.agent_icons.len())
                .find(|&i| row.agent_icons[i].glyph == symbol);
            if let Some(i) = at {
                let icon = &row.agent_icons[i];
                next = i + 1;
                if let Some(cell) = buffer.cell_mut((x, y)) {
                    cell.set_fg(icon.color);
                }
                first.get_or_insert(x);
                last = Some(x);
                let mut after = x.saturating_add(2); // skip the space after the icon
                if let Some(model) = &icon.model_name {
                    let word_color = soft_brand(icon.color);
                    let mut matched = 0u16;
                    for (offset, ch) in model.chars().enumerate() {
                        let cx = after.saturating_add(offset as u16);
                        if cx >= rect.right() {
                            break;
                        }
                        if let Some(cell) = buffer.cell_mut((cx, y)) {
                            if cell.symbol().chars().next() == Some(ch) {
                                cell.set_fg(word_color);
                                last = Some(cx);
                                matched = offset as u16 + 1;
                            } else {
                                break;
                            }
                        }
                    }
                    if matched > 0 {
                        after = after.saturating_add(matched);
                    }
                }
                if let Some((tag, tag_color)) = &icon.account_tag {
                    if after < rect.right() {
                        if let Some(cell) = buffer.cell_mut((after, y)) {
                            if cell.symbol() == tag {
                                cell.set_fg(*tag_color);
                                last = Some(after);
                            }
                        }
                    }
                }
            }
        }
        if let (Some(first), Some(last)) = (first, last) {
            for x in first..last {
                if let Some(cell) = buffer.cell_mut((x, y)) {
                    if cell.symbol() == "/" {
                        cell.set_fg(muted);
                    }
                }
            }
        }
    }
}

/// Draw a session's logos right-aligned, ending two columns from the edge:
/// "󵀃" or "󵀃/󵀅", each logo in its brand colour.
pub(super) fn put_session_icons(
    buffer: &mut Buffer,
    rect: Rect,
    icons: &[AgentIcon],
    bg: Color,
    muted: Color,
) -> u16 {
    if icons.is_empty() {
        return 0;
    }
    let width = session_icons_content_width(icons) as u16;
    if rect.width < width + 2 {
        return 0;
    }
    let mut x = rect.right().saturating_sub(width + 2);
    for (index, icon) in icons.iter().enumerate() {
        if index > 0 {
            put_text(buffer, x, rect.y, 1, "/", Style::default().fg(muted).bg(bg));
            x += 1;
        }
        put_text(
            buffer,
            x,
            rect.y,
            1,
            &icon.glyph,
            Style::default().fg(icon.color).bg(bg),
        );
        x += 1;
    }
    width
}

fn session_icons_content_width(icons: &[AgentIcon]) -> usize {
    if icons.is_empty() {
        0
    } else {
        icons.len() * 2 - 1
    }
}

fn render_compact_later_row(
    buffer: &mut Buffer,
    rect: Rect,
    row: &AgentRow,
    slot: Option<usize>,
    hovered: bool,
    config: &ClientShellConfig,
) {
    let palette = &config.palette;
    let bg = if row.focused {
        palette.active_row_bg
    } else if hovered {
        Color::Rgb(14, 14, 16)
    } else {
        palette.sidebar_bg
    };
    let row_style = Style::default().bg(bg);
    buffer.set_style(rect, row_style);

    let rail = if row.focused {
        Span::styled("▎  ", Style::default().fg(palette.accent).bg(bg))
    } else {
        Span::styled("   ", row_style)
    };
    let icon_w = session_icons_width(&row.agent_icons);
    let title_budget = (rect.width as usize).saturating_sub(6 + icon_w);
    let title = truncate_chars(&row.compact_title, title_budget);
    let title_style = if row.focused {
        Style::default().fg(palette.text).bg(bg)
    } else {
        Style::default().fg(palette.subtext0).bg(bg)
    };
    let (marker_text, dot_style) = match (row.manual_status, slot) {
        (Some(ManualStatus::Review), _) => (
            "· ".to_owned(),
            Style::default().fg(palette.text).bg(bg),
        ),
        (_, Some(n)) if config.agent_first_sidebar => (
            format!("{n} "),
            Style::default().fg(Color::Rgb(74, 74, 78)).bg(bg),
        ),
        _ => ("· ".to_owned(), Style::default().fg(palette.surface1).bg(bg)),
    };
    let spans = vec![
        rail,
        Span::styled(marker_text, dot_style),
        Span::styled(title, title_style),
    ];
    Paragraph::new(Line::from(spans))
        .style(row_style)
        .render(rect, buffer);

    put_session_icons(buffer, rect, &row.agent_icons, bg, palette.overlay0);
}

/// Columns the logos take on a compact row, with their right margin.
pub(super) fn session_icons_width(icons: &[AgentIcon]) -> usize {
    if icons.is_empty() {
        0
    } else {
        session_icons_content_width(icons) + 2
    }
}

pub(super) fn render_agent_row(
    buffer: &mut Buffer,
    rect: Rect,
    row: &AgentRow,
    slot: Option<usize>,
    hovered: bool,
    config: &ClientShellConfig,
) {
    use crate::api::schema::AgentStatus;
    let palette = &config.palette;
    let row_bg = if row.focused {
        Some(palette.active_row_bg)
    } else if hovered {
        Some(Color::Rgb(14, 14, 16))
    } else {
        None
    };
    let row_style = match row_bg {
        Some(bg) => Style::default().bg(bg),
        None => Style::default(),
    };
    // Bold only for the two states that want you: needs you, and finished.
    let title_style = match (row.focused, row.status, row.manual_status) {
        (_, AgentStatus::Blocked | AgentStatus::Done, _) => Style::default()
            .fg(palette.text)
            .add_modifier(Modifier::BOLD),
        _ => Style::default().fg(palette.text),
    };
    let status_style = if row.seen {
        Style::default().fg(palette.subtext0)
    } else if row.background {
        Style::default().fg(palette.overlay0)
    } else {
        Style::default()
            .fg(status_color(row.status, palette))
            .add_modifier(Modifier::BOLD)
    };
    let secondary = Style::default().fg(palette.overlay0);
    // Background work: a hollow, dotted circle in grey. Not busy, not done.
    // Seen: finished and read. A grey tick, so it still reads as finished.
    let icon = if row.seen {
        ("✓", Style::default().fg(palette.subtext0))
    } else if row.background {
        ("◌", Style::default().fg(palette.overlay0))
    } else {
        (
            status_icon(row.status, config.status_indicators),
            Style::default().fg(status_color(row.status, palette)),
        )
    };
    let rows = if row.rows.is_empty() {
        vec![vec![crate::ui::ResolvedToken {
            kind: crate::ui::ResolvedTokenKind::StateIcon,
            style: Default::default(),
        }]]
    } else {
        row.rows.clone()
    };
    let age_label = row
        .age
        .as_deref()
        .filter(|_| matches!(row.status, AgentStatus::Working | AgentStatus::Blocked));
    let right_meta = match (row.remote_glyph.as_deref(), age_label) {
        (Some(host), Some(age)) => Some(format!("{host} {age}")),
        (Some(host), None) => Some(host.to_owned()),
        (None, Some(age)) => Some(age.to_owned()),
        (None, None) => None,
    };
    let age_reserve = right_meta.as_deref().map_or(0, |m| display_width(m) + 3);

    for (index, tokens) in rows.iter().take(rect.height as usize).enumerate() {
        // Two columns of air on the left, so rows do not hug the edge.
        let indent = if index == 0 { 2 } else { 4 };
        let mut spans = vec![Span::raw(" ".repeat(indent))];
        let right_pad = if index == 0 { age_reserve } else { 0 };
        let custom_style = if index == 0 { title_style } else { secondary };
        spans.extend(crate::ui::resolved_token_spans(
            tokens,
            icon,
            status_style,
            title_style,
            secondary,
            custom_style,
            palette,
            (rect.width as usize).saturating_sub(indent + right_pad),
        ));
        if config.agent_first_sidebar {
            if row.status == AgentStatus::Blocked {
                spans[0] = Span::styled(if index == 0 { "▎ " } else { "▎   " }, status_style);
            } else if row.focused {
                let focus_rail = Style::default().fg(palette.accent);
                spans[0] = Span::styled(if index == 0 { "▎ " } else { "▎   " }, focus_rail);
            }
        }
        Paragraph::new(Line::from(spans)).style(row_style).render(
            Rect::new(rect.x, rect.y + index as u16, rect.width, 1),
            buffer,
        );
        if index == 1 && config.agent_first_sidebar {
            if let Some(n) = slot.filter(|&n| (1..=9).contains(&n)) {
                if rect.width > 3 {
                    let hint_style = Style::default().fg(Color::Rgb(74, 74, 78));
                    let hint_style = match row_bg {
                        Some(bg) => hint_style.bg(bg),
                        None => hint_style,
                    };
                    put_text(buffer, rect.x + 2, rect.y + 1, 1, &n.to_string(), hint_style);
                }
            }
        }
        recolour_session_icons(
            buffer,
            Rect::new(rect.x, rect.y + index as u16, rect.width, 1),
            row,
            palette.overlay0,
        );
        if index == 0 {
            if let Some(meta) = right_meta.as_deref() {
                let w = display_width(meta).min(rect.width as usize) as u16;
                if w > 0 && rect.width > w + 2 {
                    let meta_style = Style::default().fg(palette.overlay0);
                    let meta_style = match row_bg {
                        Some(bg) => meta_style.bg(bg),
                        None => meta_style,
                    };
                    put_text(
                        buffer,
                        rect.right().saturating_sub(w + 2),
                        rect.y,
                        w,
                        meta,
                        meta_style,
                    );
                }
            }
        }
    }
}

fn truncate_chars(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }
    if display_width(text) <= max_width {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let cw = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + cw + 1 > max_width {
            out.push('…');
            break;
        }
        out.push(ch);
        used += cw;
    }
    out
}

fn put_text(buffer: &mut Buffer, x: u16, y: u16, width: u16, text: &str, style: Style) {
    for (offset, character) in text.chars().take(width as usize).enumerate() {
        if let Some(cell) = buffer.cell_mut((x + offset as u16, y)) {
            cell.set_char(character).set_style(style);
        }
    }
}

fn display_width(text: &str) -> usize {
    unicode_width::UnicodeWidthStr::width(text)
}

fn sidebar_status_text(status: crate::api::schema::AgentStatus) -> &'static str {
    use crate::api::schema::AgentStatus;
    match status {
        AgentStatus::Blocked => "needs me",
        AgentStatus::Done => "done",
        AgentStatus::Working => "working",
        AgentStatus::Idle => "idle",
        AgentStatus::Unknown => "unknown",
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;
    use crate::api::schema::AgentStatus;

    #[test]
    fn explicit_states_and_attention_rail_remain_visible_at_narrow_widths() {
        let mut config = ClientShellConfig::from_config(&Config::default());
        config.agent_first_sidebar = true;
        for status in [
            AgentStatus::Blocked,
            AgentStatus::Working,
            AgentStatus::Done,
            AgentStatus::Idle,
            AgentStatus::Unknown,
        ] {
            let label = sidebar_status_text(status);
            let row = AgentRow {
                pane_id: "test".into(),
                triage_key: "test".into(),
                background: false,
                seen: false,
                status,
                focused: false,
                lane: AgentLane::Now,
                manual_status: None,
                age: None,
                remote_glyph: None,
                compact_title: "Build pipeline".into(),
                agent_icons: Vec::new(),
                icon_label: None,
                rows: vec![
                    vec![crate::ui::ResolvedToken {
                        kind: crate::ui::ResolvedTokenKind::Custom("Build pipeline".into()),
                        style: Default::default(),
                    }],
                    vec![crate::ui::ResolvedToken {
                        kind: crate::ui::ResolvedTokenKind::StateText(label.into()),
                        style: Default::default(),
                    }],
                ],
            };
            for width in [28, 40, 48] {
                let area = Rect::new(0, 0, width, 2);
                let mut buffer = Buffer::empty(area);
                render_agent_row(&mut buffer, area, &row, None, false, &config);
                let text: String = buffer.content.iter().map(|cell| cell.symbol()).collect();
                assert!(text.contains(label));
                let cell = &buffer[(4, 1)];
                assert_eq!(cell.fg, status_color(status, &config.palette));
                assert!(cell.modifier.contains(Modifier::BOLD));
                assert_eq!(
                    buffer[(0, 0)].symbol() == "▎",
                    status == AgentStatus::Blocked
                );
            }
        }
    }

    #[test]
    fn agent_first_renders_slot_hint_remote_glyph_and_claude_account_tag() {
        let mut config = ClientShellConfig::from_config(&Config::default());
        config.agent_first_sidebar = true;
        let row = AgentRow {
            pane_id: "p1".into(),
            triage_key: "k1".into(),
            background: false,
            seen: false,
            status: AgentStatus::Working,
            focused: false,
            lane: AgentLane::Now,
            manual_status: None,
            age: Some("4m".into()),
            remote_glyph: Some("\u{e712}".into()),
            compact_title: "Refactor auth".into(),
            agent_icons: vec![AgentIcon {
                glyph: "◆".into(),
                color: Color::Rgb(218, 119, 86),
                model_name: Some("opus".into()),
                account_tag: Some(("²".into(), Color::Rgb(212, 169, 95))),
            }],
            icon_label: Some("◆ opus²".into()),
            rows: vec![
                vec![crate::ui::ResolvedToken {
                    kind: crate::ui::ResolvedTokenKind::Custom("Refactor auth".into()),
                    style: Default::default(),
                }],
                vec![crate::ui::ResolvedToken {
                    kind: crate::ui::ResolvedTokenKind::Custom("◆ opus²".into()),
                    style: Default::default(),
                }],
            ],
        };
        let area = Rect::new(0, 0, 40, 2);
        let mut buffer = Buffer::empty(area);
        render_agent_row(&mut buffer, area, &row, Some(3), false, &config);
        let line0: String = (0..40).map(|x| buffer[(x, 0)].symbol()).collect();
        assert!(line0.contains("\u{e712} 4m"), "expected remote glyph + age in {line0:?}");
        assert_eq!(buffer[(2, 1)].symbol(), "3");
        // Find the superscript account tag cell and verify its amber colour.
        let tag_x = (0..40)
            .find(|&x| buffer[(x, 1)].symbol() == "²")
            .expect("account tag '²' rendered");
        assert_eq!(buffer[(tag_x, 1)].fg, Color::Rgb(212, 169, 95));
    }
}
