/** "20s", "3m", "2h", "4d" since `iso` (or until now). */
export function ago(iso: string | null | undefined, now: number = Date.now()): string {
  if (!iso) return "—";
  const t = Date.parse(iso);
  if (Number.isNaN(t)) return "—";
  return compact(Math.max(0, now - t));
}

/** Elapsed time between two instants, or until now when `end` is missing. */
export function duration(
  start: string | null | undefined,
  end?: string | null,
  now: number = Date.now(),
): string {
  if (!start) return "—";
  const a = Date.parse(start);
  const b = end ? Date.parse(end) : now;
  if (Number.isNaN(a) || Number.isNaN(b)) return "—";
  return compact(Math.max(0, b - a));
}

function compact(ms: number): string {
  const s = Math.floor(ms / 1000);
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  if (h < 48) return `${h}h`;
  return `${Math.floor(h / 24)}d`;
}

/** Local wall-clock time, `14:05:02`. */
export function clock(iso: string | null | undefined): string {
  if (!iso) return "";
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return "";
  return d.toLocaleTimeString([], {
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hour12: false,
  });
}

/** Last 6 characters of an id, for compact display. */
export function shortId(id: string | null | undefined): string {
  if (!id) return "";
  return id.replace(/-/g, "").slice(-6);
}

/** `~/code/web-app` style path. */
export function homePath(path: string | null | undefined): string {
  if (!path) return "";
  return path.replace(/^\/Users\/[^/]+/, "~");
}

export function plural(n: number, one: string, many = `${one}s`): string {
  return `${n} ${n === 1 ? one : many}`;
}
