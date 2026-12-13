import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ThemeButton } from "@/app/Shell";
import { applyStoredTheme, CANVAS, chooseTheme, currentTheme, useTheme } from "./theme";

/** Stands where the browser's answer to "does the system ask for the light theme" is; the test changes its mind for it. */
function system(light: boolean) {
  const listeners = new Set<() => void>();
  const query = {
    matches: light,
    addEventListener: (_: string, listener: () => void) => listeners.add(listener),
    removeEventListener: (_: string, listener: () => void) => listeners.delete(listener),
  };
  vi.stubGlobal("matchMedia", () => query);
  return {
    listening: () => listeners.size,
    change: (nowLight: boolean) => {
      query.matches = nowLight;
      act(() => {
        for (const listener of listeners) listener();
      });
    },
  };
}

const frameColours = () => [...document.querySelectorAll('meta[name="theme-color"]')].map((meta) => meta.getAttribute("content"));

beforeEach(() => {
  window.localStorage.clear();
  delete document.documentElement.dataset.theme;
  // As the page comes from the server: one colour for each system setting.
  document.head.innerHTML = '<meta name="theme-color" media="(prefers-color-scheme: dark)" content="#0b0d12"><meta name="theme-color" media="(prefers-color-scheme: light)" content="#f3f5fa">';
});

afterEach(() => {
  vi.unstubAllGlobals();
  document.head.innerHTML = "";
  delete document.documentElement.dataset.theme;
});

function Shown() {
  return <output>{useTheme()}</output>;
}

describe("the theme", () => {
  it("is the system's until the person chooses, and follows the system when it changes its mind", () => {
    const sys = system(false);
    render(<Shown />);
    expect(screen.getByRole("status")).toHaveTextContent("dark");
    sys.change(true);
    expect(screen.getByRole("status")).toHaveTextContent("light");
    expect(document.documentElement.dataset.theme).toBeUndefined();
    expect(frameColours()).toEqual([CANVAS.light, CANVAS.light]);
  });

  it("is one for the whole page: every button that switches it shows the same, whichever was pressed", async () => {
    system(false);
    // The frame has two of them in the page at once, one for each shape of the navigation.
    render(
      <>
        <ThemeButton />
        <ThemeButton />
        <Shown />
      </>,
    );
    expect(screen.getAllByRole("button", { name: "Switch to the light theme" })).toHaveLength(2);

    const [first, second] = screen.getAllByRole("button");
    if (!first || !second) throw new Error("two buttons were drawn");
    await userEvent.click(first);
    expect(screen.getAllByRole("button", { name: "Switch to the dark theme" })).toHaveLength(2);
    expect(screen.queryAllByRole("button", { name: "Switch to the light theme" })).toHaveLength(0);
    expect(screen.getByRole("status")).toHaveTextContent("light");
    expect(document.documentElement.dataset.theme).toBe("light");

    // The other one switches back, and the first follows.
    await userEvent.click(second);
    expect(screen.getAllByRole("button", { name: "Switch to the light theme" })).toHaveLength(2);
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(window.localStorage.getItem("mediarr-theme")).toBe("dark");
  });

  it("tells the browser the colour of the page in the theme that is in effect, each time it changes", () => {
    system(false);
    applyStoredTheme();
    expect(frameColours()).toEqual([CANVAS.dark, CANVAS.dark]);
    chooseTheme("light");
    expect(frameColours()).toEqual([CANVAS.light, CANVAS.light]);
    chooseTheme("dark");
    expect(frameColours()).toEqual([CANVAS.dark, CANVAS.dark]);
  });

  it("puts a remembered choice into effect at the start, over the system's", () => {
    system(false);
    window.localStorage.setItem("mediarr-theme", "light");
    applyStoredTheme();
    expect(document.documentElement.dataset.theme).toBe("light");
    expect(currentTheme()).toBe("light");
    expect(frameColours()).toEqual([CANVAS.light, CANVAS.light]);
  });

  it("makes the colour known to a page that came without one", () => {
    system(true);
    document.head.innerHTML = "";
    applyStoredTheme();
    expect(frameColours()).toEqual([CANVAS.light]);
  });

  it("is in effect for the visit also where nothing can be remembered", async () => {
    system(false);
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("storage is switched off");
    });
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("storage is switched off");
    });
    render(<ThemeButton />);
    await userEvent.click(screen.getByRole("button", { name: "Switch to the light theme" }));
    expect(screen.getByRole("button", { name: "Switch to the dark theme" })).toBeInTheDocument();
    expect(currentTheme()).toBe("light");
  });

  it("takes over a choice made in another tab", () => {
    system(false);
    render(<Shown />);
    act(() => {
      window.dispatchEvent(new StorageEvent("storage", { key: "mediarr-theme", newValue: "light" }));
    });
    expect(screen.getByRole("status")).toHaveTextContent("light");
    expect(frameColours()).toEqual([CANVAS.light, CANVAS.light]);
  });

  it("stops listening to the system once nothing shows the theme", () => {
    const sys = system(false);
    const shown = render(<Shown />);
    expect(sys.listening()).toBe(1);
    shown.unmount();
    expect(sys.listening()).toBe(0);
  });
});
