# Using Avocado

How things work once Avocado is installed. To build it, see [Development](development.md).

## Window and background process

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

Press `?` in the window for keyboard shortcuts.

## Where the music comes from

Each profile has one source, which is chosen when it is added: YouTube Music, or a server of your own.

YouTube Music is used signed out and without cookies, unless the profile is for a Google account. Signed out, anything that
would write there is refused before it leaves the computer.

## Your library

Likes, dislikes, playlists, subscriptions and saved albums work without an account: they are kept on this computer, in
an SQLite database. YouTube Music's pages come as they would for anyone, and Avocado puts your own marks on them before
the window gets them. Songs you dislike don't turn up in radio, autoplay or on Home; they stay in search, albums and playlists.
Home starts with "Listen again" once you have played something: a song counts after half of it, or after 4 minutes.

Pages you have visited are kept too, for an hour (Home and Explore) up to 30 days (lyrics). Without a network, they
open even when they are older than that. Only information is kept: covers and songs still need the network.

## Profiles

Several people, or several tastes, can share one Avocado. Each profile has its own library, queue, repeat, autoplay, crossfade,
notifications and starting page. Volume, components and what happens when the window closes are the same for all. The
picture at the top right switches between them, which pauses the music and keeps the queue for next time.

A profile can have a PIN. Its files are then encrypted ([SQLCipher](https://www.zetetic.net/sqlcipher/), with a key that
only the PIN opens), and Avocado asks for it after a start, after "Lock now", and after your screen was locked. The music goes on while
a profile is locked, and can be paused and skipped. Wrong PINs make you wait longer each time.

- **A forgotten PIN can't be reset.** Settings → Profiles can export a library to a file, which isn't encrypted, and import it as a new profile.
- It is meant to keep out the people around you. Someone who copies the files and has time can try out all short PINs.
- What was looked at before the PIN was set can still be in the cache that profiles without one share.
- Kept songs and videos aren't encrypted. Their files have no titles in their names, and which song is which is only written in the encrypted part.

## Your own music server

Add a profile, choose "Your music server", and enter its address with your user name and password, or with an API key if it
has those. Tried with Navidrome 0.66 and Gonic 0.23.

- **The library is the server's.** Likes are its stars, and playlists are its playlists. Avocado keeps a copy, which it brings up to
  date when the profile opens and every hour. While the server is out of reach, nothing can be changed.
- **Dislikes stay on this computer**, because OpenSubsonic has none. Settings → Profiles can use 1 star for them.
- **Plays are told to the server**, later if it was out of reach. Settings → Scrobbling turns that off.
- **Songs come as the files they are.** What Avocado can't decode, such as WMA, is asked for as MP3.
- **The login is encrypted**, with a key in your system's keyring. Without a keyring, the profile needs a PIN. The password itself
  isn't kept, unless the server accepts nothing else. Before a password or key would be sent without HTTPS, Avocado asks.

## Google accounts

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

## Background tasks

What takes longer happens in the background, such as finding out what the songs of an imported library are. A ring at the
top right shows how far it is, and opens a list to pause, stop or continue tasks, and to see what failed. They are also in
Settings → Background tasks. A task belongs to its profile: it waits while another one is open, and goes on after a restart where it was.

## Videos

Above the art on the player page is a switch: **Song** shows the cover, **Video** the moving picture. The sound stays the same, so you
can switch at any moment. That counts for the current song only. Songs start with the cover, or with the video if you turn on **Prefer video playback** in Settings → Playback.

It works for music videos, live recordings, uploads and video podcasts. For plain songs it is greyed out, as their video on YouTube is
a still picture of the cover. Music servers have no videos here.

Videos come in up to 720p, which is some 5 to 15 MB a minute. They are downloaded while the player page is open, a little ahead of what you see. See [Kept songs and videos](#kept-songs-and-videos).

## Lyrics

Lyrics follow the song, and a click on a line jumps to it. YouTube Music only sends the times to its phone apps, so lyrics
are asked for as one of those, as [Pear Desktop](https://github.com/pear-devs/pear-desktop) (MIT) found out. Songs without
times get the plain text that the web client gets.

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

## Updates

An AppImage looks for a new version when it starts and once a day, and downloads it. You get it with the next start, or right away with
Settings → About → Restart to update. The version before is kept, so you can go back to it there, and that is also where you turn this off.

The first time you start the AppImage, it copies itself to `~/Applications/Avocado.AppImage` and goes on from there, so you can delete the
download. Starting a newer download replaces that copy, and starting an older one opens the copy. It stays where it is if it is anywhere in
`~/Applications` already, or if `AVOCADO_HOME` is set.

It also adds itself to the app menu. Settings → General → Show in the app menu removes that entry. To remove Avocado, do that, quit it, and delete
the copy.

If it doesn't start and mentions FUSE, install your distribution's `fuse3`.

Other builds, such as your own, leave updates and the app menu to you.

### With Nix

Avocado is updated together with your flake. Deno and Electron come from nixpkgs then, so Settings → Components can't change them, while
the component for YouTube goes on updating itself.

On another distribution than NixOS, programs from Nix may not find your graphics driver. If the window doesn't open, start it with
[nixGL](https://github.com/nix-community/nixGL).

## Files

On Linux, files are in `~/.local/share/avocado` (`profiles/` has a database for each profile, `profiles.json` lists them, `components/`, `updates/`), `~/.config/avocado` and
`~/.cache/avocado` (`servers/` holds what is known of songs and pages, `cache/` the songs and videos you played; both can be deleted). `AVOCADO_HOME` puts everything in one
folder instead.

### Kept songs and videos

What you play is downloaded once and then played from the disk, for up to 30 days, or 7 days if it comes from your own music server.
Settings → Storage shows how much that takes, limits it (1 GB unless you change it), and clears it. When the limit is reached, what you
haven't played for longest goes first. Anything larger than half of the limit isn't kept.

A song is downloaded as a whole when it starts. A video is downloaded as you watch it, and kept once all of it is there. After half of
it, the rest is downloaded too.

A file in `cache/` is named after the SHA-256 of its content, as in `cache/4/45/455c60…`, so the same one is there only once. Which song
that is, is only written in `servers/`.
