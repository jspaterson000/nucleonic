<div align="center">

# NUCLEONIC

### The terminal cockpit for parallel coding agents.

**Inbox-zero triage · Live 7-day quota pacing · Fullscreen provider-tinted Braille telemetry · Pure-black native Rust.**

Run 8–12 agents across Claude Code, Codex, Gemini, and remote Linux workstations without losing track of what needs you — or burning blind into rate limits.

[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-242428?style=flat-square&labelColor=0a0a0c)](LICENSE)
[![Built in Rust](https://img.shields.io/badge/rust-single_binary-242428?style=flat-square&labelColor=0a0a0c)](#quick-start)
[![Platforms](https://img.shields.io/badge/macOS_%7C_Linux-SSH_multi--host-242428?style=flat-square&labelColor=0a0a0c)](#features)
[![Zero Electron](https://img.shields.io/badge/zero-electron-242428?style=flat-square&labelColor=0a0a0c)](#why-nucleonic)

<br/>

![Nucleonic Agent-First Workspace](assets/nucleonic-hero.svg)

</div>

---

## Why Nucleonic?

Running **one** coding agent in a terminal tab is easy. Running **8–12 agents in parallel** across Claude Code (multiple accounts), Codex, Gemini / Antigravity, OpenCode, and a remote Linux workstation turns normal multiplexers into chaos:

- Finished agents lose their status the moment you glance at them.
- Blocked approval prompts hide inside workspace trees while you're on another machine.
- You burn through 5-hour and 7-day rate limits blindly until a session hits a wall.
- Split panes fragment one task across multiple noisy rows.

**Nucleonic** extends [Herdr](https://github.com/herdrdev/herdr) (Apache-2.0) into an opinionated, keyboard-first cockpit built specifically for high-concurrency agent workflows:

| Capability | Plain Multiplexer / Stock Herdr | **Nucleonic** |
|---|---|---|
| **Session list** | Workspace trees; done state clears on focus | **`Now / Next / Later` triage inbox**, sticky `done` latches, `seen` & `background` states |
| **Split tabs** | Separate row per pane | **Merged into one calm row** with every provider logo (`◆ sonnet² / ◇ codex`) & most urgent status |
| **Rate limits** | Check each CLI manually | **Sidebar usage cluster** with **7-day pacing ticks (`│`)**, hover pacing readouts, & scoped model ticks (`┃`) |
| **Analytics** | None | **Fullscreen Braille Telemetry (`Cmd+U` / click usage)** — stacked multi-provider velocity, hit-time forecasts, adaptive rhythm views, model leaderboard |
| **Collapsed mode** | Minimal workspace numbers | **7-col Icon Dock Rail** (`Cmd+\` / `Cmd+B`) with brand logos, status dots, telemetry & machine toggles |
| **Navigation** | Manual cycling | **1-chord inbox triage** — `Cmd+J` next needs me / bounce back, `Cmd+Shift+D` handled & auto-advance, `Cmd+1..9` direct jump |
| **Onboarding** | Manual TOML editing | **`nucleonic setup`** pure-black interactive TUI with live preview & auto-CLI detection |

---

## Fullscreen Telemetry (`Cmd+U` or click `usage`)

Know exactly how fast you're burning across every provider, account, and machine — without leaving your terminal.

<div align="center">

![Nucleonic Fullscreen Telemetry](assets/nucleonic-telemetry.svg)

</div>

- **7-Day Pacing Ticks (`│`)** — every weekly bar marks where *today* sits in the 7-day reset window. Bar left of `│` = under pace; bar past `│` = burning hot. Hover any sidebar usage row for an instant live readout (`│ 52% wk · 14% under (~73%)`).
- **Per-Model Scoped Limits (`┃`)** — lavender tick overlays model-specific caps directly onto the account's row with zero extra vertical clutter.
- **Fullscreen Braille Dashboard (`contrib/nucleonic-telemetry`)** — press `Cmd+U` (or click anywhere on the sidebar `usage` panel) for a borderless, pure-black 24-bit TrueColor dashboard: stacked multi-provider Braille velocity curves (`Claude` coral, `Gemini` blue, `Codex` ivory), Monte Carlo hit-time forecasts, timeframe-adaptive rhythm panels (`24h` hourly pulse, `7d` day×time-of-day matrix with daily totals, `30d` daily pulse, `all` streak calendar), and ranked model usage across every machine.

---

## Features

### Inbox-Zero Triage for Agents
- **`Now / Next / Later` lanes** keep active and waiting agents at the top while parked sessions collapse into compact 1-line rows.
- **Sticky `done` tracking** — clicking a finished agent to read its output keeps its green tick until you reply, move on (`seen`), or mark it handled.
- **Live session focus & pinned notes** — sessions show a concise live 1-line status (`› …`) of what they're focusing on right now; right-click any session → **Add note** to pin a custom note (`↳ …`) that overrides the live status. Hover over either line to read the full wrapped card beside the sidebar.
- **1-chord sweep** — press `Cmd+J` to jump straight to the highest-priority `needs me` or `done` session across Mac and remote Linux hosts; press `Cmd+J` again when caught up to **bounce right back** to where you were working. Press `Cmd+Shift+D` to mark handled and auto-advance to the next session waiting on you.
- **Merged split-pane sessions** — pair Claude with Codex or a test runner in a split tab; Nucleonic keeps them on one sidebar row carrying both provider logos and surfacing whichever pane needs you.

### Pure-Black Obsidian Craft
- **Calm colour hierarchy** — pure `#000000` canvas where colour belongs strictly to provider brands (`◆` Claude, `◇` Codex, `✦` Antigravity / Gemini, `◈` OpenCode, `▸` Cursor) and actionable signals (red = `needs me`, sage = `done`). Setup adds the real provider logos in iTerm and Ghostty.
- **7-column Collapsed Icon Dock Rail** — collapse the sidebar (`Cmd+\`, `Cmd+B`, or `«`) into a sleek pure-black icon rail with full-width brand logos, status dots, active/blocked `▎` rails, telemetry trigger (`◔`), and compact machine indicators.
- **Minimal Machines Bar** — hairline-embedded `─ machines ─` header matching `─ usage ─`, OS glyphs, active focus rail, dynamic height for 3+ machines, optional live CPU% pressure pills, and quiet `sleeping ○` status for on-demand cloud workers. See [`contrib/remote-workers.md`](./contrib/remote-workers.md).

### Interactive Setup & Zero-Friction Helpers
- **`nucleonic setup`** — pure-black terminal wizard with live sidebar preview, automatic agent CLI detection, 1-click **usage account linking** (safely installs or chains Claude Code's `statusLine` hook with backup, optional 2nd Claude account, automatic Codex detection, and custom drop-ins), built-in **remote SSH machine linking** (`~/.ssh/config` discovery or manual host entry), and a ready-to-run `~/.local/bin/nucleonic` wrapper.
- **Privacy-first session titling, live focus & launcher** — `contrib/nucleonic-titles` and `contrib/nucleonic-name` run **100% locally** by default. They use Claude Code's own session titles and fast local extractors (opt in to `NUCLEONIC_NAME_LLM=1` for LLM titles); `contrib/nucleonic-launch` gives `Cmd+N` a fast repo/worktree/host picker that supports wake-on-demand remote workers.

---

## Quick Start

Works on macOS and Linux (Apple Silicon, ARM64 and x86-64). Needs `python3`.

```bash
curl -fsSL https://github.com/jspaterson000/nucleonic/releases/latest/download/install.sh | sh
```

The installer downloads the latest build, checks it, and opens setup. Setup then:

- connects Claude Code, Codex, Antigravity and OpenCode, so sessions show titles and status
- shows usage for Claude Code, Codex and Antigravity
- installs the provider logos and connects them to your terminal
- starts live titles each time you open Nucleonic

Setup adds to your existing agent hooks and status line. It does not replace them.

**Start Nucleonic**

| Terminal | How to start |
|---|---|
| iTerm | Run `nucleonic`. iTerm asks to change the profile: choose **Always Allow**, then start `nucleonic` again. The tab uses the **Nucleonic** profile (logos, `Cmd` and Option shortcuts) only while Nucleonic is open. |
| Ghostty | Restart Ghostty, then run `nucleonic`. For `Cmd` shortcuts, see [Keyboard Velocity](#keyboard-velocity). |
| Other terminals | Run `nucleonic`. Plain symbols replace the logos. |

In iTerm, setup also turns on "Right click bypasses context menu", so right-click opens the Nucleonic menu. If the iTerm menu still opens, restart iTerm.

Restart agents that were already open, so they can report their titles.

### Update

Nucleonic tells you when a new build is ready. Detach with `Ctrl+Space`, then `d`, and run:

```bash
nucleonic update
```

This updates the app, helpers, logos and agent hooks. It keeps your `config.toml` and your personal settings.

### Personal settings

Put settings in `~/.config/nucleonic/env`. Updates never change this file.

```bash
NUCLEONIC_USAGE_COLORS='claude=#6db08d'   # usage bar colours
NUCLEONIC_CUSTOM_ICONS=1                  # logos in a terminal you configured yourself
NUCLEONIC_KEEP_ITERM_PROFILE=1            # do not change the iTerm profile
```

To use the logos in another terminal, map `U+F5002-U+F5005` to the `Nucleonic Icons` font.

### Other setup commands

```bash
nucleonic setup                 # open setup again
nucleonic setup --defaults      # use the recommended settings without questions
nucleonic setup --refresh       # reinstall helpers, logos and hooks; keep your config
nucleonic setup --print-config  # show the generated config.toml
```

### Titles are missing?

- Restart the agent. Agents report their session when they start.
- Check `~/.claude/settings.json` for `CLAUDE_CODE_DISABLE_TERMINAL_TITLE`. Claude Code writes no titles while it is set.
- Run `nucleonic integration status` to see which agents are connected.

### Build from source

Needs Rust and Zig 0.16.

```bash
git clone https://github.com/jspaterson000/nucleonic
cd nucleonic
./contrib/install.sh --from-source
```

---

## Keyboard Velocity

Designed for Ghostty / modern Kitty-protocol terminals (macOS `Cmd` bindings map cleanly to `Alt` sequences in `config.toml`):

| Shortcut | Action |
|---|---|
| `Cmd+J` / `Alt+J` | Jump to top `needs me` / `done` session — press again to bounce back |
| `Cmd+Shift+D` / `Alt+Shift+D` | Mark focused session handled & auto-advance |
| `Cmd+Shift+L` / `Alt+Shift+L` | Move to / toggle `Later` lane |
| `Cmd+Shift+U` / `Alt+Shift+U` | Move to / toggle `Next` lane |
| `Cmd+1..9` / `Alt+1..9` | Direct jump to visible sidebar slot `1`–`9` |
| `Cmd+↑/↓` / `Alt+↑/↓` | Walk triaged sessions across all machines |
| `Cmd+K` / `Alt+K` | Fuzzy session navigator across all hosts |
| `Cmd+\` or `Cmd+B` | Toggle 7-col Icon Dock Rail |
| `Cmd+U` / `Alt+U` | Open fullscreen Braille Telemetry dashboard (or click `usage`) |
| `Cmd+N` / `Alt+N` | Open session launcher popup |

The iTerm **Nucleonic** profile includes the `Cmd` shortcuts. In Ghostty, add these lines to your config:

```ini
macos-option-as-alt = true
keybind = super+j=esc:j
keybind = super+k=esc:k
keybind = super+n=esc:n
keybind = super+u=esc:u
keybind = super+w=esc:w
keybind = super+backslash=csi:92;3u
keybind = super+b=csi:92;3u
keybind = super+shift+d=esc:D
keybind = super+shift+l=esc:L
keybind = super+shift+u=esc:U
keybind = super+arrow_up=csi:1;3A
keybind = super+arrow_down=csi:1;3B
```

All upstream prefix keybindings (`Ctrl+Space` or `Ctrl+B`), copy mode, pane splits, detach/reattach, SSH machines, and plugin APIs work out of the box.

---

## Provider-Agnostic Usage Protocol

Point `NUCLEONIC_USAGE_COMMAND` (or `HERDR_USAGE_COMMAND`) to any executable that writes JSON to stdout.

### Built-in collectors (`contrib/nucleonic-usage`)
1. **Codex CLI** — queried automatically via local `codex app-server` (`account/rateLimits/read`).
2. **Claude Code** — add Claude Code's documented `statusLine` hook to `~/.claude/settings.json` (pass a short account tag like `1` / `2` for multi-account setups):
   ```json
   {
     "statusLine": {
       "type": "command",
       "command": "nucleonic-usage --claude-status 1"
     }
   }
   ```
   Already using a custom status line? Chain them cleanly:
   ```json
   "command": "sh -c 'in=$(cat); printf \"%s\" \"$in\" | nucleonic-usage --claude-status 1; printf \"%s\" \"$in\" | /path/to/your-statusline'"
   ```
3. **Antigravity CLI** — read every five minutes with `agy -p /quota`. This uses no turns or tokens.
4. **Any other provider (drop-in JSON)** — write any `*.json` file to `~/.cache/nucleonic/usage.d/` (or generate an example via `nucleonic-usage --sample cursor`):
   ```json
   {
     "provider": "cursor",
     "tag": "",
     "icon": "▸",
     "color": "#7fb5b5",
     "status": "ok",
     "windows": [
       { "minutes": 300, "used_percent": 32.0, "resets_at": 1760010800 },
       { "minutes": 10080, "used_percent": 48.0, "resets_at": 1760400000 }
     ]
   }
   ```

<details>
<summary>Full collector JSON schema &amp; environment variables</summary>

```json
{
  "accounts": [
    {
      "provider": "claude",
      "tag": "1",
      "icon": "◆",
      "color": "#da7756",
      "status": "ok",
      "checked_at": 1760000000,
      "windows": [
        { "minutes": 300, "used_percent": 24.0, "resets_at": 1760010800 },
        { "minutes": 10080, "used_percent": 41.0, "resets_at": 1760400000 }
      ]
    }
  ]
}
```

- `NUCLEONIC_AGENT_FIRST_SIDEBAR=1` — enable the agent-first triage sidebar, icon dock rail, and machines bar.
- `NUCLEONIC_USAGE_COMMAND=/path/to/collector` — command producing usage snapshot JSON.
- `NUCLEONIC_USAGE_PROVIDERS=claude,codex` — optional comma-separated provider allowlist for `nucleonic-usage`.
- `NUCLEONIC_CUSTOM_ICONS=1` — show provider logos. The launcher sets this in terminals that map the logo font.
- `NUCLEONIC_USAGE_COLORS=claude=#6db08d` — optional usage bar colours for each provider.
- `NUCLEONIC_NAME_LLM=1` — opt in to LLM session titling in `nucleonic-name` (default: `0`, 100% local heuristic).
- `NUCLEONIC_HOST_METRICS_DIR=/path/to/dir` — directory holding `self.json` and `peer-<host>.json` live host CPU metrics for sidebar pills (default: `~/.local/state/compute`).
- `NUCLEONIC_SLEEPING_HOSTS=cloud-box` — comma-separated labels of disabled on-demand cloud hosts rendered as muted `sleeping ○` instead of `disabled ○` (or configure `~/.config/nucleonic/wakeable.json`; see [`contrib/remote-workers.md`](./contrib/remote-workers.md)).
- `NUCLEONIC_DEV_ROOT=dev` — folder name relative to `$HOME` (e.g. `dev` for `~/dev`) mirrored across remote hosts by `contrib/nucleonic-launch`.

</details>

---

## Development

```bash
cargo build --release
cargo test
```

See [`contrib/config.example.toml`](./contrib/config.example.toml) for a standalone pure-black configuration.

---

## License & Upstream Attribution

Nucleonic is an independent, Apache-2.0-licensed derivative fork of [**Herdr**](https://github.com/herdrdev/herdr) (based on `v0.9.5`). It is not affiliated with or endorsed by Herdr, Anthropic, OpenAI, Google, or Cursor.

Per Apache-2.0 §4(b), modified and added files are documented in [`NOTICE`](./NOTICE). All upstream Herdr code remains copyright of the Herdr authors and contributors; see [`LICENSE`](./LICENSE) and [`SPONSORS.md`](./SPONSORS.md).
