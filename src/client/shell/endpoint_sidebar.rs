use super::render::{ShellRenderState, display_width, put_right_text, put_text};
use super::*;

fn collapsed_groups_for_endpoint<'a>(
    state: &'a ShellRenderState<'_>,
    endpoint_id: &ClientEndpointId,
) -> Option<&'a HashSet<String>> {
    if endpoint_id.is_local() {
        Some(state.collapsed_groups)
    } else {
        state.remote_collapsed_groups.get(endpoint_id)
    }
}

pub(super) fn render_collapsed(
    buffer: &mut Buffer,
    area: Rect,
    config: &ClientShellConfig,
    state: &mut ShellRenderState<'_>,
    hits: &mut ShellHitMap,
) {
    if config.agent_first_sidebar {
        render_agent_first_collapsed(buffer, area, config, state, hits);
        return;
    }
    let palette = &config.palette;
    super::render::render_sidebar_background(buffer, area, palette);
    let (workspace_area, divider_y, detail_area) =
        super::sidebar::collapsed_sidebar_sections(area, config.agent_first_sidebar);
    let mut total_rows = 0usize;
    let mut selected_row = None;
    let reveal = std::mem::take(state.reveal_navigation_workspace);
    for endpoint in state.endpoints {
        total_rows += 1;
        if state.collapsed_endpoints.contains(&endpoint.endpoint_id) {
            continue;
        }
        if let Some(snapshot) = endpoint.snapshot.as_deref() {
            if reveal {
                if let Some(target) = state
                    .selected_workspace_id
                    .filter(|target| target.endpoint_id == endpoint.endpoint_id)
                {
                    selected_row = snapshot
                        .workspaces
                        .iter()
                        .position(|workspace| workspace.workspace_id == target.workspace_id)
                        .map(|index| total_rows + index);
                }
            }
            total_rows += snapshot.workspaces.len();
        }
    }
    let height = usize::from(workspace_area.height);
    let max_scroll = total_rows.saturating_sub(height);
    *state.workspace_scroll = (*state.workspace_scroll).min(max_scroll);
    if let Some(row) = selected_row {
        if row < *state.workspace_scroll {
            *state.workspace_scroll = row;
        } else if row >= state.workspace_scroll.saturating_add(height) {
            *state.workspace_scroll = row.saturating_add(1).saturating_sub(height).min(max_scroll);
        }
    }
    hits.workspace_max_scroll = max_scroll;
    let mut skip = *state.workspace_scroll;
    let mut y = workspace_area.y;
    for (index, endpoint) in state.endpoints.iter().enumerate() {
        if y >= workspace_area.bottom() {
            break;
        }
        let rect = Rect::new(workspace_area.x, y, workspace_area.width, 1);
        let active = &endpoint.endpoint_id == state.active_endpoint_id;
        let collapsed = state.collapsed_endpoints.contains(&endpoint.endpoint_id);
        if skip > 0 {
            skip -= 1;
        } else {
            if active && collapsed {
                buffer.set_style(rect, Style::default().bg(palette.active_row_bg));
            }
            let label = if endpoint.endpoint_id.is_local() {
                "L".to_owned()
            } else {
                (index + 1).to_string()
            };
            let marker = if collapsed { "▸" } else { "▾" };
            put_text(
                buffer,
                rect.x,
                rect.y,
                rect.width.saturating_sub(1),
                &format!("{marker}{label}"),
                Style::default().fg(if endpoint.status == ClientEndpointStatus::Online {
                    palette.text
                } else {
                    palette.overlay0
                }),
            );
            let mut status_badge = Rect::default();
            if !endpoint.endpoint_id.is_local() {
                let (glyph, _, color) = endpoint_status_presentation(endpoint.status, palette);
                let width = display_width(glyph).min(rect.width);
                status_badge = Rect::new(rect.right().saturating_sub(width), rect.y, width, 1);
                put_right_text(
                    buffer,
                    rect,
                    rect.y,
                    glyph,
                    state.machine_diagnostics.badge_style(
                        endpoint,
                        palette,
                        Style::default().fg(color),
                    ),
                );
            }
            hits.machines.push(MachineHit {
                rect,
                status_badge,
                collapse_toggle: Rect::new(rect.x, rect.y, u16::from(rect.width > 1), 1),
                endpoint_id: endpoint.endpoint_id.clone(),
            });
            y = y.saturating_add(1);
        }
        if collapsed {
            continue;
        }
        let Some(snapshot) = endpoint.snapshot.as_deref() else {
            continue;
        };
        for workspace in &snapshot.workspaces {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            if y >= workspace_area.bottom() {
                break;
            }
            let rect = Rect::new(workspace_area.x, y, workspace_area.width, 1);
            let focused = active && workspace.focused;
            let selected = state.selected_workspace_id.is_some_and(|target| {
                target.matches(&endpoint.endpoint_id, &workspace.workspace_id)
            });
            let selection_background = if palette.selection_bg == ratatui::style::Color::Reset {
                palette.active_row_bg
            } else {
                palette.selection_bg
            };
            if selected {
                buffer.set_style(rect, Style::default().bg(selection_background));
            } else if focused {
                buffer.set_style(
                    rect,
                    Style::default().bg(super::sidebar::workspace_active_background(
                        palette,
                        state.selected_workspace_id.is_some(),
                    )),
                );
            }
            let stale = endpoint.status != ClientEndpointStatus::Online;
            let number = format!(" {}", workspace.number);
            let number_width = super::render::display_width(&number).min(rect.width);
            let dim = if stale {
                Modifier::DIM
            } else {
                Modifier::empty()
            };
            put_text(
                buffer,
                rect.x,
                rect.y,
                number_width,
                &number,
                Style::default()
                    .fg(if focused && !stale {
                        palette.text
                    } else {
                        palette.overlay0
                    })
                    .add_modifier(dim),
            );
            put_text(
                buffer,
                rect.x.saturating_add(number_width),
                rect.y,
                rect.width.saturating_sub(number_width),
                status_icon(workspace.agent_status, config.status_indicators),
                Style::default()
                    .fg(if stale {
                        palette.overlay0
                    } else {
                        status_color(workspace.agent_status, palette)
                    })
                    .add_modifier(dim),
            );
            hits.workspaces.push(WorkspaceHit {
                rect,
                endpoint_id: endpoint.endpoint_id.clone(),
                workspace_id: workspace.workspace_id.clone(),
                indented: false,
                group_toggle: None,
            });
            y = y.saturating_add(1);
        }
    }
    if let Some(divider_y) = divider_y {
        put_text(
            buffer,
            workspace_area.x,
            divider_y,
            workspace_area.width,
            &"─".repeat(workspace_area.width as usize),
            Style::default().fg(palette.surface_dim),
        );
    }
    super::endpoint_agents::render_collapsed(
        buffer,
        detail_area,
        state.endpoints,
        state.active_endpoint_id,
        config,
        state.triage,
        hits,
    );
    hits.sidebar_toggle = if area.is_empty() || workspace_area.width == 0 {
        Rect::default()
    } else {
        Rect::new(
            workspace_area.x + workspace_area.width / 2,
            area.bottom().saturating_sub(1),
            1,
            1,
        )
    };
    put_text(
        buffer,
        hits.sidebar_toggle.x,
        hits.sidebar_toggle.y,
        hits.sidebar_toggle.width,
        "»",
        Style::default().fg(palette.overlay0),
    );
}

/// Omarchy-style 7-col collapsed icon dock rail (6 content cols + right hairline):
/// Top: brand-coloured provider logos + status glyphs with active/blocked `▎` rail.
/// Bottom: hairline, optional telemetry trigger (`◔`), compact machine dots (` ●` / ` ●`),
/// `+` launcher, and `»` expand control.
fn render_agent_first_collapsed(
    buffer: &mut Buffer,
    area: Rect,
    config: &ClientShellConfig,
    state: &mut ShellRenderState<'_>,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    super::render::render_sidebar_background(buffer, area, palette);
    let content = Rect::new(area.x, area.y, area.width.saturating_sub(1), area.height);
    if content.is_empty() {
        return;
    }

    let machine_count = state.endpoints.len().min(3) as u16;
    let has_usage = state.usage.enabled;
    // Bottom dock: hairline(1) + [telemetry(1)] + machines(N) + air(1) + '+'(1) + '»'(1)
    let dock_h = (1 + u16::from(has_usage) + machine_count + 3).min(content.height);
    let agents_h = content.height.saturating_sub(dock_h);
    let agents_area = Rect::new(content.x, content.y, content.width, agents_h);
    super::endpoint_agents::render_collapsed_icon_rail(
        buffer,
        agents_area,
        state.endpoints,
        state.active_endpoint_id,
        config,
        state.triage,
        state.hovered_agent,
        hits,
    );

    let dock_y = content.y.saturating_add(agents_h);
    if dock_y >= content.bottom() {
        return;
    }
    // Hairline divider
    put_text(
        buffer,
        content.x,
        dock_y,
        content.width,
        &"─".repeat(content.width as usize),
        Style::default().fg(palette.surface_dim),
    );

    let mut y = dock_y.saturating_add(1);
    // Optional telemetry button (click opens fullscreen Telemetry)
    if has_usage && y < content.bottom().saturating_sub(2) {
        let urect = Rect::new(content.x, y, content.width, 1);
        hits.usage_panel = urect;
        put_text(
            buffer,
            content.x.saturating_add(2),
            y,
            2,
            "◔",
            Style::default().fg(palette.overlay0),
        );
        y = y.saturating_add(1);
    }

    // Compact machine indicators: `▎  ●` / `   ●`
    for endpoint in state.endpoints.iter().take(machine_count as usize) {
        if y >= content.bottom().saturating_sub(2) {
            break;
        }
        let rect = Rect::new(content.x, y, content.width, 1);
        let active = &endpoint.endpoint_id == state.active_endpoint_id;
        let hovered = state
            .hovered_machine
            .is_some_and(|id| id == &endpoint.endpoint_id);
        let row_bg = if active && state.endpoints.len() > 1 {
            Some(palette.active_row_bg)
        } else if hovered {
            Some(ratatui::style::Color::Rgb(14, 14, 16))
        } else {
            None
        };
        if let Some(bg) = row_bg {
            buffer.set_style(rect, Style::default().bg(bg));
        }
        let with_bg = |style: Style| match row_bg {
            Some(bg) => style.bg(bg),
            None => style,
        };
        if active && state.endpoints.len() > 1 {
            put_text(
                buffer,
                rect.x,
                y,
                1,
                "▎",
                with_bg(Style::default().fg(palette.accent)),
            );
        }
        let status = if endpoint.endpoint_id.is_local() {
            ClientEndpointStatus::Online
        } else {
            endpoint.status
        };
        let (glyph, _, color) = endpoint_status_presentation(status, palette);
        let auth_needed = state.machine_diagnostics.required_for(endpoint);
        let name = machine_name(endpoint);
        let os_glyph = if name.eq_ignore_ascii_case("mac")
            || (endpoint.endpoint_id.is_local() && cfg!(target_os = "macos"))
        {
            "\u{f179}"
        } else {
            "\u{e712}"
        };
        let icon_fg = if status != ClientEndpointStatus::Online {
            palette.overlay0
        } else if active {
            palette.text
        } else {
            palette.subtext0
        };
        put_text(
            buffer,
            rect.x.saturating_add(2),
            y,
            1,
            os_glyph,
            with_bg(Style::default().fg(icon_fg)),
        );
        if rect.width >= 5 {
            let dot_color = if auth_needed { palette.red } else { color };
            put_text(
                buffer,
                rect.x.saturating_add(4),
                y,
                1,
                glyph,
                with_bg(Style::default().fg(dot_color)),
            );
        }
        hits.machines.push(MachineHit {
            rect,
            status_badge: Rect::default(),
            collapse_toggle: Rect::default(),
            endpoint_id: endpoint.endpoint_id.clone(),
        });
        y = y.saturating_add(1);
    }

    // Bottom controls: `+` launcher and `»` expand button
    let expand_y = content.bottom().saturating_sub(1);
    if config.mouse_capture && expand_y > dock_y + 1 {
        let plus_y = expand_y.saturating_sub(1);
        if plus_y >= y {
            let plus_rect = Rect::new(content.x, plus_y, content.width, 1);
            hits.new_workspace = plus_rect;
            put_text(
                buffer,
                content.x.saturating_add(content.width / 2),
                plus_y,
                1,
                "+",
                Style::default().fg(palette.overlay0),
            );
        }
    }
    hits.sidebar_toggle = Rect::new(content.x, expand_y, content.width, 1);
    put_text(
        buffer,
        content.x.saturating_add(content.width / 2),
        expand_y,
        1,
        "»",
        Style::default().fg(palette.overlay0),
    );
}

pub(super) fn render_expanded(
    buffer: &mut Buffer,
    area: Rect,
    active_snapshot: Option<&ClientShellSnapshot>,
    config: &ClientShellConfig,
    state: &mut ShellRenderState<'_>,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    super::render::render_sidebar_background(buffer, area, palette);
    hits.sidebar_divider = if area.is_empty() {
        Rect::default()
    } else {
        Rect::new(area.right().saturating_sub(1), area.y, 1, area.height)
    };
    let (workspace_area, detail_area) = crate::ui::expanded_sidebar_sections_for_machines(
        area,
        state.sidebar_section_split,
        config.agent_first_sidebar,
        state.endpoints.len(),
    );
    let detail_area = super::usage::render(
        buffer,
        detail_area,
        state.usage,
        state.hovered_usage_row,
        Some(hits),
        palette,
    );
    hits.sidebar_section_divider = crate::ui::sidebar_section_divider_rect(
        area,
        state.sidebar_section_split,
        config.agent_first_sidebar,
    );
    if config.agent_first_sidebar {
        // Leave 1 blank breathing row above the machines hairline so it never squishes against usage.
        let rule_y = workspace_area
            .y
            .saturating_add(u16::from(workspace_area.height >= 6));
        put_text(
            buffer,
            workspace_area.x,
            rule_y,
            workspace_area.width,
            &"─".repeat(workspace_area.width as usize),
            Style::default().fg(palette.surface_dim),
        );
        put_text(
            buffer,
            workspace_area.x.saturating_add(1),
            rule_y,
            workspace_area.width.saturating_sub(1),
            " machines ",
            Style::default().fg(palette.overlay0),
        );
    } else {
        put_text(
            buffer,
            workspace_area.x,
            workspace_area.y,
            workspace_area.width,
            " machines",
            Style::default()
                .fg(palette.overlay0)
                .add_modifier(Modifier::BOLD),
        );
    }

    if config.agent_first_sidebar {
        render_machine_summaries(buffer, workspace_area, config, state, hits);
    } else {
        let empty_collapsed_groups = HashSet::new();

        enum Row {
            Endpoint(usize),
            Workspace {
                endpoint: usize,
                entry: WorkspaceEntry,
            },
        }
        let mut rows = Vec::new();
        for (endpoint_index, endpoint) in state.endpoints.iter().enumerate() {
            rows.push(Row::Endpoint(endpoint_index));
            if state.collapsed_endpoints.contains(&endpoint.endpoint_id) {
                continue;
            }
            if let Some(snapshot) = endpoint.snapshot.as_deref() {
                let collapsed_groups = collapsed_groups_for_endpoint(state, &endpoint.endpoint_id)
                    .unwrap_or(&empty_collapsed_groups);
                rows.extend(
                    super::sidebar::workspace_entries(snapshot, collapsed_groups)
                        .into_iter()
                        .map(|entry| Row::Workspace {
                            endpoint: endpoint_index,
                            entry,
                        }),
                );
            }
        }
        let body = Rect::new(
            workspace_area.x,
            workspace_area.y.saturating_add(WORKSPACE_HEADER_ROWS),
            workspace_area.width,
            workspace_area
                .height
                .saturating_sub(WORKSPACE_HEADER_ROWS + 1),
        );
        hits.workspace_body = body;
        let row_heights = rows
            .iter()
            .map(|row| match row {
                Row::Endpoint(_) => 1,
                Row::Workspace { endpoint, entry } => {
                    let endpoint = &state.endpoints[*endpoint];
                    let collapsed_groups =
                        collapsed_groups_for_endpoint(state, &endpoint.endpoint_id)
                            .unwrap_or(&empty_collapsed_groups);
                    endpoint
                        .snapshot
                        .as_deref()
                        .and_then(|snapshot| {
                            let workspace = snapshot.workspaces.get(entry.index)?;
                            Some(
                                super::sidebar::workspace_rows(
                                    workspace,
                                    super::sidebar::displayed_workspace_status(
                                        snapshot,
                                        workspace,
                                        collapsed_groups,
                                    ),
                                    entry.indented,
                                    &config.spaces,
                                )
                                .len()
                                .max(1)
                                .min(u16::MAX as usize) as u16,
                            )
                        })
                        .unwrap_or(1)
                }
            })
            .collect::<Vec<_>>();
        let gaps = rows
            .iter()
            .enumerate()
            .map(|(index, row)| match (row, rows.get(index + 1)) {
                (
                    Row::Workspace { endpoint, .. },
                    Some(Row::Workspace {
                        endpoint: next_endpoint,
                        entry,
                    }),
                ) if endpoint == next_endpoint => {
                    u16::from(!entry.indented) * config.spaces.row_gap
                }
                _ => 0,
            })
            .collect::<Vec<_>>();
        let reveal_navigation =
            !body.is_empty() && std::mem::take(state.reveal_navigation_workspace);
        let reveal_focus = !body.is_empty() && std::mem::take(state.reveal_focused_workspace);
        if reveal_navigation || reveal_focus {
            let selected_row = rows.iter().position(|row| match row {
                Row::Workspace { endpoint, entry } => {
                    let endpoint = &state.endpoints[*endpoint];
                    endpoint
                        .snapshot
                        .as_deref()
                        .and_then(|snapshot| snapshot.workspaces.get(entry.index))
                        .is_some_and(|workspace| {
                            if reveal_navigation {
                                state.selected_workspace_id.is_some_and(|target| {
                                    target.matches(&endpoint.endpoint_id, &workspace.workspace_id)
                                })
                            } else {
                                &endpoint.endpoint_id == state.active_endpoint_id
                                    && active_snapshot.is_some_and(|snapshot| {
                                        snapshot.focused_workspace_id.as_deref()
                                            == Some(workspace.workspace_id.as_str())
                                    })
                            }
                        })
                }
                Row::Endpoint(_) => false,
            });
            if let Some(selected_row) = selected_row {
                *state.workspace_scroll = super::scroll::list_scroll_start_to_reveal(
                    &row_heights,
                    &gaps,
                    body.height,
                    *state.workspace_scroll,
                    selected_row,
                );
            }
        }
        let metrics = super::scroll::list_scroll_metrics(
            &row_heights,
            &gaps,
            body.height,
            *state.workspace_scroll,
        );
        hits.workspace_max_scroll = metrics.max_offset_from_bottom;
        hits.workspace_scroll_metrics = Some(metrics);
        *state.workspace_scroll = metrics
            .max_offset_from_bottom
            .saturating_sub(metrics.offset_from_bottom);
        let show_scrollbar = metrics.max_offset_from_bottom > 0 && body.width > 1;
        let content_width = body.width.saturating_sub(u16::from(show_scrollbar));
        let mut y = body.y;
        for (row_index, row) in rows.iter().enumerate().skip(*state.workspace_scroll) {
            match row {
                Row::Endpoint(index) => {
                    if y >= body.bottom() {
                        break;
                    }
                    let endpoint = &state.endpoints[*index];
                    let rect = Rect::new(body.x, y, content_width, 1);
                    let collapsed = state.collapsed_endpoints.contains(&endpoint.endpoint_id);
                    let marker = if collapsed { "▸" } else { "▾" };
                    let status_badge = render_endpoint_row(
                        buffer,
                        rect,
                        marker,
                        endpoint,
                        collapsed && &endpoint.endpoint_id == state.active_endpoint_id,
                        state.machine_diagnostics,
                        palette,
                        config.agent_first_sidebar,
                    );
                    hits.machines.push(MachineHit {
                        rect,
                        status_badge,
                        collapse_toggle: Rect::new(
                            rect.x.saturating_add(1),
                            rect.y,
                            u16::from(rect.width > 1),
                            1,
                        ),
                        endpoint_id: endpoint.endpoint_id.clone(),
                    });
                    y = y
                        .saturating_add(1)
                        .saturating_add(gaps.get(row_index).copied().unwrap_or(0));
                }
                Row::Workspace { endpoint, entry } => {
                    let endpoint = &state.endpoints[*endpoint];
                    let Some(snapshot) = endpoint.snapshot.as_deref() else {
                        continue;
                    };
                    let Some(workspace) = snapshot.workspaces.get(entry.index) else {
                        continue;
                    };
                    let collapsed_groups =
                        collapsed_groups_for_endpoint(state, &endpoint.endpoint_id)
                            .unwrap_or(&empty_collapsed_groups);
                    let status = super::sidebar::displayed_workspace_status(
                        snapshot,
                        workspace,
                        collapsed_groups,
                    );
                    let tokens = super::sidebar::workspace_rows(
                        workspace,
                        status,
                        entry.indented,
                        &config.spaces,
                    );
                    let height =
                        (tokens.len().max(1).min(u16::MAX as usize) as u16).min(body.height);
                    if y.saturating_add(height) > body.bottom() {
                        break;
                    }
                    let rect = Rect::new(body.x, y, content_width, height);
                    let nested = Rect::new(
                        rect.x.saturating_add(2),
                        rect.y,
                        rect.width.saturating_sub(2),
                        rect.height,
                    );
                    let endpoint_active = &endpoint.endpoint_id == state.active_endpoint_id;
                    let selected = state.selected_workspace_id.is_some_and(|target| {
                        target.matches(&endpoint.endpoint_id, &workspace.workspace_id)
                    });
                    super::sidebar::render_workspace_rows(
                        buffer,
                        nested,
                        status,
                        config.status_indicators,
                        entry,
                        tokens,
                        endpoint_active && workspace.focused,
                        selected,
                        state.selected_workspace_id.is_some(),
                        false,
                        palette,
                    );
                    if endpoint.status != ClientEndpointStatus::Online {
                        buffer.set_style(
                            rect,
                            Style::default()
                                .fg(palette.overlay0)
                                .add_modifier(Modifier::DIM),
                        );
                    }
                    let group_toggle = super::sidebar::render_parent_group_toggle(
                        buffer,
                        rect,
                        snapshot,
                        entry.index,
                        collapsed_groups,
                        palette,
                    );
                    hits.workspaces.push(WorkspaceHit {
                        rect,
                        endpoint_id: endpoint.endpoint_id.clone(),
                        workspace_id: workspace.workspace_id.clone(),
                        indented: entry.indented,
                        group_toggle,
                    });
                    y = y
                        .saturating_add(height)
                        .saturating_add(gaps.get(row_index).copied().unwrap_or(0));
                }
            }
        }
        if show_scrollbar {
            let track = Rect::new(body.right().saturating_sub(1), body.y, 1, body.height);
            hits.workspace_scrollbar = track;
            super::scroll::render_list_scrollbar(buffer, track, metrics, palette);
        }

        let footer_y = workspace_area.bottom().saturating_sub(1);
        if config.mouse_capture {
            let label = format!(
                " new · {}",
                crate::ui::sidebar::machine_display_label(active_endpoint_label(state))
            );
            hits.new_workspace = Rect::new(
                workspace_area.x,
                footer_y,
                display_width(&label).min(workspace_area.width),
                u16::from(workspace_area.height > 0),
            );
            put_text(
                buffer,
                workspace_area.x,
                footer_y,
                workspace_area.width,
                &label,
                Style::default().fg(palette.overlay0),
            );
            // Reserve room for the collapse control at the right of the footer.
            let footer_area = Rect {
                width: workspace_area
                    .width
                    .saturating_sub(if config.agent_first_sidebar { 2 } else { 0 }),
                ..workspace_area
            };
            let attention = active_snapshot.is_some_and(super::global_menu::global_menu_attention);
            let width = if attention { 8 } else { 6 }.min(footer_area.width);
            hits.global_launcher = Rect::new(
                footer_area.right().saturating_sub(width),
                footer_y,
                width,
                1,
            );
            put_right_text(
                buffer,
                footer_area,
                footer_y,
                if attention { "● menu" } else { "menu" },
                Style::default().fg(if attention {
                    palette.accent
                } else {
                    palette.overlay0
                }),
            );
        }
    }
    super::endpoint_agents::render_expanded(
        buffer,
        detail_area,
        active_snapshot.and_then(|snapshot| snapshot.agent_view_label.as_deref()),
        state.endpoints,
        state.active_endpoint_id,
        config,
        state.triage,
        state.hovered_agent,
        state.hovered_agent_note,
        state.agent_scroll,
        hits,
    );
    hits.sidebar_toggle = Rect::new(
        area.right().saturating_sub(2),
        area.bottom().saturating_sub(1),
        u16::from(area.width > 1),
        u16::from(area.height > 0),
    );
    put_text(
        buffer,
        hits.sidebar_toggle.x,
        hits.sidebar_toggle.y,
        hits.sidebar_toggle.width,
        "«",
        Style::default().fg(palette.overlay0),
    );
}

fn active_endpoint_label<'a>(state: &'a ShellRenderState<'_>) -> &'a str {
    state
        .endpoints
        .iter()
        .find(|endpoint| &endpoint.endpoint_id == state.active_endpoint_id)
        .map_or("Local", |endpoint| endpoint.label.as_str())
}

fn render_endpoint_row(
    buffer: &mut Buffer,
    rect: Rect,
    marker: &str,
    endpoint: &ClientShellEndpoint,
    highlighted: bool,
    auth: &super::machine_diagnostics::MachineDiagnostics,
    palette: &Palette,
    agents_first: bool,
) -> Rect {
    if highlighted {
        buffer.set_style(rect, Style::default().bg(palette.active_row_bg));
    }
    let (glyph, state, color) = endpoint_status_presentation(endpoint.status, palette);
    let state = if endpoint.status == ClientEndpointStatus::Online {
        ""
    } else {
        state
    };
    let signal = if auth.required_for(endpoint) {
        "! auth".to_owned()
    } else if endpoint.status == ClientEndpointStatus::Attention {
        "! error".to_owned()
    } else if endpoint.endpoint_id.is_local() {
        String::new()
    } else if state.is_empty() {
        glyph.to_owned()
    } else {
        format!("{glyph} {state}")
    };
    let signal_width = display_width(&signal).min(rect.width);
    put_text(
        buffer,
        rect.x,
        rect.y,
        rect.width.saturating_sub(signal_width.saturating_add(1)),
        &format!(
            " {marker} {}",
            if agents_first {
                crate::ui::sidebar::machine_display_label(if endpoint.endpoint_id.is_local() {
                    "mac"
                } else {
                    &endpoint.label
                })
            } else {
                endpoint.label.clone()
            }
        ),
        Style::default()
            .fg(
                if matches!(endpoint.status, ClientEndpointStatus::Disabled) {
                    palette.overlay0
                } else {
                    palette.text
                },
            )
            .add_modifier(Modifier::BOLD),
    );
    put_right_text(
        buffer,
        rect,
        rect.y,
        &signal,
        auth.badge_style(endpoint, palette, Style::default().fg(color)),
    );
    Rect::new(
        rect.right().saturating_sub(signal_width),
        rect.y,
        signal_width,
        1,
    )
}

/// Compact Omarchy-style machines box (agent-first sidebar):
///
/// ─ machines ───────────────────────────────────
/// ▎  Mac                       8 · 1 working  ●
///    Worker                            idle   ●
///
///   + new  ⌘N                           menu  «
fn render_machine_summaries(
    buffer: &mut Buffer,
    area: Rect,
    config: &ClientShellConfig,
    state: &mut ShellRenderState<'_>,
    hits: &mut ShellHitMap,
) {
    let palette = &config.palette;
    let top_offset: u16 = if area.height >= 6 { 2 } else { 1 };
    let body = Rect::new(
        area.x,
        area.y.saturating_add(top_offset),
        area.width,
        area.height.saturating_sub(top_offset + 1),
    );
    hits.workspace_body = body;
    for (index, endpoint) in state.endpoints.iter().enumerate() {
        let y = body.y.saturating_add(index as u16);
        if y >= body.bottom() {
            break;
        }
        let rect = Rect::new(body.x, y, body.width, 1);
        let active = &endpoint.endpoint_id == state.active_endpoint_id;
        let hovered = state
            .hovered_machine
            .is_some_and(|id| id == &endpoint.endpoint_id);
        let row_bg = if active && state.endpoints.len() > 1 {
            Some(palette.active_row_bg)
        } else if hovered {
            Some(ratatui::style::Color::Rgb(14, 14, 16))
        } else {
            None
        };
        if let Some(bg) = row_bg {
            buffer.set_style(rect, Style::default().bg(bg));
        }
        let with_bg = |style: Style| match row_bg {
            Some(bg) => style.bg(bg),
            None => style,
        };

        // Active focus rail matches the session rows above.
        if active && state.endpoints.len() > 1 {
            put_text(
                buffer,
                rect.x,
                y,
                1,
                "▎",
                with_bg(Style::default().fg(palette.accent)),
            );
        }

        let status = if endpoint.endpoint_id.is_local() {
            ClientEndpointStatus::Online
        } else {
            endpoint.status
        };
        let (glyph, status_text, color) = endpoint_status_presentation(status, palette);
        let auth_needed = state.machine_diagnostics.required_for(endpoint);
        let offline = status != ClientEndpointStatus::Online;

        let name = machine_name(endpoint);
        let os_glyph = if name.eq_ignore_ascii_case("mac")
            || (endpoint.endpoint_id.is_local() && cfg!(target_os = "macos"))
        {
            "\u{f179}"
        } else {
            "\u{e712}"
        };
        let icon_fg = if offline {
            palette.overlay0
        } else if active {
            palette.text
        } else {
            palette.subtext0
        };
        put_text(
            buffer,
            rect.x.saturating_add(2),
            y,
            2,
            os_glyph,
            with_bg(Style::default().fg(icon_fg)),
        );
        let name_style = if offline {
            Style::default().fg(palette.overlay0)
        } else if active {
            Style::default()
                .fg(palette.text)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(palette.subtext0)
        };
        let name_x = rect.x.saturating_add(4);
        let name_w = display_width(&name).min(rect.right().saturating_sub(name_x));
        put_text(buffer, name_x, y, name_w, &name, with_bg(name_style));

        // Right-aligned status dot (2 cols from edge), optional live compute load pill
        // right before it, and quiet session summary to the left of that.
        let is_sleeping_devbox = offline && !auth_needed && is_wakeable_devbox(endpoint);
        let (glyph, dot_color) = if auth_needed {
            (glyph, palette.red)
        } else if is_sleeping_devbox {
            ("○", palette.surface1)
        } else {
            (glyph, color)
        };
        let dot_x = rect.right().saturating_sub(2);
        if dot_x > name_x + name_w {
            put_text(
                buffer,
                dot_x,
                y,
                1,
                glyph,
                with_bg(Style::default().fg(dot_color)),
            );
        }

        let load_badge = if !offline && !auth_needed {
            host_compute_load(endpoint).map(|sample| compute_load_badge(sample, palette))
        } else {
            None
        };
        let mut right_edge = dot_x;
        if let Some((load_text, load_style)) = load_badge {
            let load_w = display_width(&load_text);
            if right_edge > name_x + name_w + load_w + 2 {
                let load_x = right_edge.saturating_sub(load_w + 1);
                put_text(buffer, load_x, y, load_w, &load_text, with_bg(load_style));
                right_edge = load_x;
            }
        }

        let (detail, detail_style, red_prefix) = if auth_needed {
            (
                "needs sign-in".to_owned(),
                Style::default().fg(palette.red),
                0,
            )
        } else if is_sleeping_devbox {
            (
                "sleeping".to_owned(),
                Style::default().fg(palette.surface1),
                0,
            )
        } else if offline {
            (status_text.to_owned(), Style::default().fg(color), 0)
        } else {
            let (detail, red_prefix) = session_summary(endpoint, active);
            let style = if detail == "idle" {
                Style::default().fg(palette.surface1)
            } else {
                Style::default().fg(palette.overlay0)
            };
            (detail, style, red_prefix)
        };

        let avail = right_edge.saturating_sub(name_x + name_w + 3);
        let detail_w = display_width(&detail).min(avail);
        if detail_w > 0 {
            let detail_x = right_edge.saturating_sub(detail_w + 2);
            put_text(
                buffer,
                detail_x,
                y,
                detail_w,
                &detail,
                with_bg(detail_style),
            );
            if red_prefix > 0 {
                let red: String = detail.chars().take(red_prefix).collect();
                put_text(
                    buffer,
                    detail_x,
                    y,
                    detail_w.min(red_prefix as u16),
                    &red,
                    with_bg(Style::default().fg(palette.red)),
                );
            }
        }

        hits.machines.push(MachineHit {
            rect,
            status_badge: Rect::default(),
            collapse_toggle: Rect::default(),
            endpoint_id: endpoint.endpoint_id.clone(),
        });
    }

    let footer_y = area.bottom().saturating_sub(1);
    if config.mouse_capture && area.height > 0 {
        let label = "  + new";
        let hint = if cfg!(target_os = "macos") {
            "  \u{2318}N"
        } else {
            "  \u{2325}N"
        };
        let btn_w = (display_width(label).saturating_add(display_width(hint))).min(area.width);
        hits.new_workspace = Rect::new(area.x, footer_y, btn_w, 1);
        put_text(
            buffer,
            area.x,
            footer_y,
            area.width,
            label,
            Style::default().fg(palette.overlay0),
        );
        let hint_x = area.x.saturating_add(display_width(label));
        if hint_x < area.right() {
            put_text(
                buffer,
                hint_x,
                footer_y,
                area.right().saturating_sub(hint_x),
                hint,
                Style::default().fg(palette.surface_dim),
            );
        }
        let footer_area = Rect {
            width: area.width.saturating_sub(3),
            ..area
        };
        let menu_width = 5u16.min(footer_area.width);
        hits.global_launcher = Rect::new(
            footer_area.right().saturating_sub(menu_width),
            footer_y,
            menu_width,
            1,
        );
        put_right_text(
            buffer,
            footer_area,
            footer_y,
            "menu",
            Style::default().fg(palette.overlay0),
        );
    }
}

pub(super) fn machine_name(endpoint: &ClientShellEndpoint) -> String {
    let label = if endpoint.endpoint_id.is_local() {
        if cfg!(target_os = "macos") {
            "mac".to_owned()
        } else {
            std::fs::read_to_string("/etc/hostname")
                .map(|h| h.trim().to_owned())
                .ok()
                .filter(|h| !h.is_empty())
                .unwrap_or_else(|| "this machine".to_owned())
        }
    } else {
        endpoint.label.clone()
    };
    let mut chars = label.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => label,
    }
}

/// "1 needs you · 1 working · 2 sessions", counting the same rows the agents list
/// shows, and the length of the leading "needs you" part (0 when none). It leads, so
/// a narrow sidebar cuts the plain count, not the part that needs you.
fn session_summary(endpoint: &ClientShellEndpoint, active: bool) -> (String, usize) {
    use crate::api::schema::AgentStatus;
    let Some(snapshot) = endpoint.snapshot.as_deref() else {
        return ("…".to_owned(), 0);
    };
    // A split tab is one session (agent-first; see `tab_sessions`), as busy as its busiest pane.
    let sessions = snapshot
        .agents
        .iter()
        .filter(|a| !super::tab_sessions::is_companion(snapshot, a, true))
        .filter(|a| {
            !super::session_launcher::is_hidden_shell(
                snapshot,
                a,
                active && super::tab_sessions::any_focused(snapshot, &a.pane_id, true),
            )
        })
        .map(|a| {
            super::tab_sessions::members(snapshot, &a.pane_id, true)
                .into_iter()
                .map(|member| member.agent_status)
                .max_by_key(|status| super::status_priority(*status))
                .unwrap_or(a.agent_status)
        })
        .collect::<Vec<_>>();
    let working = sessions
        .iter()
        .filter(|status| **status == AgentStatus::Working)
        .count();
    let blocked = sessions
        .iter()
        .filter(|status| **status == AgentStatus::Blocked)
        .count();
    let needs_you = (blocked > 0).then(|| format!("{blocked} needs you"));
    let red_prefix = needs_you.as_ref().map_or(0, |text| text.chars().count());
    let mut parts = needs_you.into_iter().collect::<Vec<_>>();
    if working > 0 {
        parts.push(format!("{working} working"));
    }
    parts.push(match sessions.len() {
        0 => "idle".to_owned(),
        1 => "1 session".to_owned(),
        n => format!("{n} sessions"),
    });
    (parts.join(" · "), red_prefix)
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ComputeLoadSample {
    cpu_pct: u8,
    mem_free_pct: u8,
    mem_pressure: u8,
}

#[cfg(not(test))]
#[derive(serde::Deserialize)]
struct ComputeSelfFile {
    #[serde(default)]
    ts_ms: u64,
    #[serde(default)]
    cpu: f64,
    #[serde(default)]
    mem_free: f64,
    #[serde(default)]
    mem_pressure: u8,
}

#[cfg(not(test))]
#[derive(serde::Deserialize)]
struct ComputePeerFile {
    #[serde(default)]
    recv_ms: u64,
    status: ComputeSelfFile,
}

fn compute_load_badge(sample: ComputeLoadSample, palette: &Palette) -> (String, Style) {
    let text = format!("{:>2}%", sample.cpu_pct.min(99));
    let fg = if sample.cpu_pct >= 90 || sample.mem_pressure >= 2 || sample.mem_free_pct < 12 {
        palette.red
    } else if sample.cpu_pct >= 75 || sample.mem_pressure == 1 || sample.mem_free_pct < 20 {
        palette.yellow
    } else if sample.cpu_pct == 0 {
        palette.surface1
    } else {
        palette.overlay0
    };
    (text, Style::default().fg(fg))
}

fn parse_wakeable_labels(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
        let mut out = Vec::new();
        if let Some(arr) = val.as_array() {
            for item in arr {
                if let Some(s) = item.as_str() {
                    out.push(s.trim().to_ascii_lowercase());
                } else if let Some(s) = item.get("label").and_then(|v| v.as_str()) {
                    out.push(s.trim().to_ascii_lowercase());
                }
            }
        } else if let Some(obj) = val.as_object() {
            if let Some(s) = obj.get("label").and_then(|v| v.as_str()) {
                out.push(s.trim().to_ascii_lowercase());
            }
            if let Some(arr) = obj.get("hosts").and_then(|v| v.as_array()) {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        out.push(s.trim().to_ascii_lowercase());
                    } else if let Some(s) = item.get("label").and_then(|v| v.as_str()) {
                        out.push(s.trim().to_ascii_lowercase());
                    }
                }
            }
        }
        out.retain(|s| !s.is_empty());
        return out;
    }
    trimmed
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

#[cfg(test)]
fn is_wakeable_devbox(_endpoint: &ClientShellEndpoint) -> bool {
    false
}

#[cfg(not(test))]
fn is_wakeable_devbox(endpoint: &ClientShellEndpoint) -> bool {
    use std::sync::OnceLock;
    static LABELS: OnceLock<Vec<String>> = OnceLock::new();
    if endpoint.endpoint_id.is_local() {
        return false;
    }
    let configured = LABELS.get_or_init(|| {
        let mut out = Vec::new();
        if let Ok(env_val) = std::env::var("NUCLEONIC_SLEEPING_HOSTS") {
            out.extend(parse_wakeable_labels(&env_val));
        }
        if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
            for rel in [
                ".config/nucleonic/wakeable.json",
                ".config/herdr/devbox.json",
            ] {
                if let Ok(raw) = std::fs::read_to_string(home.join(rel)) {
                    out.extend(parse_wakeable_labels(&raw));
                }
            }
        }
        out
    });
    configured
        .iter()
        .any(|lbl| endpoint.label.eq_ignore_ascii_case(lbl))
}

fn is_safe_metrics_key(key: &str) -> bool {
    !key.is_empty()
        && !key.contains("..")
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

#[cfg(test)]
fn host_compute_load(_endpoint: &ClientShellEndpoint) -> Option<ComputeLoadSample> {
    None
}

#[cfg(not(test))]
fn host_compute_load(endpoint: &ClientShellEndpoint) -> Option<ComputeLoadSample> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    const REFRESH: Duration = Duration::from_secs(2);
    const STALE_MS: u64 = 60_000;

    static CACHE: OnceLock<Mutex<HashMap<String, (Instant, Option<ComputeLoadSample>)>>> =
        OnceLock::new();

    let key = if endpoint.endpoint_id.is_local() {
        "__self__".to_owned()
    } else {
        endpoint.label.to_ascii_lowercase()
    };

    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some((at, sample)) = guard.get(&key) {
            if at.elapsed() < REFRESH {
                return *sample;
            }
        }
    }

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let state_dir = std::env::var_os("NUCLEONIC_HOST_METRICS_DIR")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|h| h.join(".local/state/compute"))
        });

    let sample = state_dir.and_then(|dir| {
        if endpoint.endpoint_id.is_local() {
            let bytes = std::fs::read(dir.join("self.json")).ok()?;
            let s: ComputeSelfFile = serde_json::from_slice(&bytes).ok()?;
            if now_ms.saturating_sub(s.ts_ms) > STALE_MS {
                return None;
            }
            Some(ComputeLoadSample {
                cpu_pct: (s.cpu * 100.0).round().clamp(0.0, 100.0) as u8,
                mem_free_pct: s.mem_free.round().clamp(0.0, 100.0) as u8,
                mem_pressure: s.mem_pressure,
            })
        } else {
            if !is_safe_metrics_key(&key) {
                return None;
            }
            let bytes = std::fs::read(dir.join(format!("peer-{key}.json"))).ok()?;
            let pf: ComputePeerFile = serde_json::from_slice(&bytes).ok()?;
            if now_ms.saturating_sub(pf.recv_ms) > STALE_MS {
                return None;
            }
            Some(ComputeLoadSample {
                cpu_pct: (pf.status.cpu * 100.0).round().clamp(0.0, 100.0) as u8,
                mem_free_pct: pf.status.mem_free.round().clamp(0.0, 100.0) as u8,
                mem_pressure: pf.status.mem_pressure,
            })
        }
    });

    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, (Instant::now(), sample));
    }
    sample
}

#[cfg(test)]
mod compute_load_tests {
    use super::*;

    #[test]
    fn compute_load_badge_scales_colour_with_pressure() {
        let palette = Palette::terminal();
        let (idle_text, idle_style) = compute_load_badge(
            ComputeLoadSample {
                cpu_pct: 0,
                mem_free_pct: 65,
                mem_pressure: 0,
            },
            &palette,
        );
        assert_eq!(idle_text, " 0%");
        assert_eq!(idle_style.fg, Some(palette.surface1));

        let (warm_text, warm_style) = compute_load_badge(
            ComputeLoadSample {
                cpu_pct: 78,
                mem_free_pct: 40,
                mem_pressure: 0,
            },
            &palette,
        );
        assert_eq!(warm_text, "78%");
        assert_eq!(warm_style.fg, Some(palette.yellow));

        let (hot_text, hot_style) = compute_load_badge(
            ComputeLoadSample {
                cpu_pct: 45,
                mem_free_pct: 10,
                mem_pressure: 2,
            },
            &palette,
        );
        assert_eq!(hot_text, "45%");
        assert_eq!(hot_style.fg, Some(palette.red));
    }

    #[test]
    fn machines_box_grows_for_three_machines() {
        let area = Rect::new(0, 0, 48, 30);
        let (two, _) = crate::ui::expanded_sidebar_sections_for_machines(area, 0.3, true, 2);
        let (three, _) = crate::ui::expanded_sidebar_sections_for_machines(area, 0.3, true, 3);
        assert_eq!(two.height, 6);
        assert_eq!(three.height, 7);
    }

    #[test]
    fn parse_wakeable_labels_handles_json_and_csv() {
        assert_eq!(
            parse_wakeable_labels("cloud-dev, gpu-box"),
            vec!["cloud-dev", "gpu-box"]
        );
        assert_eq!(
            parse_wakeable_labels(r#"{"label":"Cloud-Dev"}"#),
            vec!["cloud-dev"]
        );
        assert_eq!(
            parse_wakeable_labels(r#"{"hosts":["box-a", {"label":"Box-B"}]}"#),
            vec!["box-a", "box-b"]
        );
        assert_eq!(parse_wakeable_labels(r#"["worker-1"]"#), vec!["worker-1"]);
    }

    #[test]
    fn metrics_key_rejects_path_traversal() {
        assert!(is_safe_metrics_key("cloud-dev"));
        assert!(is_safe_metrics_key("worker_1.local"));
        assert!(!is_safe_metrics_key(""));
        assert!(!is_safe_metrics_key("../secret"));
        assert!(!is_safe_metrics_key("a/b"));
        assert!(!is_safe_metrics_key(r"a\b"));
    }
}
