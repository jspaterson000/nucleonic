//! Client-local session triage: lightweight Now / Next / Later lanes, sticky
//! "done / ready" tracking (so clicking a finished agent doesn't immediately
//! erase its tick and send it to the bottom), and optional manual status tags
//! (`review` / `waiting`), persisted to `~/.local/state/herdr/triage.json` and
//! mirrored via pane metadata tokens.
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::api::schema::AgentStatus;
use crate::protocol::{ClientShellAgent, ClientShellSnapshot};

use super::ClientEndpointId;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum AgentLane {
    #[default]
    // Legacy "done" lane aliases to Now.
    #[serde(alias = "done")]
    Now,
    Next,
    Later,
}

impl AgentLane {
    pub(super) fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "now" => Some(Self::Now),
            "next" => Some(Self::Next),
            "later" => Some(Self::Later),
            _ => None,
        }
    }

    pub(super) fn as_token(self) -> Option<&'static str> {
        match self {
            Self::Now => None,
            Self::Next => Some("next"),
            Self::Later => Some("later"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ManualStatus {
    Review,
    Waiting,
}

impl ManualStatus {
    pub(super) fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "review" => Some(Self::Review),
            "waiting" => Some(Self::Waiting),
            _ => None,
        }
    }

    pub(super) fn as_token(self) -> &'static str {
        match self {
            Self::Review => "review",
            Self::Waiting => "waiting",
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Review => "review",
            Self::Waiting => "waiting",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct TriageEntry {
    #[serde(default)]
    pub(super) lane: AgentLane,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) status: Option<ManualStatus>,
    /// Sticky done/ready latch: set when an agent finishes a turn so clicking
    /// to inspect it keeps its green tick and position until you reply or
    /// explicitly mark it handled / move it away.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) ready: bool,
    /// Name the user gave this session. Replaces the auto title in the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) name: Option<String>,
    /// Optional note the user left on this session (shown under the session
    /// header in the sidebar; hover to view the full note).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) note: Option<String>,
    /// You have looked at this finished session and moved on. It stays in
    /// its lane, below the sessions that still want you, marked "seen".
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) seen: bool,
    /// Day (since 1970) the session was last live. Only used to prune
    /// flag-only entries of sessions that have gone (see `prune_stale`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) live_day: Option<u32>,
}

/// Flag-only entries of sessions not live for this many days are dropped.
const STALE_DAYS: u32 = 7;

/// Suppress auto-generated focus subtitles on background working sessions you
/// stepped out of within this window (you still remember what they are doing).
pub(super) const AUTO_FOCUS_AWAY_WINDOW: Duration = Duration::from_secs(180);

impl TriageEntry {
    /// Only automatic flags (done / seen): nothing the user chose.
    fn is_flag_only(&self) -> bool {
        self.lane == AgentLane::Now
            && self.status.is_none()
            && self.name.is_none()
            && self.note.is_none()
    }

    fn is_default(&self) -> bool {
        self.lane == AgentLane::Now
            && self.status.is_none()
            && !self.ready
            && self.name.is_none()
            && self.note.is_none()
            && !self.seen
    }
}

/// A pane's display status, and whether it reads as "seen" or "background".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct RowState {
    pub(super) status: AgentStatus,
    pub(super) seen: bool,
    pub(super) background: bool,
}

impl RowState {
    pub(super) fn group(self) -> u8 {
        TriageState::status_group(self.status, self.seen, self.background)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct TriageState {
    #[serde(default)]
    pub(super) items: HashMap<String, TriageEntry>,
    #[serde(default)]
    pub(super) later_collapsed: bool,
    /// Finished panes in the tab you are looking at now: (endpoint, tab, key,
    /// fallback). A split tab can hold more than one. When you move to another
    /// tab, they are marked seen.
    #[serde(skip)]
    viewing_done: Vec<(String, String, String, String)>,
    #[serde(skip)]
    last_status: HashMap<String, AgentStatus>,
    #[serde(skip)]
    dismissed_done_seq: HashMap<String, u64>,
    /// Client-local timestamp of the last time you were viewing each session.
    /// Used to keep recently visited working sessions calm (2 lines) until you
    /// have been away for `AUTO_FOCUS_AWAY_WINDOW` or the session finishes/blocks.
    #[serde(skip)]
    last_visited: HashMap<String, Instant>,
}

impl TriageState {
    pub(super) fn load() -> Self {
        if cfg!(test) {
            return Self::default();
        }
        let Some(path) = state_path() else {
            return Self::default();
        };
        let Ok(content) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        let mut state: Self = serde_json::from_str(&content).unwrap_or_default();
        if state.prune_stale(today()) {
            state.save();
        }
        state
    }

    /// Drop flag-only entries (a done or seen flag) of sessions that have not
    /// been live for `STALE_DAYS`. Names, lanes, tags and manual order are
    /// kept, so a machine that is offline for a while loses nothing you chose.
    /// An entry without a recorded day starts its count now.
    pub(super) fn prune_stale(&mut self, today: u32) -> bool {
        let mut changed = false;
        self.items.retain(|_, entry| {
            if !entry.is_flag_only() {
                return true;
            }
            match entry.live_day {
                None => {
                    entry.live_day = Some(today);
                    changed = true;
                    true
                }
                Some(day) if today.saturating_sub(day) > STALE_DAYS => {
                    changed = true;
                    false
                }
                Some(_) => true,
            }
        });
        changed
    }

    pub(super) fn save(&self) {
        if cfg!(test) {
            return;
        }
        let Some(path) = state_path() else {
            return;
        };
        let Some(parent) = path.parent() else {
            return;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let Ok(bytes) = serde_json::to_vec_pretty(self) else {
            return;
        };
        let tmp = path.with_extension(format!("json.tmp-{}", std::process::id()));
        if std::fs::write(&tmp, bytes).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    pub(super) fn key_for(endpoint_id: &ClientEndpointId, agent: &ClientShellAgent) -> String {
        if let Some(session_key) = token_value(&agent.tokens, "session_key") {
            if !session_key.is_empty() {
                return format!("session:{session_key}");
            }
        }
        let host = match endpoint_id {
            ClientEndpointId::Local => "local",
            ClientEndpointId::Ssh(id) => id.as_str(),
        };
        format!("pane:{host}:{}", agent.pane_id)
    }

    pub(super) fn fallback_key(endpoint_id: &ClientEndpointId, pane_id: &str) -> String {
        let host = match endpoint_id {
            ClientEndpointId::Local => "local",
            ClientEndpointId::Ssh(id) => id.as_str(),
        };
        format!("pane:{host}:{pane_id}")
    }

    /// Observe agent transitions from incoming snapshots:
    /// - When an agent reaches `Done` (or finishes `Working -> Idle` while focused),
    ///   latch `ready = true` so clicking to read it keeps its tick & position.
    /// - When an agent starts `Working` again, automatically clear `ready = false`.
    pub(super) fn observe_snapshot(
        &mut self,
        endpoint_id: &ClientEndpointId,
        snapshot: &ClientShellSnapshot,
        active: bool,
    ) {
        self.observe_agents(endpoint_id, &snapshot.agents);
        self.observe_viewing(endpoint_id, &snapshot.agents, active);
    }

    /// Mark a finished session seen once you have looked at it and moved on.
    /// Replying to it first (it starts working) leaves it unmarked.
    pub(super) fn observe_viewing(
        &mut self,
        endpoint_id: &ClientEndpointId,
        agents: &[ClientShellAgent],
        active: bool,
    ) {
        let endpoint = endpoint_label(endpoint_id);
        let focused = agents
            .iter()
            .find(|agent| active && agent.focused && agent.agent.is_some());
        let focused_tab = focused.map(|agent| agent.tab_id.clone());
        let mut dirty = false;
        let viewing = std::mem::take(&mut self.viewing_done);
        for (viewed_endpoint, tab, key, fallback) in viewing {
            if viewed_endpoint != endpoint || focused_tab.as_deref() == Some(tab.as_str()) {
                self.viewing_done
                    .push((viewed_endpoint, tab, key, fallback));
                continue;
            }
            if let Some(agent) = agents
                .iter()
                .find(|agent| Self::key_for(endpoint_id, agent) == key)
            {
                if matches!(agent.agent_status, AgentStatus::Idle | AgentStatus::Done) {
                    self.dismissed_done_seq
                        .insert(key.clone(), agent.state_change_seq);
                    let mut entry = self.resolve(endpoint_id, agent);
                    entry.ready = false;
                    entry.seen = true;
                    self.items.remove(&fallback);
                    self.items.insert(key, entry);
                    dirty = true;
                }
            }
        }
        if dirty {
            self.save();
        }
        if let Some(tab) = &focused_tab {
            let now = Instant::now();
            // Every pane visible on screen in the focused tab counts as visited now.
            for agent in agents
                .iter()
                .filter(|agent| &agent.tab_id == tab && agent.agent.is_some())
            {
                let key = Self::key_for(endpoint_id, agent);
                let fb = Self::fallback_key(endpoint_id, &agent.pane_id);
                self.last_visited.insert(key.clone(), now);
                self.last_visited.insert(fb.clone(), now);
                let entry = self.resolve(endpoint_id, agent);
                if self.effective_status(endpoint_id, agent, &entry) != AgentStatus::Done {
                    continue;
                }
                if !self
                    .viewing_done
                    .iter()
                    .any(|(e, _, k, _)| *e == endpoint && *k == key)
                {
                    self.viewing_done
                        .push((endpoint.clone(), tab.clone(), key, fb));
                }
            }
        }
        if let Some(focused) = focused {
            // You typed into a parked session (it is working while you look
            // at it): bring it back to Now. In a split tab the lane lives on
            // the first pane, so unpark every pane of the tab.
            if focused.agent_status == AgentStatus::Working {
                for agent in agents
                    .iter()
                    .filter(|agent| agent.tab_id == focused.tab_id && agent.agent.is_some())
                {
                    let entry = self.resolve(endpoint_id, agent);
                    if matches!(entry.lane, AgentLane::Next | AgentLane::Later) {
                        let key = Self::key_for(endpoint_id, agent);
                        let fallback = Self::fallback_key(endpoint_id, &agent.pane_id);
                        self.set_lane(key, fallback, AgentLane::Now);
                    }
                }
            }
        }
    }

    pub(super) fn observe_agents(
        &mut self,
        endpoint_id: &ClientEndpointId,
        agents: &[ClientShellAgent],
    ) {
        let mut dirty = false;
        let day = today();
        for agent in agents {
            if agent.agent.is_none() {
                continue;
            }
            let key = Self::key_for(endpoint_id, agent);
            let fb = Self::fallback_key(endpoint_id, &agent.pane_id);
            let prev = self.last_status.insert(key.clone(), agent.agent_status);
            // Live today: at most one write per session per day.
            for candidate in [&key, &fb] {
                if let Some(entry) = self.items.get_mut(candidate) {
                    if entry.live_day != Some(day) {
                        entry.live_day = Some(day);
                        dirty = true;
                    }
                }
            }

            if matches!(
                agent.agent_status,
                AgentStatus::Working | AgentStatus::Blocked
            ) {
                // Active again: no longer just "seen".
                for candidate in [&key, &fb] {
                    let clear = self
                        .items
                        .get_mut(candidate)
                        .is_some_and(|entry| std::mem::replace(&mut entry.seen, false));
                    if clear {
                        if self
                            .items
                            .get(candidate)
                            .is_some_and(TriageEntry::is_default)
                        {
                            self.items.remove(candidate);
                        }
                        dirty = true;
                    }
                }
            }
            match agent.agent_status {
                AgentStatus::Working | AgentStatus::Blocked => {
                    self.dismissed_done_seq.remove(&key);
                    if let Some(entry) = self.items.get_mut(&key) {
                        if entry.ready {
                            entry.ready = false;
                            if entry.is_default() {
                                self.items.remove(&key);
                            }
                            dirty = true;
                        }
                    }
                    if let Some(entry) = self.items.get_mut(&fb) {
                        if entry.ready {
                            entry.ready = false;
                            if entry.is_default() {
                                self.items.remove(&fb);
                            }
                            dirty = true;
                        }
                    }
                }
                AgentStatus::Done => {
                    let dismissed = self
                        .dismissed_done_seq
                        .get(&key)
                        .is_some_and(|&seq| seq == agent.state_change_seq);
                    if !dismissed {
                        let mut entry = self.resolve(endpoint_id, agent);
                        if !entry.ready {
                            entry.ready = true;
                            self.items.remove(&fb);
                            self.items.insert(key, entry);
                            dirty = true;
                        }
                    }
                }
                AgentStatus::Idle if prev == Some(AgentStatus::Working) && agent.focused => {
                    // Finished while focused: server marks it Idle immediately,
                    // so latch `ready` here too. Unfocused panes go through the
                    // server's guarded `AgentStatus::Done` transition instead,
                    // preventing transient Working->Idle blips from flashing Done.
                    let mut entry = self.resolve(endpoint_id, agent);
                    if !entry.ready {
                        entry.ready = true;
                        self.items.remove(&fb);
                        self.items.insert(key, entry);
                        dirty = true;
                    }
                }
                _ => {}
            }
        }
        if dirty {
            self.save();
        }
    }

    /// Resolve stored lane + manual status + ready latch for an agent, combining
    /// local state with any server-synced `triage_lane` / `triage_status` tokens.
    pub(super) fn resolve(
        &self,
        endpoint_id: &ClientEndpointId,
        agent: &ClientShellAgent,
    ) -> TriageEntry {
        let primary = Self::key_for(endpoint_id, agent);
        let fallback = Self::fallback_key(endpoint_id, &agent.pane_id);
        if let Some(entry) = self
            .items
            .get(&primary)
            .or_else(|| self.items.get(&fallback))
        {
            return entry.clone();
        }
        let lane = token_value(&agent.tokens, "triage_lane")
            .and_then(AgentLane::parse)
            .unwrap_or(AgentLane::Now);
        let status = token_value(&agent.tokens, "triage_status").and_then(ManualStatus::parse);
        let name = token_value(&agent.tokens, "triage_name")
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned);
        let note = token_value(&agent.tokens, "triage_note")
            .map(str::trim)
            .filter(|note| !note.is_empty())
            .map(str::to_owned);
        TriageEntry {
            lane,
            status,
            ready: false,
            name,
            note,
            seen: false,
            live_day: None,
        }
    }

    /// Give a session its own name; `None` or blank goes back to the auto title.
    pub(super) fn set_name(
        &mut self,
        key: String,
        fallback: String,
        base: TriageEntry,
        name: Option<String>,
    ) -> TriageEntry {
        let mut entry = self
            .items
            .remove(&fallback)
            .or_else(|| self.items.get(&key).cloned())
            .unwrap_or(base);
        entry.name = name
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty());
        if entry.is_default() {
            self.items.remove(&key);
        } else {
            self.items.insert(key, entry.clone());
        }
        self.save();
        entry
    }

    /// Attach a personal note to a session; `None` or blank clears it.
    pub(super) fn set_note(
        &mut self,
        key: String,
        fallback: String,
        base: TriageEntry,
        note: Option<String>,
    ) -> TriageEntry {
        let mut entry = self
            .items
            .remove(&fallback)
            .or_else(|| self.items.get(&key).cloned())
            .unwrap_or(base);
        entry.note = note.and_then(|note| {
            let cleaned = note
                .chars()
                .map(|ch| {
                    if matches!(ch, '\r' | '\n' | '\t') {
                        ' '
                    } else {
                        ch
                    }
                })
                .filter(|ch| !ch.is_control())
                .collect::<String>();
            let trimmed = cleaned.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        });
        if entry.is_default() {
            self.items.remove(&key);
        } else {
            self.items.insert(key, entry.clone());
        }
        self.save();
        entry
    }

    /// Whether you were viewing this session within `AUTO_FOCUS_AWAY_WINDOW`.
    /// Keeps working sessions you just stepped out of clean (2 lines) until
    /// you have been away for a few minutes or the session finishes/blocks.
    pub(super) fn visited_recently(
        &self,
        endpoint_id: &ClientEndpointId,
        agent: &ClientShellAgent,
    ) -> bool {
        self.visited_recently_at(endpoint_id, agent, Instant::now())
    }

    pub(super) fn visited_recently_at(
        &self,
        endpoint_id: &ClientEndpointId,
        agent: &ClientShellAgent,
        now: Instant,
    ) -> bool {
        let key = Self::key_for(endpoint_id, agent);
        let fb = Self::fallback_key(endpoint_id, &agent.pane_id);
        let last = self
            .last_visited
            .get(&key)
            .or_else(|| self.last_visited.get(&fb))
            .copied();
        last.is_some_and(|at| now.saturating_duration_since(at) < AUTO_FOCUS_AWAY_WINDOW)
    }

    #[cfg(test)]
    pub(super) fn record_visit_at(&mut self, key: String, at: Instant) {
        self.last_visited.insert(key, at);
    }

    /// Effective display status: keeps `Done` sticky across focus/clicks while
    /// `entry.ready` is latched, and honours explicit dismissal for the current
    /// server `state_change_seq`.
    pub(super) fn effective_status(
        &self,
        endpoint_id: &ClientEndpointId,
        agent: &ClientShellAgent,
        entry: &TriageEntry,
    ) -> AgentStatus {
        let key = Self::key_for(endpoint_id, agent);
        match agent.agent_status {
            AgentStatus::Done => {
                let dismissed = self
                    .dismissed_done_seq
                    .get(&key)
                    .is_some_and(|&seq| seq == agent.state_change_seq);
                if dismissed {
                    AgentStatus::Idle
                } else {
                    AgentStatus::Done
                }
            }
            AgentStatus::Idle if entry.ready => AgentStatus::Done,
            other => other,
        }
    }

    /// What a session row shows for one pane. The row and the sort both use it.
    pub(super) fn row_state(
        &self,
        endpoint_id: &ClientEndpointId,
        agent: &ClientShellAgent,
    ) -> RowState {
        let entry = self.resolve(endpoint_id, agent);
        let status = self.effective_status(endpoint_id, agent, &entry);
        RowState {
            status,
            seen: entry.seen && status == AgentStatus::Idle,
            background: status == AgentStatus::Working
                && token_value(&agent.tokens, "activity") == Some("background"),
        }
    }

    /// The most urgent state among a session's panes; the first pane wins a tie.
    pub(super) fn session_state(
        &self,
        endpoint_id: &ClientEndpointId,
        members: &[&ClientShellAgent],
    ) -> Option<RowState> {
        members
            .iter()
            .map(|agent| self.row_state(endpoint_id, agent))
            .min_by_key(|state| state.group())
    }

    /// Effective display lane: any agent that needs attention (`Blocked`)
    /// surfaces into `Now` automatically so nothing stalls while parked.
    pub(super) fn display_lane(entry: &TriageEntry, status: AgentStatus) -> AgentLane {
        if status == AgentStatus::Blocked {
            AgentLane::Now
        } else {
            entry.lane
        }
    }

    /// Display order inside a lane (lower sorts first):
    /// needs you, done, working, seen, background, then idle.
    pub(super) fn status_group(status: AgentStatus, seen: bool, background: bool) -> u8 {
        match status {
            AgentStatus::Blocked => 0,
            AgentStatus::Done => 1,
            AgentStatus::Working if background => 4,
            AgentStatus::Working => 2,
            AgentStatus::Idle if seen => 3,
            AgentStatus::Idle | AgentStatus::Unknown => 5,
        }
    }

    /// Priority rank inside a lane (higher sorts first).
    pub(super) fn lane_priority(status: AgentStatus, manual: Option<ManualStatus>) -> u8 {
        match (status, manual) {
            (AgentStatus::Blocked, _) => 5,
            (AgentStatus::Done, _) => 4,
            (_, Some(ManualStatus::Review)) => 3,
            (AgentStatus::Working, _) => 2,
            (_, Some(ManualStatus::Waiting)) => 1,
            (AgentStatus::Idle | AgentStatus::Unknown, None) => 0,
        }
    }

    pub(super) fn set_lane(
        &mut self,
        key: String,
        fallback: String,
        lane: AgentLane,
    ) -> TriageEntry {
        let mut entry = self
            .items
            .remove(&fallback)
            .or_else(|| self.items.get(&key).cloned())
            .unwrap_or_default();
        entry.lane = lane;
        if lane == AgentLane::Later {
            entry.ready = false;
        }
        if entry.is_default() {
            self.items.remove(&key);
        } else {
            self.items.insert(key, entry.clone());
        }
        self.save();
        entry
    }

    pub(super) fn set_status(
        &mut self,
        key: String,
        fallback: String,
        status: Option<ManualStatus>,
    ) -> TriageEntry {
        let mut entry = self
            .items
            .remove(&fallback)
            .or_else(|| self.items.get(&key).cloned())
            .unwrap_or_default();
        entry.status = status;
        if status.is_some() {
            entry.ready = false;
        }
        if entry.is_default() {
            self.items.remove(&key);
        } else {
            self.items.insert(key, entry.clone());
        }
        self.save();
        entry
    }

    /// Explicitly mark a finished ("done / ready") session as handled so it
    /// calmly drops to Idle.
    pub(super) fn mark_handled(
        &mut self,
        key: String,
        fallback: String,
        state_change_seq: u64,
    ) -> TriageEntry {
        self.dismissed_done_seq
            .insert(key.clone(), state_change_seq);
        let mut entry = self
            .items
            .remove(&fallback)
            .or_else(|| self.items.get(&key).cloned())
            .unwrap_or_default();
        entry.ready = false;
        entry.seen = true;
        if entry.is_default() {
            self.items.remove(&key);
        } else {
            self.items.insert(key, entry.clone());
        }
        self.save();
        entry
    }

    pub(super) fn toggle_later_collapsed(&mut self) {
        self.later_collapsed = !self.later_collapsed;
        self.save();
    }
}

fn today() -> u32 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| (elapsed.as_secs() / 86_400) as u32)
}

fn endpoint_label(endpoint_id: &ClientEndpointId) -> String {
    match endpoint_id {
        ClientEndpointId::Local => "local".to_owned(),
        ClientEndpointId::Ssh(id) => id.as_str().to_owned(),
    }
}

pub(super) fn token_value<'a>(tokens: &'a [(String, String)], name: &str) -> Option<&'a str> {
    tokens
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn state_path() -> Option<PathBuf> {
    Some(crate::config::state_dir().join("triage.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(pane_id: &str, status: AgentStatus, tokens: Vec<(&str, &str)>) -> ClientShellAgent {
        ClientShellAgent {
            pane_id: pane_id.into(),
            workspace_id: "w1".into(),
            tab_id: "w1:t1".into(),
            name: None,
            display_agent: None,
            agent: Some("claude".into()),
            title: None,
            terminal_title: None,
            terminal_title_stripped: None,
            agent_status: status,
            state_change_seq: 1,
            state_labels: vec![],
            tokens: tokens
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
            focused: false,
        }
    }

    #[test]
    fn blocked_agent_surfaces_to_now_without_losing_saved_lane() {
        let mut triage = TriageState::default();
        let a = agent(
            "w1:p1",
            AgentStatus::Blocked,
            vec![("session_key", "abc-123")],
        );
        let key = TriageState::key_for(&ClientEndpointId::Local, &a);
        let fb = TriageState::fallback_key(&ClientEndpointId::Local, &a.pane_id);
        triage.set_lane(key, fb, AgentLane::Later);
        let entry = triage.resolve(&ClientEndpointId::Local, &a);
        assert_eq!(entry.lane, AgentLane::Later);
        assert_eq!(
            TriageState::display_lane(&entry, AgentStatus::Blocked),
            AgentLane::Now
        );
        assert_eq!(
            TriageState::display_lane(&entry, AgentStatus::Idle),
            AgentLane::Later
        );
    }

    #[test]
    fn done_stays_sticky_after_click_until_working_or_handled() {
        let mut triage = TriageState::default();
        // 1. Agent finishes -> Done
        let done_agent = agent("w1:p1", AgentStatus::Done, vec![("session_key", "s1")]);
        triage.observe_agents(&ClientEndpointId::Local, &[done_agent]);
        // 2. User clicks it -> server flips to Idle, but effective_status stays Done!
        let clicked_idle = agent("w1:p1", AgentStatus::Idle, vec![("session_key", "s1")]);
        triage.observe_agents(&ClientEndpointId::Local, &[clicked_idle.clone()]);
        let entry = triage.resolve(&ClientEndpointId::Local, &clicked_idle);
        assert!(entry.ready);
        assert_eq!(
            triage.effective_status(&ClientEndpointId::Local, &clicked_idle, &entry),
            AgentStatus::Done
        );
        // 3. User replies -> Working clears ready latch
        let working = agent("w1:p1", AgentStatus::Working, vec![("session_key", "s1")]);
        triage.observe_agents(&ClientEndpointId::Local, &[working.clone()]);
        let entry = triage.resolve(&ClientEndpointId::Local, &working);
        assert!(!entry.ready);

        // 4. Finishes again -> explicit mark_handled clears it to Idle
        let done2 = agent("w1:p1", AgentStatus::Done, vec![("session_key", "s1")]);
        triage.observe_agents(&ClientEndpointId::Local, &[done2.clone()]);
        let key = TriageState::key_for(&ClientEndpointId::Local, &done2);
        let fb = TriageState::fallback_key(&ClientEndpointId::Local, &done2.pane_id);
        triage.mark_handled(key, fb, done2.state_change_seq);
        let entry = triage.resolve(&ClientEndpointId::Local, &done2);
        assert_eq!(
            triage.effective_status(&ClientEndpointId::Local, &done2, &entry),
            AgentStatus::Idle
        );
    }

    #[test]
    fn resolves_server_synced_tokens_when_absent_locally() {
        let triage = TriageState::default();
        let a = agent(
            "w1:p1",
            AgentStatus::Idle,
            vec![
                ("triage_lane", "next"),
                ("triage_status", "review"),
                ("triage_note", "check webhook retries before merge"),
            ],
        );
        let entry = triage.resolve(&ClientEndpointId::Local, &a);
        assert_eq!(entry.lane, AgentLane::Next);
        assert_eq!(entry.status, Some(ManualStatus::Review));
        assert_eq!(
            entry.note.as_deref(),
            Some("check webhook retries before merge")
        );
    }

    #[test]
    fn note_persists_survives_pruning_and_clears_when_blank() {
        let mut triage = TriageState::default();
        let ep = ClientEndpointId::Local;
        let a = agent("w1:p1", AgentStatus::Idle, vec![("session_key", "s-note")]);
        let key = TriageState::key_for(&ep, &a);
        let fb = TriageState::fallback_key(&ep, &a.pane_id);

        let saved = triage.set_note(
            key.clone(),
            fb.clone(),
            TriageEntry::default(),
            Some("  check rounding\non negative totals\t ".into()),
        );
        assert_eq!(
            saved.note.as_deref(),
            Some("check rounding on negative totals")
        );

        // User notes must never be pruned as stale automatic flags.
        triage.items.get_mut(&key).unwrap().live_day = Some(1);
        assert!(!triage.prune_stale(500));
        assert_eq!(
            triage.resolve(&ep, &a).note.as_deref(),
            Some("check rounding on negative totals")
        );

        // Serde round-trip preserves the note.
        let json = serde_json::to_string(&triage).unwrap();
        let loaded: TriageState = serde_json::from_str(&json).unwrap();
        assert_eq!(
            loaded.resolve(&ep, &a).note.as_deref(),
            Some("check rounding on negative totals")
        );

        // Clearing via whitespace-only note drops the entry when otherwise default.
        let base = triage.resolve(&ep, &a);
        let cleared = triage.set_note(key.clone(), fb, base, Some("   \n\t ".into()));
        assert_eq!(cleared.note, None);
        assert!(!triage.items.contains_key(&key));
    }

    #[test]
    fn blocked_clears_ready_latch_and_unfocused_working_to_idle_does_not_latch() {
        let mut triage = TriageState::default();
        let ep = ClientEndpointId::Local;

        // 1. Unfocused Working -> Idle blip without Done must NOT latch ready.
        let mut a = agent("w1:p1", AgentStatus::Working, vec![("session_key", "s1")]);
        a.focused = false;
        triage.observe_agents(&ep, &[a.clone()]);
        a.agent_status = AgentStatus::Idle;
        triage.observe_agents(&ep, &[a.clone()]);
        assert_eq!(triage.row_state(&ep, &a).status, AgentStatus::Idle);

        // 2. Focused Working -> Idle latches ready (Done), then Blocked clears it
        // so approving a prompt (Blocked -> Idle) does not flash false Done.
        let mut b = agent("w1:p2", AgentStatus::Working, vec![("session_key", "s2")]);
        b.focused = true;
        triage.observe_agents(&ep, &[b.clone()]);
        b.agent_status = AgentStatus::Idle;
        triage.observe_agents(&ep, &[b.clone()]);
        assert_eq!(triage.row_state(&ep, &b).status, AgentStatus::Done);

        b.agent_status = AgentStatus::Blocked;
        triage.observe_agents(&ep, &[b.clone()]);
        assert_eq!(triage.row_state(&ep, &b).status, AgentStatus::Blocked);

        b.agent_status = AgentStatus::Idle;
        triage.observe_agents(&ep, &[b.clone()]);
        assert_eq!(triage.row_state(&ep, &b).status, AgentStatus::Idle);
    }
}

#[cfg(test)]
mod compat_tests {
    use super::*;

    #[test]
    fn pruning_drops_only_old_flags_and_keeps_what_you_chose() {
        let entry = |json: &str| serde_json::from_str::<TriageEntry>(json).unwrap();
        let mut state = TriageState::default();
        state
            .items
            .insert("old-done".into(), entry(r#"{"ready":true,"live_day":100}"#));
        state
            .items
            .insert("old-seen".into(), entry(r#"{"seen":true,"live_day":100}"#));
        state
            .items
            .insert("recent".into(), entry(r#"{"ready":true,"live_day":105}"#));
        state
            .items
            .insert("legacy".into(), entry(r#"{"ready":true}"#));
        state
            .items
            .insert("named".into(), entry(r#"{"name":"Kept","live_day":1}"#));
        state.items.insert(
            "parked".into(),
            entry(r#"{"lane":"later","seen":true,"live_day":1}"#),
        );
        state.items.insert(
            "tagged".into(),
            entry(r#"{"status":"review","live_day":1}"#),
        );

        assert!(state.prune_stale(110));
        let mut kept = state.items.keys().cloned().collect::<Vec<_>>();
        kept.sort();
        assert_eq!(kept, ["legacy", "named", "parked", "recent", "tagged"]);
        // A legacy entry starts its count on the day it is first pruned.
        assert_eq!(state.items["legacy"].live_day, Some(110));
        assert!(!state.prune_stale(110));
        assert!(state.prune_stale(118));
        assert!(!state.items.contains_key("legacy"));
    }

    #[test]
    fn a_saved_done_lane_still_loads_as_now() {
        let state: TriageState = serde_json::from_str(
            r#"{"items":{"session:x":{"lane":"done","name":"Kept"}},"order":["session:x"]}"#,
        )
        .unwrap();
        let entry = &state.items["session:x"];
        assert_eq!(entry.lane, AgentLane::Now);
        assert_eq!(entry.name.as_deref(), Some("Kept"));
    }
}
