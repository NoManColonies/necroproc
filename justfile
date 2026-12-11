# The file's own table of contents: bare `just` renders the list.
default:
    @just --list

# Install necroproc for this machine — native-CPU codegen, inline so the flag never leaks.
install:
    RUSTFLAGS="-C target-cpu=native" cargo +stable install --path . --bin necroproc

# Run the repo's internal test spirit — any args ride through.
poltergeist *args:
    cargo +stable run --bin poltergeist -- {{args}}

# Record the demo tapes: vhs renders every tape to WebM (25fps), and
# img2webp packs the lossless WebP the README embeds. The logo clip
# trims to 200 frames — two of the sweep's 100-frame periods (the
# card's perimeter / 3 cells a beat / 100ms a frame at the tape's
# 25fps) — so the loop seam lands shade on shade; the clip is the
# splash alone (the README's opening logo): the boot typing and the
# dismissal are hidden in the tape. After the takes, every tape's
# private daemon gets the pid-file SIGINT (a graceful shutdown proven
# to land even where the verb's reply lies), so a recording never
# strands a daemon. The WebM intermediates never land.
record:
    #!/bin/sh
    set -e
    for f in tapes/*tape; do
        vhs "$f"
    done
    for home in $(grep -h 'Env HOME' tapes/*.tape | sed 's/.*"\(.*\)"/\1/' | sort -u); do
        [ -f "$home/.necroproc/tape-recording.pid" ] || continue
        kill -INT "$(cat "$home/.necroproc/tape-recording.pid")" 2>/dev/null || true
    done
    sleep 2
    tmp=$(mktemp -d)
    for f in docs/assets/demo-*.webm; do
        [ -e "$f" ] || continue
        ffmpeg -y -loglevel error -i "$f" "$tmp/clip-%04d.png"
        img2webp -lossless -d 40 -loop 0 -o "${f%.webm}.webp" "$tmp"/clip-*.png
        rm "$f"
    done
    rm -rf "$tmp"
