// Shared Tauri IPC/event doubles for component tests. Plain functions instead of vi.fn: Vitest 5's
// vi.fn tracking reports a handled rejection of a plain object (what Tauri's IPC rejects with) as
// a failure.
type Handler = (event: { payload: unknown }) => void;

export const ipc = {
  calls: [] as { command: string; args: unknown }[],
  respond: (() => Promise.resolve([])) as (command: string, args: unknown) => Promise<unknown>,
  listeners: new Map<string, Handler[]>(),
  reset() {
    this.calls.length = 0;
    this.respond = () => Promise.resolve([]);
    this.listeners.clear();
  },
  emit(topic: string, payload: unknown) {
    for (const h of this.listeners.get(topic) ?? []) h({ payload });
  },
};

export function invoke(command: string, args?: unknown): Promise<unknown> {
  ipc.calls.push({ command, args });
  return ipc.respond(command, args);
}

export function listen(topic: string, handler: Handler): Promise<() => void> {
  const list = ipc.listeners.get(topic) ?? [];
  list.push(handler);
  ipc.listeners.set(topic, list);
  return Promise.resolve(() => {
    ipc.listeners.set(
      topic,
      (ipc.listeners.get(topic) ?? []).filter((h) => h !== handler),
    );
  });
}
