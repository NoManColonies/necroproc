# The rig's image: the Debian rust base, plus the one fact it lacks —
# a non-root user. The gate argued for `build` over `image`+post-create
# exactly here: the user must exist at container creation (the door
# execs as them), and chowning the toolchain homes at BUILD time means
# the named volumes initialize rust-owned on first mount — no chown
# dance, ever. The container still STARTS as root (no USER directive —
# the post-create chowns the fresh `target` volume), and every exec
# face drops to `rust` via `remoteUser`.
FROM rust:1.100.1-bookworm

# 1000: the Linux convention. The runtime's bind mapping presents the
# workspace as owned by the container's own uid, so this user writes
# source files natively; the named volumes match the uid forever.
RUN groupadd -g 1000 rust && useradd -m -u 1000 -g rust -s /bin/bash rust

# The toolchain homes are the volumes' seed content: rust-owned at
# first mount, because the image's own directories are.
RUN chown -R rust:rust /usr/local/cargo /usr/local/rustup
