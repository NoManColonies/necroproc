# The rig's image: the Debian rust base, plus the one fact it lacks —
# a non-root user. The gate argued for `build` over `image`+post-create
# exactly here: the user must exist at container creation (the door
# execs as them). The toolchain homes ride the workspace
# (devcontainer.json's containerEnv) — the image's own copies stay
# rust-owned for the un-mounted face, and no named volume seeds from
# this image anymore. The container still STARTS as root (no USER
# directive — the post-create chowns the fresh `target` volume), and
# every exec face drops to `rust` via `remoteUser`.
FROM rust:1.100.1-bookworm

# 1000: the Linux convention. The runtime's bind mapping presents the
# workspace as owned by the container's own uid, so this user writes
# source files natively; the named volumes match the uid forever.
RUN groupadd -g 1000 rust && useradd -m -u 1000 -g rust -s /bin/bash rust

# The image's own toolchain homes stay rust-owned for the un-mounted
# face only: BOTH homes ride the workspace now (CARGO_HOME and
# RUSTUP_HOME in devcontainer.json's containerEnv — the dirs arrive
# with the workspace's ownership, the initialize's seed runs
# host-side as the host user), and no named volume seeds from this
# image anymore. The proxies at `/usr/local/cargo/bin` keep their
# PATH seat and dispatch into the workspace rustup home.
RUN chown -R rust:rust /usr/local/cargo /usr/local/rustup

# The rustup proxies are NOT copied to /usr/local/bin here: the cargo
# home lives inside the workspace (`CARGO_HOME` in devcontainer.json's
# containerEnv) and the initializeCommand seeds its `bin/` from this
# image at every `up`. A stray rustup on a second PATH seat would
# only mask the seed's failure with the worse `rustup is not
# installed` error. This image's own `/usr/local/cargo/bin` keeps its
# PATH seat — the proxies run from there and dispatch through
# RUSTUP_HOME, writing their shims into the workspace cargo home.

# The Secret Service — the rig's keychain (131): the `secret` verbs
# and the daemon's reads speak the freedesktop Secret Service, and
# the recipe is headless: the container's own start command
# (devcontainer.json's overrideCommand) raises a session bus and
# unlocks gnome-keyring against a blank password as the bus's first
# client — no display, no XDG_RUNTIME_DIR. `--no-install-recommends`
# holds the stack to the two packages the recipe names; the lists
# clean behind the install.
RUN apt-get update \
    && apt-get install -y --no-install-recommends dbus gnome-keyring \
    && rm -rf /var/lib/apt/lists/*

# The start command: one session bus, the unlock in the bus's
# first-client seat, then the long sleep. Executable at the fixed
# seat the committed overrideCommand names.
COPY necroproc-rig-init.sh /usr/local/bin/necroproc-rig-init.sh
RUN chmod 0755 /usr/local/bin/necroproc-rig-init.sh

# Zig 0.17.1 — the build tool of libghostty-vt, the daemon's terminal
# engine: the `libghostty-vt-sys` crate's build script compiles the
# engine's release source with the `zig` on PATH, and the engine's own
# check (`src/build/zig.zig`) demands the same major AND minor — 0.17,
# patch 0 or later — so any other Zig is refused before a file
# compiles. (Zig 0.15, the line the binding's released crates still
# build on, is not an option: its linker cannot match the .tbd files of
# the Xcode 26.4+ SDKs, and its build cannot run on such a host at
# all.) The official aarch64-linux tarball, its published sha256
# checked (ziglang.org/download/index.json); the version and the hash
# move together, at a seal. Linked into /usr/local/bin — on PATH for
# every exec face. The tarball is aarch64 alone: a build on any other
# arch stops here, in words, instead of at an exec-format error three
# layers down. Zig's package cache rides the cargo-home volume, not the
# `rust` user's home: the rig's `ZIG_GLOBAL_CACHE_DIR`
# (devcontainer.json) names the seat — the only way to move it, since
# 0.17 dropped the flag — so a recreated container builds from the
# packages it already fetched.
ARG ZIG_VERSION=0.17.1
ARG ZIG_SHA256=a1546d5646eb184437918d6635ca6b762a0e889eac09cef720ee7a1ed3fe7795
RUN uname -m | grep -qx aarch64 \
        || { echo "the rig's Zig tarball is aarch64-linux: build the image on arm64" >&2; exit 1; } \
    && curl -fsSL "https://ziglang.org/download/${ZIG_VERSION}/zig-aarch64-linux-${ZIG_VERSION}.tar.xz" \
        -o /tmp/zig.tar.xz \
    && echo "${ZIG_SHA256}  /tmp/zig.tar.xz" | sha256sum -c - \
    && tar -xJf /tmp/zig.tar.xz -C /usr/local \
    && mv "/usr/local/zig-aarch64-linux-${ZIG_VERSION}" /usr/local/zig \
    && ln -s /usr/local/zig/zig /usr/local/bin/zig \
    && rm /tmp/zig.tar.xz
