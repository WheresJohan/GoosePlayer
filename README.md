<p align="center">
  <img src="screenshots/banner.png" alt="GoosePlayer goose logo and name" width="100%">
</p>

GoosePlayer is a media player for Windows. It plays your local video and audio with the `libmpv` engine, keeps the controls in a compact floating dock, and adds a play queue, a video library, subtitle tools and a built-in YouTube view.

**[Download the latest release](https://github.com/WheresJohan/GoosePlayer/releases)** · [What's new in 0.8.4](RELEASE_NOTES_0.8.4.md) · [MIT License](LICENSE)

## Screenshots

![GoosePlayer start screen with two videos under Continue watching](screenshots/start-screen.png)

![GoosePlayer playing a video with subtitles and the floating playback dock](screenshots/playback.png)

| Play queue with previews | Video library with posters |
| --- | --- |
| ![Play queue with six videos and their previews](screenshots/play-queue.png) | ![Video library with posters, grouped by folder](screenshots/library.png) |
| **Subtitles** | **Quick settings** |
| ![Subtitle menu with track choice and delay controls](screenshots/subtitles.png) | ![Quick settings drawer with speed, tracks and picture options](screenshots/quick-settings.png) |
| **Folder browser** | |
| ![Folder browser showing a folder of videos](screenshots/folder-browser.png) | |

The screenshots come from a newer development build (0.8.5). In the released 0.8.4, the library layout is different. Apart from the start screen, they use made-up sample videos.

## Install

1. Open the [GitHub Releases page](https://github.com/WheresJohan/GoosePlayer/releases).
2. Download the Windows x64 installer, for example `GoosePlayer_0.8.4_x64-setup.exe`.
3. Run it. If the Microsoft WebView2 Runtime is missing, the setup downloads it from Microsoft.

> **The installer is unsigned** (it has no Windows Authenticode signature). Windows may show an unknown publisher or a SmartScreen warning. Download and install at your own risk.

GoosePlayer is for 64-bit Windows. Version 0.8.0 was tested on 64-bit Windows 11; other versions of Windows are untested. On the "N" editions of Windows, MP4 clip export needs Microsoft's Media Feature Pack.

## Update

Open **Settings > About > Check for updates**, or turn on **Check for updates at start**. You can also download the newer installer and run it yourself.

The in-app updater installs an update only when its Tauri updater signature matches the public key built into the app and is bound to the exact version that the update feed announces. An update with a missing, wrong or unbound signature is refused.

## Features

**Playback**
- Local video and audio, opened from a file dialog, a folder or by dragging onto the window.
- Resume where you left off, recently played videos and a searchable play history.
- Speed from 0.25x to 4x, A–B loop, repeat, frame stepping, chapters and optional intro, recap and credits skipping.
- Mini player, always on top, sleep timer and night mode.

**Queue and library**
- Play queue with previews of local videos, drag-and-drop reordering and M3U playlist save and load.
- Folder browser for local disks, network shares and DLNA media servers.
- Video library for your folders. Titles, years and posters come from TMDB and need your own TMDB API Read Access Token.

**Subtitles**
- Choose a track or turn subtitles off; GoosePlayer remembers the choice for each local video.
- Adjust delay and appearance, set preferred audio and subtitle languages, and fix timing by matching the subtitle to the sound (done on your PC).
- Search and download from OpenSubtitles with your own API key.
- Convert picture subtitles to text, or copy text from a paused picture, using Windows' offline text recognition.

**Picture and capture**
- Brightness, contrast and other picture controls, ambient glow, and optional upscaling and sharpening presets (Sharpen, FSR, Anime4K).
- Save or copy screenshots.
- Export clips from local media in the original format or as MP4, WebM or GIF.

**Online**
- Open media links and playlists.
- Browse YouTube in an embedded view of youtube.com. Sign-in is handled by the site itself.
- An optional link helper (`yt-dlp` with Deno), downloaded only when you ask for it in Settings, resolves supported links for playback.
- A bookmarklet and an optional `gooseplayer://` link type send pages from your browser to GoosePlayer.

Online features depend on the service and your network.

## Keyboard shortcuts

These are the defaults. Press `?` for the full list in the app, where you can also change them.

| Keys | Action |
| --- | --- |
| `Space` or `K` | Play / pause |
| `Left` / `Right` | Back / forward 5 seconds |
| `J` / `L` | Back / forward 10 seconds |
| `Up` / `Down` | Volume up / down |
| `M` | Mute |
| `[` / `]` | Slower / faster |
| `H` (hold) | 2x speed |
| `,` / `.` | Previous / next frame |
| `0` to `9` | Jump to 0% to 90% |
| `P` / `N` | Previous / next file |
| `F` | Fullscreen |
| `C` | Subtitles on / off |
| `Shift+S` | Find subtitles |
| `Z` / `Shift+Z` | Subtitles earlier / later |
| `A`, `B`, `Shift+B` | Set loop start, set loop end, clear loop |
| `I` | Media info and live stats |
| `Q` | Quick settings |
| `Ctrl+K` | Command palette |
| `Ctrl+O` / `Ctrl+U` | Open a file / open a link |
| `Ctrl+G` | Go to time |
| `Ctrl+H` | Play history |
| `Ctrl+Shift+Q` | Play queue |
| `Ctrl+Shift+M` | Mini player |
| `Ctrl+S` / `Ctrl+Shift+S` | Save / copy screenshot |
| `Shift+E` | Export clip |
| `Ctrl+Y` | YouTube |
| `Ctrl+Q` | Settings |

## Build from source

You need:

- Windows with the Microsoft [Evergreen WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/).
- Node.js 22.22.2 or later in the 22.x series, 24.15.0 or later in the 24.x series, or 26.0.0 or newer.
- A Rust toolchain with the MSVC target.

From a fresh clone, install the packages and start the development app:

```powershell
npm ci
npm run tauri dev
```

To build the app, or the app and its installer:

```powershell
npm run tauri build -- --no-bundle
npm run tauri build -- --bundles nsis --no-sign
```

Build output goes to `src-tauri/target-p6`. Without `--no-sign` the installer build ends with an error, because update signatures need the project's private key. A local build is not a signed public release.

The engine files `libmpv-2.dll` and `libmpv-wrapper.dll`, and the `vcruntime140.dll` they need, are checked in under `src-tauri/lib`, so there is nothing extra to download.

Checks: `npm run check` for types and `npm test` for the interface tests. For the Rust tests, run `npm run build` once, then `cargo test` in `src-tauri`.

## Data and privacy

Settings, history, resume positions and logs are stored under `%LOCALAPPDATA%\GoosePlayer`. Screenshots go to `%USERPROFILE%\Pictures\GoosePlayer` by default. API keys and tokens are kept in Windows' Credential Manager. The uninstaller can also delete the app data and saved keys.

GoosePlayer's own code contains no telemetry and sends no usage data. It goes online only for the services you use (such as YouTube, TMDB, OpenSubtitles and DLNA devices), to check GitHub for updates, to download the link helper when you ask for it, and for links and network folders that you open. The interface runs in Microsoft's WebView2 Runtime, which has its own privacy terms.

## License and notices

GoosePlayer is licensed under the MIT License; see [LICENSE](LICENSE).

It uses Tauri, Svelte and `libmpv`. The bundled engine is two unchanged files: `libmpv-2.dll`, which is mpv (LGPL 2.1 or later) with FFmpeg (LGPL 3 or later) inside, and `libmpv-wrapper.dll` (LGPL 2.1). Their exact origin, their source code and all other licenses are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and the [licenses](licenses) folder.

This program uses TMDB and the TMDB APIs but is not endorsed, certified, or otherwise approved by TMDB.
