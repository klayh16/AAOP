import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { task } from "../../test/fixtures";
import { ipc } from "../../test/tauri-mock";
import { withoutCheckpoint, YourTurn } from "./YourTurn";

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

const waiting = task({
  status: "waiting_for_input",
  projectId: "p1",
  primarySession: { id: "s1", status: "completed", title: "t", providerSessionId: "x" } as never,
});

beforeEach(() => ipc.reset());
afterEach(() => cleanup());

describe("your turn", () => {
  it("hides the checkpoint block from the reply", () => {
    expect(withoutCheckpoint('Done.\n\n```aaop_checkpoint\n{"confirmed": []}\n```')).toBe("Done.");
    expect(withoutCheckpoint("Done. ```aaop_checkpoint {cut")).toBe("Done.");
  });

  it("shows the agent's last reply and sends a follow-up", async () => {
    ipc.respond = (command) => {
      if (command === "session_get_events")
        return Promise.resolve([
          {
            id: "e1",
            eventType: "assistant.message",
            summary: "Done.",
            payload: { text: "I changed the theme color." },
          },
        ]);
      if (command === "provider_list_installations")
        return Promise.resolve([
          {
            provider: "claude_code",
            availability: "available",
            capabilities: { capabilities: { resume_session: "supported" } },
          },
        ]);
      if (command === "project_list_verification_commands") return Promise.resolve([{ id: "v1" }]);
      return Promise.resolve(task({ status: "queued" }));
    };
    render(wrap(<YourTurn task={waiting} />));
    expect(await screen.findByText("I changed the theme color.")).toBeInTheDocument();
    expect(await screen.findByText(/continues the same conversation/)).toBeInTheDocument();
    expect(screen.getByText("Finishing runs the project's checks.")).toBeInTheDocument();
    const send = screen.getByRole("button", { name: /Send/ });
    expect(send).toBeDisabled();
    fireEvent.change(screen.getByLabelText("What should the agent do next?"), {
      target: { value: "Also the footer." },
    });
    fireEvent.click(send);
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "task_follow_up")?.args).toEqual({
        taskId: waiting.id,
        message: "Also the footer.",
      }),
    );
  });

  it("finishes the task", async () => {
    ipc.respond = (command) =>
      Promise.resolve(command === "task_finish" ? task({ status: "completed_unverified" }) : []);
    render(wrap(<YourTurn task={waiting} />));
    expect(
      await screen.findByText(/starts a new conversation from the task and its checkpoint/),
    ).toBeInTheDocument();
    expect(screen.getByText(/the task ends unverified/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Finish task" }));
    await vi.waitFor(() =>
      expect(ipc.calls.find((c) => c.command === "task_finish")?.args).toEqual({
        taskId: waiting.id,
      }),
    );
  });
});
