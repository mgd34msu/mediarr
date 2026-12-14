import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach } from "vitest";

// Each test starts with an empty page.
afterEach(() => {
  cleanup();
});

// The test page has no modal dialogs of its own: it knows the element but not how to open
// one. These stand in with the part the components rely on (the open state and the close
// event); focus trapping and the backdrop are the browser's and are tested in a browser, for
// every dialog of the application at every size, in e2e/dialogs.spec.ts.
// Tests that run without a page at all (they say so in their first line) have no dialogs.
if (typeof HTMLDialogElement !== "undefined" && typeof HTMLDialogElement.prototype.showModal !== "function") {
  HTMLDialogElement.prototype.showModal = function showModal(this: HTMLDialogElement) {
    this.setAttribute("open", "");
  };
  HTMLDialogElement.prototype.close = function close(this: HTMLDialogElement) {
    if (!this.hasAttribute("open")) return;
    this.removeAttribute("open");
    this.dispatchEvent(new Event("close"));
  };
}
