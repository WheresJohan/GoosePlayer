# GoosePlayer

GoosePlayer is a Windows desktop media player for local video and audio, with a compact interface built around a playback dock. It combines the `libmpv` playback engine with a native YouTube view and tools for managing a personal video collection.

> **Release 0.8.0 r2:** [Download GoosePlayer 0.8.0 r2](https://github.com/WheresJohan/GoosePlayer/releases/tag/v0.8.0-r2), a maintenance rebuild for Windows. Existing 0.8.0 installations need a manual install; see [Current availability](#current-availability).

## Screenshots

The screenshots show GoosePlayer 0.8.0 on Windows 11. The film in the second one is a generated test clip.

![GoosePlayer start screen](screenshots/start-screen.png)

![GoosePlayer playing local media](screenshots/playback.png)

## Features

- Play local video and audio using the bundled LGPL `libmpv` engine.
- Use a floating playback dock, keyboard shortcuts, a command palette, and quick settings.
- Open links in the embedded YouTube view or resolve supported media links for playback.
- Browse folders and network sources, including DLNA, and organize videos in a library with TMDB metadata matching.
- Keep a play queue, recent history, and playback resume progress.
- Load and find subtitles, adjust subtitle timing and appearance, and use picture-subtitle OCR tools.
- Capture screenshots and export clips from local media.
- Use optional picture upscaling and sharpening presets.

These features are present in the current source tree; individual online services may require their own network access, account, or API credentials. YouTube sign-in is handled by the embedded YouTube site.

## System requirements

- Windows (the application uses Windows APIs and WebView2).
- Node.js 22.22.2 or later in the 22.x series, 24.15.0 or later in the 24.x series, or 26.0.0 or newer, to build from source.
- A Rust toolchain with the MSVC target, for the desktop build.
- The WebView2 Runtime for the embedded web view. It is commonly installed with Windows; if it is missing, the setup downloads it from Microsoft. To run a build from source, install Microsoft's Evergreen WebView2 Runtime yourself.

GoosePlayer 0.8.0 was tested on 64-bit Windows 11. Other versions of Windows are untested. On the "N" editions of Windows, MP4 clip export needs Microsoft's Media Feature Pack.

## Current availability

GoosePlayer 0.8.0 r2 is available as an x64 NSIS installer for Windows: [download `GoosePlayer_0.8.0_x64-setup.exe`](https://github.com/WheresJohan/GoosePlayer/releases/download/v0.8.0-r2/GoosePlayer_0.8.0_x64-setup.exe). See the [release notes](RELEASE_NOTES_0.8.0-r2.md) for the reliability fixes in this rebuild.

The app and updater version remain `0.8.0`. Install r2 manually; existing 0.8.0 installations will not be offered this same-version rebuild by automatic update.

**Windows installer notice:** This installer is unsigned (it has no Windows Authenticode signature). Windows may show an unknown publisher or a SmartScreen warning. Download and install at your own risk.

Automatic updates are verified. The player installs an update only when its Tauri updater signature matches the public key built into the app and the signature is bound to the exact version that the update feed announces. An update with a missing, wrong or unbound signature is refused. Use **Settings > About > Check for updates**, or turn on **Check for updates at start**.

## Build and development

From a fresh clone, install the packages, then start the Tauri development app:

```powershell
npm ci
npm run tauri dev
```

The engine files `libmpv-2.dll` and `libmpv-wrapper.dll` are checked in under `src-tauri/lib`, so nothing has to be downloaded or copied. `libmpv-wrapper.dll` needs the Microsoft Visual C++ runtime, so `vcruntime140.dll` is checked in there too and the installer puts it next to `gooseplayer.exe`.

To build the app:

```powershell
npm run tauri build -- --no-bundle
```

To build the installer as well:

```powershell
npm run tauri build -- --bundles nsis --no-sign
```

The repository's Cargo configuration sends build output to `src-tauri/target-p6`. Without `--no-sign`, the installer build ends with an error, because update signatures need the project's private key. Building locally does not make the result a signed public release.

`npm run check` checks the types, and `npm test` runs the interface tests. For the Rust tests, run `npm run build` once, then `cargo test` in `src-tauri`.

## Using GoosePlayer

1. Start the app, then choose **Open a file** or **Browse folders**, or drag a media file onto its window.
2. Use the dock to play or pause, seek, adjust volume, and open playback tools. Keyboard shortcuts and the command palette are available from the start screen.
3. Use **Library** to browse a video collection, **Open a link** for a supported media address, or **YouTube** to open YouTube in the embedded view.
4. Configure playback, subtitles, folders, services, and controls in **Settings**.

Online playback, metadata lookup, subtitle search, and network browsing depend on the relevant service and its availability. Some integrations require credentials configured in Settings.

## Data and privacy

The source stores player settings, history/resume information, and logs under `%LOCALAPPDATA%\GoosePlayer`; screenshot captures default to `%USERPROFILE%\Pictures\GoosePlayer`. Service features such as YouTube, TMDB, OpenSubtitles, and DLNA communicate with those services or devices when used. See [Third-party notices](THIRD_PARTY_NOTICES.md) for bundled components and attribution.

GoosePlayer's own code contains no telemetry and sends no usage data. It goes online only for the services above, to check GitHub for updates, to download the link helper when you ask for it, and for links and network folders that you open. The interface runs in Microsoft's WebView2 Runtime, which has its own privacy terms. If that runtime is missing, the setup downloads it from Microsoft.

## Acknowledgements and licensing

GoosePlayer uses Tauri, Svelte, and `libmpv`. The bundled engine is two unchanged files: `libmpv-2.dll`, which is mpv (LGPL 2.1 or later) with FFmpeg (LGPL 3 or later) inside, and `libmpv-wrapper.dll` (LGPL 2.1). Their exact origin, their source code and all other licenses are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) and the [licenses](licenses) folder.

GoosePlayer is licensed under the MIT License; see [LICENSE](LICENSE). TMDB is a third-party service; GoosePlayer is not endorsed or certified by TMDB.
