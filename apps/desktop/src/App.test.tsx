import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App from "./App";

// Plain stub instead of vi.fn: Vitest 5's vi.fn tracking reports a handled rejection of a plain
// object (which is what Tauri's IPC rejects with) as a test failure.
type InvokeImpl = (command: string, args?: unknown) => Promise<unknown>;
let invokeImpl: InvokeImpl = () => Promise.resolve(undefined);
const invokeCalls: string[] = [];

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (command: string, args?: unknown) => {
    invokeCalls.push(command);
    return invokeImpl(command, args);
  },
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: () => Promise.resolve(() => undefined),
}));

const status = {
  schemaVersion: 1,
  appVersion: "0.1.0",
  milestone: "M2",
  databaseSchemaVersion: 1,
};

const installation = {
  id: "i1",
  provider: "claude_code",
  executablePath: "/Users/me/.local/bin/claude",
  version: "2.1.353",
  availability: "available",
  capabilities: { problem: null },
};

describe("App", () => {
  beforeEach(() => {
    invokeCalls.length = 0;
  });
  afterEach(() => cleanup());

  it("shows runtime status and the temporary console", async () => {
    invokeImpl = (command) => {
      if (command === "app_get_runtime_status") return Promise.resolve(status);
      if (command === "provider_list_installations") return Promise.resolve([installation]);
      return Promise.resolve([]);
    };
    render(<App />);
    expect(screen.getByRole("status")).toHaveTextContent("Connecting");
    expect(await screen.findByText("v0.1.0")).toBeInTheDocument();
    expect(screen.getByText("Database schema").nextElementSibling).toHaveTextContent("1");
    expect(await screen.findByText(/2\.1\.353/)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Launch" })).toBeDisabled();
    expect(invokeCalls).toContain("session_list");
    expect(invokeCalls).not.toContain("provider_detect_installations");
  });

  it("asks for detection when no installation is known yet", async () => {
    invokeImpl = (command) => {
      if (command === "app_get_runtime_status") return Promise.resolve(status);
      if (command === "provider_detect_installations") return Promise.resolve([installation]);
      return Promise.resolve([]);
    };
    render(<App />);
    expect(await screen.findByText(/2\.1\.353/)).toBeInTheDocument();
    expect(invokeCalls).toContain("provider_detect_installations");
  });

  it("shows an error state when the runtime call fails", async () => {
    // Tauri rejects with a plain ApiError object, not an Error instance.
    invokeImpl = () => Promise.reject({ code: "internal", message: "boom", retryable: false });
    render(<App />);
    expect(await screen.findByRole("alert")).toHaveTextContent("Runtime unavailable: boom");
  });
});
