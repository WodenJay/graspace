#!/bin/bash
set -euo pipefail
cd "$1"
mkdir lib
# Resolve private dependencies without changing the environment of spawned shells.
for app in gsp-gui gsp-daemon; do
    if ! ldd "$app" > "../linked.txt"; then
        file "$app" | grep -Eq 'statically linked|static-pie linked'
        continue
    fi
    if grep 'not found' ../linked.txt; then exit 1; fi
    while read -r name arrow path rest; do
        [[ $arrow == '=>' && $path == /* ]] || continue
        case "$name" in
            libc.so.*|libm.so.*|libdl.so.*|libpthread.so.*|librt.so.*|libresolv.so.*|libgcc_s.so.*|libstdc++.so.*) continue ;;
        esac
        if [[ ! -e lib/$name ]]; then
            cp -L "$path" "lib/$name"
            pkg=$(dpkg-query -S "$path" 2>/dev/null || dpkg-query -S "$(realpath "$path")")
            cp -L "/usr/share/doc/${pkg%%:*}/copyright" "licenses/$name.txt"
            patchelf --set-rpath '$ORIGIN' "lib/$name"
        fi
    done < ../linked.txt
    patchelf --set-rpath '$ORIGIN/lib' "$app"
done
