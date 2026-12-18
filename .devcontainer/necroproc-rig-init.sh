#!/bin/sh
# The rig's start script (postStartCommand — it runs at EVERY
# successful start, as the remote user, and must RETURN: the
# container's own command is the CLI's keep-alive, and the daemons
# outlive this script — the bus is daemonized, and the keyring
# follows its bus, not its parent). It raises the session bus the
# Secret Service speaks on and unlocks the keyring as the bus's
# FIRST client (the order law — a client before the unlock is
# D-Bus-activated into a locked daemon, and the later unlock spawns
# a rival that never owns the name). A stale socket from a dead bus
# is removed first, and the seat is created here, as rust: nothing
# under the home is ever root-owned (a root-made ~/.cache refuses
# the keyring's control socket, and the daemon never owns its name).
set -e
seat=/home/rust/.cache/necroproc-keyring
mkdir -p "$seat"
rm -f "$seat/bus"
# THE CHILDREN DETACH: an invocation face attaches streams (a
# `docker exec -i` remedy does), and a child holding one open holds
# the CALLER forever — docker waits for the streams after the
# command exits, and the bus never closes them. Every child's
# stdin/stdout/stderr point away from the caller's: the bus speaks
# its address to the file alone, the keyring speaks to nothing.
dbus-daemon --session --address="unix:path=$seat/bus" --print-address \
    < /dev/null > "$seat/address" 2>/dev/null &
while [ ! -s "$seat/address" ]; do
    sleep 0.1
done
export DBUS_SESSION_BUS_ADDRESS="unix:path=$seat/bus"
# THE PIPE IS THE FEED: the blank password rides the client's stdin
# — no stdin redirect here, or the feed is overridden with /dev/null
# and the collection stays locked (the "unlock prompt was dismissed"
# morning of 2026-12-18). The spawned daemon inherits the client's
# silenced stdout/stderr, so nothing of the world holds the caller's
# streams.
printf "\n" | gnome-keyring-daemon --unlock --components=secrets \
    > /dev/null 2>&1
rm -f "$seat/address"
