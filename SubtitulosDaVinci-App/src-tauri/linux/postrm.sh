#!/bin/sh
# deb/rpm hook after removing the package. The package manager deletes its own
# files; this deletes the copies that the app made for each user, so that
# DaVinci Resolve doesn't keep a script without its app. Models, settings and
# transcripts stay. Never fail the removal.
case "$1" in
    # rpm: versions left. deb: what is going on.
    0 | remove | purge) ;;
    *) exit 0 ;;
esac
getent passwd | while IFS=: read -r _ _ _ _ _ home _; do
    [ -n "$home" ] || continue
    rm -f "$home/.local/share/DaVinciResolve/Fusion/Scripts/Utility/SubtitulosDaVinci.lua" \
        "$home/.config/autostart/com.subtitulosdavinci.resolve-launcher.desktop" 2>/dev/null
done
# rpm deletes the files of a package, and leaves the folders it was not told about.
delete_empty() {
    [ -d "$1" ] && [ ! -L "$1" ] || return 0
    for inside in "$1"/*; do
        delete_empty "$inside"
    done
    rmdir "$1" 2>/dev/null
}
delete_empty /usr/lib/SubtitulosDaVinci
delete_empty /usr/lib/subtitulos-davinci
exit 0
