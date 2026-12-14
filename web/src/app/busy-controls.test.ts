// @vitest-environment node
import { readdirSync, readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

// A control that is switched off (the `disabled` attribute) while it has the keyboard drops
// the keyboard: someone who pressed it with Enter or Space is left nowhere, and a screen
// reader loses its place. So a control is never switched off because its own action is under
// way; it is marked busy instead (`busy` on Button, IconButton and Switch, `aria-disabled` on
// anything else), which refuses the press and keeps the keyboard. This reads every component
// of the application for a `disabled` that depends on something being under way.
describe("controls whose action is under way", () => {
  const src = new URL("../", import.meta.url);
  const files = (readdirSync(src, { recursive: true }) as string[])
    .map((file) => file.replaceAll("\\", "/"))
    .filter((file) => file.endsWith(".tsx") && !file.endsWith(".test.tsx"));

  it("are marked busy and keep the keyboard, never switched off", () => {
    expect(files.length).toBeGreaterThan(15);
    const found: string[] = [];
    let disabledProps = 0;
    for (const file of files) {
      const text = readFileSync(new URL(file, src), "utf8");
      for (const match of text.matchAll(/(?<![-\w])disabled=\{([^}]*)\}/g)) {
        disabledProps += 1;
        if (/isPending|isFetching|busy|saving|waiting/i.test(match[1] ?? "")) found.push(`${file}: disabled={${match[1]}}`);
      }
    }
    // Controls that cannot be used for another reason are switched off, and there are some.
    expect(disabledProps).toBeGreaterThan(5);
    expect(found).toEqual([]);
  });
});
