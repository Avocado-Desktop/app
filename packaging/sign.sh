#!/bin/bash
# Writes the list that running copies of Avocado look at, and signs it. Usage: sign.sh <version> <folder with the AppImage>
# The private key comes from the variable UPDATE_KEY, as PEM.
set -euo pipefail
version=$1 folder=$2
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
key=$(mktemp)
trap 'rm -f "$key"' EXIT
printf '%s\n' "$UPDATE_KEY" >"$key"
# With another key, no copy would accept the update
openssl pkey -in "$key" -pubout -outform DER | tail -c 32 | cmp - "$here/update-key.pub"

file=$folder/Avocado-x86_64.AppImage
python3 - "$version" "$(sha256sum "$file" | cut -d' ' -f1)" "$(stat -c %s "$file")" >"$folder/latest.json" <<'PYTHON'
import json, sys
version, sha256, size = sys.argv[1:]
url = f"https://github.com/Avocado-Desktop/app/releases/download/v{version}/Avocado-x86_64.AppImage"
print(json.dumps({"version": version, "files": {"x86_64": {"url": url, "sha256": sha256, "size": int(size)}}}, indent=2))
PYTHON
openssl pkeyutl -sign -rawin -inkey "$key" -in "$folder/latest.json" -out "$folder/latest.json.sig"
