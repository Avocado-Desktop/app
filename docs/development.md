# Development

## Build and run

```sh
cargo run -p avocado --release
```

Building needs a recent Rust and, on Linux, the development files of ALSA, fontconfig, Wayland, X11 and xkbcommon.

Videos are played by libmpv, which the first build downloads, builds and puts into the program. That takes a minute or two and needs Bash, curl,
a C and C++ compiler, make, Meson, Ninja, NASM, pkg-config, and Python with Jinja2:

```sh
# Arch
sudo pacman -S --needed base-devel curl meson nasm python-jinja
# Debian and Ubuntu
sudo apt install build-essential curl meson nasm pkg-config python3-jinja2 xz-utils
```

## How it works

YouTube Music's server describes each page as a tree of `*Renderer` objects, and the client draws whatever arrives.
Avocado works the same way, so anything that speaks that format (InnerTube) can be behind it. For servers that speak
[OpenSubsonic](https://opensubsonic.netlify.app), such as Navidrome and Gonic, it draws the pages itself.

| Crate | Holds |
|---|---|
| `crates/avocado` | The program: its command line, and which process to be |
| `crates/ui` | The window. Asks for pages over HTTP, sends commands and hears about playback over a WebSocket |
| `crates/daemon` | The background process: library, database, components, queue, playback, tray, media controls |
| `crates/innertube` | The format's types, and a client for YouTube Music's pages, ported from [YouTube.js](https://ytjs.dev) (MIT) |
| `crates/library` | Draws the pages of a library that is kept here, in YouTube Music's format |
| `crates/mpv` | Plays videos with libmpv, in step with the sound |
| `crates/testkit` | For tests only: a music service with invented songs, also as an OpenSubsonic server. It isn't part of the program |

A renderer the app doesn't know shows up as a dashed box with its name; to support it, add its type in
`crates/innertube/src/renderer.rs` and draw it in `crates/ui/src/view/nodes.rs`.

## Videos

The component also says where a song's video is, without its sound. The background process passes on the parts that the window asks for
(`/video`), and libmpv plays them in the window's process. The sound sets the pace: `crates/mpv` compares the picture with it 20 times a
second, plays a little faster or slower to stay with it, and jumps when they are far apart.

`crates/mpv/build.sh` builds libmpv with nothing but MP4, H.264 and drawing into memory, which is a small part of what a distribution's
has. The result is in `target/libmpv`, for all kinds of builds. To play more, enable it in that script. To update something, change its
line in `sources.txt`. That crate is also the only one with `unsafe` code.

## Components

Where a song can be downloaded changes whenever YouTube does, so finding that out isn't part of the app. A small program does
it, one for each platform. They live in [Avocado-Desktop/components](https://github.com/Avocado-Desktop/components), which
explains how they work. For now there is one, for YouTube. It uses YouTube.js and BgUtils, and yt-dlp when that fails.

Avocado downloads them and Deno on its first start (about 160 MB on the disk, in
`components/` of its data folder). A Deno of your own is neither used nor changed. After that
it looks for updates at every start and once a day, and tries each one on a song before it switches over. Settings →
Components shows them, can go back to the version before, and turns automatic updates off.

The list of components comes over HTTPS, and every download has to match the checksum in it. Those that find songs run in Deno's
sandbox: they reach the hosts and the folders they need, and nothing else on your computer.

To try out another list, set `AVOCADO_COMPONENTS` to its address.

## Tests

```sh
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The window's tests run the real background process, muted, and need a sound device. Those of the media controls need
`dbus-daemon`, and run on a bus of their own. More tests need YouTube too; add
`-- --ignored` for those. `--features driver` lets a script operate the running app (see
[GPUI Kit's driver](https://gpui-kit.com/docs/driver.md)).

To try Avocado with a music server that has no real songs, start the one of the tests. It prints its address and login:

```sh
cargo run -p avocado-testkit --example subsonic
```
