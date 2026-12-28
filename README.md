<div align="center">

<img src="assets/icon.svg" alt="" width="128">

# Avocado

**A desktop music player for YouTube Music and your own music server**

[Features](#features) · [Screenshots](#screenshots) · [Install](#install) · [Guide](docs/guide.md)

<br>

<img src="docs/images/artist.webp" alt="An artist's page in Avocado, with a song playing" width="900">

</div>

## Features

- Songs, albums, artists, playlists, podcasts and charts from YouTube Music
- No ads
- No account needed: likes, playlists and subscriptions are saved on your computer
- Google sign-in, if you want the library and recommendations you already have
- Your own music from Navidrome, Gonic and other OpenSubsonic servers
- Music videos, live recordings and video podcasts, with a switch between cover and video
- Lyrics that follow the song. Click a line to jump to it
- Crossfade, even loudness and playback speed
- Autoplay that keeps going with similar songs
- Profiles with their own library and queue, and a PIN if you share the computer
- Background playback with a tray icon, media keys and song notifications
- A native app, written in Rust

## Screenshots

<p align="center">
  <img src="docs/images/home.webp" alt="Home" width="49%">
  <img src="docs/images/album.webp" alt="An album" width="49%">
</p>
<p align="center">
  <img src="docs/images/lyrics.webp" alt="Lyrics that follow the song" width="49%">
  <img src="docs/images/server.webp" alt="Music from a server of your own" width="49%">
</p>

## Install

Avocado runs on Linux.

### AppImage

[**Download Avocado**](https://github.com/Avocado-Desktop/app/releases/latest/download/Avocado-x86_64.AppImage), make the file executable and open it:

```sh
chmod +x Avocado-x86_64.AppImage
./Avocado-x86_64.AppImage
```

It runs on 64-bit Intel and AMD computers with a distribution from about 2020 or later. It moves to `~/Applications`, adds itself to the app menu, and
[keeps itself up to date](docs/guide.md#updates).

### Nix

```sh
nix run github:Avocado-Desktop/app
```

This builds it from source. To keep it, add the flake to yours, as `inputs.avocado.url = "github:Avocado-Desktop/app"`, and then one of these:

```nix
# NixOS
environment.systemPackages = [ inputs.avocado.packages.x86_64-linux.default ];

# Home Manager
imports = [ inputs.avocado.homeModules.default ];
programs.avocado.enable = true;
```

### From source

You need [Rust](https://rustup.rs):

```sh
git clone https://github.com/Avocado-Desktop/app.git avocado
cd avocado
cargo run -p avocado --release
```

The first build also builds [mpv](https://mpv.io), for the videos, so it takes a few minutes longer. If the build complains about a missing library, [Development](docs/development.md) lists what it needs.

## Coming up

- Downloads for listening offline
- Plugins
- macOS and Windows

## Good to know

Avocado isn't made or approved by Google or YouTube. If you sign in, a spare account is the safer choice.
[The guide](docs/guide.md#google-accounts) explains what happens with your login.

## Thanks

- [YouTube.js](https://ytjs.dev), which showed how to talk to YouTube Music
- [yt-dlp](https://github.com/yt-dlp/yt-dlp)
- [Pear Desktop](https://github.com/pear-devs/pear-desktop), for finding the timed lyrics
- [GPUI Kit](https://gpui-kit.com), which draws the window

## License

Avocado is free software under the [GNU General Public License](LICENSE), version 3 or later.
The fonts and the code from YouTube.js keep [their own licenses](THIRD-PARTY.md).
