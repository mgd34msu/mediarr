// @vitest-environment node
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { CANVAS } from "./theme";

// The colour of the page is written down in three places that cannot read each other: the
// style sheet that paints it, the page as it is before any script ran, and the script that
// tells the browser about it afterwards. They must say the same.
describe("the colour of the page in each theme", () => {
  const styles = readFileSync(new URL("../styles.css", import.meta.url), "utf8");
  const page = readFileSync(new URL("../../index.html", import.meta.url), "utf8");
  const canvasIn = (rule: RegExp) => new RegExp(`${rule.source} \\{[^}]*--canvas: (#[0-9a-f]{6});`).exec(styles)?.[1];

  it("is the same in the style sheet as in what the browser is told", () => {
    expect({
      dark: canvasIn(/:root/),
      light: canvasIn(/:root\[data-theme="light"\]/),
      lightBySystem: canvasIn(/:root:not\(\[data-theme\]\)/),
    }).toEqual({ dark: CANVAS.dark, light: CANVAS.light, lightBySystem: CANVAS.light });
  });

  it("is the same in the page as it is served, one for each setting of the system", () => {
    const metas = [...page.matchAll(/<meta name="theme-color" media="\(prefers-color-scheme: (dark|light)\)" content="(#[0-9a-f]{6})" \/>/g)].map((meta) => [meta[1], meta[2]]);
    expect(metas).toEqual([
      ["dark", CANVAS.dark],
      ["light", CANVAS.light],
    ]);
  });
});
