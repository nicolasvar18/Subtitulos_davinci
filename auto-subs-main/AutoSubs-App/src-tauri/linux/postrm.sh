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
    rm -f "$home/.local/share/DaVinciResolve/Fusion/Scripts/Utility/AutoSubs.lua" \
        "$home/.config/autostart/com.autosubs.resolve-launcher.desktop" 2>/dev/null
done
exit 0
