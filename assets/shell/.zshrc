# Markhor mac-style zsh (v0.0.10) — used ONLY via ZDOTDIR pointing
# here from the markhor-terminal launcher inside an Markhor session.
# The user's own ~/.zshrc is sourced first and never modified.
[ -f "$HOME/.zshrc" ] && . "$HOME/.zshrc"

# History must persist (audit S13-074: HISTFILE was empty under
# ZDOTDIR, so nothing was ever saved). Respect a user's own
# settings from ~/.zshrc; fill only what is missing.
: ${HISTFILE:=$HOME/.zsh_history}
(( HISTSIZE < 1000 )) && HISTSIZE=10000
(( SAVEHIST < 1000 )) && SAVEHIST=10000
setopt APPEND_HISTORY SHARE_HISTORY HIST_IGNORE_DUPS HIST_IGNORE_SPACE

# macOS-style greeting: "Last login: Wed Dec  9 16:05:08 on ttys003"
# (tty is /dev/pts/3 — basename alone lost the pts/ and every
# window claimed ttys000).
__markhor_tty=$(tty 2>/dev/null); __markhor_tty=${__markhor_tty#/dev/}
case "$__markhor_tty" in
    pts/*) __markhor_tty="ttys$(printf '%03d' "${__markhor_tty#pts/}")" ;;
    tty*)  : ;;
    *) __markhor_tty="ttys000" ;;
esac
echo "Last login: $(date '+%a %b %e %H:%M:%S') on $__markhor_tty"
unset __markhor_tty

# macOS default prompt: name@host dir %
PROMPT='%n@%m %1~ %% '

# Window/tab title = current folder (was "Terminal -" / "Untitled").
__markhor_title() { print -Pn '\e]0;%1~\a' }
autoload -Uz add-zsh-hook 2>/dev/null && add-zsh-hook precmd __markhor_title
__markhor_title
