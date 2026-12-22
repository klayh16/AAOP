import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Checkpoint } from "../../lib/api";
import { session, task } from "../../test/fixtures";
import { ipc } from "../../test/tauri-mock";
import { CheckpointPanel } from "./CheckpointPanel";
import { CloseAfterCheckDialog } from "./CloseAfterCheckDialog";
import { resumeBlocker } from "./LaunchAgainDialog";

vi.mock("@tauri-apps/api/core", async () => import("../../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../../test/tauri-mock"));

const checkpoint: Checkpoint = {
  id: "c1",
  taskId: "t1",
  version: 1,
  phase: "unknown",
  confirmed: [
    { text: "Last session: completed (provider reported success)", source: "app" },
    { text: "parser handles empty input", source: "agent" },
  ],
  rejectedHypotheses: [{ text: "the cache is stale", source: "agent" }],
  nextSteps: [],
  unverified: [],
  artifactRefs: [],
  contractVersion: 1,
  createdAt: "2026-12-22T10:00:00.000Z",
};

function wrap(children: ReactNode) {
  return (
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      {children}
    </QueryClientProvider>
  );
}

beforeEach(() => ipc.reset());
afterEach(() => cleanup());

describe("checkpoint panel", () => {
  it("marks agent claims unverified and saves a confirmation as the next version", async () => {
    ipc.respond = (command) =>
      Promise.resolve(command === "checkpoint_list" ? [checkpoint] : { ...checkpoint, version: 2 });
    render(wrap(<CheckpointPanel task={task({ status: "completed_unverified" })} />));
    expect(await screen.findByText("parser handles empty input")).toBeInTheDocument();
    expect(screen.getAllByText("agent · unverified")).toHaveLength(2);
    expect(screen.getByText("AAOP")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    fireEvent.click(screen.getAllByRole("button", { name: "Confirm" })[0] as HTMLElement);
    fireEvent.click(screen.getByRole("button", { name: "Save as version 2" }));
    await vi.waitFor(() => {
      const call = ipc.calls.find((c) => c.command === "checkpoint_save");
      expect(call?.args).toMatchObject({ taskId: task().id, expectedVersion: 1 });
      const edit = (call?.args as { edit: Checkpoint }).edit;
      expect(edit.confirmed[1]).toEqual({ text: "parser handles empty input", source: "user" });
      expect(edit.rejectedHypotheses[0]?.source).toBe("agent");
    });
  });

  it("explains what a checkpoint is before the first one", async () => {
    ipc.respond = () => Promise.resolve([]);
    render(wrap(<CheckpointPanel task={task({ status: "running" })} />));
    expect(await screen.findByText("No checkpoint yet")).toBeInTheDocument();
  });
});

describe("resume", () => {
  const ended = session({ status: "completed", providerSessionId: "p1" });
  it("is offered only when it can really continue the conversation", () => {
    const t = task({ status: "completed_unverified", worktreePath: "/wt", branchName: "aaop/x" });
    expect(resumeBlocker(t, ended, true)).toBeNull();
    expect(resumeBlocker(t, ended, false)).toMatch(/cannot resume/);
    expect(resumeBlocker(t, session({ status: "running", providerSessionId: "p1" }), true)).toMatch(
      /not ended/,
    );
    expect(resumeBlocker(t, undefined, true)).toMatch(/no previous session/);
    expect(resumeBlocker({ ...t, worktreeRemovedAt: "2026-12-22T00:00:00Z" }, ended, true)).toMatch(
      /worktree was removed/,
    );
  });
});

describe("close after checking", () => {
  it("needs a note", async () => {
    ipc.respond = () => Promise.resolve(task({ status: "failed" }));
    render(wrap(<CloseAfterCheckDialog taskId="t1" open onOpenChange={() => undefined} />));
    const button = await screen.findByRole("button", { name: "Mark failed" });
    expect(button).toBeDisabled();
    fireEvent.change(screen.getByLabelText("What you checked (required)"), {
      target: { value: "log ends early" },
    });
    fireEvent.click(button);
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "task_mark_failed_after_check")?.args).toEqual({
        taskId: "t1",
        note: "log ends early",
      }),
    );
  });
});
