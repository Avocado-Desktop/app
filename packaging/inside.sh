#!/bin/bash
# The part of build.sh that runs in the container.
set -euo pipefail
machine=$(uname -m)
case $machine in
    x86_64) sum=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
    *) echo "There is no AppImage for $machine yet" >&2; exit 1 ;;
esac
cargo build --locked --release -p avocado

app=target/AppDir
rm -rf $app
install -D target/release/avocado $app/usr/bin/avocado
strip $app/usr/bin/avocado
install -D packaging/AppRun $app/AppRun
install -D -m 644 packaging/avocado.desktop $app/avocado.desktop
install -D -m 644 packaging/avocado.desktop $app/usr/share/applications/avocado.desktop
install -D -m 644 assets/icon.svg $app/avocado.svg
install -D -m 644 assets/icon.svg $app/usr/share/icons/hicolor/scalable/apps/avocado.svg
ln -s avocado.svg $app/.DirIcon
install -D -m 644 -t $app/usr/share/doc/avocado LICENSE THIRD-PARTY.md
mkdir -p $app/usr/lib
for library in libxkbcommon.so.0 libxkbcommon-x11.so.0 libxcb-xkb.so.1; do
    cp -L "/usr/lib/$machine-linux-gnu/$library" $app/usr/lib/
done
for package in libxkbcommon0 libxkbcommon-x11-0 libxcb-xkb1; do
    install -D -m 644 /usr/share/doc/$package/copyright $app/usr/share/doc/$package/copyright
done

# What makes the file a program: it mounts what follows it, and starts AppRun
runtime=target/runtime-$sum
if ! [[ -f $runtime ]]; then
    curl --fail --silent --show-error --location --retry 3 --proto '=https' -o "$runtime.part" \
        "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$machine"
    echo "$sum  $runtime.part" | sha256sum --check --quiet
    mv "$runtime.part" "$runtime"
fi
rm -f target/files.squashfs
mksquashfs $app target/files.squashfs -root-owned -noappend -no-xattrs -comp zstd -Xcompression-level 19 -b 1M -quiet -no-progress
result=target/Avocado-$machine.AppImage
cat "$runtime" target/files.squashfs >"$result.part"
chmod 755 "$result.part"
mv "$result.part" "$result"
rm target/files.squashfs
ls -l "$result"
