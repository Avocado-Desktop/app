#!/bin/bash
# Builds target/flatpak/Avocado-x86_64.flatpak from what packaging/build.sh has built. Needs flatpak-builder, and the runtime and SDK of the manifest.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
here=packaging/flatpak out=target/flatpak
rm -rf $out/repo
mkdir -p $out
flatpak-builder --force-clean --disable-rofiles-fuse --default-branch=stable \
    --state-dir=$out/state --repo=$out/repo $out/build $here/moe.avocado.Avocado.yml
# It isn't signed before it gets into the repository. So it can't name that one: Flatpak would refuse to install it
flatpak build-bundle --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
    $out/repo $out/Avocado-x86_64.flatpak moe.avocado.Avocado stable
ls -l $out/Avocado-x86_64.flatpak
