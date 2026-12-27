# Avocado

A native desktop client for YouTube Music and for music servers of your own, written in Rust with [GPUI Kit](https://gpui-kit.com).

YouTube Music's server describes each page as a tree of `*Renderer` objects, and the client draws whatever arrives.
Avocado works the same way, so anything that speaks that format (InnerTube) can be behind it. For servers that speak
[OpenSubsonic](https://opensubsonic.netlify.app), such as Navidrome and Gonic, it draws the pages itself.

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
| `avocado serve` | Only the background process: pages, library, queue, playback, tray icon, media controls |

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

`open` takes links to songs and playlists on YouTube and YouTube Music.

Lyrics are in `xesam:asText` once the Lyrics tab has shown them for the current song. They aren't fetched otherwise.

## Lyrics

Lyrics follow the song, and a click on a line jumps to it. YouTube Music only sends the times to its phone apps, so lyrics
are asked for as one of those, as [Pear Desktop](https://github.com/pear-devs/pear-desktop) (MIT) found out. Songs without
times get the plain text that the web client gets.

## Where the music comes from

Each profile has one source, which is chosen when it is added: YouTube Music, or a server of your own.

YouTube Music is used signed out and without cookies, unless the profile is for a Google account. Signed out, anything that
would write there is refused before it leaves the computer.

### Your library

Likes, dislikes, playlists, subscriptions and saved albums work without an account: they are kept on this computer, in
an SQLite database. YouTube Music's pages come as they would for anyone, and Avocado puts your own marks on them before
the window gets them. Songs you dislike don't turn up in radio, autoplay or on Home; they stay in search, albums and playlists.
Home starts with "Listen again" once you have played something: a song counts after half of it, or after 4 minutes.

Pages you have visited are kept too, for an hour (Home and Explore) up to 30 days (lyrics). Without a network, they
open even when they are older than that. Only information is kept: covers and songs still need the network.

### Profiles

Several people, or several tastes, can share one Avocado. Each profile has its own library, queue, repeat, autoplay, crossfade,
notifications and starting page. Volume, components and what happens when the window closes are the same for all. The
picture at the top right switches between them, which pauses the music and keeps the queue for next time.

A profile can have a PIN. Its files are then encrypted ([SQLCipher](https://www.zetetic.net/sqlcipher/), with a key that
only the PIN opens), and Avocado asks for it after a start, after "Lock now", and after your screen was locked. The music goes on while
a profile is locked, and can be paused and skipped. Wrong PINs make you wait longer each time.

- **A forgotten PIN can't be reset.** Settings → Profiles can export a library to a file, which isn't encrypted, and import it as a new profile.
- It is meant to keep out the people around you. Someone who copies the files and has time can try out all short PINs.
- What was looked at before the PIN was set can still be in the cache that profiles without one share.

### Your own music server

Add a profile, choose "Your music server", and enter its address with your user name and password, or with an API key if it
has those. Tried with Navidrome 0.66 and Gonic 0.23.

- **The library is the server's.** Likes are its stars, and playlists are its playlists. Avocado keeps a copy, which it brings up to
  date when the profile opens and every hour. While the server is out of reach, nothing can be changed.
- **Dislikes stay on this computer**, because OpenSubsonic has none. Settings → Profiles can use 1 star for them.
- **Plays are told to the server**, later if it was out of reach. Settings → Scrobbling turns that off.
- **Songs come as the files they are.** What Avocado can't decode, such as WMA, is asked for as MP3.
- **The login is encrypted**, with a key in your system's keyring. Without a keyring, the profile needs a PIN. The password itself
  isn't kept, unless the server accepts nothing else. Before a password or key would be sent without HTTPS, Avocado asks.

### Google accounts

A profile can be for a channel of your Google account. Its library, Home page and history are then those of YouTube Music.

- **Avocado isn't made or approved by Google**, which might object to your account being used with it. A spare one is safer.
- **You sign in on Google's own page**, in a window whose address you can see. It is
  [a component](https://github.com/Avocado-Desktop/components) that runs in Electron (about 280 MB on the disk), which is downloaded
  when you first sign in and never runs otherwise. Avocado gets the cookies of YouTube, and never sees your password.
- **The cookies are encrypted**, with a key in your system's keyring, or with a PIN where there is none. Avocado renews them by itself.
- **If Google ends the login**, pages you have seen can still be opened. Settings → Profiles signs you in again. Signing out there, or
  deleting the profile, asks Google to end it too. In the first trial Google went on accepting it; Avocado says so then, and you can end
  it in your Google Account → Security → Your devices.
- **Songs are found without your account** where that is possible. It is used for those that need one, such as with an age limit, and
  always if you have Premium.
- **What you play is in your history**, as on the website.
- **Your account's picture** stands for the profile. Like its name, it can be seen without the profile's PIN.
- Uploaded songs aren't supported.

How long such a login lasts is still being tested. `sign-in.log` in the cache folder says when it was renewed and why, without any
cookies.

### Background tasks

What takes longer happens in the background, such as finding out what the songs of an imported library are. A ring at the
top right shows how far it is, and opens a list to pause, stop or continue tasks, and to see what failed. They are also in
Settings → Background tasks. A task belongs to its profile: it waits while another one is open, and goes on after a restart where it was.

### Components

Where a song can be downloaded changes whenever YouTube does, so finding that out isn't part of the app. Small programs
do it, one after the other until one succeeds. They live in
[Avocado-Desktop/components](https://github.com/Avocado-Desktop/components), which explains how they work:

1. The YouTube resolver, with YouTube.js and BgUtils, in Deno
2. yt-dlp, in a Python made of WebAssembly, in Deno too

Avocado downloads them and Deno on its first start (about 160 MB on the disk, in
`components/` of its data folder). A Deno of your own is neither used nor changed. After that
it looks for updates at every start and once a day, and tries each one on a song before it switches over. Settings →
Components shows them, can go back to the version before, and turns automatic updates off.

The list of components comes over HTTPS, and every download has to match the checksum in it. Both resolvers run in Deno's
sandbox: they reach the YouTube and Google hosts they need and their own folders, and nothing else on your computer.

To try out another list, set `AVOCADO_COMPONENTS` to its address.

## How it fits together

| Crate | Holds |
|---|---|
| `crates/avocado` | The program: its command line, and which process to be |
| `crates/ui` | The window. Asks for pages over HTTP, sends commands and hears about playback over a WebSocket |
| `crates/daemon` | The background process: library, database, components, queue, playback, tray, media controls |
| `crates/innertube` | The format's types, and a client for YouTube Music's pages, ported from [YouTube.js](https://ytjs.dev) (MIT) |
| `crates/library` | Draws the pages of a library that is kept here, in YouTube Music's format |
| `crates/testkit` | For tests only: a music service with invented songs, also as an OpenSubsonic server. It isn't part of the program |

A renderer the app doesn't know shows up as a dashed box with its name; to support it, add its type in
`crates/innertube/src/renderer.rs` and draw it in `crates/ui/src/view/nodes.rs`.

On Linux, files are in `~/.local/share/avocado` (`profiles/` has a database for each profile, `profiles.json` lists them, `components/`), `~/.config/avocado` and
`~/.cache/avocado` (`servers/` holds what is known of songs and pages, and can be deleted). `AVOCADO_HOME` puts everything in one
folder instead.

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

## Roadmap

Next:

- A longer test of how long a sign-in with Google lasts
- Downloads
- Plugins
- macOS and Windows. The code is meant to be portable, but nothing is tested there, and the tray icon and media
  controls are Linux only

The layout follows YouTube Music's web app. The name, logo, accent colour and heading font are Avocado's own.
