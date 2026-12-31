# Using Avocado

[Install and update](#install-and-update) · [Your library](#your-library) · [Google accounts](#google-accounts) ·
[Your own music server](#your-own-music-server) · [Profiles](#profiles) · [Videos](#videos) · [Lyrics](#lyrics) ·
[In the background](#in-the-background) · [Storage](#storage) · [Troubleshooting](#troubleshooting)

## Install and update

### AppImage

Download [Avocado](https://github.com/Avocado-Desktop/app/releases/latest/download/Avocado-x86_64.AppImage), make it executable and open it:

```sh
chmod +x Avocado-x86_64.AppImage
./Avocado-x86_64.AppImage
```

It runs on 64-bit Intel and AMD computers, with a distribution from about 2020 or later.

Avocado moves into `~/Applications` and adds itself to your app menu, so you can delete the download. New versions are downloaded by themselves. You
get them with the next start, or right away with **Settings → About → Restart to update**. There you can also go back to the version before, or
turn updates off.

To remove Avocado, turn off **Settings → General → Show in the app menu**, quit it, and delete `~/Applications/Avocado.AppImage`.

### Flatpak

```sh
flatpak install --user https://flatpak.avocado.moe/moe.avocado.Avocado.flatpakref
```

New versions come with your app store, or with `flatpak update`. You get them once you quit Avocado and open it again.

- **It has its own folders**, so it doesn't see the library of an AppImage. To take that along, use **Settings → Profiles** to export it there and
  import it here.
- **It can't read your files.** You choose the ones that you import or export.
- **The window for signing in with Google** runs without the sandbox of its browser, Chromium, since that doesn't work inside of a Flatpak. The Flatpak
  still keeps it away from your files.

To remove Avocado and all that it saved:

```sh
flatpak uninstall --delete-data moe.avocado.Avocado
```

### Nix

```sh
nix run github:Avocado-Desktop/app
```

To keep it, add `inputs.avocado.url = "github:Avocado-Desktop/app"` to your flake, and then one of these:

```nix
# NixOS
environment.systemPackages = [ inputs.avocado.packages.x86_64-linux.default ];

# Home Manager
imports = [ inputs.avocado.homeModules.default ];
programs.avocado.enable = true;
```

Avocado is then updated together with your flake.

## Your library

Like songs, make playlists, save albums and subscribe to artists, all without an account. Everything is saved on your computer.

- **Home** starts with "Listen again" once you have played something.
- **Disliked songs** stay out of radio, autoplay and Home. You still find them in search, albums and playlists.
- **Pages you have visited** open without a network, too.
- **Settings → Profiles** exports your library to a file, and imports it again. That file isn't encrypted.

## Google accounts

Add a profile and choose **Google account** to get your YouTube Music library, recommendations and history. What you play is added to your
history, as on the website.

You sign in on Google's own page, and Avocado never sees your password. The login is saved encrypted. The first time, Avocado downloads the window for
signing in, which takes about 280 MB.

- **Premium** is used if you have it.
- **More than one channel?** A profile is for one of them, and you can add another profile for the next.
- **Signing out** is in Settings → Profiles. Google may keep the login in its list: to end it there as well, go to your Google Account → Security →
  Your devices.
- Google might object to an account being used with another app. A spare account keeps your main one out of it.

## Your own music server

Add a profile, choose **Your music server**, and enter its address and your login. Navidrome, Gonic and other servers that speak OpenSubsonic work, and
so do API keys.

- **Likes and playlists are the server's**, so your other apps have them, too.
- **Plays are reported to the server.** Settings → Scrobbling turns that off.
- **Dislikes are saved on this computer.** Settings → Profiles can also save them there, as 1 star.
- **Your login is saved encrypted.** Avocado asks before it would send it over a connection without HTTPS.

## Profiles

Share Avocado with others, or keep your tastes apart. Each profile has its own library, queue and playback settings. Switch with the picture at the
top right: the music pauses, and the queue waits for you.

Give a profile a PIN to encrypt its library. Avocado asks for the PIN after a start, after **Lock now**, and after your screen was locked.

- **A forgotten PIN can't be reset.** Export your library if you want a way back.
- A PIN keeps out the people around you. Somebody who copies your files can try out all short PINs, so take a long one if that matters to you.
- Songs and videos on the disk aren't encrypted, and neither are pages you opened before you set the PIN.

## Videos

Switch between **Song** and **Video** above the cover on the player page, at any moment: the sound goes on. The switch is for the current song. To always start with the video, turn on **Settings → Playback → Prefer video playback**.

It works for music videos, live recordings, uploads and video podcasts.

## Lyrics

Lyrics follow the song. Click a line to jump to it. Songs without timed lyrics show the text.

## In the background

The music goes on when you close the window. The tray icon opens it again, where you left off, and quits Avocado. To end the music with the window instead, turn off **Settings → General → Keep playing when the window closes**.

Media keys and your desktop's media controls work, and so does `playerctl`:

```sh
playerctl -p avocado play-pause
playerctl -p avocado shuffle on
playerctl -p avocado loop Playlist
playerctl -p avocado open "https://music.youtube.com/playlist?list=<id>"
```

`open` takes links to songs and playlists on YouTube and YouTube Music.

Longer tasks, such as importing a library, show a ring at the top right. Click it to pause, stop or continue them.

Press `?` in the window for keyboard shortcuts.

## Storage

Songs and videos you played are kept on the disk, and played from there the next time. **Settings → Storage** shows how much that takes, sets the limit
(1 GB at first), and clears it. When it is full, what you haven't played for longest goes first.

| Folder | Holds |
|---|---|
| `~/.local/share/avocado` | Your profiles and libraries |
| `~/.config/avocado` | Settings |
| `~/.cache/avocado` | Songs, videos and pages. You can delete it |

With Flatpak, they are `data/avocado`, `config/avocado` and `cache/avocado` in `~/.var/app/moe.avocado.Avocado`.

## Troubleshooting

**The AppImage doesn't start and mentions FUSE.** Install your distribution's `fuse3`.

**The window doesn't open with Nix on another distribution than NixOS.** Start it with [nixGL](https://github.com/nix-community/nixGL), so that it finds your graphics driver.

**Google ended the login.** Sign in again in Settings → Profiles.

**Closing the window ends the music.** Turn on Settings → General → Keep playing when the window closes. It needs a desktop with a tray.

**Something else?** [Open an issue](https://github.com/Avocado-Desktop/app/issues).
