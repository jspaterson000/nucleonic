//! Client-local account display. Collection is off the UI thread and independent
//! of panes/endpoints. It neither changes the runtime protocol nor starts turns.
use super::render::put_text;
use super::*;
use serde::Deserialize;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Default, Deserialize)]
pub(super) struct Snapshot {
    #[serde(default)]
    codex: Provider,
    #[serde(default)]
    claude: Provider,
    #[serde(default)]
    claude2: Option<Provider>,
    #[serde(default)]
    antigravity: Option<Provider>,
}

#[derive(Default, Deserialize)]
struct Provider {
    #[serde(default)]
    checked_at: u64,
    #[serde(default)]
    windows: Vec<Window>,
    #[serde(default)]
    status: String,
    #[serde(default)]
    banked_resets: Option<BankedResets>,
    /// Per-model weekly limits. Only the first is drawn.
    #[serde(default)]
    scoped: Vec<Window>,
}

#[derive(Deserialize)]
struct BankedResets {
    available_count: u64,
    next_expiry: Option<u64>,
}

#[derive(Deserialize)]
struct Window {
    minutes: u64,
    used_percent: f64,
    resets_at: Option<u64>,
}

#[derive(Default)]
pub(super) struct Usage {
    receiver: Option<mpsc::Receiver<Snapshot>>,
    _stop: Option<mpsc::Sender<()>>,
    pub(super) snapshot: Snapshot,
    pub(super) enabled: bool,
    now: u64,
    next_clock: Option<Instant>,
}

impl Usage {
    pub(super) fn from_env() -> Self {
        // Tests must never launch collectors inherited from a user terminal.
        if cfg!(test) {
            return Self::default();
        }
        let Some(command) = std::env::var_os("HERDR_USAGE_COMMAND") else {
            return Self::default();
        };
        let (sender, receiver) = mpsc::channel();
        let (stop, stopped) = mpsc::channel();
        std::thread::spawn(move || {
            loop {
                // The installed collector has bounded network/process timeouts and
                // shares a one-minute cache across attached clients.
                if let Ok(output) = std::process::Command::new(&command).output() {
                    if output.status.success() {
                        if let Ok(snapshot) = serde_json::from_slice(&output.stdout) {
                            if sender.send(snapshot).is_err() {
                                break;
                            }
                        }
                    }
                }
                // 15 s: a cached run costs ~0.1 s, keeping the panel responsive.
                if stopped.recv_timeout(Duration::from_secs(15))
                    != Err(mpsc::RecvTimeoutError::Timeout)
                {
                    break;
                }
            }
        });
        Self {
            receiver: Some(receiver),
            _stop: Some(stop),
            enabled: true,
            ..Self::default()
        }
    }

    pub(super) fn tick(&mut self, now: Instant) -> bool {
        if !self.enabled {
            return false;
        }
        let mut changed = false;
        if let Some(receiver) = &self.receiver {
            while let Ok(snapshot) = receiver.try_recv() {
                self.snapshot = snapshot;
                changed = true;
            }
        }
        if self.next_clock.is_none_or(|deadline| now >= deadline) {
            self.now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            self.next_clock = Some(now + Duration::from_secs(30));
            changed = true;
        }
        changed
    }
}

impl Usage {
    /// A fixed reading for the local style preview (tests/calm_preview.rs).
    #[cfg(test)]
    pub(super) fn preview(json: &str) -> Self {
        Self {
            enabled: true,
            now: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            snapshot: serde_json::from_str(json).unwrap_or_default(),
            ..Self::default()
        }
    }
}

impl ClientShellState {
    pub(crate) fn tick_usage(&mut self, now: Instant) -> bool {
        self.usage.tick(now)
    }
}

/// Compact reset countdown: "3h20m", "1d3h", "45m".
fn short_countdown(seconds: u64) -> String {
    let minutes = seconds.div_ceil(60);
    match (minutes / 1440, minutes % 1440 / 60, minutes % 60) {
        (0, 0, m) => format!("{m}m"),
        (0, h, 0) => format!("{h}h"),
        (0, h, m) => format!("{h}h{m}m"),
        (d, 0, _) => format!("{d}d"),
        (d, h, _) => format!("{d}d{h}h"),
    }
}

fn shade((r, g, b): (u8, u8, u8), level: f32) -> ratatui::style::Color {
    let f = |c: u8| (f32::from(c) * level).round() as u8;
    ratatui::style::Color::Rgb(f(r), f(g), f(b))
}

const CLAUDE_RGB: (u8, u8, u8) = (218, 119, 86);
const CLAUDE1_TAG_RGB: (u8, u8, u8) = (110, 150, 148);
const CLAUDE2_TAG_RGB: (u8, u8, u8) = (212, 169, 95);
// Codex uses a white logo, so keep its bar neutral grey.
const CODEX_RGB: (u8, u8, u8) = (196, 196, 194);
const ANTIGRAVITY_RGB: (u8, u8, u8) = (92, 158, 255);
/// A per-model weekly limit shares its account's line: a tick on the bar and a
/// percentage, both in this lavender, so it never reads as the account's own bar.
const SCOPED_RGB: (u8, u8, u8) = (178, 160, 240);

struct AccountRow<'a> {
    icon: &'static str,
    icon_rgb: (u8, u8, u8),
    tag: Option<(&'static str, (u8, u8, u8))>,
    provider: &'a Provider,
}

fn weekly_window(provider: &Provider) -> Option<&Window> {
    provider.windows.iter().find(|w| w.minutes >= 1440)
}

fn session_window(provider: &Provider) -> Option<&Window> {
    provider.windows.iter().find(|w| w.minutes < 1440)
}

/// Sleek one-line usage bar: solid `━` (with `╸` half-step) on a thin `─` track.
fn draw_bar(
    buffer: &mut Buffer,
    x: u16,
    y: u16,
    width: u16,
    used: f64,
    brand: (u8, u8, u8),
    quiet: bool,
    palette: &Palette,
) {
    if width == 0 {
        return;
    }
    let used = used.clamp(0.0, 100.0);
    let bar_color = if quiet {
        palette.surface1
    } else if used >= 90.0 {
        palette.red
    } else if used >= 70.0 {
        palette.yellow
    } else {
        shade(brand, 0.95)
    };
    let halves = ((used / 100.0) * f64::from(width) * 2.0).round() as u16;
    let halves = if !quiet && used > 0.0 {
        halves.max(1)
    } else {
        halves
    };
    let full = (halves / 2).min(width);
    let half = halves % 2 == 1 && full < width;
    let track_style = Style::default().fg(palette.surface1);

    for i in 0..width {
        let cx = x + i;
        if i < full {
            put_text(buffer, cx, y, 1, "━", Style::default().fg(bar_color));
        } else if i == full && half {
            put_text(buffer, cx, y, 1, "╸", Style::default().fg(bar_color));
        } else {
            put_text(buffer, cx, y, 1, "─", track_style);
        }
    }
}

/// Minimalistic one-line-per-account usage panel:
/// bar (7d) + 5h % (where applicable) + 7d % + time until weekly reset.
pub(super) fn render(buffer: &mut Buffer, area: Rect, usage: &Usage, palette: &Palette) -> Rect {
    if !usage.enabled || area.width < 28 {
        return area;
    }
    let has_claude2 = usage.snapshot.claude2.is_some();
    let mut rows = Vec::with_capacity(4);
    rows.push(AccountRow {
        icon: "\u{f5003}",
        icon_rgb: CLAUDE_RGB,
        tag: has_claude2.then_some(("1", CLAUDE1_TAG_RGB)),
        provider: &usage.snapshot.claude,
    });
    if let Some(claude2) = usage.snapshot.claude2.as_ref() {
        rows.push(AccountRow {
            icon: "\u{f5003}",
            icon_rgb: CLAUDE_RGB,
            tag: Some(("2", CLAUDE2_TAG_RGB)),
            provider: claude2,
        });
    }
    rows.push(AccountRow {
        icon: "\u{f5002}",
        icon_rgb: CODEX_RGB,
        tag: None,
        provider: &usage.snapshot.codex,
    });
    if let Some(agy) = usage.snapshot.antigravity.as_ref() {
        rows.push(AccountRow {
            icon: "\u{f5005}",
            icon_rgb: ANTIGRAVITY_RGB,
            tag: None,
            provider: agy,
        });
    }

    // 1 top rule (carrying "usage", banked resets, and 5h / 7d / reset headers) + 1 row per
    // account. A per-model weekly limit sits on its account's line, not a row of its own.
    let height = 1 + rows.len() as u16;
    if area.height < height + 8 {
        return area;
    }

    let panel = Rect::new(area.x, area.bottom() - height, area.width, height);
    let dim = Style::default().fg(palette.overlay0);
    let faint = Style::default().fg(palette.surface_dim);

    // Column geometry:
    //  [icon][tag] [bar............] [ m%] [ 5h] [ 7d] [reset]
    // `m%` is the per-model weekly limit; it has no header, only its colour.
    let show_5h_col = rows.iter().any(|r| session_window(r.provider).is_some());
    let show_scoped_col = rows.iter().any(|r| !r.provider.scoped.is_empty());
    let reset_w: u16 = 5;
    let w7_w: u16 = 4;
    let w5_w: u16 = if show_5h_col { 4 } else { 0 };
    let end = panel.right().saturating_sub(1);
    let reset_x = end.saturating_sub(reset_w);
    let w7_x = reset_x.saturating_sub(1 + w7_w);
    let w5_x = if show_5h_col {
        w7_x.saturating_sub(1 + w5_w)
    } else {
        w7_x
    };
    let scoped_w: u16 = if show_scoped_col { 4 } else { 0 };
    let scoped_x = if show_scoped_col {
        w5_x.saturating_sub(1 + scoped_w)
    } else {
        w5_x
    };
    let icon_x = panel.x + 1;
    let bar_x = icon_x + 3;
    let bar_end = scoped_x.saturating_sub(1);
    let bar_w = bar_end.saturating_sub(bar_x);

    // Top rule with subtle lowercase title, optional banked count, and aligned column headers.
    put_text(
        buffer,
        panel.x,
        panel.y,
        panel.width,
        &"─".repeat(panel.width as usize),
        faint,
    );
    put_text(buffer, panel.x + 1, panel.y, 7, " usage ", dim);
    if let Some(banked) = usage
        .snapshot
        .codex
        .banked_resets
        .as_ref()
        .filter(|r| r.available_count > 0)
    {
        let n = banked.available_count;
        let soon = banked
            .next_expiry
            .is_some_and(|e| e > usage.now && e - usage.now < 2 * 86_400);
        let text = format!("· \u{f099b}{n} ");
        let len = text.chars().count() as u16;
        if panel.x + 8 + len < w5_x {
            put_text(
                buffer,
                panel.x + 8,
                panel.y,
                len,
                &text,
                if soon {
                    Style::default().fg(palette.yellow)
                } else {
                    dim
                },
            );
        }
    }
    if show_5h_col {
        put_text(buffer, w5_x + w5_w - 2, panel.y, 2, "5h", dim);
    }
    put_text(buffer, w7_x + w7_w - 2, panel.y, 2, "7d", dim);
    put_text(buffer, reset_x, panel.y, reset_w, "reset", dim);

    let mut y = panel.y + 1;
    for row in &rows {
        let provider = row.provider;
        let age = usage.now.saturating_sub(provider.checked_at);
        // Only age greys a row so transient refresh failures do not flicker the panel.
        let stale = provider.checked_at > 0 && age > 900;

        let icon_color = if row.icon == "\u{f5002}" {
            ratatui::style::Color::White
        } else {
            shade(row.icon_rgb, 1.0)
        };
        put_text(
            buffer,
            icon_x,
            y,
            1,
            row.icon,
            Style::default().fg(icon_color),
        );
        if let Some((tag, rgb)) = row.tag {
            put_text(
                buffer,
                icon_x + 1,
                y,
                1,
                tag,
                Style::default().fg(shade(rgb, 1.0)),
            );
        }

        let w7 = weekly_window(provider);
        let w5 = session_window(provider);
        let Some(primary) = w7.or(w5) else {
            let status = if provider.status.is_empty() {
                "waiting…"
            } else {
                provider.status.as_str()
            };
            put_text(buffer, bar_x, y, end.saturating_sub(bar_x), status, dim);
            y += 1;
            continue;
        };

        let primary_expired = primary.resets_at.is_some_and(|r| r <= usage.now);
        let quiet = primary_expired || stale;
        let primary_used = primary.used_percent.clamp(0.0, 100.0);

        draw_bar(
            buffer,
            bar_x,
            y,
            bar_w,
            primary_used,
            row.icon_rgb,
            quiet,
            palette,
        );
        if let Some(scoped) = provider.scoped.first() {
            draw_scoped(
                buffer,
                ScopedAt {
                    y,
                    bar_x,
                    bar_w,
                    text_x: scoped_x,
                    text_w: scoped_w,
                },
                scoped,
                usage.now,
                stale,
                palette,
            );
        }

        // 5-hour percentage (where applicable)
        if show_5h_col {
            if let Some(s) = w5 {
                let s_expired = s.resets_at.is_some_and(|r| r <= usage.now);
                let s_quiet = s_expired || stale;
                let s_used = s.used_percent.clamp(0.0, 100.0);
                let text = if s_expired {
                    "—".to_string()
                } else {
                    format!("{s_used:.0}%")
                };
                let style = if s_quiet {
                    dim
                } else if s_used >= 90.0 {
                    Style::default().fg(palette.red)
                } else if s_used >= 70.0 {
                    Style::default().fg(palette.yellow)
                } else {
                    Style::default().fg(palette.subtext0)
                };
                put_text(
                    buffer,
                    w5_x + w5_w.saturating_sub(text.chars().count() as u16),
                    y,
                    w5_w,
                    &text,
                    style,
                );
            }
        }

        // 7-day percentage (where applicable)
        if let Some(w) = w7 {
            let w_expired = w.resets_at.is_some_and(|r| r <= usage.now);
            let w_quiet = w_expired || stale;
            let w_used = w.used_percent.clamp(0.0, 100.0);
            let text = if w_expired {
                "—".to_string()
            } else {
                format!("{w_used:.0}%")
            };
            let style = if w_quiet {
                dim
            } else {
                Style::default().fg(palette.text)
            };
            put_text(
                buffer,
                w7_x + w7_w.saturating_sub(text.chars().count() as u16),
                y,
                w7_w,
                &text,
                style,
            );
        }

        // Weekly reset countdown (or primary reset if no weekly window)
        let reset = match primary.resets_at {
            _ if stale => "stale".into(),
            Some(_) if primary_expired => "soon".into(),
            Some(r) => short_countdown(r - usage.now),
            None => "—".into(),
        };
        let reset: String = reset.chars().take(reset_w as usize).collect();
        put_text(
            buffer,
            reset_x + reset_w.saturating_sub(reset.chars().count() as u16),
            y,
            reset_w,
            &reset,
            dim,
        );
        y += 1;
    }

    Rect::new(area.x, area.y, area.width, area.height - height)
}

struct ScopedAt {
    y: u16,
    bar_x: u16,
    bar_w: u16,
    text_x: u16,
    text_w: u16,
}

/// A per-model limit on its account's line: a lavender tick on the bar where its
/// usage sits, and its percentage in the same lavender. No label: the colour says it.
fn draw_scoped(
    buffer: &mut Buffer,
    at: ScopedAt,
    window: &Window,
    now: u64,
    stale: bool,
    palette: &Palette,
) {
    let expired = window.resets_at.is_some_and(|r| r <= now);
    let quiet = expired || stale;
    let used = window.used_percent.clamp(0.0, 100.0);
    // The tick keeps its lavender so it never blends into a yellow or red bar;
    // only the number warns.
    let tick = if quiet {
        palette.overlay0
    } else {
        shade(SCOPED_RGB, 1.0)
    };
    let colour = if quiet {
        palette.overlay0
    } else if used >= 90.0 {
        palette.red
    } else if used >= 70.0 {
        palette.yellow
    } else {
        tick
    };
    if at.bar_w > 0 && !expired {
        let offset = ((used / 100.0) * f64::from(at.bar_w)).round() as u16;
        let x = at.bar_x + offset.min(at.bar_w - 1);
        put_text(buffer, x, at.y, 1, "┃", Style::default().fg(tick));
    }
    let text = if expired {
        "—".to_string()
    } else {
        format!("{used:.0}%")
    };
    put_text(
        buffer,
        at.text_x + at.text_w.saturating_sub(text.chars().count() as u16),
        at.y,
        at.text_w,
        &text,
        Style::default().fg(colour),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage_lines(data: &str, now: u64, width: u16) -> (Vec<String>, Rect) {
        let usage = Usage {
            enabled: true,
            now,
            snapshot: serde_json::from_str(data).unwrap(),
            ..Default::default()
        };
        let palette = ClientShellConfig::from_config(&Config::default()).palette;
        let area = Rect::new(0, 0, width, 30);
        let mut buffer = Buffer::empty(area);
        let rest = render(&mut buffer, area, &usage, &palette);
        let lines = (rest.bottom()..area.height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect();
        (lines, rest)
    }

    #[test]
    fn compact_four_account_panel_shows_5h_7d_and_weekly_reset() {
        let now: u64 = 1_000_000;
        let data = serde_json::json!({
            "claude": {"checked_at": now, "windows": [{"minutes": 10080, "used_percent": 91.0, "resets_at": now + 61200}]},
            "claude2": {"checked_at": now, "windows": [{"minutes": 10080, "used_percent": 28.0, "resets_at": now + 4 * 86400}]},
            "codex": {"checked_at": now, "windows": [{"minutes": 10080, "used_percent": 25.0, "resets_at": now + 5 * 86400}],
                      "banked_resets": {"available_count": 3, "next_expiry": now + 30 * 86400}},
            "antigravity": {"checked_at": now, "windows": [
                {"minutes": 300, "used_percent": 43.0, "resets_at": now + 5400},
                {"minutes": 10080, "used_percent": 32.0, "resets_at": now + 6 * 86400}
            ]}
        }).to_string();
        for width in [28, 40, 48] {
            let (lines, rest) = usage_lines(&data, now, width);
            assert_eq!(rest.height, 30 - 5, "rule + 4 account lines");
            assert!(
                lines[0].contains("usage")
                    && lines[0].contains("5h")
                    && lines[0].contains("7d")
                    && lines[0].contains("reset"),
                "{}",
                lines[0]
            );
            assert!(
                lines[1].contains("1") && lines[1].contains("91%") && lines[1].contains("17h"),
                "{}",
                lines[1]
            );
            assert!(
                lines[2].contains("2") && lines[2].contains("28%") && lines[2].contains("4d"),
                "{}",
                lines[2]
            );
            assert!(
                lines[3].contains("25%") && lines[3].contains("5d"),
                "{}",
                lines[3]
            );
            assert!(
                lines[4].contains("43%") && lines[4].contains("32%") && lines[4].contains("6d"),
                "{}",
                lines[4]
            );
        }
    }

    #[test]
    fn scoped_limit_shares_its_claude_account_line_without_a_label() {
        let now: u64 = 1_000_000;
        let reset = now + 3 * 86400;
        let data = serde_json::json!({
            "claude": {"checked_at": now, "windows": [{"minutes": 10080, "used_percent": 50.0, "resets_at": reset}],
                       "scoped": [{"minutes": 10080, "used_percent": 64.0, "resets_at": reset, "label": "Scoped"}]},
            "claude2": {"checked_at": now, "windows": [{"minutes": 10080, "used_percent": 51.0, "resets_at": reset}],
                        "scoped": [{"minutes": 10080, "used_percent": 12.0, "resets_at": reset + 2 * 86400, "label": "Scoped"}]},
            "codex": {"checked_at": now, "windows": [{"minutes": 10080, "used_percent": 14.0, "resets_at": reset}]}
        })
        .to_string();
        for width in [28, 40, 48] {
            let (lines, rest) = usage_lines(&data, now, width);
            assert_eq!(rest.height, 30 - 4, "rule + 3 accounts, no extra rows");
            assert!(
                lines.iter().all(|l| !l.to_lowercase().contains("scoped")),
                "{}",
                lines.join("\n")
            );
            assert!(
                lines[1].contains("64%") && lines[1].contains("50%") && lines[1].contains("┃"),
                "{}",
                lines[1]
            );
            assert!(
                lines[2].contains("12%") && lines[2].contains("51%"),
                "{}",
                lines[2]
            );
            assert!(
                lines[3].contains("14%") && !lines[3].contains("┃"),
                "{}",
                lines[3]
            );
        }
    }

    #[test]
    fn a_failed_refresh_with_a_recent_reading_keeps_its_colour() {
        let now: u64 = 1_000_000;
        let reading = |status: &str| {
            serde_json::json!({
                "claude": {"checked_at": now - 60, "status": status,
                           "windows": [{"minutes": 10080, "used_percent": 50.0, "resets_at": now + 86400}]}
            })
            .to_string()
        };
        let colour = |data: String| {
            let usage = Usage {
                enabled: true,
                now,
                snapshot: serde_json::from_str(&data).unwrap(),
                ..Default::default()
            };
            let palette = ClientShellConfig::from_config(&Config::default()).palette;
            let area = Rect::new(0, 0, 40, 30);
            let mut buffer = Buffer::empty(area);
            render(&mut buffer, area, &usage, &palette);
            buffer[(4, 28)].fg // the Claude bar row (rule at 27, Codex at 29)
        };
        assert_eq!(colour(reading("")), colour(reading("unavailable")));
    }

    #[test]
    fn hides_5h_column_when_no_provider_reports_5h() {
        let now: u64 = 10_000;
        let data = serde_json::json!({
            "codex": {"checked_at": 0, "status": "sign in to Codex", "windows": []},
            "claude": {"checked_at": now, "windows": [
                {"minutes": 10080, "used_percent": 50.0, "resets_at": now + 100000}
            ]}
        })
        .to_string();
        let (lines, rest) = usage_lines(&data, now, 40);
        assert_eq!(rest.height, 30 - 3, "{}", lines.join("\n"));
        assert!(
            !lines[0].contains("5h") && lines[0].contains("7d"),
            "{}",
            lines[0]
        );
        assert!(lines[1].contains("50%"), "{}", lines[1]);
        assert!(lines[2].contains("sign in to Codex"), "{}", lines[2]);

        // Stale readings show "stale"
        let (lines, _) = usage_lines(&data, now + 3600, 40);
        assert!(lines[1].contains("stale"), "{}", lines[1]);
    }
}
