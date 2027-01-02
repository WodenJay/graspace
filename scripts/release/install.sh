#!/bin/sh
set -eu
src=$(CDPATH='' cd "$(dirname "$0")" && pwd)
if [ -d "$src/Graspace.app" ]; then
    root="$HOME/Library/Application Support/Graspace/releases/@TAG@"
    link="$HOME/Applications/Graspace.app"
    target="$root/Graspace.app"
    bin="$target/Contents/MacOS"
else
    # ldd reports missing libraries and versions without starting the app.
    for app in gsp-gui gsp-daemon; do
        if ! linked=$(ldd "$src/$app" 2>&1) || printf '%s\n' "$linked" | grep -q 'not found'; then
            printf 'Graspace cannot run on this system. It needs x86-64 Linux with glibc 2.35 or later.\n' >&2
            printf '%s\n' "$linked" | grep 'not found' >&2
            exit 1
        fi
    done
    data=${XDG_DATA_HOME:-$HOME/.local/share}
    root="$data/graspace/releases/@TAG@"
    link="$HOME/.local/bin/graspace"
    target="$root/gsp-gui"
    bin=$root
    desktop="$data/applications/dev.graspace.desktop"
    icon="$data/icons/hicolor/512x512/apps/dev.graspace.png"
    case "$link" in
        *'
'*) printf 'Cannot create a launcher for a path containing a newline\n' >&2; exit 1 ;;
    esac
    mkdir -p "$(dirname "$desktop")" "$(dirname "$icon")"
fi
if [ -e "$link" ] && [ ! -L "$link" ]; then
    printf 'Cannot replace %s\n' "$link" >&2
    exit 1
fi
if [ -L "$root" ] || [ -L "$root/.graspace-installed" ] || [ -L "$root/graspace-files.txt" ]; then
    printf 'Cannot install through a link in %s\n' "$root" >&2
    exit 1
fi
mkdir -p "$(dirname "$root")" "$(dirname "$link")"
pin='@PIN@'
runtime="$(dirname "$root")/herdr-$pin"
if [ -n "$pin" ]; then
    if [ -L "$runtime" ]; then
        printf 'Cannot install through a link in %s\n' "$runtime" >&2
        exit 1
    elif [ ! -d "$runtime" ]; then
        stage=$(mktemp -d "$runtime.XXXXXX")
        trap 'rm -rf "$stage"' EXIT
        cp -R "$src/herdr/." "$stage/"
        mv "$stage" "$runtime"
    else
        # Check the package's own inventory, never paths from the destination.
        receipt="$runtime/.graspace-installed"
        if [ ! -f "$receipt" ]; then receipt="$runtime/graspace-files.txt"; fi
        [ ! -L "$receipt" ] && cmp -s "$src/herdr/graspace-files.txt" "$receipt" || exit 1
        tail -n +2 "$src/herdr/graspace-files.txt" | while IFS= read -r file; do
            [ ! -L "$runtime/$file" ] || exit 1
            if [ -d "$src/herdr/$file" ]; then
                [ -d "$runtime/$file" ] || exit 1
            else
                [ -f "$runtime/$file" ] && cmp -s "$src/herdr/$file" "$runtime/$file" || exit 1
            fi
        done
        [ -x "$runtime/herdr-core" ] || exit 1
    fi
fi
if [ ! -d "$root" ]; then
    stage=$(mktemp -d "$root.XXXXXX")
    trap 'rm -rf "$stage"' EXIT
    for item in "$src"/*; do
        if [ -n "$pin" ] && [ "$item" = "$src/herdr" ]; then continue; fi
        cp -R "$item" "$stage/"
    done
    mv "$stage" "$root"
fi
cd "$HOME"
# A reinstall must pass the same readiness check as a first upgrade.
if [ -f "$root/.graspace-installed" ] && [ ! -e "$root/graspace-files.txt" ]; then
    mv "$root/.graspace-installed" "$root/graspace-files.txt"
fi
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
if [ ! -d "$src/Graspace.app" ]; then
    # Graphical launchers need not inherit ~/.local/bin on PATH. Exec uses
    # desktop-entry escapes first, then quoted-argument escapes and field codes.
    executable=$(printf '%s' "$link" | sed 's/\\/\\\\\\\\/g; s/["$`]/\\\\&/g; s/%/%%/g')
    entry=$(mktemp "$desktop.XXXXXX")
    trap 'rm -f "$entry"' EXIT
    sed '/^Exec=/d' "$root/dev.graspace.desktop" > "$entry"
    printf 'Exec="%s"\n' "$executable" >> "$entry"
    chmod 644 "$entry"
    ln -sfn "$root/graspace.png" "$icon"
    mv -f "$entry" "$desktop"
fi
if [ -f "$root/graspace-files.txt" ]; then
    mv "$root/graspace-files.txt" "$root/.graspace-installed"
fi
if [ -n "$pin" ] && [ ! -e "$runtime/.graspace-installed" ]; then
    mv "$runtime/graspace-files.txt" "$runtime/.graspace-installed"
fi
printf 'Installed %s\n' "$link"
