#!/bin/bash
# Builds target/flatpak/Avocado-x86_64.flatpak from what packaging/build.sh has built. Needs flatpak-builder, and the internet.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
here=packaging/flatpak out=target/flatpak
rm -rf $out/repo
mkdir -p $out
flatpak-builder --user --install-deps-from=flathub --force-clean --disable-rofiles-fuse --default-branch=stable \
    --state-dir=$out/state --repo=$out/repo $out/build $here/moe.avocado.Avocado.yml
# It knows the repository, so whoever installs this file gets updates, too
flatpak build-bundle --repo-url=https://flatpak.avocado.moe/repo/ --gpg-keys=$here/avocado.gpg \
    --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
    $out/repo $out/Avocado-x86_64.flatpak moe.avocado.Avocado stable
ls -l $out/Avocado-x86_64.flatpak
