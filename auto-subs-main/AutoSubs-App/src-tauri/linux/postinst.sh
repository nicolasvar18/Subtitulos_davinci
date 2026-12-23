#!/bin/sh
# deb/rpm hook after installing the package. Puts the script in the DaVinci Resolve folder
# of everyone who has opened Resolve, so that it is in the menu before the app is opened
# for the first time. The app writes the same file when it starts. From the folder for
# everybody, /opt/resolve, it would be in the menu twice.
#
# AutoSubs 3.10.0 left a startup scriptlib there: it runs the bridge via fusion:Execute and
# breaks Fusion's scripted controls for the whole Resolve session.
#
# Each user does it, not root: with a link in their folder they could make root write
# anywhere. Never fail the install.
getent passwd | while IFS=: read -r name _ _ _ _ home _; do
    support="$home/.local/share/DaVinciResolve"
    [ -n "$home" ] && [ -d "$support" ] || continue
    runuser -u "$name" -- sh -c '
        rm -f "$1/AutoSubs.scriptlib"
        mkdir -p "$1/Utility" && cp /usr/lib/autosubs/AutoSubs.lua "$1/Utility/AutoSubs.lua"
    ' sh "$support/Fusion/Scripts" </dev/null >/dev/null 2>&1
done
exit 0
