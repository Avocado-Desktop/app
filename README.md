<div align="center">

<img src="assets/icon.svg" alt="" width="128">

# Avocado

**A desktop music player for YouTube Music and your own music server**

<a href="https://github.com/Avocado-Desktop/app/releases/latest/download/Avocado-x86_64.AppImage"><img src="docs/images/download.svg" alt="Download for Linux" height="52"></a>

[Screenshots](#screenshots) · [Install](#install) · [Guide](docs/guide.md)

<br>

<img src="docs/images/artist.webp" alt="An artist's page in Avocado, with a song playing" width="900">

</div>

## Features

- **No ads.**
- **No account needed.** Likes, playlists and subscriptions are saved on your computer. Sign in with Google if you want the library you already have.
- **Your own music, too**, from Navidrome, Gonic and other OpenSubsonic servers.
- **Songs and their videos**, with a switch between the two.
- **Lyrics that follow the song.** Click a line to jump to it.
- **Crossfade, even loudness, playback speed**, and autoplay that keeps going with similar songs.
- **Profiles**, each with its own library and queue, and a PIN if you share the computer.
- **A native app**, written in Rust. It plays on in the background, with a tray icon and media keys.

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

**AppImage:** [Avocado-x86_64.AppImage](https://github.com/Avocado-Desktop/app/releases/latest/download/Avocado-x86_64.AppImage)

**Flatpak:**

```sh
flatpak install --user https://flatpak.avocado.moe/moe.avocado.Avocado.flatpakref
```

**Nix:**

```sh
nix run github:Avocado-Desktop/app
```

**From source**, with [Rust](https://rustup.rs) and [a few build tools](docs/development.md):

```sh
git clone https://github.com/Avocado-Desktop/app.git avocado
cd avocado
cargo run -p avocado --release
```

[The guide](docs/guide.md#install-and-update) has the rest, such as adding Avocado to NixOS or Home Manager.

## Coming up

- Downloads for listening offline
- Plugins
- macOS and Windows

## Thanks

- [YouTube.js](https://ytjs.dev), which showed how to talk to YouTube Music
- [yt-dlp](https://github.com/yt-dlp/yt-dlp)
- [Pear Desktop](https://github.com/pear-devs/pear-desktop), for finding the timed lyrics
- [GPUI Kit](https://gpui-kit.com), which draws the window

## License

[GNU General Public License](LICENSE), version 3 or later. The fonts and the code from YouTube.js keep [their own licenses](THIRD-PARTY.md).

<sub>Avocado is not affiliated with Google or YouTube.</sub>
