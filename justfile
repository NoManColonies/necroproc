# The file's own table of contents: bare `just` renders the list.
# The container door's nvm breath: the CLI rides the node the
# committed .nvmrc pins (the version is node's alone — the product
# grows no node dependency).
_nvm := ". \"$HOME/.nvm/nvm.sh\" && nvm use >/dev/null"

default:
    @just --list

# Bring the rig up by hand (`devcontainer exec` auto-starts it when it
# is down, so this is never a prerequisite — it is the front door).
dev:
    {{_nvm}} && exec devcontainer up --workspace-folder "$PWD"

# The ONLY cargo door: every cargo invocation rides the container (the
# gates, the schema regen, the item-work builds — same commands, new
# seat). `just cargo test --lib`, `just cargo +nightly fmt`. The env
# law: the container env is the image's + the rig's containerEnv — the
# CLI forwards NO host env — plus exactly the host's NECROPROC_*
# namespace (our knob: NECROPROC_DAEMON_LOG_DIR and friends), passed by
# name. Space-free by house law (our own namespace and our own args —
# just hands the recipe's args over by interpolation, unquoted).
cargo *args:
    #!/bin/sh
    set -e
    . "$HOME/.nvm/nvm.sh" && nvm use >/dev/null
    remote_env=""
    for kv in $(env | grep '^NECROPROC_' || true); do
        remote_env="$remote_env --remote-env=$kv"
    done
    exec devcontainer exec $remote_env --workspace-folder "$PWD" cargo {{args}}

# Install necroproc for this machine — the other host-native build
# runs on the macOS release runners, with both native knobs unset
# (the ruling: the tree's faces ride the container, but a container
# build is a Linux ELF and the host's own consumers cannot execute it —
# the recording rig spawns necroproc as a macOS process, and the
# user's TUI session runs host-native). Native-CPU codegen, inline so
# the flag never leaks; necroproc onto your PATH. The engine's C
# library follows the same law: `LIBGHOSTTY_VT_SYS_CPU=native` beside
# the flag (the sys crate defaults to Zig's `baseline` — built to run
# anywhere, slower here). That build wants Zig 0.17.1 on the host's
# PATH — the one tool the host must carry itself (the official
# tarball; docs/development.md, Toolchain).
install:
    RUSTFLAGS="-C target-cpu=native" LIBGHOSTTY_VT_SYS_CPU=native cargo +stable install --path . --bin necroproc

# Run the repo's internal test spirit — any args ride through. The
# same env law as the cargo door: the host's NECROPROC_* namespace
# rides along, nothing else.
poltergeist *args:
    #!/bin/sh
    set -e
    . "$HOME/.nvm/nvm.sh" && nvm use >/dev/null
    remote_env=""
    for kv in $(env | grep '^NECROPROC_' || true); do
        remote_env="$remote_env --remote-env=$kv"
    done
    exec devcontainer exec $remote_env --workspace-folder "$PWD" cargo run --bin poltergeist -- {{args}}

# The rig keychain's remedy — the words the `Unavailable` voice
# names. THE WORLD GETS REBUILT, not just re-unlocked: a plain
# `docker restart` skips `postStartCommand` (the CLI recreates on an
# IMAGE change only), so the bus can be GONE with its socket left
# stale — and an unlock with no bus to connect to is a silent
# nothing (proven by the Connection-refused morning of 2026-12-18:
# every store client rode cargo into `Failed to connect to socket`,
# and the old recipe fixed nothing). The kill is TARGETED — the
# world's own bus path rides the pattern, so a test's private bus
# never meets it — and bracketed: `pkill -f` reads FULL command
# lines, so a plain pattern matches the very shell carrying it —
# the shell dies mid-recipe, exit 143 (the pkill self-match law).
# The keyring follows its bus down; the init script then rebuilds
# the pair in the order law (the seat, the stale socket removed,
# the bus, the unlock as its FIRST client) and returns.
keyring-unlock:
    #!/bin/sh
    set -e
    . "$HOME/.nvm/nvm.sh" && nvm use >/dev/null
    # THE KILL IS TARGETED: the world's own bus path rides the
    # pattern, so a test's private bus never meets it — and the
    # bracketed `[d]` defeats the self-match (the plain pattern
    # self-kills the shell, exit 143). The keyring follows its bus
    # down.
    devcontainer exec --workspace-folder "$PWD" sh -c \
        'pkill -f "[d]bus-daemon --session --address=unix:path=/home/rust/.cache/necroproc-keyring" || true'
    # THE REBUILD, NOT JUST AN UNLOCK: a plain `docker restart` skips
    # `postStartCommand` (the CLI recreates on an IMAGE change only),
    # so the bus can be GONE with its socket left stale — and an
    # unlock with no bus to connect to is a silent nothing (proven by
    # the Connection-refused morning of 2026-12-18, when the recipe
    # fixed nothing and every store client rode cargo into `Failed to
    # connect to socket`). The init script IS the repair: the seat,
    # the stale socket removed, the bus started, the unlock as the
    # bus's FIRST client (the order law), a return. The exec's stdin
    # detaches: the exec face attaches streams, and the remedy never
    # waits on one.
    exec devcontainer exec --workspace-folder "$PWD" \
        /usr/local/bin/necroproc-rig-init.sh < /dev/null

# Record the demo tapes: vhs renders every tape to WebM (25fps), and
# img2webp packs the lossless WebP the README embeds. The logo tape
# is the exception: the splash is the whole clip, so its WebM is cut
# to ONE settled frame — docs/assets/logo.png, a beat in (the word
# now tears on its schedule, so the automatic still can land on a
# torn frame — the band is part of the look) — while the four demo
# tapes keep the loop pipeline; the clip is the splash alone (the
# README's opening logo): the boot typing and the dismissal are
# hidden in the tape. After the takes, every tape's private daemon
# gets the pid-file SIGINT (a graceful shutdown proven to land even
# where the verb's reply lies), so a recording never strands a
# daemon. The WebM intermediates never land.
record:
    #!/bin/sh
    set -e
    # The tapes speak to the HOST binary (`just install`'s artifact —
    # the one host-native cargo face; the container's build is a Linux
    # ELF no macOS process can execute).
    for f in tapes/*.tape; do
        vhs "$f"
    done
    for home in $(grep -h 'Env HOME' tapes/*.tape | sed 's/.*"\(.*\)"/\1/' | sort -u); do
        [ -f "$home/.necroproc/tape-recording.pid" ] || continue
        kill -INT "$(cat "$home/.necroproc/tape-recording.pid")" 2>/dev/null || true
    done
    sleep 2
    tmp=$(mktemp -d)
    for f in docs/assets/*.webm; do
        [ -e "$f" ] || continue
        if [ "${f##*/}" = "logo.webm" ]; then
            # The splash's word is the still's whole subject: one
            # settled frame is the logo, cut a beat in (the first
            # frames ride the boot) — though the word now tears on
            # its schedule, so the still can land mid-tear, the band
            # part of the look.
            ffmpeg -y -loglevel error -ss 1.2 -i "$f" -frames:v 1 \
                docs/assets/logo.png
        else
            ffmpeg -y -loglevel error -i "$f" "$tmp/clip-%04d.png"
            img2webp -lossless -d 40 -loop 0 -o "${f%.webm}.webp" "$tmp"/clip-*.png
        fi
        rm "$f"
    done
    rm -rf "$tmp"
