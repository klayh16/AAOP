import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PlanStep, VerificationCommand } from "../../lib/api";
import { ipc } from "../../test/tauri-mock";
import { E2eSuggestion } from "../plans/NoChecksWarning";
import { VerificationPresets } from "./VerificationPresets";

vi.mock("@tauri-apps/api/core", async () => import("../../test/tauri-mock"));
vi.mock("@tauri-apps/api/event", async () => import("../../test/tauri-mock"));

function wrap(children: ReactNode) {
  return (
    <QueryClientProvider
      client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}
    >
      {children}
    </QueryClientProvider>
  );
}

const preset = (name: string, runAt: VerificationCommand["runAt"]): VerificationCommand => ({
  id: name,
  projectId: "p1",
  name,
  executable: "npm",
  args: ["run", name],
  relativeCwd: ".",
  timeoutSeconds: 600,
  required: true,
  runAt,
  createdAt: "",
  updatedAt: "",
});

let presets: VerificationCommand[] = [];
beforeEach(() => {
  ipc.reset();
  ipc.respond = (command) =>
    Promise.resolve(command === "project_list_verification_commands" ? presets : {});
});
afterEach(() => cleanup());

describe("when a check runs", () => {
  it("shows and saves whether a preset runs at every step or only at milestone gates", async () => {
    presets = [preset("test", "every_step"), preset("e2e", "milestone_gate")];
    render(wrap(<VerificationPresets projectId="p1" />));
    expect(await screen.findByText("Milestone gates")).toBeInTheDocument();
    expect(screen.getByText("Every step")).toBeInTheDocument();
    fireEvent.click(screen.getAllByRole("button", { name: "Edit" })[0] as HTMLElement);
    fireEvent.change(screen.getByLabelText("Runs"), { target: { value: "milestone_gate" } });
    fireEvent.click(screen.getByRole("button", { name: "Save preset" }));
    await vi.waitFor(() =>
      expect(
        ipc.calls.find((c) => c.command === "project_save_verification_command")?.args,
      ).toMatchObject({ input: { runAt: "milestone_gate" } }),
    );
  });

  it("suggests adding the end-to-end command once its setup step is merged", async () => {
    const steps = [
      { title: "Set up end-to-end tests (suggested)", status: "merged" },
    ] as unknown as PlanStep[];
    presets = [preset("test", "every_step")];
    render(wrap(<E2eSuggestion projectId="p1" steps={steps} />));
    expect(await screen.findByRole("button", { name: "Add the check" })).toBeInTheDocument();
    cleanup();
    presets = [preset("e2e", "milestone_gate")];
    render(wrap(<E2eSuggestion projectId="p1" steps={steps} />));
    await vi.waitFor(() => expect(ipc.calls.length).toBeGreaterThan(1));
    await new Promise((r) => setTimeout(r, 50));
    expect(screen.queryByRole("button", { name: "Add the check" })).toBeNull();
  });
});
