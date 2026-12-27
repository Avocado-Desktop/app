#!/bin/bash
# Builds libmpv and what it needs into one object that holds only what Avocado uses: MP4 files with H.264, drawn into memory.
# Usage: build.sh <folder to work in> <where to put mpv.o>
set -euo pipefail
work=$1 result=$2
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
downloads=$work/downloads prefix=$work/prefix
mkdir -p "$downloads"
rm -rf "$prefix" "$work/src" && mkdir -p "$prefix" "$work/src"

for tool in curl meson ninja nasm pkg-config python3 cc c++ ld ar objcopy make tar xz; do
    command -v "$tool" >/dev/null || { echo "Building libmpv needs $tool" >&2; exit 1; }
done
python3 -c 'import jinja2' 2>/dev/null || { echo "Building libmpv needs Jinja2 for Python" >&2; exit 1; }

# Downloads, checks and unpacks everything in the list
while read -r name sum address; do
    [[ -z $name || $name == \#* ]] && continue
    file=$downloads/$sum
    if ! [[ -f $file ]]; then
        curl --fail --silent --show-error --location --retry 3 --proto '=https' --proto-redir '=https' -o "$file.part" "$address"
        echo "$sum  $file.part" | sha256sum --check --quiet || { echo "$address is not what it was" >&2; exit 1; }
        mv "$file.part" "$file"
    fi
    mkdir "$work/src/$name"
    tar -xf "$file" -C "$work/src/$name" --strip-components=1 --no-same-owner
done <"$here/sources.txt"
cp -r "$work/src/fast_float/." "$work/src/libplacebo/3rdparty/fast_float/"
# Needed even without Vulkan
mkdir -p "$work/src/libplacebo/3rdparty/Vulkan-Headers"
cp -r "$work/src/vulkan-headers/." "$work/src/libplacebo/3rdparty/Vulkan-Headers/"

# Scripts expect it there, but Nix builds where it isn't
if ! [[ -e /usr/bin/env ]]; then
    grep -rlIZ '^#! */usr/bin/env ' "$work/src" | xargs -0 -r sed -i "1s|^#! */usr/bin/env |#!$(command -v env) |"
fi

# Nothing of the system but its C library
export PKG_CONFIG_LIBDIR=$prefix/lib/pkgconfig PKG_CONFIG_PATH=
export CFLAGS="-O2 -fPIC -ffunction-sections -fdata-sections -fvisibility=hidden"
export CXXFLAGS=$CFLAGS
unset LDFLAGS CPPFLAGS

with_meson() {
    local name=$1
    shift
    cd "$work/src/$name"
    meson setup build --prefix="$prefix" --libdir=lib --buildtype=release --default-library=static --wrap-mode=nofallback \
        --auto-features=disabled -Db_ndebug=true -Db_staticpic=true "$@"
    ninja -C build install
}
with_meson freetype -Dzlib=none
with_meson fribidi -Dbin=false -Ddocs=false -Dtests=false
with_meson harfbuzz -Dfreetype=enabled -Dtests=disabled -Ddocs=disabled -Dutilities=disabled
with_meson libass -Drequire-system-font-provider=false -Dasm=enabled
with_meson libplacebo -Ddemos=false -Dtests=false

cd "$work/src/ffmpeg"
./configure --prefix="$prefix" --enable-static --disable-shared --enable-pic --disable-everything --disable-autodetect --disable-network \
    --disable-programs --disable-doc --disable-debug --enable-decoder=h264 --enable-parser=h264 --enable-demuxer=mov \
    --extra-cflags="$CFLAGS"
make -j"$(nproc)" install

with_meson mpv -Dgpl=false -Dcplayer=false -Dlibmpv=true -Dbuild-date=false -Dgl=disabled -Dvector=enabled

# One object without names that could get into the way of other libraries, such as the system's own FreeType
mapfile -t keep <"$here/functions.txt"
mapfile -t libraries < <(pkg-config --static --libs mpv | tr ' ' '\n' | sed -n 's/^-l//p' | awk '!seen[$0]++' |
    while read -r library; do [[ -f $prefix/lib/lib$library.a ]] && echo "$prefix/lib/lib$library.a"; done)
# The little that is needed of the C++ library goes in, too
libraries+=("$(c++ -print-file-name=libstdc++.a)")
undefined=() exported=()
for name in "${keep[@]}"; do undefined+=(-u "$name") exported+=(--keep-global-symbol="$name"); done
ld -r --gc-sections "${undefined[@]}" -o "$work/all.o" --start-group "${libraries[@]}" --end-group
objcopy "${exported[@]}" --strip-debug "$work/all.o" "$result.part"
mv "$result.part" "$result"
rm -rf "$work/src" "$prefix" "$work/all.o"
