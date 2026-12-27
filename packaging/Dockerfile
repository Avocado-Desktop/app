# The oldest system that Avocado is built on. A program runs on this version of the C library and on all later ones.
FROM debian:11@sha256:6f519a81440354a85eb592c5f32109ab80605f6b892455983a6f618bf87fabe9
# Debian 11 has left the usual servers in part. The image names the day it was made from, and the snapshot of that day stays as it is
RUN sed -i -E 's/^deb /#off /; s/^# deb (http:\/\/snapshot)/deb [check-valid-until=no] \1/' /etc/apt/sources.list \
    && apt-get -o Acquire::Retries=5 update \
    && apt-get -o Acquire::Retries=5 install -y --no-install-recommends \
        build-essential ca-certificates cmake curl git nasm ninja-build perl pkg-config python3-jinja2 python3-pip squashfs-tools xz-utils \
        libasound2-dev libfontconfig-dev libwayland-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev \
    && rm -rf /var/lib/apt/lists/*
RUN pip3 install --no-cache-dir meson==1.7.2
ENV RUSTUP_HOME=/opt/rustup PATH=/opt/cargo/bin:$PATH
RUN curl -sSf --proto '=https' https://sh.rustup.rs | CARGO_HOME=/opt/cargo sh -s -- -y --no-modify-path --profile minimal --default-toolchain 1.100.1
