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

# iTerm: use the Nucleonic profile (logos, Cmd and Option shortcuts) while the interface is
# open, then return the tab to its own profile. iTerm asks for permission the first time, and
# the switch works from the next start. NUCLEONIC_KEEP_ITERM_PROFILE=1 turns this off.
if [ "$#" -eq 0 ] && [ "${TERM_PROGRAM:-}" = iTerm.app ] && [ -t 1 ] &&
  [ "${ITERM_PROFILE:-Nucleonic}" != Nucleonic ] &&
  [ -z "${NUCLEONIC_KEEP_ITERM_PROFILE:-}${HERDR_ENV:-}${SSH_CONNECTION:-}" ] &&
  [ -r "$HOME/Library/Application Support/iTerm2/DynamicProfiles/nucleonic.json" ]; then
  case "$(defaults read com.googlecode.iterm2 PreventEscapeSequenceFromChangingProfile 2>/dev/null)" in
    0)
      nucleonic_profile=$ITERM_PROFILE
      nucleonic_status=0
      printf '\033]1337;SetProfile=Nucleonic\007'
      ITERM_PROFILE=Nucleonic "$0" || nucleonic_status=$?
      # The default profile first, in case the original one was renamed.
      printf '\033]1337;SetProfile=\007\033]1337;SetProfile=%s\007' "$nucleonic_profile"
      exit "$nucleonic_status"
      ;;
    1) ;;
    *) printf '\033]1337;SetProfile=Nucleonic\007' ;;
  esac
fi

# Live titles: starts one background copy, and only when the interface opens.
if [ "$#" -eq 0 ] && [ -x "$HOME/.local/bin/nucleonic-titles" ]; then
  "$HOME/.local/bin/nucleonic-titles" --ensure >/dev/null 2>&1 || true
fi
