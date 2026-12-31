#!/bin/sh
set -eu
src=$(CDPATH='' cd "$(dirname "$0")" && pwd)
if [ -d "$src/Graspace.app" ]; then
    root="$HOME/Library/Application Support/Graspace/releases/@TAG@"
    link="$HOME/Applications/Graspace.app"
    target="$root/Graspace.app"
    bin="$target/Contents/MacOS"
else
    root="${XDG_DATA_HOME:-$HOME/.local/share}/graspace/releases/@TAG@"
    link="$HOME/.local/bin/graspace"
    target="$root/gsp-gui"
    bin=$root
fi
if [ -e "$link" ] && [ ! -L "$link" ]; then
    printf 'Cannot replace %s\n' "$link" >&2
    exit 1
fi
mkdir -p "$(dirname "$root")" "$(dirname "$link")"
if [ ! -d "$root" ]; then
    stage=$(mktemp -d "$root.XXXXXX")
    trap 'rm -rf "$stage"' EXIT
    cp -R "$src/." "$stage/"
    mv "$stage" "$root"
fi
cd "$HOME"
if [ -L "$link" ]; then
    previous=$(readlink "$link")
    if [ -d "$src/Graspace.app" ]; then
        daemon="$previous/Contents/MacOS/gsp-daemon"
    else
        daemon="$(dirname "$previous")/gsp-daemon"
    fi
    if [ -x "$daemon" ]; then
        "$bin/gsp-daemon" --upgrade "$daemon"
    fi
fi
# Keep the active release reachable until the replacement answers.
ln -sfn "$target" "$link"
printf 'Installed %s\n' "$link"
