import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useState } from "react";
import { ConfirmDialog } from "../components/aaop/ConfirmDialog";

/** The runtime asks before quitting while agents run (TDS §16). */
export const TOPIC_QUIT_REQUESTED = "app://quit-requested";

/**
 * Asks before AAOP quits while agents are running: while it is closed, every request that
 * needs approval is denied. Also keeps the Dock badge at the number of waiting approvals.
 */
export function QuitGuard({ pendingApprovals }: { pendingApprovals: number }) {
  const [running, setRunning] = useState<number | null>(null);
  useEffect(() => {
    const off = listen<number>(TOPIC_QUIT_REQUESTED, (e) => setRunning(e.payload));
    return () => void off.then((unlisten) => unlisten());
  }, []);
  useEffect(() => {
    try {
      void getCurrentWindow()
        .setBadgeCount(pendingApprovals > 0 ? pendingApprovals : undefined)
        .catch(() => {});
    } catch {
      // Outside the app shell (tests): no window to badge.
    }
  }, [pendingApprovals]);
  const agents = running === 1 ? "1 agent is" : `${running ?? 0} agents are`;
  return (
    <ConfirmDialog
      open={running !== null}
      onOpenChange={(o) => {
        if (!o) setRunning(null);
      }}
      title="Quit while agents are running?"
      body={
        <>
          {agents} still running. While AAOP is closed, every request that needs your approval is
          denied, so an agent may skip steps such as installing packages or running checks. They
          keep running, and AAOP reads what they did when it opens again.
        </>
      }
      confirmLabel="Quit anyway"
      danger
      onConfirm={() => void invoke("app_quit")}
    />
  );
}
