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

With Nix, `nix develop` has all of that ready.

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

## Processes

`avocado` opens the window, or brings the open one forward, and starts the background process if none is running. `avocado serve` is only the
background process: pages, library, queue, playback, tray icon and media controls. It also remembers the pages, history and player page of a closed
window. After three hours without a window, the pages are fetched again.

On Linux it is an [MPRIS](https://specifications.freedesktop.org/mpris-spec/latest/) player, `org.mpris.MediaPlayer2.avocado`, with the queue
(`TrackList`) and the library's playlists (`Playlists`). Lyrics are in `xesam:asText` once the Lyrics tab has shown them for the current song.

## Data

| Folder | Holds |
|---|---|
| `~/.local/share/avocado` | `profiles.json`, a database for each profile in `profiles/`, `components/`, `updates/` |
| `~/.config/avocado` | Settings |
| `~/.cache/avocado` | What is known of songs and pages in `servers/`, songs and videos in `cache/` |

`AVOCADO_HOME` puts everything in one folder instead.

- **Library:** SQLite. YouTube Music's pages come as they would for anyone, and Avocado puts the profile's own marks on them. Signed out, anything that
  would write to YouTube Music is refused before it leaves the computer.
- **Plays:** a song counts after half of it, or after 4 minutes.
- **PIN:** the profile's files are encrypted with [SQLCipher](https://www.zetetic.net/sqlcipher/), with a key that only the PIN opens. Wrong PINs make
  you wait longer each time.
- **Pages:** kept for an hour (Home and Explore) up to 30 days (lyrics). Without a network, older ones open as well.
- **Songs and videos:** kept for up to 30 days, or 7 days from a music server. Anything larger than half of the limit isn't kept. A song is
  downloaded as a whole when it starts, and a video as it is watched; after half of it, the rest follows. Files are named after the SHA-256 of their
  content, as in `cache/4/45/455c60…`. Which song that is, is only written in `servers/`.
- **Lyrics:** YouTube Music only sends the times to its phone apps, so lyrics are asked for as one of those, as
  [Pear Desktop](https://github.com/pear-devs/pear-desktop) (MIT) found out.

## Logins

- **Google:** the window for signing in is a [component](https://github.com/Avocado-Desktop/components) that runs in Electron. Avocado gets the cookies
  of YouTube, encrypts them with a key in the system's keyring, or with the PIN where there is none, and renews them. Songs are found without
  the account where that is possible, and always with it for Premium. `sign-in.log` in the cache folder says when the cookies were renewed and
  why, without the cookies.
- **Music servers:** the login is encrypted in the same way. The password itself isn't kept, unless the server accepts nothing else. The copy of the
  library is brought up to date when the profile opens and every hour, and plays are reported later if the server was out of reach. Files that
  Avocado can't decode are asked for as MP3.

## Releases

1. Set `version` in `Cargo.toml`, add the version to `packaging/flatpak/moe.avocado.Avocado.metainfo.xml`, commit, and push a tag such as `v1.2.3`.
2. The workflow [Release](../.github/workflows/release.yml) builds an AppImage and a Flatpak, signs the update, and makes a draft of a release.
3. Try both from the draft, then publish it. From then on, every AppImage in use downloads it, and the workflow
   [Flatpak repository](../.github/workflows/flatpak.yml) adds it to flatpak.avocado.moe.

Started by hand, the workflow Release only builds them to try.

## AppImage

```sh
packaging/build.sh
```

This builds `target/appimage/Avocado-x86_64.AppImage` in a Docker container with Debian 11, so that it runs on systems from about 2020
on. It holds Avocado and three small libraries, which are only used where the system has none of its own.

At its first start, the AppImage copies itself to `~/Applications/Avocado.AppImage` and goes on from there. A newer download replaces that copy,
and an older one opens it. It stays where it is if it is anywhere in `~/Applications` already, or if `AVOCADO_HOME` is set.

Avocado reads `latest.json` of the newest release. It only believes it with a signature (Ed25519) that fits `packaging/update-key.pub`, and
an update has to match the checksum in it and start before it is used. The private key is the secret `UPDATE_KEY` of the repository.
Whoever has it can send a program to everybody who uses the AppImage. If it is lost, those who have the AppImage no longer get updates.

To try out an update, set `AVOCADO_UPDATES` to the address of another `latest.json`. It has to be signed as well.

## Flatpak

```sh
packaging/build.sh
packaging/flatpak/build.sh
flatpak install --user target/flatpak/Avocado-x86_64.flatpak
```

This packs the program of the AppImage as `moe.avocado.Avocado`, and needs `flatpak-builder` and `org.freedesktop.Sdk//26.08`. The file, also the one of a
release, is for trying it: only what is installed from the repository gets updates.

What is different in there (`instance::flatpak`):

- **Runtime folder:** each start gets its own, so the address of the background process is in `app/moe.avocado.Avocado` of it, which they share.
- **Build:** files have no time, so the Flatpak's commit tells two builds apart. After an update, the next window replaces the background process.
- **Names:** the window, notifications and media controls name `moe.avocado.Avocado` as the desktop entry. The media controls stay
  `org.mpris.MediaPlayer2.avocado`.
- **Electron:** runs without Chromium's sandbox. That one would only work if Electron were a part of the Flatpak, about 120 MB for everybody.
- **Keys:** are in a file of the Flatpak, encrypted with a secret from the desktop's portal.

The GitHub Pages of this repository are https://flatpak.avocado.moe: the repository in `repo/`, a `.flatpakref`, a `.flatpakrepo` and a page.
`packaging/flatpak/update-repo.sh` downloads what is there, adds the new version, and keeps the two before. There is no other copy.

It is signed with the GPG key `922977E357B3E22D99BD80907593DA62D4626C25`, whose public half is `packaging/flatpak/avocado.gpg`. The private half is only
in the secret `FLATPAK_GPG_PRIVATE_KEY` of the environment `flatpak-pages`, which only tags like `v1.2.3` can use. If it is lost, make a new one, replace both
halves and publish a release. Everybody who uses the Flatpak then has to accept it once:

```sh
curl -O https://raw.githubusercontent.com/Avocado-Desktop/app/main/packaging/flatpak/avocado.gpg
flatpak remotes --user
flatpak remote-modify --user --gpg-import=avocado.gpg <name of the remote>
```

## Nix

`flake.nix` offers the package, an overlay, the development shell and a module for Home Manager. The package is in `nix/package.nix`.

- **libmpv:** Nix gets the files listed in `crates/mpv/sources.txt` and puts them where `build.sh` would download them to. A change of that list is all
  it needs.
- **Deno and Electron:** what Avocado downloads doesn't start on NixOS. `AVOCADO_TOOLS` names a JSON file with a version and an absolute path for each
  tool, by its id in the list of components, and those are used instead. Electron has to be of the version in that list, at least up to the first dot.
- **Settings → Components** can't change Deno and Electron then. The component for YouTube goes on updating itself.
- **Newer versions:** `nix flake update` brings a newer nixpkgs, and with it Deno and Electron.

```sh
nix build
nix flake check
nix fmt flake.nix nix/*.nix
```

