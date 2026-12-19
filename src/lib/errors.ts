/** What to say when mpv ends a file with the reason `error`. */
export function playbackErrorMessage(path: string): string {
  return /^[a-z][a-z0-9+.-]*:\/\//i.test(path)
    ? "This link cannot be played. Check the link and the connection."
    : "This file cannot be played";
}

/**
 * H9: the update offer is only for a reason that is not about the video itself.
 * The link helper is out of date when it fails to extract a page, not when
 * YouTube says the video is unavailable, private, removed, age-limited,
 * members-only, country-blocked or not started yet, or the site is unsupported.
 * The texts below are recorded yt-dlp reasons.
 */
const VIDEO_ITSELF: RegExp[] = [
  /video (is )?unavailable/i,
  /this video is unavailable/i,
  /private video/i,
  /video (is|has been) private/i,
  /has been removed/i,
  /removed by the (uploader|user)/i,
  /account (has been )?terminated/i,
  /sign in/i,
  /log ?in/i,
  /age[- ]?(restricted|limit|gated)/i,
  /members[- ]only/i,
  /join this channel/i,
  /not available in your country/i,
  /not available in this country/i,
  /geo[- ]?(restricted|blocked)/i,
  /blocked (it )?in your country/i,
  /has not begun/i,
  /will begin|premiere|upcoming/i,
  /live event will (start|begin)/i,
  /unsupported url/i,
  /not a valid url/i,
  /no video formats found/i,
  /requested format is not available/i,
];

export function linkProblemIsAboutTheVideo(reason: string): boolean {
  return VIDEO_ITSELF.some((rule) => rule.test(reason));
}

/** Whether the "the link helper may be out of date" offer belongs here. */
export function updateHintFor(reason: string): boolean {
  return !linkProblemIsAboutTheVideo(reason);
}
