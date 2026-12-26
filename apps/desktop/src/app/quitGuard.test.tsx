import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { act } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ipc } from "../test/tauri-mock";
import { QuitGuard, TOPIC_QUIT_REQUESTED } from "./QuitGuard";

vi.mock("@tauri-apps/api/core", async () => import("../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../test/tauri-mock"));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ setBadgeCount: () => Promise.resolve() }),
}));

beforeEach(() => ipc.reset());
afterEach(() => cleanup());

describe("quitting while agents run", () => {
  it("asks first, and quits only when confirmed", async () => {
    render(<QuitGuard pendingApprovals={2} />);
    expect(screen.queryByRole("dialog")).toBeNull();
    await act(async () => {
      await Promise.resolve();
      ipc.emit(TOPIC_QUIT_REQUESTED, 2);
    });
    const dialog = await screen.findByRole("dialog");
    expect(dialog).toHaveTextContent("2 agents are still running");
    expect(dialog).toHaveTextContent("every request that needs your approval is denied");
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(ipc.calls.some((c) => c.command === "app_quit")).toBe(false);

    await act(async () => {
      ipc.emit(TOPIC_QUIT_REQUESTED, 1);
    });
    expect(await screen.findByRole("dialog")).toHaveTextContent("1 agent is still running");
    fireEvent.click(screen.getByRole("button", { name: "Quit anyway" }));
    expect(ipc.calls.some((c) => c.command === "app_quit")).toBe(true);
  });
});
