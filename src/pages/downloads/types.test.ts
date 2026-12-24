import { describe, expect, it } from "vitest";
import th from "../../locales/th.json";
import { explainError, formatDuration, linkService } from "./types";

describe("downloads", () => {
  it("tells links from search words by their host", () => {
    expect(linkService(" https://open.spotify.com/track/1 ")).toBe("spotify");
    expect(linkService("https://music.youtube.com/watch?v=1")).toBe("youtube_music");
    expect(linkService("https://netflix.com/1")).toBe("other");
    expect(linkService("https://evil.example/?u=spotify.com")).toBe("other");
    expect(linkService("alan walker faded")).toBeNull();
  });

  it("explains failures in Thai", () => {
    for (const raw of [
      "TRACK_LINK_ONLY", "LIVE_STREAM", "[vimeo] 1: The web client only works when logged-in.",
      "unable to download video data: HTTP Error 403: Forbidden", "Video unavailable", "Unsupported URL: https://x",
      "error sending request for url", "Permission denied (os error 13)", "No space left on device", "???",
    ])
      expect(th).toHaveProperty([explainError(raw)]);
    expect(explainError("HTTP Error 403: Forbidden")).toMatch(/refused/);
  });

  it("writes lengths", () => {
    expect([formatDuration(262.4), formatDuration(3725), formatDuration(null)]).toEqual(["4:22", "1:02:05", ""]);
  });
});
