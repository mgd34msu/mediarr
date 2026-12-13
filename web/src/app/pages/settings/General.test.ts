import { describe, expect, it } from "vitest";
import description from "@/lib/openapi.json";
import { fromDraft, SECTIONS, type SectionSpec, toDraft, wordsOf } from "./General";

describe("the name of a setting nobody wrote a label for", () => {
  it("is its key in words, with a capital at the start only", () => {
    expect(wordsOf("checkHistoryDays")).toBe("Check history days");
    expect(wordsOf("podcasts")).toBe("Podcasts");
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

const megabytes: SectionSpec = {
  title: "Logging",
  fields: { rotateSizeBytes: { label: "Size", scale: 1_048_576, whole: true, storedIn: "bytes" }, filesKept: { label: "Files", whole: true } },
};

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

  it("refuses a fraction where the setting is a whole number, says so, and sends nothing of it", () => {
    const stored = { rotateSizeBytes: 1_048_576, filesKept: 50 };
    for (const typed of ["2.6", "0.5", "49.999", "1e-3"]) {
      const { document, errors } = fromDraft({ rotateSizeBytes: "1", filesKept: typed }, stored, megabytes);
      expect(errors, typed).toEqual({ filesKept: "A whole number." });
      // Not rounded to the nearest whole number and sent as if that had been typed.
      expect(document, typed).toEqual({ rotateSizeBytes: 1_048_576 });
    }
    for (const typed of ["12", " 12 ", "12.0", "1.2e1"]) {
      expect(fromDraft({ rotateSizeBytes: "1", filesKept: typed }, stored, megabytes), typed).toEqual({ document: { rotateSizeBytes: 1_048_576, filesKept: 12 }, errors: {} });
    }
  });

  it("takes a fraction of the shown unit when it is a whole number of the stored one, and refuses it when it is not", () => {
    const stored = { rotateSizeBytes: 1_048_576, filesKept: 50 };
    expect(fromDraft({ rotateSizeBytes: "0.5", filesKept: "50" }, stored, megabytes)).toEqual({ document: { rotateSizeBytes: 524_288, filesKept: 50 }, errors: {} });
    const { document, errors } = fromDraft({ rotateSizeBytes: "0.3", filesKept: "50" }, stored, megabytes);
    expect(errors).toEqual({ rotateSizeBytes: "A number that is a whole number of bytes." });
    expect(document).toEqual({ filesKept: 50 });
  });

  it("sends a number as it was typed where nothing here says whether the setting takes fractions", () => {
    // A section a media type brings: the server knows what the setting is and refuses what does not fit.
    const stored = { days: 7, ratio: 0.5 };
    expect(fromDraft({ days: "2.6", ratio: "0.25" }, stored, undefined)).toEqual({ document: { days: 2.6, ratio: 0.25 }, errors: {} });
    expect(fromDraft({ days: "3", ratio: "2" }, stored, undefined)).toEqual({ document: { days: 3, ratio: 2 }, errors: {} });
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

describe("what the form knows about the settings that ship", () => {
  // The description of the API names the schema of each section; the form's own list says
  // which of their numbers are whole. The two must agree, for every number of every section.
  const SCHEMAS: Record<string, string> = { backup: "BackupSettings", history: "HistorySettings", logs: "LogSettings" };
  const schemas = description.components.schemas as unknown as Record<string, { properties: Record<string, { type?: string }> }>;

  it("covers the sections the form names, and no other", () => {
    expect(Object.keys(SECTIONS).sort()).toEqual(Object.keys(SCHEMAS).sort());
  });

  it("holds a number to whole numbers exactly where the server takes only whole numbers", () => {
    let numbers = 0;
    for (const [section, schema] of Object.entries(SCHEMAS)) {
      const properties = schemas[schema]?.properties ?? {};
      expect(Object.keys(properties).length, schema).toBeGreaterThan(0);
      for (const [key, property] of Object.entries(properties)) {
        const whole = SECTIONS[section]?.fields[key]?.whole === true;
        expect(whole, `${section}.${key} is ${property.type ?? "not a number"} to the server`).toBe(property.type === "integer");
        if (property.type === "integer" || property.type === "number") numbers += 1;
      }
    }
    // Six settings are numbers today; a count of none would mean nothing was compared.
    expect(numbers).toBeGreaterThanOrEqual(6);
  });
});
