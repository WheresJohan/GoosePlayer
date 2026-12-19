# GoosePlayer 0.8.0 r2

This maintenance release improves reliability when managing play history, queues, video libraries, and exported clips.

The app version remains `0.8.0`. Install this rebuild manually; existing 0.8.0 installations will not be offered it by automatic update.

- Clearing history or recent videos also clears the corresponding resume positions. Older playback sessions and other windows can no longer bring cleared entries back.
- The play queue stays in sync with playback when you reorder, sort, or load a playlist. The currently playing item stays selected, and failed saves restore the previous queue.
- Library scans detect changes in nested folders and retry when a folder is unavailable or a scan is incomplete, preserving existing library entries until a complete scan succeeds.
- Clip exports are checked before replacing a file. Cancelling or encountering a failed or incomplete export preserves the existing destination, and the source video cannot be selected as the destination.
- Settings and library changes are preserved when multiple windows save at the same time.
