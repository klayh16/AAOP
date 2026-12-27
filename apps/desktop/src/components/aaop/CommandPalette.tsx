import { Command } from "cmdk";
import { useApp } from "../../app/store";
import { useSessions, useTasks } from "../../lib/queries";
import { Kbd } from "./Controls";
import { NAV_ITEMS, NavIcon } from "./Sidebar";
import { StatusIcon } from "./Status";

/** ⌘K: jump to any screen, task or session, or create a task. */
export function CommandPalette() {
  const open = useApp((s) => s.paletteOpen);
  const setOpen = useApp((s) => s.setPaletteOpen);
  const navigate = useApp((s) => s.navigate);
  const tasks = useTasks();
  const sessions = useSessions();

  return (
    <Command.Dialog
      open={open}
      onOpenChange={setOpen}
      label="Command palette"
      overlayClassName="ao-overlay"
      contentClassName="ao-palette ao-palette-dialog"
    >
      <div className="ao-palette-input">
        <NavIcon name="activity" />
        <Command.Input placeholder="Type a command or search…" />
      </div>
      <Command.List>
        <Command.Empty>No matches.</Command.Empty>
        <Command.Group heading="Actions">
          <Command.Item onSelect={() => navigate({ name: "task-new" })}>
            Create task<Kbd>C</Kbd>
          </Command.Item>
          <Command.Item onSelect={() => navigate({ name: "projects" })}>
            Add project folder…
          </Command.Item>
        </Command.Group>
        <Command.Group heading="Go to">
          {NAV_ITEMS.map((item) => (
            <Command.Item
              key={item.id}
              value={`go ${item.label}`}
              onSelect={() => useApp.getState().openSection(item.id)}
            >
              <NavIcon name={item.id} />
              {item.label}
              <Kbd>⌘{item.shortcut}</Kbd>
            </Command.Item>
          ))}
        </Command.Group>
        {tasks.data && tasks.data.length > 0 ? (
          <Command.Group heading="Tasks">
            {tasks.data.slice(0, 30).map((t) => (
              <Command.Item
                key={t.id}
                value={`task ${t.title} ${t.id}`}
                onSelect={() => navigate({ name: "tasks", taskId: t.id, tab: "all" })}
              >
                <StatusIcon status={t.status} />
                {t.title}
              </Command.Item>
            ))}
          </Command.Group>
        ) : null}
        {sessions.data && sessions.data.length > 0 ? (
          <Command.Group heading="Sessions">
            {sessions.data.slice(0, 30).map((s) => (
              <Command.Item
                key={s.id}
                value={`session ${s.title ?? ""} ${s.id}`}
                onSelect={() => navigate({ name: "sessions", sessionId: s.id, tab: "all" })}
              >
                <StatusIcon status={s.status} />
                {s.title ?? "Untitled session"}
              </Command.Item>
            ))}
          </Command.Group>
        ) : null}
      </Command.List>
    </Command.Dialog>
  );
}
