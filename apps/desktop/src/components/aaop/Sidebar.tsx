import type { ReactNode } from "react";

const NAV_ICONS: Record<string, string> = {
  overview: "M2.5 2.5h4v4h-4zM7.5 2.5h4v4h-4zM2.5 7.5h4v4h-4zM7.5 7.5h4v4h-4z",
  approvals: "M7 1.8l4.6 2v3.3c0 2.6-1.9 4.5-4.6 5.1-2.7-.6-4.6-2.5-4.6-5.1V3.8z",
  tasks: "M2.5 3.5h9M2.5 7h9M2.5 10.5h6",
  plans: "M2 2.5h3v3H2zM9 2.5h3v3H9zM5.5 8.5h3v3h-3zM3.5 5.5v1.5h7V5.5M7 7v1.5",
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

export type NavId =
  "overview" | "approvals" | "tasks" | "plans" | "sessions" | "activity" | "projects" | "settings";

/** Primary sections (TDS §13.1). The approvals inbox is always one click away. */
export const NAV_ITEMS: { id: NavId; label: string; shortcut: string }[] = [
  { id: "overview", label: "Overview", shortcut: "1" },
  { id: "approvals", label: "Approvals", shortcut: "2" },
  { id: "tasks", label: "Tasks", shortcut: "3" },
  { id: "plans", label: "Plans", shortcut: "8" },
  { id: "sessions", label: "Agent sessions", shortcut: "4" },
  { id: "activity", label: "Activity", shortcut: "5" },
  { id: "projects", label: "Projects", shortcut: "6" },
  { id: "settings", label: "Settings", shortcut: "7" },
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
            {item.id === "approvals" && count ? (
              <span className="ao-counter" aria-label={`${count} pending approvals`}>
                {count}
              </span>
            ) : count ? (
              <span className="ao-nav-count">{count}</span>
            ) : null}
          </button>
        );
      })}
      {footer ? <div style={{ marginTop: "auto" }}>{footer}</div> : null}
    </nav>
  );
}
