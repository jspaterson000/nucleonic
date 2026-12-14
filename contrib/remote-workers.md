# Multi-Host & On-Demand Cloud Workers

Running 5–12 parallel coding agents (`claude`, `codex`, `agy`, `opencode`) rarely bottlenecks on AI inference — it bottlenecks on local CPU and RAM from parallel test runners (`vitest`, `cargo`, `tsc`), linters, and dev servers (`next dev`, `wrangler`, `vite`).

Nucleonic natively federates multiple SSH hosts into one calm `Now / Next / Later` inbox, and supports **live host CPU pills**, **dynamic multi-host `─ machines ─` scaling**, and **on-demand auto-sleeping cloud workers**.

---

## 1. Live Host CPU Pills (`─ machines ─`)

When host metric snapshots exist in `$NUCLEONIC_HOST_METRICS_DIR` (defaults to `~/.local/state/compute`), Nucleonic displays a compact, right-aligned CPU% indicator next to each machine's online dot:

- Muted grey when calm (`0%`–`74%`)
- Amber when warm (`≥75%` CPU, `<20%` free RAM, or memory pressure `1`)
- Red when saturated (`≥90%` CPU, `<12%` free RAM, or memory pressure `2`)

Snapshots are read directly from disk (cached every 2 s, zero subprocesses or network calls on the UI thread). If the directory does not exist, the sidebar omits the pills with zero overhead.

### Quick Start with `contrib/nucleonic-metrics`

`contrib/nucleonic-metrics` is a zero-dependency Python 3 helper (installed into `~/.local/bin/nucleonic-metrics` by `contrib/install.sh`) that populates `self.json` locally (macOS & Linux) and polls **enabled** SSH machines in parallel without ever waking disabled/sleeping cloud workers:

```bash
# Test local sampling
nucleonic-metrics sample

# Run in the background (or via launchd / systemd --user)
nucleonic-metrics watch --interval 10
```

If a remote host already updates its own `~/.local/state/compute/self.json`, `nucleonic-metrics` reuses it directly; otherwise it samples `/proc/stat` and `/proc/meminfo` over SSH.

### JSON Schema

- **Local host:** `$NUCLEONIC_HOST_METRICS_DIR/self.json`
  ```json
  { "ts_ms": 1760000000000, "cpu": 0.24, "mem_free": 68.0, "mem_pressure": 0 }
  ```
- **Remote host `<label>`:** `$NUCLEONIC_HOST_METRICS_DIR/peer-<label>.json`
  ```json
  {
    "recv_ms": 1760000000000,
    "status": { "ts_ms": 1760000000000, "cpu": 0.08, "mem_free": 84.0, "mem_pressure": 0 }
  }
  ```

Readings older than 60 seconds are treated as stale and hidden.

---

## 2. On-Demand Auto-Sleeping Cloud Workers

If you pair your laptop with an on-demand cloud VM (for example an AWS EC2 `m7a.2xlarge` or `c7g.2xlarge` that stops itself when idle so you pay `$0/hr` overnight):

1. **Mark the host as wakeable** so Nucleonic shows a quiet muted `sleeping ○` status instead of `reconnecting` whenever it is powered down:
   - Set `NUCLEONIC_SLEEPING_HOSTS=cloud-dev` (comma-separated), **or**
   - Create `~/.config/nucleonic/wakeable.json`:
     ```json
     {
       "hosts": [
         {
           "label": "cloud-dev",
           "instance_id": "i-0123456789abcdef0",
           "region": "us-east-1",
           "ssh_host": "cloud-dev",
           "wake_command": ["~/.local/bin/cloud-dev", "wake"]
         }
       ]
     }
     ```
2. **Use `contrib/nucleonic-launch`** (bound to `Cmd+N` / `Alt+N`) and customize `contrib/nucleonic-cloud-wake.example` to wake the VM on demand (~15–30 s on EC2) and re-enable it in Herdr automatically.
3. **Keep zero public inbound ports:** connect over a private overlay (Tailscale or Cloudflare Tunnel + WARP) with an empty cloud security group and `ufw default deny incoming`.

### Auto-Sleep Idle Timer (Systemd Example)

Install on your cloud worker so it powers off cleanly after 15 minutes of inactivity (with a 10-minute boot grace period):

```bash
#!/usr/bin/env bash
# Save as /usr/local/bin/cloud-dev-idle-check (chmod 755)
set -euo pipefail
STATE_FILE=/run/cloud-dev-idle-count
HERDR_USER="${HERDR_USER:-ubuntu}"  # non-root user running Herdr on the VM
GRACE_SECS=600                      # 10 min after boot
IDLE_LIMIT=3                        # 3 x 5 min = 15 min consecutive idle

[ "$(awk '{print int($1)}' /proc/uptime)" -lt "$GRACE_SECS" ] && { echo 0 > "$STATE_FILE"; exit 0; }

busy=""
[ -n "$(who 2>/dev/null || true)" ] && busy="ssh"
if [ -z "$busy" ] && id "$HERDR_USER" >/dev/null 2>&1; then
  runuser -u "$HERDR_USER" -- sh -lc 'command -v herdr >/dev/null 2>&1 && herdr pane list --json 2>/dev/null' \
    | grep -qiE '"(working|blocked)"' && busy="agent"
fi
if [ -z "$busy" ] && awk -v l="$(awk '{print $2}' /proc/loadavg)" 'BEGIN { exit !(l >= 0.40) }'; then
  busy="load"
fi

if [ -n "$busy" ]; then
  echo 0 > "$STATE_FILE"
  exit 0
fi

count=$(( $(cat "$STATE_FILE" 2>/dev/null || echo 0) + 1 ))
echo "$count" > "$STATE_FILE"
[ "$count" -ge "$IDLE_LIMIT" ] && /sbin/shutdown -h now
```

Schedule with a 5-minute systemd timer (`OnBootSec=5min`, `OnUnitActiveSec=5min`).

### Security Checklist for Cloud Workers

- **Restrict config permissions:** `chmod 600 ~/.config/nucleonic/wakeable.json` (and keep `wakeable.json` strictly local — never commit it).
- **Least-privilege AWS IAM:** Scope the laptop IAM user/role strictly to `ec2:DescribeInstances`, `ec2:StartInstances`, and `ec2:StopInstances` on your single worker instance ARN. Do not place AWS credentials on the cloud worker itself.
- **No public inbound ports:** Connect over a private overlay (Tailscale or Cloudflare Tunnel + WARP) with an empty cloud inbound security group and `ufw default deny incoming`.
- **Loopback-only port forwarding:** `contrib/nucleonic-cloud-wake.example forward` binds strictly to `127.0.0.1` so remote dev servers are never exposed on your LAN.

---

## 3. Recommended Laptop-First Pattern

Keep interactive sessions on your laptop so every agent always has native access to your logged-in desktop browser, while offloading heavy builds/tests/dev-servers (with automatic localhost port forwarding) to your home Linux workstation first and overflowing to an auto-waking cloud VM only when needed. For overnight or lid-closed remote sessions, install headless Chrome + `chrome-devtools-mcp` directly on the remote worker.
