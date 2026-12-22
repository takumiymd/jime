#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"

MODE="${1:---user}"
case "$MODE" in
    --user | --system) ;;
    *)
        echo "usage: $0 [--user | --system]" >&2
        exit 1
        ;;
esac

make model || echo "warning: could not download the Kanaformer model; installing without it" >&2
make all

if [ "$MODE" = "--system" ]; then
    sudo make install
else
    make install-user
    mkdir -p "$HOME/.config/environment.d"
    printf 'FCITX_ADDON_DIRS=%s/.local/lib/fcitx5:/usr/lib/fcitx5\n' "$HOME" > "$HOME/.config/environment.d/fcitx5-jime.conf"
fi

if pgrep -x fcitx5 >/dev/null 2>&1; then
    FCITX_ADDON_DIRS="$HOME/.local/lib/fcitx5:/usr/lib/fcitx5" fcitx5 -r -d >/dev/null 2>&1 || true
fi
