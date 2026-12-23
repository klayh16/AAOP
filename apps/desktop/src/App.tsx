import { QueryClient, QueryClientProvider, useQuery } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { Shell } from "./app/Shell";
import { useApp } from "./app/store";
import { EmptyState } from "./components/aaop/EmptyState";
import { Toaster, toastMutationCache } from "./components/aaop/Toast";
import { describeError, getRuntimeStatus } from "./lib/api";

function makeClient() {
  return new QueryClient({
    mutationCache: toastMutationCache(),
    defaultOptions: {
      queries: {
        // Live events invalidate what changed; this is only a safety net.
        staleTime: 5_000,
        refetchInterval: 30_000,
        refetchOnWindowFocus: true,
        retry: 1,
      },
    },
  });
}

/** Applies the theme: the user's choice, or the system's (TDS §13.9). */
function useTheme() {
  const choice = useApp((s) => s.theme);
  useEffect(() => {
    const media = window.matchMedia?.("(prefers-color-scheme: light)");
    const apply = () => {
      const theme = choice === "system" ? (media?.matches ? "light" : "dark") : choice;
      document.documentElement.dataset.theme = theme;
    };
    apply();
    media?.addEventListener?.("change", apply);
    return () => media?.removeEventListener?.("change", apply);
  }, [choice]);
}

function Runtime() {
  const status = useQuery({
    queryKey: ["runtime"],
    queryFn: getRuntimeStatus,
    retry: 2,
    refetchInterval: false,
  });
  if (status.isPending) {
    return (
      <div className="flex h-full items-center justify-center bg-bg-000 p-6">
        <p role="status" className="small text-ink-muted">
          Connecting to runtime…
        </p>
      </div>
    );
  }
  if (status.isError) {
    return (
      <div className="flex h-full items-center justify-center bg-bg-000 p-6">
        <EmptyState kind="error" title="Runtime unavailable" body={describeError(status.error)} />
      </div>
    );
  }
  return <Shell />;
}

export default function App({ client }: { client?: QueryClient }) {
  useTheme();
  const [queryClient] = useState(() => client ?? makeClient());
  return (
    <QueryClientProvider client={queryClient}>
      <Runtime />
      <Toaster />
    </QueryClientProvider>
  );
}
