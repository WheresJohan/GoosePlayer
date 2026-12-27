# GoosePlayer 0.8.2 for Windows x64

## What's new since 0.8.1

- Choose Minimal or Classic under **Settings > Interface > Dock theme**. Open the play queue from either dock or press **Ctrl+Shift+Q**.
- Navigate with Back and Forward or enter a folder path. Tracked folders stay in your library when a drive is disconnected. Reconnect the original drive and choose **Scan now**. Untracking a folder leaves its files alone.
- Right-click a video to play it next, add it to the queue, or remove it from Recent without deleting the file.
- Settings are grouped into tabs. The app and Windows shortcuts have updated icons.
- Opening a new file or returning Home takes priority over an earlier request. Local paths with mixed Windows separators now trigger end-of-playback actions correctly. Some YouTube videos may take a few seconds longer to start while the audio becomes available.
- When a video ends or the sleep timer expires, GoosePlayer asks before scheduling a PC shutdown. Choose **Yes** to start the 30-second countdown. You can still select **Cancel shutdown** during the countdown.

## Install or update

In GoosePlayer, open **Settings > About > Check for updates**. For a manual installation, download and run **GoosePlayer_0.8.2_x64-setup.exe**. Setup downloads Microsoft WebView2 if needed.

The installer has no Windows Authenticode signature. Windows may show an unknown publisher or a SmartScreen warning. Only run it if you trust the download. The in-app updater verifies a separate signature tied to the announced version.

The optional engine source ZIP retains its original 0.8.0 folder name because both playback engine files are unchanged.
