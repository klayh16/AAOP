import { QuitGuard } from "./QuitGuard";
import { useEffect } from "react";
import { CommandPalette } from "../components/aaop/CommandPalette";
import { NAV_ITEMS, Sidebar, type NavId } from "../components/aaop/Sidebar";
import { ActivityPage } from "../features/activity/ActivityPage";
import { ApprovalsPage } from "../features/approvals/ApprovalsPage";
import { OverviewPage } from "../features/overview/OverviewPage";
import { ProjectsPage } from "../features/projects/ProjectsPage";
import { SessionsPage } from "../features/sessions/SessionsPage";
import { SettingsPage } from "../features/settings/SettingsPage";
import { PlansPage } from "../features/plans/PlansPage";
import { stepsNeedingYou } from "../features/plans/PlanDetail";
import { NewTaskPage } from "../features/tasks/NewTaskPage";
import { TasksPage } from "../features/tasks/TasksPage";
import { useDashboard, useLiveUpdates, usePlans } from "../lib/queries";
import { useApp, type Route } from "./store";

function navId(route: Route): NavId {
  return route.name === "task-new" ? "tasks" : route.name;
}

function isTyping(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return target.isContentEditable || ["INPUT", "TEXTAREA", "SELECT"].includes(target.tagName);
}

/** Keyboard: ⌘K palette, ⌘1–7 sections, C create task (TDS §13.9). */
function useShortcuts() {
  const navigate = useApp((s) => s.navigate);
  const setPaletteOpen = useApp((s) => s.setPaletteOpen);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setPaletteOpen(!useApp.getState().paletteOpen);
        return;
      }
      if (e.metaKey) {
        const item = NAV_ITEMS.find((i) => i.shortcut === e.key);
        if (item) {
          e.preventDefault();
          navigate({ name: item.id });
        }
        return;
      }
      if (
        !e.ctrlKey &&
        !e.altKey &&
        e.key === "c" &&
        !isTyping(e.target) &&
        !useApp.getState().paletteOpen
      ) {
        e.preventDefault();
        navigate({ name: "task-new" });
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [navigate, setPaletteOpen]);
}

function Page({ route }: { route: Route }) {
  switch (route.name) {
    case "overview":
      return <OverviewPage />;
    case "approvals":
      return <ApprovalsPage />;
    case "tasks":
      return <TasksPage taskId={route.taskId} tab={route.tab ?? "active"} />;
    case "task-new":
      return <NewTaskPage projectId={route.projectId} />;
    case "plans":
      return <PlansPage planId={route.planId} view={route.view} />;
    case "sessions":
      return <SessionsPage sessionId={route.sessionId} tab={route.tab ?? "all"} />;
    case "activity":
      return <ActivityPage />;
    case "projects":
      return <ProjectsPage projectId={route.projectId} view={route.view} />;
    case "settings":
      return <SettingsPage />;
  }
}

export function Shell() {
  useLiveUpdates();
  useShortcuts();
  const route = useApp((s) => s.route);
  const navigate = useApp((s) => s.navigate);
  const dashboard = useDashboard();
  const activeSessions = dashboard.data?.activeSessions.length ?? 0;
  const pendingApprovals = dashboard.data?.pendingApprovals.length ?? 0;
  const plans = usePlans();
  const planWaiting = (plans.data ?? []).reduce(
    (n, p) => n + stepsNeedingYou(p).length + (p.status === "milestone_review" ? 1 : 0),
    0,
  );

  return (
    <div className="flex h-full min-h-0 bg-bg-000 text-ink">
      <div className="flex w-[232px] flex-none bg-bg-100">
        <Sidebar
          active={navId(route)}
          counts={{ sessions: activeSessions, approvals: pendingApprovals, plans: planWaiting }}
          onNavigate={(id) => navigate({ name: id })}
          footer={
            <button
              type="button"
              className="ao-nav-item"
              onClick={() => useApp.getState().setPaletteOpen(true)}
            >
              <span className="ao-kbd">⌘K</span>
              <span className="small">Search and commands</span>
            </button>
          }
        />
      </div>
      <main className="flex min-w-0 flex-1 flex-col overflow-hidden">
        <Page route={route} />
      </main>
      <CommandPalette />
      <QuitGuard pendingApprovals={pendingApprovals} />
    </div>
  );
}
