#!/bin/bash
# Builds target/appimage/Avocado-<architecture>.AppImage in a container. Needs Docker, and the internet.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
# Apart from the usual builds, whose libmpv needs the C library of this system
out=$PWD/target/appimage
mkdir -p "$out/home"
docker build --tag avocado-build packaging
docker run --rm --user "$(id -u):$(id -g)" --env HOME=/source/target/home --env CARGO_HOME=/source/target/home/cargo \
    --volume "$PWD:/source:ro" --volume "$out:/source/target" --workdir /source avocado-build packaging/inside.sh
