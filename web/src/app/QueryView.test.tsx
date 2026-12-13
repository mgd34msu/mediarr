import { keepPreviousData, QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it } from "vitest";
import { QueryView } from "./QueryView";

/** A read the test answers by hand, one request at a time. */
function server() {
  const waiting: { key: string; answer: (names: string[]) => void; refuse: (reason: string) => void }[] = [];
  const read = (key: string) =>
    new Promise<string[]>((resolve, reject) => {
      waiting.push({ key, answer: resolve, refuse: (reason) => reject(new Error(reason)) });
    });
  const next = () => {
    const request = waiting.shift();
    if (!request) throw new Error("nothing was asked for");
    return request;
  };
  return { read, next, asked: () => waiting.length };
}

function Names({ read }: { read: (key: string) => Promise<string[]> }) {
  const [page, setPage] = useState(1);
  const query = useQuery({ queryKey: ["names", page], queryFn: () => read(`page ${page}`), placeholderData: keepPreviousData, retry: false });
  return (
    <>
      <QueryView query={query} loading="Loading names" failure="The names could not be loaded.">
        {(names) => (
          <ul aria-label="Names">
            {names.map((name) => (
              <li key={name}>{name}</li>
            ))}
            <li>
              <button type="button" onClick={() => setPage(page + 1)}>
                Next page
              </button>
            </li>
          </ul>
        )}
      </QueryView>
      <button type="button" onClick={() => void query.refetch()}>
        Ask again
      </button>
    </>
  );
}

function shown(read: (key: string) => Promise<string[]>) {
  const queryClient = new QueryClient();
  render(
    <QueryClientProvider client={queryClient}>
      <Names read={read} />
    </QueryClientProvider>,
  );
}

const settle = () => act(async () => undefined);

describe("what a read shows", () => {
  it("says that it is loading, then shows what came", async () => {
    const api = server();
    shown(api.read);
    expect(screen.getByRole("status")).toHaveTextContent("Loading names");
    expect(screen.queryByRole("list")).not.toBeInTheDocument();
    api.next().answer(["anime"]);
    await waitFor(() => expect(screen.getByRole("list", { name: "Names" })).toHaveTextContent("anime"));
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
  });

  it("says that it failed and why, and asks again when told to", async () => {
    const api = server();
    shown(api.read);
    api.next().refuse("The server could not be reached.");
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("The names could not be loaded.");
    expect(alert).toHaveTextContent("The server could not be reached.");
    // Nothing was loaded before, so nothing is said about what is shown.
    expect(alert).not.toHaveTextContent("loaded before");

    await userEvent.click(within(alert).getByRole("button", { name: "Try again" }));
    expect(api.asked()).toBe(1);
    api.next().answer(["anime"]);
    await waitFor(() => expect(screen.getByRole("list", { name: "Names" })).toHaveTextContent("anime"));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("keeps what it had when asking again fails, and says that it may no longer be true", async () => {
    const api = server();
    shown(api.read);
    api.next().answer(["anime"]);
    await screen.findByRole("list", { name: "Names" });

    await userEvent.click(screen.getByRole("button", { name: "Ask again" }));
    api.next().refuse("Something went wrong on the server");
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("The names could not be loaded.");
    expect(alert).toHaveTextContent("Something went wrong on the server");
    expect(alert).toHaveTextContent("What is shown is what was loaded before, and may have changed since.");
    expect(screen.getByRole("list", { name: "Names" })).toHaveTextContent("anime");

    // Its button asks again, and the note goes when the answer comes.
    await userEvent.click(within(alert).getByRole("button", { name: "Try again" }));
    api.next().answer(["anime", "kids"]);
    await waitFor(() => expect(screen.getByRole("list", { name: "Names" })).toHaveTextContent("kids"));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
  });

  it("says that the next view is loading while the one before it is still shown, and leaves the reader where they were", async () => {
    const api = server();
    shown(api.read);
    api.next().answer(["anime"]);
    const list = await screen.findByRole("list", { name: "Names" });
    const button = screen.getByRole("button", { name: "Next page" });

    button.focus();
    await userEvent.keyboard("{Enter}");
    await settle();
    // The names of the first page are still there, said to be on their way out.
    expect(screen.getByRole("status")).toHaveTextContent("Loading names");
    expect(screen.getByRole("list", { name: "Names" })).toHaveTextContent("anime");
    expect(list.closest("[aria-busy]")).toHaveAttribute("aria-busy", "true");
    // The same list and the same button as before: what was in use was not thrown away and made anew.
    expect(screen.getByRole("list", { name: "Names" })).toBe(list);
    expect(button).toHaveFocus();

    api.next().answer(["kids"]);
    await waitFor(() => expect(screen.getByRole("list", { name: "Names" })).toHaveTextContent("kids"));
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.getByRole("list", { name: "Names" })).not.toHaveTextContent("anime");
    expect(screen.getByRole("button", { name: "Next page" })).toBe(button);
    expect(button).toHaveFocus();
    expect(list.closest("[aria-busy]")).toBeNull();
  });

  it("says that the next view failed, without what the view before it showed", async () => {
    const api = server();
    shown(api.read);
    api.next().answer(["anime"]);
    await screen.findByRole("list", { name: "Names" });
    await userEvent.click(screen.getByRole("button", { name: "Next page" }));
    api.next().refuse("Something went wrong on the server");
    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("The names could not be loaded.");
    // The first page's names are not passed off as the second's.
    expect(screen.queryByRole("list")).not.toBeInTheDocument();
    expect(alert).not.toHaveTextContent("loaded before");
  });
});
