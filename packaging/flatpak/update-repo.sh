#!/bin/bash
# Adds a version to the repository at flatpak.avocado.moe. Usage: update-repo.sh <bundle> <folder for the website>
# The website is the only copy of the repository, so it is downloaded first. The key that signs has to be in the keyring of gpg.
set -euo pipefail
bundle=$1 site=$2
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
url=${FLATPAK_SITE:-https://flatpak.avocado.moe}
repo=$site/repo
# Versions before the newest that stay
depth=2

# With another key, no copy of Avocado would accept the update
key=$(gpg --batch --with-colons --show-keys "$here/avocado.gpg" | awk -F: '$1 == "fpr" { print $10; exit }')
gpg --batch --list-secret-keys "$key" >/dev/null

mkdir -p "$site"
ostree init --repo="$repo" --mode=archive
# Only if there is none may a new one begin. Anything else that is wrong must not empty the one that is there
status=$(curl --silent --show-error --location --retry 5 --output /dev/null --write-out '%{http_code}' "$url/repo/config")
case $status in
    200)
        ostree remote add --repo="$repo" --gpg-import="$here/avocado.gpg" live "$url/repo/"
        refs=$(ostree remote refs --repo="$repo" live)
        for ref in $refs; do
            ostree pull --repo="$repo" --mirror --depth=$depth live "${ref#live:}"
        done
        ostree remote delete --repo="$repo" live
        ;;
    404) echo "There is no repository at $url yet" ;;
    *) echo "$url answers with $status" >&2; exit 1 ;;
esac

sign=(--gpg-sign="$key")
if [[ -n ${GNUPGHOME:-} ]]; then sign+=(--gpg-homedir="$GNUPGHOME"); fi
# The bundle knows nothing of the versions before it. So it is committed anew, as the one that follows them
new=$(mktemp -d)
trap 'rm -rf "$new"' EXIT
ostree init --repo="$new" --mode=archive
flatpak build-import-bundle --no-update-summary "$new" "$bundle"
flatpak build-commit-from "${sign[@]}" --no-update-summary --src-repo="$new" "$repo" app/moe.avocado.Avocado/x86_64/stable
flatpak build-update-repo "${sign[@]}" --title=Avocado --default-branch=stable --generate-static-deltas --prune --prune-depth=$depth "$repo"

public=$(base64 --wrap=0 "$here/avocado.gpg")
for file in "$here"/site/*.in; do
    sed "s|@KEY@|$public|" "$file" >"$site/$(basename "$file" .in)"
done
cp "$here/site/index.html" "$here/../../assets/icon.svg" "$site/"
ostree refs --repo="$repo"
du -sh "$site"
