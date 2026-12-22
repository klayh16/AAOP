import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { STATUS, statusInfo } from "../../lib/status";
import { ActionBar } from "./ActionBar";
import { LogLines } from "./LogViewer";
import { StatusBadge } from "./Status";
import { eventStatus, sortEvents } from "./Timeline";

afterEach(() => cleanup());

const TASK_STATUSES = [
  "draft",
  "ready",
  "queued",
  "running",
  "waiting_for_input",
  "waiting_for_approval",
  "blocked",
  "verifying",
  "succeeded",
  "failed",
  "stalled",
  "budget_exhausted",
  "completed_unverified",
  "accepted_manual",
  "cancelled",
];
const SESSION_STATUSES = [
  "discovering",
  "starting",
  "running",
  "waiting_for_input",
  "waiting_for_approval",
  "idle",
  "interrupting",
  "interrupted",
  "completed",
  "failed",
  "unknown",
];

describe("status language (TDS §13.7)", () => {
  it("has a label for every task and session state", () => {
    for (const s of [...TASK_STATUSES, ...SESSION_STATUSES]) {
      expect(STATUS[s], s).toBeDefined();
    }
    expect(statusInfo("waiting_for_input").label).toBe("Waiting for input");
    expect(statusInfo("interrupting").label).toBe("Interrupting");
  });

  it("never shows unknown or unverified work as success", () => {
    for (const s of [
      "unknown",
      "completed",
      "completed_unverified",
      "accepted_manual",
      "something_new",
    ]) {
      expect(statusInfo(s).tone, s).not.toBe("success");
      expect(statusInfo(s).glyph, s).not.toBe("check");
    }
  });

  it("renders the label and the reason", () => {
    render(<StatusBadge status="blocked" reason="worktree_setup_failed: pnpm exited 1" />);
    const badge = screen.getByText("Blocked").parentElement;
    expect(badge).toHaveAttribute("title", "Blocked: worktree_setup_failed: pnpm exited 1");
    expect(badge).toHaveClass("ao-tone-attention");
  });
});

describe("ActionBar (TDS §7.9)", () => {
  it("shows supported actions as buttons and explains the others without a button", () => {
    render(
      <ActionBar
        actions={[
          { label: "Stop", onRun: () => undefined, supported: true },
          {
            label: "Send instruction",
            onRun: () => undefined,
            supported: false,
            reason: "no input while running",
          },
        ]}
      />,
    );
    expect(screen.getByRole("button", { name: "Stop" })).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: /Send instruction/ })).toBeNull();
    expect(
      screen.getByText(/Send instruction unavailable: no input while running/),
    ).toBeInTheDocument();
  });
});

describe("LogLines", () => {
  it("renders only a window of a long log", () => {
    // jsdom has no layout; give the scroll container a size like a real window would.
    Object.defineProperty(HTMLElement.prototype, "clientHeight", {
      configurable: true,
      get: () => 260,
    });
    Object.defineProperty(HTMLElement.prototype, "clientWidth", {
      configurable: true,
      get: () => 600,
    });
    const lines = Array.from({ length: 10_000 }, (_, i) => `line ${i}`);
    const { container } = render(<LogLines lines={lines} height={260} />);
    const rendered = container.querySelectorAll(".ao-log-line").length;
    expect(rendered).toBeGreaterThan(0);
    expect(rendered).toBeLessThan(100);
    Reflect.deleteProperty(HTMLElement.prototype, "clientHeight");
    Reflect.deleteProperty(HTMLElement.prototype, "clientWidth");
  });
});

describe("timeline glyphs", () => {
  it("never spin: an event is a point in time, not a live state", () => {
    const types = [
      "session.started",
      "session.resumed",
      "session.completed",
      "session.failed",
      "session.interrupted",
      "session.waiting_for_approval",
      "tool.started",
      "tool.completed",
      "tool.failed",
      "environment.failure",
      "provider.warning",
      "recovery.reconciled",
      "unknown.provider_event",
      "message.assistant",
    ];
    for (const eventType of types) {
      const glyph = statusInfo(eventStatus({ eventType, source: "stdout" })).glyph;
      expect(["spin", "half", "alert"], eventType).not.toContain(glyph);
    }
  });
});

describe("timeline order", () => {
  const ev = (id: string, occurredAt: string | null, receivedAt: string, sequenceNo: number) => ({
    id,
    occurredAt,
    receivedAt,
    sequenceNo,
  });
  const events = [
    ev("approval", "2026-12-21T15:49:00.100Z", "2026-12-21T15:49:00.100Z", 3),
    ev("tool", "2026-12-21T15:48:59.900Z", "2026-12-21T15:49:00.300Z", 4),
    ev("start", null, "2026-12-21T15:48:56.000Z", 1),
  ];
  it("orders by when events happened, not when AAOP read them", () => {
    expect(sortEvents(events).map((e) => e.id)).toEqual(["start", "tool", "approval"]);
    expect(sortEvents(events, true).map((e) => e.id)).toEqual(["approval", "tool", "start"]);
    expect(events[0]?.id).toBe("approval");
  });
});
