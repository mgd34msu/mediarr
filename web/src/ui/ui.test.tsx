import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { Button, IconButton } from "./Button";
import { type Column, DataList } from "./DataList";
import { ConfirmDialog, Dialog } from "./Dialog";
import { Banner, ErrorState } from "./feedback";
import { Switch, TextField } from "./form";
import { Icon } from "./Icon";
import { Pagination } from "./Pagination";
import { ToastProvider, useToast } from "./toast";

describe("Button", () => {
  it("cannot be pressed again while its action is under way", async () => {
    const onClick = vi.fn();
    render(
      <Button busy onClick={onClick}>
        Save
      </Button>,
    );
    const button = screen.getByRole("button", { name: "Save" });
    // Said to be unavailable, rather than switched off: see the next test for why.
    expect(button).toHaveAttribute("aria-disabled", "true");
    expect(button).toHaveAttribute("aria-busy", "true");
    await userEvent.click(button);
    expect(onClick).not.toHaveBeenCalled();
  });

  it("keeps the keyboard while its action is under way, and does not send its form again", async () => {
    const sent = vi.fn((event: SubmitEvent) => event.preventDefault());
    function Form() {
      const [busy, setBusy] = useState(false);
      return (
        <form onSubmit={(event) => sent(event.nativeEvent as SubmitEvent)}>
          <TextField label="Label" defaultValue="anime" />
          <Button type="submit" busy={busy} onClick={() => setBusy(true)}>
            Save
          </Button>
        </form>
      );
    }
    render(<Form />);
    const button = screen.getByRole("button", { name: "Save" });
    button.focus();
    await userEvent.keyboard("{Enter}");
    expect(sent).toHaveBeenCalledTimes(1);
    expect(button).toHaveAttribute("aria-busy", "true");
    expect(button).toHaveFocus();
    // Neither the button nor Enter in a field of its form sends it a second time.
    await userEvent.keyboard("{Enter}");
    await userEvent.click(screen.getByLabelText("Label"));
    await userEvent.keyboard("{Enter}");
    expect(sent).toHaveBeenCalledTimes(1);
  });

  it("is switched off when it is not to be used at all", () => {
    render(
      <Button busy disabled>
        Save
      </Button>,
    );
    expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
  });

  it("with only an icon, also keeps the keyboard and refuses a second press while its action is under way", async () => {
    const pressed = vi.fn();
    function Run() {
      const [busy, setBusy] = useState(false);
      return (
        <IconButton
          icon="play"
          label="Run Housekeeping now"
          busy={busy}
          onClick={() => {
            pressed();
            setBusy(true);
          }}
        />
      );
    }
    render(<Run />);
    const button = screen.getByRole("button", { name: "Run Housekeeping now" });
    button.focus();
    await userEvent.keyboard("{Enter}");
    await userEvent.keyboard("{Enter}");
    await userEvent.keyboard(" ");
    expect(pressed).toHaveBeenCalledTimes(1);
    expect(button).toHaveAttribute("aria-disabled", "true");
    expect(button).toHaveFocus();
  });

  it("has a name even when it shows only an icon", () => {
    render(<IconButton icon="trash" label="Delete the tag anime" />);
    expect(screen.getByRole("button", { name: "Delete the tag anime" })).toBeInTheDocument();
  });
});

describe("Icon", () => {
  it("draws a stand-in for a name it does not have", () => {
    const { container } = render(
      <>
        <Icon name="film" />
        <Icon name="an-icon-nobody-drew" />
      </>,
    );
    const drawn = [...container.querySelectorAll("svg")].map((svg) => svg.getAttribute("data-icon"));
    expect(drawn).toEqual(["film", "generic"]);
  });

  it("is hidden from screen readers unless it carries meaning of its own", () => {
    const { container } = render(
      <>
        <Icon name="warning" />
        <Icon name="warning" title="Needs attention" />
      </>,
    );
    const [decorative] = [...container.querySelectorAll("svg")];
    expect(decorative).toHaveAttribute("aria-hidden", "true");
    expect(screen.getByRole("img", { name: "Needs attention" })).toBeInTheDocument();
  });
});

describe("Dialog", () => {
  function Example({ onConfirm }: { onConfirm: () => void }) {
    const [open, setOpen] = useState(false);
    return (
      <>
        <Button onClick={() => setOpen(true)}>Delete</Button>
        <ConfirmDialog open={open} title="Delete the tag?" confirmLabel="Delete" destructive onConfirm={onConfirm} onClose={() => setOpen(false)}>
          Nothing that carries the tag is deleted.
        </ConfirmDialog>
      </>
    );
  }

  it("opens as a modal with its title as its name, and closes on cancel without confirming", async () => {
    const onConfirm = vi.fn();
    render(<Example onConfirm={onConfirm} />);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: "Delete" }));
    const dialog = screen.getByRole("dialog", { name: "Delete the tag?" });
    expect(dialog).toHaveAttribute("open");
    expect(within(dialog).getByText("Nothing that carries the tag is deleted.")).toBeInTheDocument();

    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it("confirms only when the confirming button is pressed", async () => {
    const onConfirm = vi.fn();
    render(<Example onConfirm={onConfirm} />);
    await userEvent.click(screen.getByRole("button", { name: "Delete" }));
    await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Delete" }));
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it("closes from its close button and renders nothing while closed", async () => {
    const onClose = vi.fn();
    const { rerender } = render(
      <Dialog open title="Add a root folder" onClose={onClose}>
        <p>Body</p>
      </Dialog>,
    );
    await userEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(onClose).toHaveBeenCalled();
    rerender(
      <Dialog open={false} title="Add a root folder" onClose={onClose}>
        <p>Body</p>
      </Dialog>,
    );
    expect(screen.queryByText("Body")).not.toBeInTheDocument();
  });
});

describe("where a dialog puts the reader", () => {
  it("starts at the first thing in its body that can be used, not at the cross in its corner", async () => {
    function Form() {
      const [open, setOpen] = useState(false);
      return (
        <>
          <Button onClick={() => setOpen(true)}>Add tag</Button>
          {open ? (
            <Dialog open title="Add a tag" onClose={() => setOpen(false)} footer={<Button onClick={() => setOpen(false)}>Cancel</Button>}>
              <TextField label="Label" defaultValue="" />
            </Dialog>
          ) : null}
        </>
      );
    }
    render(<Form />);
    await userEvent.click(screen.getByRole("button", { name: "Add tag" }));
    expect(screen.getByLabelText("Label")).toHaveFocus();
  });

  it("starts at the button that changes nothing when its body has nothing to use", async () => {
    function Ask() {
      const [open, setOpen] = useState(false);
      return (
        <>
          <Button onClick={() => setOpen(true)}>Delete</Button>
          <ConfirmDialog open={open} title="Delete the tag?" confirmLabel="Delete tag" destructive onConfirm={() => undefined} onClose={() => setOpen(false)}>
            Nothing carries it.
          </ConfirmDialog>
        </>
      );
    }
    render(<Ask />);
    await userEvent.click(screen.getByRole("button", { name: "Delete" }));
    expect(within(screen.getByRole("dialog")).getByRole("button", { name: "Cancel" })).toHaveFocus();
  });

  it("returns to what opened it when it closes, whether it stays in the page or is taken off it", async () => {
    function Both() {
      const [kept, setKept] = useState(false);
      const [made, setMade] = useState(false);
      return (
        <>
          <Button onClick={() => setKept(true)}>Open the one that stays</Button>
          <Button onClick={() => setMade(true)}>Open the one that is made</Button>
          <Dialog open={kept} title="Stays in the page" onClose={() => setKept(false)}>
            <p>Body</p>
          </Dialog>
          {made ? (
            <Dialog open title="Made for the occasion" onClose={() => setMade(false)}>
              <p>Body</p>
            </Dialog>
          ) : null}
        </>
      );
    }
    render(<Both />);
    for (const [opener, title] of [
      ["Open the one that stays", "Stays in the page"],
      ["Open the one that is made", "Made for the occasion"],
    ] as const) {
      const button = screen.getByRole("button", { name: opener });
      await userEvent.click(button);
      const dialog = screen.getByRole("dialog", { name: title });
      expect(dialog.contains(document.activeElement), `${title}: the reader is inside it`).toBe(true);
      await userEvent.click(within(dialog).getByRole("button", { name: "Close" }));
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
      expect(button, `${title}: back at what opened it`).toHaveFocus();
    }
  });

  it("returns to the content of the page when what opened it is gone", async () => {
    function Row() {
      const [there, setThere] = useState(true);
      const [asking, setAsking] = useState(false);
      return (
        <main tabIndex={-1}>
          {there ? <Button onClick={() => setAsking(true)}>Delete anime</Button> : null}
          <ConfirmDialog
            open={asking}
            title="Delete anime?"
            confirmLabel="Delete tag"
            destructive
            onConfirm={() => {
              setThere(false);
              setAsking(false);
            }}
            onClose={() => setAsking(false)}
          >
            Nothing carries it.
          </ConfirmDialog>
        </main>
      );
    }
    render(<Row />);
    await userEvent.click(screen.getByRole("button", { name: "Delete anime" }));
    await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Delete tag" }));
    expect(screen.queryByRole("button", { name: "Delete anime" })).not.toBeInTheDocument();
    expect(screen.getByRole("main")).toHaveFocus();
  });
});

describe("a switch whose change is being made", () => {
  it("keeps the keyboard, takes no other change until it is made, and then takes the next", async () => {
    const asked: boolean[] = [];
    function Monitored() {
      const [on, setOn] = useState(true);
      const [busy, setBusy] = useState(false);
      return (
        <>
          <Switch
            label="Monitored"
            checked={on}
            busy={busy}
            onChange={(next) => {
              asked.push(next);
              setBusy(true);
              setOn(next);
            }}
          />
          <Button onClick={() => setBusy(false)}>Made</Button>
        </>
      );
    }
    render(<Monitored />);
    const toggle = screen.getByRole("switch", { name: "Monitored" });
    toggle.focus();
    await userEvent.keyboard(" ");
    expect(toggle).not.toBeChecked();
    expect(toggle).toHaveAttribute("aria-disabled", "true");
    expect(toggle).toHaveFocus();
    // Pressed again before the change was made: not taken, and still showing the change being made.
    await userEvent.keyboard(" ");
    expect(asked).toEqual([false]);
    expect(toggle).not.toBeChecked();
    act(() => screen.getByRole("button", { name: "Made" }).click());
    toggle.focus();
    await userEvent.keyboard(" ");
    expect(asked).toEqual([false, true]);
    expect(toggle).toBeChecked();
  });
});

describe("form fields", () => {
  it("ties label, help and error to the input", () => {
    render(<TextField label="Label" help="Shown on everything that carries the tag." error="A tag needs a label" defaultValue="" />);
    const input = screen.getByLabelText("Label");
    expect(input).toBeInvalid();
    expect(input).toHaveAccessibleDescription("Shown on everything that carries the tag. A tag needs a label");
    expect(screen.getByRole("alert")).toHaveTextContent("A tag needs a label");
  });

  it("switches by its label, by keyboard too", async () => {
    const onChange = vi.fn();
    render(<Switch label="Monitored" checked={false} onChange={onChange} />);
    const control = screen.getByRole("switch", { name: "Monitored" });
    await userEvent.click(screen.getByText("Monitored"));
    expect(onChange).toHaveBeenLastCalledWith(true);
    control.focus();
    await userEvent.keyboard(" ");
    expect(onChange).toHaveBeenCalledTimes(2);
  });
});

describe("DataList", () => {
  interface Tag {
    id: number;
    label: string;
    uses: number;
  }
  const columns: Column<Tag>[] = [
    { id: "label", header: "Label", cell: (tag) => tag.label, primary: true },
    { id: "uses", header: "Used by", cell: (tag) => `${tag.uses} titles`, align: "end" },
    { id: "id", header: "Id", cell: (tag) => tag.id, wideOnly: true },
  ];
  const rows: Tag[] = [
    { id: 1, label: "anime", uses: 12 },
    { id: 2, label: "kids", uses: 0 },
  ];

  it("offers the same records as a table and as a list of cards", () => {
    render(<DataList label="Tags" columns={columns} rows={rows} rowKey={(tag) => tag.id} actions={(tag) => <IconButton icon="trash" label={`Delete ${tag.label}`} />} />);

    const table = screen.getByRole("table", { name: "Tags" });
    expect(within(table).getAllByRole("columnheader").map((th) => th.textContent)).toEqual(["Label", "Used by", "Id", "Actions"]);
    expect(within(table).getAllByRole("row")).toHaveLength(3);
    expect(within(table).getByRole("button", { name: "Delete anime" })).toBeInTheDocument();

    const cards = within(screen.getByRole("list", { name: "Tags" })).getAllByRole("listitem");
    expect(cards).toHaveLength(2);
    const first = cards[0];
    if (!first) throw new Error("no card");
    expect(within(first).getByText("anime")).toBeInTheDocument();
    expect(within(first).getByText("12 titles")).toBeInTheDocument();
    // What is marked for wide screens only is left off the card.
    expect(within(first).queryByText("Id")).not.toBeInTheDocument();
    expect(within(first).getByRole("button", { name: "Delete anime" })).toBeInTheDocument();
  });
});

describe("Pagination", () => {
  it("says where in the list the page is and stops at both ends", async () => {
    const onPage = vi.fn();
    const { rerender } = render(<Pagination page={1} pageSize={50} total={120} onPage={onPage} />);
    expect(screen.getByText("1 to 50 of 120")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Previous page" })).toBeDisabled();
    await userEvent.click(screen.getByRole("button", { name: "Next page" }));
    expect(onPage).toHaveBeenLastCalledWith(2);

    rerender(<Pagination page={3} pageSize={50} total={120} onPage={onPage} />);
    expect(screen.getByText("101 to 120 of 120")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Next page" })).toBeDisabled();
  });

  it("is not shown when everything fits on one page", () => {
    const { container } = render(<Pagination page={1} pageSize={50} total={50} onPage={() => undefined} />);
    expect(container).toBeEmptyDOMElement();
  });
});

describe("feedback", () => {
  it("shows a failure with the reason given and a way to try again", async () => {
    const onRetry = vi.fn();
    render(<ErrorState title="The tags could not be loaded." error={new Error("Safe mode is on")} onRetry={onRetry} />);
    const alert = screen.getByRole("alert");
    expect(alert).toHaveTextContent("The tags could not be loaded.");
    expect(alert).toHaveTextContent("Safe mode is on");
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(onRetry).toHaveBeenCalled();
  });

  it("announces a lasting condition as a note, not as an alarm", () => {
    render(
      <Banner tone="warn" title="Safe mode is on">
        Nothing outside the data directory is changed.
      </Banner>,
    );
    expect(screen.getByRole("note")).toHaveTextContent("Safe mode is on");
  });
});

describe("toasts", () => {
  function Trigger() {
    const toast = useToast();
    return (
      <>
        <Button onClick={() => toast.show("ok", "Tag saved")}>Save</Button>
        <Button onClick={() => toast.show("danger", "The tag could not be saved")}>Fail</Button>
      </>
    );
  }

  it("takes a success away after a while and keeps a failure until dismissed", async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime });
    render(
      <ToastProvider>
        <Trigger />
      </ToastProvider>,
    );
    await user.click(screen.getByRole("button", { name: "Save" }));
    await user.click(screen.getByRole("button", { name: "Fail" }));
    expect(screen.getByRole("status")).toHaveTextContent("Tag saved");
    expect(screen.getByRole("alert")).toHaveTextContent("The tag could not be saved");

    await act(async () => {
      await vi.advanceTimersByTimeAsync(6000);
    });
    expect(screen.queryByRole("status")).not.toBeInTheDocument();
    expect(screen.getByRole("alert")).toBeInTheDocument();

    await user.click(screen.getByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("alert")).not.toBeInTheDocument();
    vi.useRealTimers();
  });
});
