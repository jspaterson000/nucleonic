#!/usr/bin/env sh
# Nucleonic installer — builds the binary, installs optional helpers, and launches `nucleonic setup`.
set -eu

REPO_ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
BIN_DIR="${NUCLEONIC_BIN_DIR:-$HOME/.local/bin}"
LIB_DIR="${NUCLEONIC_LIB_DIR:-$HOME/.local/lib/nucleonic}"
SKIP_BUILD=0
SKIP_SETUP=0
PREBUILT_BIN=""

while [ "$#" -gt 0 ]; do
  case "$1" in
    --binary)
      if [ "$#" -lt 2 ]; then
        echo "--binary requires a path" >&2
        exit 2
      fi
      PREBUILT_BIN="$2"
      SKIP_BUILD=1
      shift 2
      ;;
    --skip-setup)
      SKIP_SETUP=1
      shift
      ;;
    -h|--help)
      cat <<'EOF'
Nucleonic installer

Usage:
  ./contrib/install.sh                 Build from source, install helpers, launch setup TUI
  ./contrib/install.sh --binary PATH   Install a prebuilt binary instead of compiling
  ./contrib/install.sh --skip-setup    Skip the interactive setup wizard after install
EOF
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 2
      ;;
  esac
done

mkdir -p "$BIN_DIR" "$LIB_DIR"

if [ "$SKIP_BUILD" -eq 0 ]; then
  if ! command -v cargo >/dev/null 2>&1; then
    echo "cargo is required to build from source (https://rustup.rs)." >&2
    exit 1
  fi
  if [ -z "${ZIG:-}" ] && ! command -v zig >/dev/null 2>&1; then
    if command -v mise >/dev/null 2>&1; then
      ZIG="$(mise which zig 2>/dev/null || true)"
      export ZIG
    fi
  fi
  if [ -z "${ZIG:-}" ] && ! command -v zig >/dev/null 2>&1; then
    echo "zig (0.16+) is required to compile vendored libghostty-vt (set ZIG or install zig)." >&2
    exit 1
  fi
  echo "Building Nucleonic (release)..."
  cargo build --release --manifest-path "$REPO_ROOT/Cargo.toml"
  PREBUILT_BIN="$REPO_ROOT/target/release/herdr"
fi

if [ ! -f "$PREBUILT_BIN" ]; then
  echo "Binary not found at $PREBUILT_BIN" >&2
  exit 1
fi

cp "$PREBUILT_BIN" "$LIB_DIR/herdr.tmp"
chmod +x "$LIB_DIR/herdr.tmp"
mv -f "$LIB_DIR/herdr.tmp" "$LIB_DIR/herdr"

for helper in nucleonic-usage nucleonic-titles nucleonic-name nucleonic-telemetry nucleonic-launch nucleonic-metrics; do
  if [ -f "$REPO_ROOT/contrib/$helper" ]; then
    cp "$REPO_ROOT/contrib/$helper" "$BIN_DIR/$helper"
    chmod +x "$BIN_DIR/$helper"
  fi
done

echo "Installed binary:  $LIB_DIR/herdr"
echo "Installed helpers: $BIN_DIR/nucleonic-{usage,titles,name,telemetry,launch,metrics}"

case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *)
    echo ""
    echo "Note: $BIN_DIR is not on your PATH yet. Add this to your ~/.zshrc or ~/.bashrc:"
    echo "  export PATH=\"$BIN_DIR:\$PATH\""
    ;;
esac

if [ "$SKIP_SETUP" -eq 0 ] && [ -t 0 ] && [ -t 1 ]; then
  exec "$LIB_DIR/herdr" setup
else
  echo "Run '$LIB_DIR/herdr setup' in a terminal (or '--defaults') to configure Nucleonic."
fi
