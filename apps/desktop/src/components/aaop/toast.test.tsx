import { act, cleanup, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Toaster, TOAST_MS, toast, toastMutationCache, useToasts } from "./Toast";

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  useToasts.setState({ items: [] });
});

describe("toasts", () => {
  it("shows a confirmation and hides it on its own", () => {
    vi.useFakeTimers();
    render(<Toaster />);
    act(() => toast.success("Plan settings saved"));
    expect(screen.getByRole("status")).toHaveTextContent("Plan settings saved");
    act(() => vi.advanceTimersByTime(TOAST_MS + 10));
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("says what a successful mutation set in meta, and nothing otherwise", () => {
    const cache = toastMutationCache();
    const onSuccess = (cache as unknown as { config: { onSuccess: (...a: unknown[]) => void } })
      .config.onSuccess;
    onSuccess({ id: 1 }, undefined, undefined, { meta: { success: "Plan created" } });
    expect(useToasts.getState().items[0]?.message).toBe("Plan created");
    useToasts.setState({ items: [] });
    onSuccess(null, undefined, undefined, { meta: { success: (d: unknown) => (d ? "x" : null) } });
    onSuccess(null, undefined, undefined, { meta: undefined });
    expect(useToasts.getState().items).toEqual([]);
  });
});
