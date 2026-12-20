# syntax=docker/dockerfile:1
# Build/test image of the Rust rewrite: Linux (x86_64-unknown-linux-gnu) and Windows (x86_64-pc-windows-gnu, mingw-w64 from Debian packages).
# Same pinned Rust base as the old project's dev image.
FROM rust:1.99.1-bookworm@sha256:48b7f435b8fc6378ce43b44f15e3a47fd8919b2825f835c39bd4bd3da50af5b8

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      # Windows cross toolchain (distribution packages) + tools for crypto crates that assemble/compile C
      gcc-mingw-w64-x86-64-posix g++-mingw-w64-x86-64-posix binutils-mingw-w64-x86-64 nasm cmake clang pkg-config \
      # Linux GUI (winit/glow) build + run dependencies
      libxkbcommon-dev libxkbcommon-x11-0 libwayland-dev libx11-dev libx11-xcb-dev libxcursor-dev libxrandr-dev libxi-dev \
      libxinerama-dev libgl1-mesa-dev libegl1-mesa-dev libfontconfig1-dev libgtk-3-dev \
      # software GPU for the egui_kittest snapshots (lavapipe) and a virtual display for smoke runs
      mesa-vulkan-drivers libvulkan1 libgl1-mesa-dri xvfb xauth \
      # fonts used only to copy the OFL files into rust/assets/fonts; ImageMagick for the pixel comparison
      fonts-noto-core fonts-jetbrains-mono imagemagick \
      git ca-certificates curl zip unzip sudo \
    && update-alternatives --set x86_64-w64-mingw32-gcc /usr/bin/x86_64-w64-mingw32-gcc-posix \
    && update-alternatives --set x86_64-w64-mingw32-g++ /usr/bin/x86_64-w64-mingw32-g++-posix \
    && rm -rf /var/lib/apt/lists/*

RUN rustup target add x86_64-pc-windows-gnu && rustup component add rustfmt clippy

# Tools live outside CARGO_HOME so that the cargo volume never shadows them.
ENV CARGO_INSTALL_ROOT=/opt/tools
RUN cargo install --locked cargo-audit cargo-deny && rm -rf /usr/local/cargo/registry

RUN useradd -m -s /bin/bash -u 1000 dev \
 && mkdir -p /build /home/dev/.cargo /work && chown -R dev:dev /build /home/dev /work
ENV PATH=/opt/tools/bin:$PATH \
    CARGO_HOME=/home/dev/.cargo \
    CARGO_TARGET_DIR=/build/target \
    CARGO_TERM_COLOR=never
USER dev
WORKDIR /work/rust
