import { expect, type Page, test } from "@playwright/test";
import { addressOf, headingOf, PAGES } from "./pages";
import { expectAccessible, expectFits, realtimeSwitch, seedTitle, unique } from "./support";

// Every page against a server that cannot be reached, a server that fails, and a server
// that is slow. In none of the three does a page pass off not knowing as knowing: it says
// that it is loading or that it failed, offers to try again, and shows no "nothing here",
// no "not found" and no number in the meantime. When the server is well again, trying again
// brings the page.

const API = /\/api\/v1\//;
const REASON = "The database did not answer in time";

/** What a page says only when the server told it that there is nothing: the empty states, "not found" among them. */
const emptiness = (page: Page) => page.locator("[data-empty]");
const retries = (page: Page) => page.getByRole("alert").getByRole("button", { name: "Try again" });

/** The digits on the cards of the home page; without an answer from the server there are none. */
async function numbersOnCards(page: Page): Promise<string[]> {
  return (await page.locator('[data-testid^="area-card-"]').allTextContents()).filter((text) => /\d/.test(text));
}

/**
 * Presses every "Try again" there is until none is left, as someone would. A read that could
 * not even start while another failed (what is in a root folder, before the root folders are
 * known) may fail on its own once it starts, and offer to try again in turn: done is when
 * nothing has failed and nothing is loading, and it stays so.
 */
async function tryAgain(page: Page, where: string): Promise<void> {
  await expect(async () => {
    const button = retries(page).first();
    if ((await button.count()) > 0) await button.click({ timeout: 2000 });
    await expect(page.getByRole("alert")).toHaveCount(0, { timeout: 3000 });
    await expect(page.locator("[data-loading]")).toHaveCount(0, { timeout: 5000 });
    await page.waitForTimeout(500);
    expect(await page.getByRole("alert").count()).toBe(0);
  }, where).toPass({ timeout: 45_000 });
}

/** The page as it is with a server that is well: its heading, nothing loading, nothing failed. */
async function expectWell(page: Page, heading: string, where: string): Promise<void> {
  await expect(page.getByRole("heading", { name: heading, level: 1 }), where).toBeVisible();
  await expect(page.locator("[data-loading]"), where).toHaveCount(0);
  await expect(page.getByRole("alert"), where).toHaveCount(0);
  await expect(page.locator("[data-unknown]"), where).toHaveCount(0);
}

for (const [kind, reason] of [
  ["cannot be reached", "The server could not be reached."],
  ["fails", REASON],
] as const) {
  test(`every page says so when the server ${kind}, shows nothing it does not know, and loads when asked again once the server is well`, async ({ page, request }, info) => {
    test.setTimeout(300_000);
    const movie = await seedTitle(request, info, "movie", { name: unique("Failing") });
    // The realtime channel is down as well, and stays down: what brings a page back here is the person asking again.
    const realtime = await realtimeSwitch(page);
    await realtime.drop();
    let well = false;
    await page.route(API, async (route) => {
      if (well) return route.continue();
      if (kind === "fails") return route.fulfill({ status: 500, contentType: "application/json", body: JSON.stringify({ code: "internal", message: REASON }) });
      return route.abort("connectionrefused");
    });

    for (const entry of PAGES) {
      const address = addressOf(entry, movie);
      const where = `${address} when the server ${kind}`;
      well = false;
      await page.goto(address);

      // The frame says what it could not load, with the reason and a way to try again.
      const frame = page.getByTestId("shell-problems");
      await expect(frame, where).toContainText(reason, { timeout: 20_000 });
      await expect(frame, where).toContainText("The media types could not be loaded: the navigation is without them.");
      await expect(frame, where).toContainText("it is not known whether safe mode is on.");
      await expect(frame, where).toContainText("it is not known whether something needs attention.");
      await expect(frame.getByRole("button", { name: "Try again" }), where).toBeVisible();
      // The navigation says that part of it is missing rather than being silently shorter.
      await expect(page.getByTestId("areas-unknown").filter({ visible: true }), where).toHaveCount(1);
      await expect(page.getByTestId("safe-mode-banner"), where).toHaveCount(0);

      // The page itself says so too, unless it is an address of nothing, which needs no answer to say that.
      const inPage = page.getByTestId("page").getByRole("alert");
      if (entry.route === null) {
        await expect(page.getByText("There is nothing at this address"), where).toBeVisible();
        await expect(inPage, where).toHaveCount(0);
      } else {
        await expect(inPage.first(), where).toContainText(reason, { timeout: 20_000 });
        await expect(inPage.first().getByRole("button", { name: "Try again" }), where).toBeVisible();
        await expect(emptiness(page), where).toHaveCount(0);
      }
      await expect(page.locator("[data-loading]"), where).toHaveCount(0, { timeout: 20_000 });
      expect(await numbersOnCards(page), where).toEqual([]);
      await expectFits(page, where);
      await expectAccessible(page, where);

      // The server is well again; nothing changes until someone asks again, and then the page is there.
      well = true;
      await tryAgain(page, where);
      await expectWell(page, headingOf(entry, movie), `${address} once the server is well again`);
    }
  });
}

test("every page says that it is loading while a slow server has not answered, and shows nothing it does not know yet", async ({ page, request }, info) => {
  test.setTimeout(300_000);
  const movie = await seedTitle(request, info, "movie", { name: unique("Slow") });
  let hold: Promise<void> = Promise.resolve();
  let release = (): void => undefined;
  await page.route(API, async (route) => {
    await hold;
    await route.continue().catch(() => undefined);
  });

  for (const entry of PAGES) {
    const address = addressOf(entry, movie);
    const where = `${address} while the server has not answered`;
    hold = new Promise<void>((resolve) => {
      release = resolve;
    });
    await page.goto(address);

    // The frame says that it is loading, at the place this size has for it, and the navigation that part of it is still to come.
    await expect(page.getByTestId("shell-loading").filter({ visible: true }), where).toHaveCount(1);
    await expect(page.locator("nav [data-loading]").filter({ hasText: "the media types", visible: true }), where).toHaveCount(1);
    if (entry.route === null) {
      await expect(page.getByText("There is nothing at this address"), where).toBeVisible();
    } else {
      await expect(page.getByTestId("page").locator("[data-loading]").first(), where).toBeAttached();
      await expect(emptiness(page), where).toHaveCount(0);
    }
    await expect(page.getByRole("alert"), where).toHaveCount(0);
    await expect(page.getByTestId("safe-mode-banner"), where).toHaveCount(0);
    expect(await numbersOnCards(page), where).toEqual([]);
    await expectFits(page, where);
    await expectAccessible(page, where);
    // Still so a while later: waiting does not turn into an answer.
    await page.waitForTimeout(1500);
    await expect(page.getByRole("alert"), where).toHaveCount(0);
    if (entry.route !== null) await expect(emptiness(page), where).toHaveCount(0);
    await expect(page.getByTestId("shell-loading").filter({ visible: true }), where).toHaveCount(1);

    release();
    await expectWell(page, headingOf(entry, movie), `${address} once the server has answered`);
  }
});
