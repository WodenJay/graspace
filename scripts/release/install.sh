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
ln -sfn "$target" "$link"
cd "$HOME"
"$bin/gsp-daemon" --upgrade
printf 'Installed %s\n' "$link"
