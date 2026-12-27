<script lang="ts">
  let { name, size = 20 }: { name: string; size?: number } = $props();

  const filled = new Set(["play", "pause"]);
  const paths: Record<string, string[]> = {
    play: ["M8 5v14l11-7z"],
    pause: ["M6 5h4v14H6z", "M14 5h4v14h-4z"],
    volume: ["M4 9v6h4l5 4V5L8 9H4z", "M16.5 8.5a5 5 0 010 7", "M19 6a8.5 8.5 0 010 12"],
    "volume-low": ["M4 9v6h4l5 4V5L8 9H4z", "M16.5 9.5a3.5 3.5 0 010 5"],
    "volume-muted": ["M4 9v6h4l5 4V5L8 9H4z", "M16 9l5 6", "M21 9l-5 6"],
    subtitles: ["M3 5h18v14H3z", "M6 12h4", "M12 12h3", "M6 16h9"],
    settings: [
      "M12 8.6a3.4 3.4 0 100 6.8 3.4 3.4 0 000-6.8z",
      "M19.4 15a1.7 1.7 0 00.34 1.86l.06.06-2 3.46-.07-.03a1.7 1.7 0 00-1.82.11 7.7 7.7 0 01-1.7 1 1.7 1.7 0 00-1.2 1.56V23h-4v-.02a1.7 1.7 0 00-1.2-1.55 7.7 7.7 0 01-1.7-1 1.7 1.7 0 00-1.82-.11l-.07.03-2-3.46.06-.06A1.7 1.7 0 004.6 15a7.8 7.8 0 010-2 1.7 1.7 0 00-.34-1.86l-.06-.06 2-3.46.07.03a1.7 1.7 0 001.82-.11 7.7 7.7 0 011.7-1A1.7 1.7 0 0011 4.98V5h4v-.02a1.7 1.7 0 001.2 1.55 7.7 7.7 0 011.7 1 1.7 1.7 0 001.82.11l.07-.03 2 3.46-.06.06A1.7 1.7 0 0019.4 13a7.8 7.8 0 010 2z",
    ],
    fullscreen: ["M4 9V4h5", "M20 9V4h-5", "M4 15v5h5", "M20 15v5h-5"],
    "exit-fullscreen": ["M9 4v5H4", "M15 4v5h5", "M9 20v-5H4", "M15 20v-5h5"],
    chapters: ["M8 6h13", "M8 12h13", "M8 18h13", "M3 6h.01", "M3 12h.01", "M3 18h.01"],
    queue: ["M3 6h18", "M3 12h9", "M3 18h9", "M16 11.5v7l5-3.5z"],
    info: ["M12 22a10 10 0 100-20 10 10 0 000 20z", "M12 11v6", "M12 7.5h.01"],
    folder: ["M3 7a2 2 0 012-2h5l2 2h7a2 2 0 012 2v8a2 2 0 01-2 2H5a2 2 0 01-2-2z"],
    link: [
      "M10 13a4 4 0 006 0l2-2a4 4 0 00-6-6l-1 1",
      "M14 11a4 4 0 00-6 0l-2 2a4 4 0 006 6l1-1",
    ],
    keyboard: ["M3 7h18v10H3z", "M7 11h.01", "M11 11h.01", "M15 11h.01", "M19 11h.01", "M7 14h10"],
    minimize: ["M5 12h14"],
    maximize: ["M5 5h14v14H5z"],
    restore: ["M8 8V5h11v11h-3", "M5 8h11v11H5z"],
    close: ["M6 6l12 12", "M18 6L6 18"],
    "chevron-down": ["M6 9l6 6 6-6"],
    "chevron-left": ["M15 5l-7 7 7 7"],
    "chevron-right": ["M9 5l7 7-7 7"],
    camera: ["M4 8h3l2-2h6l2 2h3v11H4z", "M12 16a3 3 0 100-6 3 3 0 000 6z"],
    copy: ["M9 9h11v11H9z", "M5 15V4h11"],
    repeat: ["M4 11V8a3 3 0 013-3h11l-2-2", "M20 13v3a3 3 0 01-3 3H6l2 2"],
    "repeat-one": ["M4 11V8a3 3 0 013-3h11l-2-2", "M20 13v3a3 3 0 01-3 3H6l2 2", "M12 9l1-1v5"],
    skip: ["M5 6l9 6-9 6z", "M16 6v12"],
    flag: ["M6 21V4h9l-2 4 2 4H6"],
    trash: ["M4 7h16", "M9 7V4h6v3", "M6 7l1 13h10l1-13", "M10 11v5", "M14 11v5"],
    monitor: ["M3 5h18v11H3z", "M9 20h6", "M12 16v4"],
    speed: ["M12 21a9 9 0 100-18 9 9 0 000 18z", "M12 12l4-3"],
    sun: [
      "M12 8a4 4 0 100 8 4 4 0 000-8z",
      "M12 2v2",
      "M12 20v2",
      "M2 12h2",
      "M20 12h2",
      "M4.9 4.9l1.4 1.4",
      "M17.7 17.7l1.4 1.4",
      "M4.9 19.1l1.4-1.4",
      "M17.7 6.3l1.4-1.4",
    ],
    moon: ["M21 13A9 9 0 1111 3a7 7 0 0010 10z"],
    reset: ["M4 12a8 8 0 101.5-4.7", "M4 4v5h5"],
    rotate: ["M20 12a8 8 0 11-1.5-4.7", "M20 4v5h-5"],
    home: ["M4 11l8-7 8 7", "M6 10v10h12V10", "M10 20v-6h4v6"],
    check: ["M5 13l4 4L19 7"],
    plus: ["M12 5v14", "M5 12h14"],
    minus: ["M5 12h14"],
    film: ["M4 4h16v16H4z", "M8 4v16", "M16 4v16", "M4 9h16", "M4 15h16"],
  };
</script>

<svg
  viewBox="0 0 24 24"
  width={size}
  height={size}
  fill={filled.has(name) ? "currentColor" : "none"}
  stroke={filled.has(name) ? "none" : "currentColor"}
  stroke-width="1.7"
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
  focusable="false"
>
  {#each paths[name] ?? [] as d}
    <path {d} />
  {/each}
</svg>
