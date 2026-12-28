import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { RunView, VerificationCommand, VerificationView } from "../../lib/api";
import { task } from "../../test/fixtures";
import { ipc } from "../../test/tauri-mock";
import { AcceptDialog } from "./AcceptDialog";
import { VerificationPanel, canRunVerification } from "./VerificationPanel";

vi.mock("@tauri-apps/api/core", async () => import("../../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../../test/tauri-mock"));

const preset = (id: string, required = true): VerificationCommand => ({
  id,
  projectId: "p1",
  name: id,
  executable: "pnpm",
  args: [id],
  relativeCwd: ".",
  timeoutSeconds: 600,
  required,
  runAt: "every_step",
  createdAt: "",
  updatedAt: "",
});

const run = (id: string, over: Partial<RunView> = {}): RunView => ({
  id: `r-${id}`,
  taskId: "t1",
  projectId: "p1",
  commandId: id,
  commandName: id,
  argv: ["pnpm", id],
  workingDirectory: "/wt",
  artifactFingerprint: "9c41e2a0000",
  artifactFingerprintAfter: "9c41e2a0000",
  status: "passed",
  exitCode: 0,
  stdoutLogPath: null,
  stderrLogPath: null,
  startedAt: "2026-12-21T10:00:00.000Z",
  endedAt: "2026-12-21T10:00:02.000Z",
  summary: "exit 0 in 2.0s",
  stale: false,
  ...over,
});

function view(over: Partial<VerificationView> = {}): VerificationView {
  return {
    presets: [preset("tests"), preset("lint", false), preset("format")],
    latest: [
      run("tests"),
      run("lint", { stale: true, artifactFingerprint: "1111111aaaa" }),
      run("format", { status: "mutated_artifact", artifactFingerprintAfter: "2222" }),
    ],
    history: [],
    currentFingerprint: "9c41e2a0000",
    fingerprintProblem: null,
    running: false,
    ...over,
  };
}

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

describe("verification panel", () => {
  it("binds results to fingerprints: stale and mutated runs are not shown as evidence", async () => {
    ipc.respond = () => Promise.resolve(view());
    render(wrap(<VerificationPanel task={task({ status: "completed_unverified" })} />));
    expect(await screen.findByText("current fp 9c41e2a")).toBeInTheDocument();
    expect(screen.getByText("Passed")).toBeInTheDocument();
    expect(screen.getByText("Stale: ran on fp 1111111, files changed since.")).toBeInTheDocument();
    expect(screen.getByText("Stale")).toBeInTheDocument();
    expect(
      screen.getByText(/Changed files while running, so the result is not evidence/),
    ).toBeInTheDocument();
    expect(screen.getByText("optional")).toBeInTheDocument();
  });

  it("runs all checks from a re-runnable state", async () => {
    ipc.respond = (command) =>
      Promise.resolve(command === "task_get_verification" ? view() : task({ status: "verifying" }));
    render(wrap(<VerificationPanel task={task({ status: "failed" })} />));
    fireEvent.click(await screen.findByRole("button", { name: /Run all/ }));
    await vi.waitFor(() =>
      expect(ipc.calls.some((c) => c.command === "task_run_verification")).toBe(true),
    );
  });

  it("offers runs only when presets exist and the task can re-run", () => {
    expect(canRunVerification(task({ status: "completed_unverified" }), view())).toBe(true);
    expect(canRunVerification(task({ status: "running" }), view())).toBe(false);
    expect(canRunVerification(task({ status: "failed" }), view({ running: true }))).toBe(false);
    expect(canRunVerification(task({ status: "failed" }), view({ presets: [] }))).toBe(false);
  });

  it("points to project settings when there are no presets", async () => {
    ipc.respond = () => Promise.resolve(view({ presets: [], latest: [] }));
    render(wrap(<VerificationPanel task={task({ status: "completed_unverified" })} />));
    expect(await screen.findByText("No verification presets")).toBeInTheDocument();
  });
});

describe("accept manually", () => {
  it("requires a note and sends it", async () => {
    ipc.respond = () => Promise.resolve(task({ status: "accepted_manual" }));
    render(wrap(<AcceptDialog taskId="t1" open onOpenChange={() => undefined} />));
    const accept = await screen.findByRole("button", { name: "Accept manually" });
    expect(accept).toBeDisabled();
    fireEvent.change(screen.getByLabelText("How you checked it (required)"), {
      target: { value: "Ran it by hand" },
    });
    expect(accept).toBeEnabled();
    fireEvent.click(accept);
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "task_accept_manual")?.args).toEqual({
        taskId: "t1",
        note: "Ran it by hand",
      }),
    );
  });
});
