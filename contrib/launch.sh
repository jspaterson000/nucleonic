# Shared launch steps for the `nucleonic` command. Installed to ~/.local/lib/nucleonic.
# `nucleonic update` replaces this file. Put personal settings in ~/.config/nucleonic/env.

# Show provider logos only where the terminal maps them to the Nucleonic Icons font.
# Other terminals show plain symbols, never empty boxes.
if [ -z "${NUCLEONIC_CUSTOM_ICONS:-}" ]; then
  case "${TERM_PROGRAM:-}" in
    iTerm.app)
      if [ "${ITERM_PROFILE:-}" = "Nucleonic" ]; then
        export NUCLEONIC_CUSTOM_ICONS=1
      fi
      ;;
    ghostty)
      if grep -qs '^[[:space:]]*font-codepoint-map.*U+F5002' \
        "${XDG_CONFIG_HOME:-$HOME/.config}/ghostty/config" \
        "${XDG_CONFIG_HOME:-$HOME/.config}/ghostty/config.ghostty" \
        "$HOME/Library/Application Support/com.mitchellh.ghostty/config" \
        "$HOME/Library/Application Support/com.mitchellh.ghostty/config.ghostty"; then
        export NUCLEONIC_CUSTOM_ICONS=1
      fi
      ;;
  esac
fi

if [ -r "$HOME/.config/nucleonic/env" ]; then
  set -a
  . "$HOME/.config/nucleonic/env"
  set +a
fi

if [ -n "${NUCLEONIC_USAGE_PROVIDERS:-}" ] && [ -z "${NUCLEONIC_USAGE_COMMAND:-}" ] &&
  [ -x "$HOME/.local/bin/nucleonic-usage" ]; then
  export NUCLEONIC_USAGE_COMMAND="$HOME/.local/bin/nucleonic-usage"
fi

# Live titles: starts one background copy, and only when the interface opens.
if [ "$#" -eq 0 ] && [ -x "$HOME/.local/bin/nucleonic-titles" ]; then
  "$HOME/.local/bin/nucleonic-titles" --ensure >/dev/null 2>&1 || true
fi
