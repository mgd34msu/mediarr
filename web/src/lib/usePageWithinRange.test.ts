import { renderHook } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { lastPageOf, usePageWithinRange } from "./usePageWithinRange";

describe("the last page of a list", () => {
  it("is the first when the list is empty or fits on one page", () => {
    expect(lastPageOf(0)).toBe(1);
    expect(lastPageOf(1)).toBe(1);
    expect(lastPageOf(50)).toBe(1);
  });

  it("is one more for every page that is begun", () => {
    expect(lastPageOf(51)).toBe(2);
    expect(lastPageOf(100)).toBe(2);
    expect(lastPageOf(101)).toBe(3);
    expect(lastPageOf(7, 3)).toBe(3);
  });
});

describe("a list shown at a page past its end", () => {
  const shown = (total: number | undefined, page: number, isPlaceholderData = false) => {
    const goTo = vi.fn<(page: number) => void>();
    const hook = renderHook(({ total, page, isPlaceholderData }) => usePageWithinRange({ data: total === undefined ? undefined : { total }, isPlaceholderData }, page, goTo), {
      initialProps: { total, page, isPlaceholderData },
    });
    return { goTo, hook };
  };

  it("is taken to its last page", () => {
    expect(shown(55, 9).goTo.mock.calls).toEqual([[2]]);
    expect(shown(50, 2).goTo.mock.calls).toEqual([[1]]);
    expect(shown(0, 4).goTo.mock.calls).toEqual([[1]]);
  });

  it("stays where it is on a page it has", () => {
    expect(shown(55, 1).goTo).not.toHaveBeenCalled();
    expect(shown(55, 2).goTo).not.toHaveBeenCalled();
    expect(shown(0, 1).goTo).not.toHaveBeenCalled();
  });

  it("waits for the answer before deciding", () => {
    const { goTo, hook } = shown(undefined, 3);
    expect(goTo).not.toHaveBeenCalled();
    // What is still shown from the page before says nothing about this one.
    hook.rerender({ total: 20, page: 3, isPlaceholderData: true });
    expect(goTo).not.toHaveBeenCalled();
    hook.rerender({ total: 120, page: 3, isPlaceholderData: false });
    expect(goTo).not.toHaveBeenCalled();
  });

  it("follows a list that became shorter while it was shown, once", () => {
    const { goTo, hook } = shown(55, 2);
    hook.rerender({ total: 50, page: 2, isPlaceholderData: false });
    expect(goTo.mock.calls).toEqual([[1]]);
    hook.rerender({ total: 50, page: 2, isPlaceholderData: false });
    hook.rerender({ total: 50, page: 1, isPlaceholderData: false });
    expect(goTo).toHaveBeenCalledTimes(1);
  });
});
