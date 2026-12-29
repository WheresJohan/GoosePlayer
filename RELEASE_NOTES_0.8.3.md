# GoosePlayer 0.8.3 for Windows x64

## What's new since 0.8.2

- Open the queue with **Ctrl+Shift+Q** to see previews of local videos. Long queues now load only the rows you need. Use **Go to current** to return to the playing video.
- Drag a video to reorder it, press **Alt+Up** or **Alt+Down** on a focused row, or right-click and choose **To top**. Use **Home**, **End**, **Page Up** and **Page Down** to navigate.
- GoosePlayer remembers the subtitle track you choose for each local video, including **Off**. It recognizes Windows paths with different capitalization and subtitle filenames containing `#`.
- Queue previews check the original drive for library entries and videos tied to a disk. Each preview uses the color settings of its own video, so you can mix HDR and SDR videos in the same queue.

GoosePlayer automatically reopens an external subtitle only when it can verify the original drive. You may need to select subtitles on network shares again.

## Install or update

In GoosePlayer, open **Settings > About > Check for updates**. For a manual installation, run **GoosePlayer_0.8.3_x64-setup.exe**. Setup downloads Microsoft WebView2 if needed.

The installer has no Windows Authenticode signature. Windows may show an unknown publisher or SmartScreen warning. The in-app updater verifies a separate signature tied to the announced version.

The optional engine source ZIP keeps its original 0.8.0 folder name because the bundled playback engine files are unchanged.
