import { MutationCache } from "@tanstack/react-query";
import { useEffect } from "react";
import { create } from "zustand";

/** What a mutation says when it succeeds: `meta: { success: "Plan created" }`. */
declare module "@tanstack/react-query" {
  interface Register {
    mutationMeta: {
      success?: string | ((data: unknown, variables: unknown) => string | null) | undefined;
    };
  }
}

export const TOAST_MS = 1_800;

interface ToastItem {
  id: number;
  kind: "success" | "error";
  message: string;
}

interface ToastState {
  items: ToastItem[];
  push: (kind: ToastItem["kind"], message: string) => void;
  dismiss: (id: number) => void;
}

let nextId = 1;

export const useToasts = create<ToastState>((set) => ({
  items: [],
  push: (kind, message) =>
    // One at a time keeps the corner calm; the newest wins.
    set(() => ({ items: [{ id: nextId++, kind, message }] })),
  dismiss: (id) => set((s) => ({ items: s.items.filter((t) => t.id !== id) })),
}));

export const toast = {
  success: (message: string) => useToasts.getState().push("success", message),
  error: (message: string) => useToasts.getState().push("error", message),
};

/** Shows each successful mutation's `meta.success` as a toast. */
export function toastMutationCache(): MutationCache {
  return new MutationCache({
    onSuccess: (data, variables, _context, mutation) => {
      const success = mutation.meta?.success;
      const message = typeof success === "function" ? success(data, variables) : success;
      if (message) toast.success(message);
    },
  });
}

function Icon({ kind }: { kind: ToastItem["kind"] }) {
  return kind === "success" ? (
    <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" className="text-success">
      <circle cx="8" cy="8" r="7" fill="currentColor" />
      <path
        d="M4.8 8.2l2.1 2.1 4.3-4.5"
        stroke="var(--bg-000)"
        strokeWidth="1.6"
        fill="none"
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  ) : (
    <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true" className="text-failed">
      <circle cx="8" cy="8" r="7" fill="currentColor" />
      <path
        d="M8 4.5v4.2M8 11.2v.1"
        stroke="var(--bg-000)"
        strokeWidth="1.6"
        strokeLinecap="round"
      />
    </svg>
  );
}

function ToastView({ item }: { item: ToastItem }) {
  const dismiss = useToasts((s) => s.dismiss);
  useEffect(() => {
    const timer = setTimeout(() => dismiss(item.id), TOAST_MS);
    return () => clearTimeout(timer);
  }, [item.id, dismiss]);
  return (
    <div role="status" className="ao-toast" data-kind={item.kind}>
      <Icon kind={item.kind} />
      <span className="body">{item.message}</span>
    </div>
  );
}

/** Short confirmations in the bottom-right corner; they hide on their own. */
export function Toaster() {
  const items = useToasts((s) => s.items);
  return (
    <div aria-live="polite" className="ao-toaster">
      {items.map((item) => (
        <ToastView key={item.id} item={item} />
      ))}
    </div>
  );
}
