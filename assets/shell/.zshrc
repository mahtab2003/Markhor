# Markhor mac-style zsh (v0.0.10) — used ONLY via ZDOTDIR pointing
# here from the markhor-terminal launcher inside an Markhor session.
# The user's own ~/.zshrc is sourced first and never modified.
[ -f "$HOME/.zshrc" ] && . "$HOME/.zshrc"

# macOS-style greeting: "Last login: Wed Dec  9 16:05:08 on ttys003"
__markhor_tty=$(basename "$(tty 2>/dev/null)" 2>/dev/null)
case "$__markhor_tty" in
    pts/*) __markhor_tty="ttys$(printf '%03d' "${__markhor_tty#pts/}")" ;;
    *) __markhor_tty="ttys000" ;;
esac
echo "Last login: $(date '+%a %b %e %H:%M:%S') on $__markhor_tty"
unset __markhor_tty

# macOS default prompt: name@host dir %
PROMPT='%n@%m %1~ %% '
