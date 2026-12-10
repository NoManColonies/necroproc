# The file's own table of contents: bare `just` renders the list.
default:
    @just --list

# Install necroproc for this machine — native-CPU codegen, inline so the flag never leaks.
install:
    RUSTFLAGS="-C target-cpu=native" cargo install --path . --bin necroproc

# Run the repo's internal test spirit — any args ride through.
poltergeist *args:
    cargo run --bin poltergeist -- {{args}}

# Record the demo tapes: vhs renders every tape to WebM (25fps), and
# img2webp packs the lossless WebP the README embeds. The splash clip
# trims to 300 frames — exactly three of the sweep's 100-frame
# periods (the card's perimeter / 3 cells a beat / 100ms a frame at
# the tape's 25fps) — so the loop seam lands shade on shade, and the
# clip is the splash alone: the boot typing and the dismissal are
# hidden in the tape. The WebM intermediates never land.
record:
    #!/bin/sh
    set -e
    vhs tapes/*.tape
    tmp=$(mktemp -d)
    ffmpeg -y -loglevel error -ss 1.2 -i docs/assets/demo-splash.webm -frames:v 200 "$tmp/splash-%04d.png"
    img2webp -lossless -d 40 -loop 0 -o docs/assets/demo-splash.webp "$tmp"/splash-*.png
    rm docs/assets/demo-splash.webm
    for f in docs/assets/demo-*.webm; do
        [ -e "$f" ] || continue
        ffmpeg -y -loglevel error -i "$f" "$tmp/clip-%04d.png"
        img2webp -lossless -d 40 -loop 0 -o "${f%.webm}.webp" "$tmp"/clip-*.png
        rm "$f"
    done
    rm -rf "$tmp"
