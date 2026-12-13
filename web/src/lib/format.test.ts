import { describe, expect, it } from "vitest";
import { formatBytes, formatDuration, formatInterval, formatRelative } from "./format";

describe("formatting", () => {
  it("shows sizes in the largest readable unit", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(1023)).toBe("1,023 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(250 * 1024 ** 3)).toBe("250 GB");
    expect(formatBytes(4.25 * 1024 ** 4)).toBe("4.3 TB");
    expect(formatBytes(-1)).toBe("unknown");
  });

  it("shows durations at the scale they have", () => {
    expect(formatDuration(12)).toBe("12 ms");
    expect(formatDuration(4200)).toBe("4 s");
    expect(formatDuration(125_000)).toBe("2 min 5 s");
    expect(formatDuration(3 * 3600_000 + 60_000)).toBe("3 h 1 min");
  });

  it("names intervals in whole units where they are whole", () => {
    expect(formatInterval(86_400)).toBe("Every day");
    expect(formatInterval(6 * 3600)).toBe("Every 6 hours");
    expect(formatInterval(300)).toBe("Every 5 minutes");
    expect(formatInterval(90)).toBe("Every 90 seconds");
  });

  it("places a moment relative to now, before or after", () => {
    const now = new Date("2026-06-01T12:00:00Z");
    expect(formatRelative("2026-06-01T11:55:00Z", now)).toBe("5 minutes ago");
    expect(formatRelative("2026-06-01T15:00:00Z", now)).toBe("in 3 hours");
    expect(formatRelative("2026-05-30T12:00:00Z", now)).toBe("2 days ago");
    expect(formatRelative("nonsense", now)).toBe("unknown");
  });
});
