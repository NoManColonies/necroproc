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
dbus-daemon --session --address="unix:path=$seat/bus" --print-address \
    > "$seat/address" &
while [ ! -s "$seat/address" ]; do
    sleep 0.1
done
export DBUS_SESSION_BUS_ADDRESS="unix:path=$seat/bus"
printf "\n" | gnome-keyring-daemon --unlock --components=secrets \
    > /dev/null
rm -f "$seat/address"
