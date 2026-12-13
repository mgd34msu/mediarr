import { afterEach, describe, expect, it } from "vitest";
import { keepKeyboard } from "./keepKeyboard";

/** Lets the observer of the page see what was changed. */
const observed = () => new Promise((done) => setTimeout(done, 0));

describe("the keyboard when what had it is taken off the page", () => {
  let stop: () => void = () => undefined;
  afterEach(() => {
    stop();
    document.body.innerHTML = "";
  });

  function page() {
    document.body.innerHTML = `<main tabindex="-1"><ul><li><button>Delete anime</button></li><li><button>Delete drama</button></li></ul></main><aside><button>Elsewhere</button></aside>`;
    const main = document.querySelector("main") as HTMLElement;
    stop = keepKeyboard(() => main);
    const [anime, drama] = [...document.querySelectorAll("li button")] as HTMLButtonElement[];
    return { main, anime: anime as HTMLButtonElement, drama: drama as HTMLButtonElement, elsewhere: document.querySelector("aside button") as HTMLButtonElement };
  }

  it("comes back to the content of the page", async () => {
    const { main, anime } = page();
    anime.focus();
    anime.closest("li")?.remove();
    await observed();
    expect(document.activeElement).toBe(main);
  });

  it("stays where it is when something else is taken away", async () => {
    const { anime, drama } = page();
    anime.focus();
    drama.closest("li")?.remove();
    await observed();
    expect(document.activeElement).toBe(anime);
  });

  it("stays where the person put it after leaving what was then taken away", async () => {
    const { anime, elsewhere } = page();
    anime.focus();
    elsewhere.focus();
    anime.closest("li")?.remove();
    await observed();
    expect(document.activeElement).toBe(elsewhere);
  });

  it("is left to a modal dialog that is open", async () => {
    const { anime } = page();
    const dialog = document.createElement("dialog");
    dialog.setAttribute("open", "");
    document.body.append(dialog);
    anime.focus();
    anime.closest("li")?.remove();
    await observed();
    expect(document.activeElement).toBe(document.body);
  });

  it("is left alone once stopped", async () => {
    const { anime } = page();
    stop();
    anime.focus();
    anime.closest("li")?.remove();
    await observed();
    expect(document.activeElement).toBe(document.body);
  });
});
