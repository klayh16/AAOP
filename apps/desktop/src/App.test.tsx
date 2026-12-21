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

describe("App", () => {
  beforeEach(() => {
    invokeCalls.length = 0;
  });
  afterEach(() => cleanup());

  it("shows runtime status from the backend", async () => {
    invokeImpl = () =>
      Promise.resolve({
        schemaVersion: 1,
        appVersion: "0.1.0",
        milestone: "M1",
        databaseSchemaVersion: 1,
      });
    render(<App />);
    expect(screen.getByRole("status")).toHaveTextContent("Connecting");
    expect(await screen.findByText("v0.1.0")).toBeInTheDocument();
    expect(screen.getByText("Database schema").nextElementSibling).toHaveTextContent("1");
    expect(invokeCalls).toEqual(["app_get_runtime_status"]);
  });

  it("shows an error state when the runtime call fails", async () => {
    // Tauri rejects with a plain ApiError object, not an Error instance.
    invokeImpl = () => Promise.reject({ code: "internal", message: "boom", retryable: false });
    render(<App />);
    expect(await screen.findByRole("alert")).toHaveTextContent("Runtime unavailable: boom");
  });
});
