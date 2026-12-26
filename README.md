# Avocado

A native desktop client for YouTube Music, written in Rust with [GPUI Kit](https://gpui-kit.com).

YouTube Music's server describes each page as a tree of `*Renderer` objects, and the client draws whatever arrives.
Avocado works the same way, so anything that speaks that format (InnerTube) can be behind it. The long-term goal is
one client that streams both straight from YouTube Music and from a backend of its own, through the same interface.

## Run it

```sh
cargo run -p avocado --release
```

This opens the window and starts a background process, if none is running. Music lives in the background process, so it
goes on when the window is closed, unless Settings say otherwise. The tray icon opens the window again, controls playback, and quits. Without a tray,
closing the window ends both.

A window that is opened again goes on where the last one was closed: the same pages, scrolled as they were, the history and
the player page. The background process keeps that in memory, so it is gone once that ends. After three hours without a
window, the pages are fetched again.

| Command | Does |
|---|---|
| `avocado` | Opens the window, or brings the open one forward |
| `avocado serve` | Only the background process: backend, queue, playback, tray icon, media controls |
| `avocado capture [search query]` | Records signed-out YouTube Music responses, for `fixtures` |

Press `?` in the window for keyboard shortcuts. On Linux, building needs the development files of ALSA, fontconfig,
Wayland, X11 and xkbcommon.

## Control it from elsewhere

On Linux, Avocado is a complete [MPRIS](https://specifications.freedesktop.org/mpris-spec/latest/) player,
`org.mpris.MediaPlayer2.avocado`. Media keys, the desktop's media widget and `playerctl` all work, and so do the queue
(`TrackList`) and the library's playlists (`Playlists`).

```sh
playerctl -p avocado play-pause
playerctl -p avocado shuffle on
playerctl -p avocado loop Playlist
playerctl -p avocado open "https://music.youtube.com/playlist?list=<id>"
```

`open` takes links to songs and playlists: `https://` ones with `live` and `fixtures`, `avocado://` ones with `catalog`.

Lyrics are in `xesam:asText` once the Lyrics tab has shown them for the current song. They aren't fetched otherwise.

## Lyrics

Lyrics follow the song, and a click on a line jumps to it. YouTube Music only sends the times to its phone apps, so lyrics
are asked for as one of those, as [Pear Desktop](https://github.com/pear-devs/pear-desktop) (MIT) found out. Songs without
times get the plain text that the web client gets.

## Where the music comes from

The `AVOCADO_SOURCE` environment variable decides, at startup. There is no switch in the app.

| Value | Source |
|---|---|
| `live` (default) | The real YouTube Music API, signed out and without cookies. Anything that writes is refused before it leaves the computer |
| `catalog` | The mock backend: an invented library with generated covers and songs composed on the fly. Likes and playlists are kept |
| `fixtures` | Replays recorded responses. Only the recorded pages exist |

```sh
AVOCADO_SOURCE=catalog cargo run -p avocado
```

### Components

Where a song can be downloaded changes whenever YouTube does, so finding that out isn't part of the app. Small programs
do it, one after the other until one succeeds. They live in
[Avocado-Desktop/components](https://github.com/Avocado-Desktop/components), which explains how they work:

1. The YouTube resolver, with YouTube.js and BgUtils, in Deno
2. yt-dlp, in a Python that uv sets up

With the `live` and `fixtures` sources, Avocado downloads them, Deno, uv and Python on its first start (about 330 MB on
the disk, in `components/` of its data folder). A Deno, uv or Python of your own is neither used nor changed. After that
it looks for updates at every start and once a day, and tries each one on a song before it switches over. Settings →
Components shows them, can go back to the version before, and turns automatic updates off.

Every download is checked against the checksum in the list of components, and that list comes over HTTPS from the latest
release over there. So whoever can publish there can run code on your computer. Deno only lets its resolver reach
YouTube and its own folders; yt-dlp has no such limits.

To try out another list, set `AVOCADO_COMPONENTS` to its address.

## How it fits together

| Crate | Holds |
|---|---|
| `crates/avocado` | The program: its command line, and which process to be |
| `crates/ui` | The window. Asks for pages over HTTP, sends commands and hears about playback over a WebSocket |
| `crates/daemon` | The background process: sources, components, queue, playback, tray, media controls |
| `crates/innertube` | The format's types, and a client for YouTube Music's pages, ported from [YouTube.js](https://ytjs.dev) (MIT) |
| `crates/catalog` | The mock backend |

To see the point of it, reorder the shelves in `crates/catalog/src/pages` and run with `AVOCADO_SOURCE=catalog`. A
renderer the app doesn't know shows up as a dashed box with its name; to support it, add its type in
`crates/innertube/src/renderer.rs` and draw it in `crates/ui/src/view/nodes.rs`.

On Linux, files are in `~/.local/share/avocado` (`library.json`, `queue-*.json`, `fixtures/`, `components/`), `~/.config/avocado` and
`~/.cache/avocado`. Recordings are YouTube's content, and an optional `fixtures/account.json` is personal: keep both out
of the repository. `AVOCADO_HOME` puts everything in one folder instead.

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

## Roadmap

The MVP is what the earlier web version could do: browse, search, play, queue, lyrics, likes and playlists. Next:

- Signing in. Resolvers can already be given more than the song's id, but only those that say they accept it
- A custom backend on another machine
- Downloads
- Plugins
- macOS and Windows. The code is meant to be portable, but nothing is tested there, and the tray icon and media
  controls are Linux only

The layout follows YouTube Music's web app. The name, logo, accent colour and heading font are Avocado's own.
