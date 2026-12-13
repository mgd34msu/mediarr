import { describe, expect, it } from "vitest";
import { fromDraft, type SectionSpec, toDraft, wordsOf } from "./General";

describe("the name of a setting nobody wrote a label for", () => {
  it("is its key in words, with a capital at the start only", () => {
    expect(wordsOf("checkHistoryDays")).toBe("Check history days");
    expect(wordsOf("audiobooks")).toBe("Audiobooks");
    expect(wordsOf("commandHistoryDays")).toBe("Command history days");
    expect(wordsOf("keep7Days")).toBe("Keep7 days");
  });

  it("reads keys written with underscores or dashes the same way", () => {
    expect(wordsOf("check_history_days")).toBe("Check history days");
    expect(wordsOf("rotate-size-bytes")).toBe("Rotate size bytes");
    expect(wordsOf("__padded__")).toBe("Padded");
    expect(wordsOf("")).toBe("");
  });
});

const megabytes: SectionSpec = { title: "Logging", fields: { rotateSizeBytes: { label: "Size", scale: 1_048_576 }, filesKept: { label: "Files" } } };

describe("what is typed into a settings form", () => {
  it("starts as the stored document with its numbers as text, in the unit the field is shown in", () => {
    expect(toDraft({ folder: "backups", intervalDays: 7, enabled: true }, undefined)).toEqual({ folder: "backups", intervalDays: "7", enabled: true });
    expect(toDraft({ rotateSizeBytes: 2_621_440, filesKept: 50, fileLevel: "info" }, megabytes)).toEqual({ rotateSizeBytes: "2.5", filesKept: "50", fileLevel: "info" });
    expect(toDraft({}, megabytes)).toEqual({});
  });

  it("becomes a document again, with numbers where numbers were stored", () => {
    const stored = { folder: "backups", intervalDays: 7, enabled: true };
    const typed = { folder: "elsewhere", intervalDays: " 14 ", enabled: false };
    expect(fromDraft(typed, stored, undefined)).toEqual({ document: { folder: "elsewhere", intervalDays: 14, enabled: false }, errors: {} });
  });

  it("comes back unchanged when nothing was typed", () => {
    const stored = { rotateSizeBytes: 1_048_576, filesKept: 50, fileLevel: "info", ratio: 0.5 };
    expect(fromDraft(toDraft(stored, megabytes), stored, megabytes)).toEqual({ document: stored, errors: {} });
  });

  it("turns the shown unit back into the stored one", () => {
    const stored = { rotateSizeBytes: 1_048_576, filesKept: 50 };
    expect(fromDraft({ rotateSizeBytes: "2.5", filesKept: "12" }, stored, megabytes).document).toEqual({ rotateSizeBytes: 2_621_440, filesKept: 12 });
  });

  it("keeps a whole number whole and lets a fraction be one", () => {
    const stored = { days: 7, ratio: 0.5 };
    expect(fromDraft({ days: "2.6", ratio: "0.25" }, stored, undefined).document).toEqual({ days: 3, ratio: 0.25 });
  });

  it("names the fields that are not numbers and leaves them out of the document", () => {
    const stored = { days: 7, kept: 3, label: "x" };
    for (const typed of ["", "   ", "many", "1,5", "Infinity", "NaN", "7 days"]) {
      const { document, errors } = fromDraft({ days: typed, kept: "4", label: "y" }, stored, undefined);
      expect(errors, typed).toEqual({ days: "A number." });
      expect(document, typed).toEqual({ kept: 4, label: "y" });
    }
  });

  it("leaves text that happens to be digits as text", () => {
    expect(fromDraft({ folder: "2026" }, { folder: "backups" }, undefined).document).toEqual({ folder: "2026" });
  });
});
