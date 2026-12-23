#!/bin/sh
# Nucleonic installer.
#   curl -fsSL https://github.com/jspaterson000/nucleonic/releases/latest/download/install.sh | sh
set -eu

MANIFEST_URL="${NUCLEONIC_MANIFEST_URL:-https://github.com/jspaterson000/nucleonic/releases/latest/download/nucleonic.json}"
LIB_DIR="$HOME/.local/lib/nucleonic"
BIN_DIR="$HOME/.local/bin"
SOURCE=0
SKIP_SETUP=0
DEFAULTS=0
BINARY=""
TMP=""

fail() {
  echo "error: $*" >&2
  exit 1
}

usage() {
  cat <<'USAGE'
Nucleonic installer

  install.sh                 Download the latest build, then run setup
  install.sh --defaults      Use the recommended settings without questions
  install.sh --from-source   Build this checkout (needs Rust and Zig 0.16)
  install.sh --binary PATH   Install a binary you already built
  install.sh --skip-setup    Install the files but keep your current settings
USAGE
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --from-source) SOURCE=1 ;;
    --skip-setup) SKIP_SETUP=1 ;;
    --defaults) DEFAULTS=1 ;;
    --binary)
      [ "$#" -ge 2 ] || fail "--binary requires a path"
      BINARY="$2"
      shift
      ;;
    -h | --help)
      usage
      exit 0
      ;;
    *) fail "unknown option: $1" ;;
  esac
  shift
done

command -v python3 >/dev/null 2>&1 || fail "python3 is required (on macOS, run: xcode-select --install)"

download() {
  command -v curl >/dev/null 2>&1 || fail "curl is required"
  case "$(uname -s)" in
    Darwin) os=macos ;;
    Linux) os=linux ;;
    *) fail "unsupported system: $(uname -s)" ;;
  esac
  case "$(uname -m)" in
    arm64 | aarch64) arch=aarch64 ;;
    x86_64 | amd64) arch=x86_64 ;;
    *) fail "unsupported processor: $(uname -m)" ;;
  esac
  TMP="$(mktemp -d)"
  trap 'rm -rf "$TMP"' EXIT
  trap 'exit 1' HUP INT TERM
  curl -fsSL --retry 3 --max-time 30 -o "$TMP/nucleonic.json" "$MANIFEST_URL" ||
    fail "could not download the release list"
  asset="$(python3 -c '
import json, sys
asset = json.load(open(sys.argv[1]))["assets"][sys.argv[2]]
print(asset["url"], asset["sha256"])
' "$TMP/nucleonic.json" "$os-$arch")" || fail "no build is available for $os-$arch"
  echo "Downloading Nucleonic for $os-$arch..."
  curl -fsSL --retry 3 --max-time 300 -o "$TMP/herdr" "${asset% *}" || fail "download failed"
  actual="$(python3 -c 'import hashlib, sys; print(hashlib.sha256(open(sys.argv[1], "rb").read()).hexdigest())' "$TMP/herdr")"
  [ "$actual" = "${asset##* }" ] || fail "the download is damaged (checksum mismatch)"
  BINARY="$TMP/herdr"
}

build() {
  root="$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)"
  [ -f "$root/Cargo.toml" ] || fail "--from-source must run from a Nucleonic checkout"
  command -v cargo >/dev/null 2>&1 || fail "cargo is required (https://rustup.rs)"
  if [ -z "${ZIG:-}" ] && ! command -v zig >/dev/null 2>&1; then
    ZIG="$(mise which zig 2>/dev/null || true)"
    [ -n "$ZIG" ] || fail "zig 0.16 is required (set ZIG or install zig)"
    export ZIG
  fi
  cargo build --release --locked --manifest-path "$root/Cargo.toml"
  BINARY="${CARGO_TARGET_DIR:-$root/target}/release/herdr"
}

if [ -z "$BINARY" ]; then
  if [ "$SOURCE" -eq 1 ]; then build; else download; fi
fi
[ -f "$BINARY" ] || fail "binary not found: $BINARY"

mkdir -p "$LIB_DIR" "$BIN_DIR"
cp "$BINARY" "$LIB_DIR/.herdr.tmp"
chmod 755 "$LIB_DIR/.herdr.tmp"
"$LIB_DIR/.herdr.tmp" --version >/dev/null 2>&1 || {
  rm -f "$LIB_DIR/.herdr.tmp"
  fail "this build does not run on this computer"
}
mv -f "$LIB_DIR/.herdr.tmp" "$LIB_DIR/herdr"
echo "Installed $("$LIB_DIR/herdr" --version)"

case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) echo "Add this line to your shell profile: export PATH=\"$BIN_DIR:\$PATH\"" ;;
esac

if [ "$SKIP_SETUP" -eq 1 ]; then
  "$LIB_DIR/herdr" setup --refresh
elif [ "$DEFAULTS" -eq 1 ]; then
  "$LIB_DIR/herdr" setup --defaults
elif [ -t 1 ] && (: </dev/tty) 2>/dev/null; then
  # The script itself can arrive on stdin, so setup reads the keyboard directly.
  "$LIB_DIR/herdr" setup </dev/tty
else
  "$LIB_DIR/herdr" setup --defaults
fi
