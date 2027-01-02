import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { CollapseButton, ResizablePane } from "./ResizablePane";

afterEach(() => {
  cleanup();
  localStorage.clear();
});

describe("resizable pane", () => {
  it("resizes with the keyboard, stays in bounds, resets and remembers", () => {
    const { unmount } = render(
      <ResizablePane storageKey="t" defaultWidth={400} min={300} max={448} label="List">
        <p>content</p>
      </ResizablePane>,
    );
    const handle = screen.getByRole("separator", { name: "Resize List" });
    fireEvent.keyDown(handle, { key: "ArrowRight" });
    expect(handle).toHaveAttribute("aria-valuenow", "424");
    fireEvent.keyDown(handle, { key: "ArrowRight" });
    fireEvent.keyDown(handle, { key: "ArrowRight" });
    expect(handle).toHaveAttribute("aria-valuenow", "448");
    unmount();
    render(
      <ResizablePane storageKey="t" defaultWidth={400} min={300} max={448} label="List">
        <p>content</p>
      </ResizablePane>,
    );
    const again = screen.getByRole("separator", { name: "Resize List" });
    expect(again).toHaveAttribute("aria-valuenow", "448");
    fireEvent.doubleClick(again);
    expect(again).toHaveAttribute("aria-valuenow", "400");
  });

  it("a pane on the right grows when dragged left", () => {
    render(
      <ResizablePane storageKey="r" defaultWidth={380} edge="left" label="Chat">
        <p>chat</p>
      </ResizablePane>,
    );
    const handle = screen.getByRole("separator", { name: "Resize Chat" });
    fireEvent.keyDown(handle, { key: "ArrowLeft" });
    expect(handle).toHaveAttribute("aria-valuenow", "404");
  });

  it("folds into a rail, remembers it, and unfolds at the width it had", () => {
    const pane = () => (
      <ResizablePane
        storageKey="c"
        defaultWidth={400}
        min={300}
        max={448}
        label="Plan list"
        collapsible={{ rail: <span>rail content</span> }}
      >
        {({ collapse }) => (
          <>
            <p>full list</p>
            <CollapseButton label="Plan list" onClick={collapse} />
          </>
        )}
      </ResizablePane>
    );
    const { unmount } = render(pane());
    fireEvent.keyDown(screen.getByRole("separator"), { key: "ArrowRight" });
    fireEvent.click(screen.getByRole("button", { name: "Hide plan list" }));
    expect(screen.queryByText("full list")).not.toBeInTheDocument();
    expect(screen.getByText("rail content")).toBeInTheDocument();
    expect(screen.queryByRole("separator")).not.toBeInTheDocument();
    unmount();
    render(pane());
    expect(screen.getByText("rail content")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Show plan list" }));
    expect(screen.getByText("full list")).toBeInTheDocument();
    expect(screen.getByRole("separator")).toHaveAttribute("aria-valuenow", "424");
  });

  it("a pane without collapsible never folds, even with a stored flag", () => {
    localStorage.setItem("aaop.pane.n.collapsed", "1");
    render(
      <ResizablePane storageKey="n" defaultWidth={400} label="List">
        <p>content</p>
      </ResizablePane>,
    );
    expect(screen.getByText("content")).toBeInTheDocument();
  });
});
