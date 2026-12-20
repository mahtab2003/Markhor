# Markhor mac-style bash (v0.0.10) — used ONLY via
# `bash --rcfile` from the markhor-terminal launcher inside an Markhor
# session. The user's own ~/.bashrc is sourced first and never
# modified; this file only styles the session terminal.
[ -f /etc/bash.bashrc ] && . /etc/bash.bashrc
[ -f "$HOME/.bashrc" ] && . "$HOME/.bashrc"

# macOS-style greeting: "Last login: Wed Dec  9 16:05:08 on ttys003"
__markhor_tty=$(tty 2>/dev/null); __markhor_tty=${__markhor_tty#/dev/}
case "$__markhor_tty" in
    pts/*) __markhor_tty="ttys$(printf '%03d' "${__markhor_tty#pts/}")" ;;
    tty*) : ;;
    *) __markhor_tty="ttys000" ;;
esac
echo "Last login: $(date '+%a %b %e %H:%M:%S') on $__markhor_tty"
unset __markhor_tty

# macOS zsh-style prompt: name@host dir %
PS1='\u@\h \W % '

# Window/tab title = current folder (was "Terminal -" / "Untitled").
__markhor_title() { printf '\033]0;%s\007' "$(basename "$PWD")"; }
case "$PROMPT_COMMAND" in *__markhor_title*) ;; *) PROMPT_COMMAND="__markhor_title${PROMPT_COMMAND:+;$PROMPT_COMMAND}" ;; esac
__markhor_title
