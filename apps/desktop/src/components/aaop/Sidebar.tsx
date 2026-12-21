import type { ReactNode } from "react";

const NAV_ICONS: Record<string, string> = {
  overview: "M2.5 2.5h4v4h-4zM7.5 2.5h4v4h-4zM2.5 7.5h4v4h-4zM7.5 7.5h4v4h-4z",
  tasks: "M2.5 3.5h9M2.5 7h9M2.5 10.5h6",
  sessions: "M2.5 3h9v8h-9zM4.5 6l1.5 1.2-1.5 1.2M7.5 8.5h2",
  activity: "M1.5 7h2.5l1.5-3.5 3 7 1.5-3.5h2.5",
  projects: "M1.8 3.5h3.8l1.2 1.4h5.4v6.6H1.8z",
  settings:
    "M7 4.6a2.4 2.4 0 1 0 0 4.8 2.4 2.4 0 0 0 0-4.8zM7 1.5v1.6M7 10.9v1.6M1.5 7h1.6M10.9 7h1.6",
};

export function NavIcon({ name }: { name: string }) {
  return (
    <svg width={14} height={14} viewBox="0 0 14 14" aria-hidden="true">
      <path
        d={NAV_ICONS[name] ?? NAV_ICONS.overview}
        fill="none"
        stroke="currentColor"
        strokeWidth={1.3}
        strokeLinejoin="round"
        strokeLinecap="round"
      />
    </svg>
  );
}

export type NavId = "overview" | "tasks" | "sessions" | "activity" | "projects" | "settings";

/**
 * Primary sections (TDS §13.1). Approvals joins this list with the permission bridge (M4);
 * sections only appear once they work.
 */
export const NAV_ITEMS: { id: NavId; label: string; shortcut: string }[] = [
  { id: "overview", label: "Overview", shortcut: "1" },
  { id: "tasks", label: "Tasks", shortcut: "2" },
  { id: "sessions", label: "Agent sessions", shortcut: "3" },
  { id: "activity", label: "Activity", shortcut: "4" },
  { id: "projects", label: "Projects", shortcut: "5" },
  { id: "settings", label: "Settings", shortcut: "6" },
];

export function Sidebar({
  active,
  counts = {},
  onNavigate,
  footer,
}: {
  active: NavId;
  counts?: Partial<Record<NavId, number>>;
  onNavigate: (id: NavId) => void;
  footer?: ReactNode;
}) {
  return (
    <nav className="ao-sidebar" aria-label="Primary">
      <div className="ao-brand">
        <span className="ao-brand-mark">A</span>AAOP
      </div>
      {NAV_ITEMS.map((item) => {
        const count = counts[item.id];
        return (
          <button
            key={item.id}
            type="button"
            className="ao-nav-item"
            aria-current={item.id === active ? "page" : undefined}
            onClick={() => onNavigate(item.id)}
            title={`${item.label} (⌘${item.shortcut})`}
          >
            <NavIcon name={item.id} />
            {item.label}
            {count ? <span className="ao-nav-count">{count}</span> : null}
          </button>
        );
      })}
      {footer ? <div style={{ marginTop: "auto" }}>{footer}</div> : null}
    </nav>
  );
}
