#!/bin/sh
# Per-user installation, including on desktops that do not put ~/.local/bin on PATH.
set -eu
cd "$(dirname "$0")"
data=${XDG_DATA_HOME:-"$HOME/.local/share"}
case "$data" in
    /*) ;;
    *) echo 'Use an absolute XDG_DATA_HOME.' >&2; exit 1 ;;
esac
case "$data" in
    *['"\$`%']*|*'
'*) echo 'Unsupported character in data directory.' >&2; exit 1 ;;
esac
app="$data/applications/smooth-task-view.desktop"
exe="$data/smooth-task-view/smooth-task-view"
icon="$data/icons/hicolor/scalable/apps/smooth-task-view.svg"
case ${1:-install} in
    install)
        install -Dm755 smooth-task-view "$exe"
        install -Dm644 smooth-task-view.svg "$icon"
        install -d "$data/applications"
        {
            grep -v '^Exec=' smooth-task-view.desktop
            printf 'Exec="%s"\n' "$exe"
        } > "$app"
        echo "Installed Smooth Task View. Pin it from the applications menu." ;;
    uninstall)
        rm -f -- "$app" "$exe" "$icon"
        rmdir -- "$data/smooth-task-view" 2>/dev/null || :
        echo "Removed Smooth Task View." ;;
    *) echo 'Usage: sh install.sh [install|uninstall]' >&2; exit 2 ;;
esac
