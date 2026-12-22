import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { ResizablePane } from "./ResizablePane";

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
});
