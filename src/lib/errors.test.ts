import { describe, expect, it } from "vitest";
import { linkProblemIsAboutTheVideo, playbackErrorMessage, updateHintFor } from "./errors";

describe("playback failures", () => {
  it("names a link as a link", () => {
    expect(playbackErrorMessage("http://127.0.0.1:8765/page.html")).toBe(
      "This link cannot be played. Check the link and the connection.",
    );
    expect(playbackErrorMessage("https://example.com/x.mp4")).toContain("This link cannot be played.");
  });

  it("names a local file as a file", () => {
    expect(playbackErrorMessage("C:\\Media\\Garbage.mp4")).toBe("This file cannot be played");
    expect(playbackErrorMessage("\\\\server\\share\\x.mp4")).toBe("This file cannot be played");
  });
});

describe("the update offer after a helper failure (H9)", () => {
  it("stays away for a reason about the video itself", () => {
    for (const reason of [
      "This video is unavailable",
      "Private video. Sign in if you've been granted access",
      "This video has been removed by the uploader",
      "Sign in to confirm you're not a bot",
      "Sign in to confirm your age",
      "This video is age-restricted",
      "Join this channel to get access to members-only content",
      "This video is not available in your country",
      "This live event has not begun. Check back later",
      "Unsupported URL: https://example.com/watch?v=x",
    ]) {
      expect(linkProblemIsAboutTheVideo(reason), reason).toBe(true);
      expect(updateHintFor(reason), reason).toBe(false);
    }
  });

  it("comes for an extraction failure", () => {
    for (const reason of [
      "Unable to extract player response",
      "Unable to extract initial data",
      "nsig extraction failed",
    ]) {
      expect(linkProblemIsAboutTheVideo(reason), reason).toBe(false);
      expect(updateHintFor(reason), reason).toBe(true);
    }
  });
});
