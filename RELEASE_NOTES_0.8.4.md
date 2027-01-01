# GoosePlayer 0.8.4 for Windows x64

## What's new since 0.8.3

- Your subtitle choice now follows you through a series. When you turn subtitles off, or pick a language in the subtitle menu, **Next**, **Previous** and autoplay keep that choice in the following video. A language you picked takes priority over the track saved for that video. Opening a video directly still uses its own saved choice.
- Settings open in a larger window in the middle of the player, with the categories listed down the left side. Use **Up** and **Down** to move between them.
- **Settings > Playback > Invert timeline wheel** reverses the scroll direction over the timeline.
- The subtitle menu opens next to its dock button, wherever the dock is placed and at any dock size.

Subtitles that are visible in one video count as "on" for the next one in the series, even if you never chose them. The language carries over only when the track has a language tag that matches exactly.

## Install or update

In GoosePlayer, open **Settings > About > Check for updates**. For a manual installation, run **GoosePlayer_0.8.4_x64-setup.exe**. Setup downloads Microsoft WebView2 if needed.

The installer has no Windows Authenticode signature. Windows may show an unknown publisher or SmartScreen warning. The in-app updater verifies a separate signature tied to the announced version.

The optional engine source ZIP keeps its original 0.8.0 folder name because the bundled playback engine files are unchanged.
