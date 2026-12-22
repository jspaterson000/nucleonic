use super::render::put_text;
use super::triage::TriageState;
use super::*;

/// Sleek Omarchy collapsed icon dock rail for agent-first mode (6 content cols):
/// `[▎ rail][air][brand logo + space][status dot]` with breathing gap when space permits.
#[allow(clippy::too_many_arguments)]
pub(super) fn render_collapsed_icon_rail(
    buffer: &mut Buffer,
    area: Rect,
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    triage: &TriageState,
    hovered_agent: Option<&(ClientEndpointId, String)>,
    hits: &mut ShellHitMap,
) {
    use crate::api::schema::AgentStatus;
    if area.height == 0 || area.width < 4 {
        return;
    }
    let palette = &config.palette;
    let rows = agent_rows(endpoints, active_endpoint_id, config, triage);
    let top_y = area.y.saturating_add(u16::from(area.height > 2));
    let avail = area.bottom().saturating_sub(top_y) as usize;
    let step: u16 = if rows.len().saturating_mul(2) <= avail { 2 } else { 1 };
    let mut y = top_y;
    for row in rows {
        if y >= area.bottom() {
            break;
        }
        let rect = Rect::new(area.x, y, area.width, 1);
        let hovered = hovered_agent
            .is_some_and(|(ep, pane)| ep == &row.endpoint_id && pane == &row.agent.pane_id);
        let row_bg = if row.agent.focused {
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

        // Left focus / blocked rail
        if row.agent.status == AgentStatus::Blocked {
            put_text(
                buffer,
                rect.x,
                y,
                1,
                "▎",
                with_bg(Style::default().fg(palette.red).add_modifier(Modifier::BOLD)),
            );
        } else if row.agent.focused {
            put_text(
                buffer,
                rect.x,
                y,
                1,
                "▎",
                with_bg(Style::default().fg(palette.accent)),
            );
        }

        // Brand-coloured provider logo (followed by a space so Ghostty renders PUA full-width)
        let (logo_glyph, logo_color) = row
            .agent
            .agent_icons
            .first()
            .map(|ic| (ic.glyph.as_str(), ic.color))
            .unwrap_or(("◇", palette.subtext0));
        let logo_style = if row.stale {
            Style::default()
                .fg(palette.overlay0)
                .add_modifier(Modifier::DIM)
        } else {
            Style::default().fg(logo_color)
        };
        put_text(buffer, rect.x + 2, y, 1, logo_glyph, with_bg(logo_style));

        // Crisp status dot at column +4 (leaves col +3 blank for full-width PUA logo)
        if rect.width >= 5 {
            let (st_glyph, st_color) = if row.stale {
                ("·", palette.overlay0)
            } else if row.agent.seen {
                ("✓", palette.subtext0)
            } else if row.agent.background {
                ("◌", palette.overlay0)
            } else if row.agent.status == AgentStatus::Idle {
                ("·", palette.surface1)
            } else {
                (
                    status_icon(row.agent.status, config.status_indicators),
                    status_color(row.agent.status, palette),
                )
            };
            put_text(
                buffer,
                rect.x + 4,
                y,
                1,
                st_glyph,
                with_bg(Style::default().fg(st_color)),
            );
        }

        hits.endpoint_agents
            .push((rect, row.endpoint_id, row.agent.pane_id));
        y = y.saturating_add(step);
    }
}

pub(super) fn render_collapsed(
    buffer: &mut Buffer,
    area: Rect,
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    triage: &TriageState,
    hits: &mut ShellHitMap,
) {
    let rows = agent_rows(endpoints, active_endpoint_id, config, triage);
    for (index, row) in rows.into_iter().take(area.height as usize).enumerate() {
        let rect = Rect::new(area.x, area.y + index as u16, area.width, 1);
        if row.agent.focused {
            buffer.set_style(rect, Style::default().bg(config.palette.active_row_bg));
        }
        let initial = row.machine_label.chars().next().unwrap_or('?');
        put_text(
            buffer,
            rect.x,
            rect.y,
            rect.width,
            &format!(
                "{initial}{}",
                status_icon(row.agent.status, config.status_indicators)
            ),
            Style::default()
                .fg(if row.stale {
                    config.palette.overlay0
                } else {
                    status_color(row.agent.status, &config.palette)
                })
                .add_modifier(if row.stale {
                    Modifier::DIM
                } else {
                    Modifier::empty()
                }),
        );
        hits.endpoint_agents
            .push((rect, row.endpoint_id, row.agent.pane_id));
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_expanded(
    buffer: &mut Buffer,
    area: Rect,
    agent_view_label: Option<&str>,
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    triage: &TriageState,
    hovered_agent: Option<&(ClientEndpointId, String)>,
    hovered_agent_note: Option<&(ClientEndpointId, String)>,
    agent_scroll: &mut usize,
    hits: &mut ShellHitMap,
) {
    let rows = agent_rows(endpoints, active_endpoint_id, config, triage);
    let summary = super::agent_sidebar::attention_summary(rows.iter().map(|r| &r.agent));
    if !super::agent_sidebar::render_agent_panel_header(
        buffer,
        area,
        agent_view_label,
        summary,
        config,
        hits,
    ) {
        return;
    }
    super::agent_sidebar::render_triaged_agent_list(
        buffer,
        area,
        &rows,
        agent_view_label.map(|_| " no matching agents"),
        config,
        triage,
        agent_scroll,
        hits,
        |row| &row.agent,
        |buffer, rect, row, compact, slot, hits| {
            let hovered = hovered_agent
                .is_some_and(|(ep, pane)| ep == &row.endpoint_id && pane == &row.agent.pane_id);
            let note_hovered = hovered_agent_note
                .is_some_and(|(ep, pane)| ep == &row.endpoint_id && pane == &row.agent.pane_id);
            if compact {
                // Use compact later row rendering via agent_sidebar
                render_compact_endpoint_row(buffer, rect, row, slot, hovered, note_hovered, config);
                if row.agent.note.is_some() {
                    hits.agent_note_rows.push((
                        rect,
                        row.endpoint_id.clone(),
                        row.agent.pane_id.clone(),
                    ));
                }
            } else if let Some(note_rect) = super::agent_sidebar::render_agent_row(
                buffer,
                rect,
                &row.agent,
                slot,
                hovered,
                note_hovered,
                config,
            ) {
                hits.agent_note_rows.push((
                    note_rect,
                    row.endpoint_id.clone(),
                    row.agent.pane_id.clone(),
                ));
            }
            if row.stale {
                buffer.set_style(
                    rect,
                    Style::default()
                        .fg(config.palette.overlay0)
                        .add_modifier(Modifier::DIM),
                );
            }
            hits.endpoint_agents
                .push((rect, row.endpoint_id.clone(), row.agent.pane_id.clone()));
        },
    );
}

fn render_compact_endpoint_row(
    buffer: &mut Buffer,
    rect: Rect,
    row: &EndpointAgentRow,
    slot: Option<usize>,
    hovered: bool,
    note_hovered: bool,
    config: &ClientShellConfig,
) {
    let palette = &config.palette;
    let bg = if row.agent.focused {
        palette.active_row_bg
    } else if hovered {
        ratatui::style::Color::Rgb(14, 14, 16)
    } else {
        palette.sidebar_bg
    };
    buffer.set_style(rect, Style::default().bg(bg));
    if row.agent.focused {
        put_text(
            buffer,
            rect.x,
            rect.y,
            1,
            "▎",
            Style::default().fg(palette.accent).bg(bg),
        );
    }
    let (marker, dot_color) = match (row.agent.manual_status, slot) {
        (Some(super::triage::ManualStatus::Review), _) => ("·".to_owned(), palette.text),
        (_, Some(n)) if config.agent_first_sidebar => {
            (n.to_string(), ratatui::style::Color::Rgb(74, 74, 78))
        }
        _ => ("·".to_owned(), palette.surface1),
    };
    put_text(
        buffer,
        rect.x + 3,
        rect.y,
        1,
        &marker,
        Style::default().fg(dot_color).bg(bg),
    );
    let icon_w = super::agent_sidebar::session_icons_width(&row.agent.agent_icons).max(1) as u16;
    let note_w = u16::from(row.agent.note.is_some()) * 2;
    let title_w = rect.width.saturating_sub(6 + icon_w + note_w);
    let title_fg = if row.agent.focused {
        palette.text
    } else {
        palette.subtext0
    };
    put_text(
        buffer,
        rect.x + 5,
        rect.y,
        title_w,
        &row.agent.compact_title,
        Style::default().fg(title_fg).bg(bg),
    );
    if row.agent.note.is_some() {
        super::agent_sidebar::put_compact_note_marker(
            buffer,
            rect,
            &row.agent.agent_icons,
            bg,
            note_hovered,
            palette,
        );
    }
    super::agent_sidebar::put_session_icons(
        buffer,
        rect,
        &row.agent.agent_icons,
        bg,
        palette.overlay0,
    );
}

impl ClientShellState {
    pub(super) fn reveal_endpoint_agent(
        &mut self,
        endpoint_id: &ClientEndpointId,
        pane_id: &str,
        body_height: u16,
    ) {
        if body_height == 0 {
            return;
        }
        let rows = agent_rows(
            &self.endpoints,
            &self.active_endpoint_id,
            &self.config,
            &self.triage,
        );
        // A pane beside the lead is listed on the lead's row.
        let pane_id = self
            .endpoints
            .iter()
            .find(|endpoint| &endpoint.endpoint_id == endpoint_id)
            .and_then(|endpoint| endpoint.snapshot.as_deref())
            .map_or_else(
                || pane_id.to_owned(),
                |snapshot| {
                    super::tab_sessions::lead_pane_id(
                        snapshot,
                        pane_id,
                        self.config.agent_first_sidebar,
                    )
                },
            );
        let Some((heights, gaps, target)) = super::agent_sidebar::triaged_reveal_metrics(
            &rows,
            &self.config,
            &self.triage,
            |row| &row.agent,
            |row| &row.endpoint_id == endpoint_id && row.agent.pane_id == pane_id,
        ) else {
            return;
        };
        self.agent_scroll = super::scroll::list_scroll_start_to_reveal(
            &heights,
            &gaps,
            body_height,
            self.agent_scroll,
            target,
        );
    }
}

struct EndpointAgentRow {
    endpoint_id: ClientEndpointId,
    machine_label: String,
    stale: bool,
    agent: super::agent_sidebar::AgentRow,
}

fn agent_rows(
    endpoints: &[ClientShellEndpoint],
    active_endpoint_id: &ClientEndpointId,
    config: &ClientShellConfig,
    triage: &TriageState,
) -> Vec<EndpointAgentRow> {
    let mut rendered_rows = endpoints
        .iter()
        .filter_map(|endpoint| {
            endpoint.snapshot.as_deref().map(|snapshot| {
                // Agent-first names the machine plainly (e.g. Mac / Remote), like its machines box.
                let machine = if config.agent_first_sidebar {
                    super::endpoint_sidebar::machine_name(endpoint)
                } else {
                    endpoint.label.clone()
                };
                snapshot
                    .agents
                    .iter()
                    .filter(|agent| {
                        !super::tab_sessions::is_companion(
                            snapshot,
                            agent,
                            config.agent_first_sidebar,
                        )
                    })
                    .filter_map(|agent| {
                        super::agent_sidebar::session_row(
                            snapshot,
                            &agent.pane_id,
                            config,
                            Some(&machine),
                            &endpoint.endpoint_id,
                            triage,
                        )
                    })
                    .map(|agent| ((endpoint.endpoint_id.clone(), agent.pane_id.clone()), agent))
                    .collect::<Vec<_>>()
            })
        })
        .flatten()
        .collect::<HashMap<_, _>>();

    super::aggregate_navigation::aggregate_agent_rows_triaged(
        endpoints,
        active_endpoint_id,
        config.agent_panel_sort,
        triage,
        config.agent_first_sidebar,
    )
    .into_iter()
    .filter_map(|row| {
        let key = (row.endpoint.endpoint_id.clone(), row.agent.pane_id.clone());
        let mut agent = rendered_rows.remove(&key)?;
        agent.focused &= row.endpoint.endpoint_id == active_endpoint_id;
        Some(EndpointAgentRow {
            endpoint_id: row.endpoint.endpoint_id.clone(),
            machine_label: row.endpoint.label.to_owned(),
            stale: row.endpoint.stale(),
            agent,
        })
    })
    .collect()
}
