# Nucleonic

**A calm, agent-first terminal workspace for running parallel coding agents.**

Built on [Herdr](https://github.com/herdrdev/herdr) (Apache-2.0) — one Rust binary, no Electron, persistent background server, and multi-machine SSH support — extended with a triage-first sidebar, sharp terminal setup wizard, and an extensible multi-provider usage panel.

> **Independent fork:** Nucleonic is a community derivative of Herdr v0.9.5. It is not affiliated with or endorsed by Herdr, Anthropic, OpenAI, Google, or Cursor.

```text
╭──────────────────────────────────────────╮
│  NUCLEONIC                               │
│  ──────────────────────────────────────  │
│  NOW                                     │
│  ◉  API rate limits         ◆ opus       │
│  ◐  Sidebar scroll fix      ◇ gpt-5.4    │
│                                          │
│  NEXT                                    │
│  ●  Cache invalidation      ✦ gemini-2.5 │
│  ──────────────────────────────────────  │
│  ◆  ████░░░░  38% 3h     ███░░░░░  42%   │
│  ◇  ██░░░░░░  19% 4h     █████░░░  56%   │
╰──────────────────────────────────────────╯
```

---

## What Nucleonic adds

- **Agent-first triage sidebar** — surfaces active, blocked, and waiting sessions at the top in `Now` / `Next` / `Later` lanes instead of burying them under workspace trees.
- **Merged split-pane sessions** — split tabs appear as a single calm row carrying each provider glyph and the most urgent status.
- **Sharp interactive setup screen (`nucleonic setup`)** — pure-black terminal wizard with a live sidebar preview, automatic detection of installed agent CLIs, backup-before-write config generation, and a ready-to-run `~/.local/bin/nucleonic` launcher.
- **Calm, readable model badges** — crisp built-in Unicode provider glyphs (`◆` Claude, `◇` Codex, `✦` Antigravity / Gemini, `◈` OpenCode, `▸` Cursor) paired with spaced, subtly tinted model names (`◆ opus`, `◇ gpt-5.4`). Optional `NUCLEONIC_CUSTOM_ICONS=1` opt-in for custom icon fonts.
- **Versatile, provider-agnostic usage panel & fullscreen telemetry** — renders any number of accounts and providers (including custom icons, tags, `#rrggbb` brand colours, 7-day pacing ticks, and live hover pacing readouts) from any command returning a simple JSON snapshot. Click the usage panel or press `Cmd+U` / `Alt+U` to open the calm, fullscreen Braille telemetry dashboard (`contrib/nucleonic-telemetry`) with token velocity curves, 7-day forecasts, activity heatmap, and ranked model usage.
- **Omarchy-inspired machines & keyboard triage** — hairline-framed machines section with OS glyphs, active focus rail, and right-aligned status; right-click any local or remote session to **Rename**, **Re-title**, **Mark handled**, move across **Now / Next / Later**, or **Close session**. Instant `Cmd+K` fuzzy navigator, `Cmd+J` next-needs-me / bounce-back, `Cmd+\` zen sidebar toggle, and `Option+Up` / `Option+Down` cross-machine cycling.

All core [Herdr](https://herdr.dev) runtime capabilities remain available: detach without stopping work, local + remote SSH machines in one window, socket API & agent skill, plugins, and tmux-style prefix keys.

---

## Quick start

### 1. Build and install

Requires Rust (`cargo`) and **Zig 0.16+** (for the vendored `libghostty-vt` terminal parser).

```bash
git clone https://github.com/jspaterson000/nucleonic
cd nucleonic
./contrib/install.sh
```

`install.sh` compiles the release binary into `~/.local/lib/nucleonic/herdr` (keeping the underlying binary and `~/.config/herdr` paths compatible with existing Herdr servers and CLI tooling), installs the optional helpers (`nucleonic-usage`, `nucleonic-titles`, `nucleonic-name`) into `~/.local/bin/`, and launches the interactive setup screen when run in a terminal.

### 2. Run the setup wizard any time

```bash
nucleonic setup                 # interactive pure-black TUI with live preview
nucleonic setup --defaults      # non-interactive recommended defaults
nucleonic setup --print-config  # preview generated config.toml on stdout
```

Existing `~/.config/herdr/config.toml` and `~/.local/bin/nucleonic` files are backed up with unique timestamped filenames before writing. Running `nucleonic setup` without a terminal exits cleanly unless `--defaults` or `--print-config` is explicitly passed.

### 3. Launch Nucleonic

```bash
nucleonic
```

---

## Versatile usage panel

Set `NUCLEONIC_USAGE_COMMAND` (or `HERDR_USAGE_COMMAND`) to any executable that prints JSON to stdout. The `nucleonic` wrapper created by `nucleonic setup` automatically wires `~/.local/bin/nucleonic-usage` when present.

### Built-in sources (`contrib/nucleonic-usage`)

1. **Codex CLI** — queried automatically via local `codex app-server` (`account/rateLimits/read`).
2. **Claude Code** — add Claude Code's documented `statusLine` hook to `~/.claude/settings.json`:
   ```json
   {
     "statusLine": {
       "type": "command",
       "command": "nucleonic-usage --claude-status"
     }
   }
   ```
   - Using an existing `statusLine` script? Chain them (POSIX `/bin/sh`-safe) so your status line stays intact:
     ```json
     "command": "sh -c 'in=$(cat); printf \"%s\" \"$in\" | nucleonic-usage --claude-status; printf \"%s\" \"$in\" | /path/to/your-statusline'"
     ```
   - Or set `NUCLEONIC_STATUSLINE_ECHO=1` to echo compact percentages directly.
   - Using multiple Claude accounts? Pass a short tag per profile: `nucleonic-usage --claude-status 1`, `nucleonic-usage --claude-status 2`.
3. **Any other provider (drop-in JSON)** — write any `*.json` file to `~/.cache/nucleonic/usage.d/` (or generate an example with `nucleonic-usage --sample cursor`):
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

### Full usage JSON schema

Any custom collector script can output:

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

- `provider`: `"claude"`, `"codex"`, `"antigravity"`, `"gemini"`, `"opencode"`, `"cursor"`, or any custom name.
- `tag` *(optional)*: 1-character account suffix rendered beside the icon (e.g. `"1"`, `"2"`, `"w"`).
- `icon` *(optional)*: overrides the default Unicode provider glyph.
- `color` *(optional)*: `#rrggbb` hex override for the provider glyph colour.
- `windows`: array of usage windows (`minutes`, `used_percent` `0..100`, optional epoch `resets_at`).

---

## Optional session titles & model badges

To populate clean 2–4 word task titles and model badges automatically in the sidebar:

```bash
nucleonic-titles        # polls local snapshot & publishes pane metadata tokens
nucleonic-titles --once # single pass
```

By default, `nucleonic-name` runs **100% locally** using a fast heuristic extractor and sends nothing to external models. To opt in to LLM-generated titles via `claude -p --model haiku` (which sends short excerpts of local Claude/Codex prompts to Anthropic through the Claude CLI), set `NUCLEONIC_NAME_LLM=1`.

Environment variables:
- `NUCLEONIC_AGENT_FIRST_SIDEBAR=1` — enable the agent-first triage sidebar.
- `NUCLEONIC_USAGE_COMMAND=/path/to/collector` — command producing usage snapshot JSON.
- `NUCLEONIC_USAGE_PROVIDERS=claude,codex` — optional comma-separated provider allowlist for `nucleonic-usage`.
- `NUCLEONIC_CUSTOM_ICONS=1` — opt into Private Use Area glyphs if using a custom icon font.
- `NUCLEONIC_NAME_LLM=1` — opt in to LLM session titling in `nucleonic-name` (default: `0`, local heuristic only).

---

## Development

```bash
cargo build --release
cargo test
```

See [`contrib/config.example.toml`](./contrib/config.example.toml) for a standalone pure-black configuration example.

---

## Modifications & License

Nucleonic is a modified derivative of [**Herdr**](https://github.com/herdrdev/herdr) (based on `v0.9.5`), licensed under the [Apache License 2.0](LICENSE).

Per Apache-2.0 §4(b), a summary of modified and added files is documented in [`NOTICE`](./NOTICE). Key changes include the opt-in agent-first sidebar (`src/client/shell/`), interactive setup wizard (`src/cli/setup.rs`), extensible usage panel (`src/client/shell/usage.rs`), and optional `contrib/` helpers.

All upstream Herdr code remains copyright of the Herdr authors and contributors; see [LICENSE](LICENSE) and [SPONSORS.md](SPONSORS.md).
