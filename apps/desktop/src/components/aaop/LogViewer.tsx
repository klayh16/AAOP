import { useQuery } from "@tanstack/react-query";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useEffect, useMemo, useRef, useState } from "react";
import { getSessionLogs } from "../../lib/api";
import { cn } from "../../lib/cn";
import { homePath } from "../../lib/format";

/** How much of the end of a log is loaded at once. */
const TAIL_BYTES = 512 * 1024;
const LINE_HEIGHT = 18;

interface Tail {
  lines: string[];
  truncated: boolean;
}

async function loadTail(sessionId: string, stream: "stdout" | "stderr"): Promise<Tail> {
  const probe = await getSessionLogs(sessionId, stream, 0, 0);
  const start = Math.max(0, probe.size - TAIL_BYTES);
  const chunk = await getSessionLogs(sessionId, stream, start, TAIL_BYTES);
  const lines = chunk.text.split("\n");
  if (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
  // Starting mid-file means the first line is partial.
  if (start > 0) lines.shift();
  return { lines, truncated: start > 0 };
}

/**
 * Virtualised view of a long list of log lines (TDS §13.9): only the visible rows are in the DOM.
 * Lines have a fixed height and do not wrap (long lines scroll sideways), so no row is measured.
 * Follows the end while the user is at the bottom.
 */
export function LogLines({
  lines,
  stderr = false,
  height = 260,
}: {
  lines: string[];
  stderr?: boolean;
  height?: number;
}) {
  const parent = useRef<HTMLDivElement>(null);
  const atBottom = useRef(true);
  // The app does not use the React Compiler; useVirtualizer is used as its docs describe.
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: lines.length,
    getScrollElement: () => parent.current,
    estimateSize: () => LINE_HEIGHT,
    overscan: 20,
    initialRect: { width: 600, height },
  });

  useEffect(() => {
    if (atBottom.current && lines.length > 0)
      virtualizer.scrollToIndex(lines.length - 1, { align: "end" });
  }, [lines.length, virtualizer]);

  return (
    <div
      ref={parent}
      className="ao-log-body"
      style={{ maxHeight: "none", height, overflowX: "auto" }}
      onScroll={(e) => {
        const el = e.currentTarget;
        atBottom.current = el.scrollHeight - el.scrollTop - el.clientHeight < LINE_HEIGHT * 2;
      }}
      tabIndex={0}
      aria-label="Log lines"
    >
      <div style={{ height: virtualizer.getTotalSize(), position: "relative" }}>
        {virtualizer.getVirtualItems().map((item) => (
          <div
            key={item.key}
            className={cn("ao-log-line", stderr && "ao-log-err")}
            style={{
              position: "absolute",
              top: 0,
              left: 0,
              minWidth: "100%",
              height: LINE_HEIGHT,
              whiteSpace: "pre",
              wordBreak: "normal",
              transform: `translateY(${item.start}px)`,
            }}
          >
            <span className="ao-log-n">{item.index + 1}</span>
            <span>{lines[item.index]}</span>
          </div>
        ))}
      </div>
    </div>
  );
}

export function LogViewer({
  sessionId,
  stdoutPath,
  stdoutOffset,
  stderrOffset,
  live,
}: {
  sessionId: string;
  stdoutPath: string | null;
  stdoutOffset: number;
  stderrOffset: number;
  live: boolean;
}) {
  const [stream, setStream] = useState<"stdout" | "stderr">("stdout");
  // The offsets change as the tailer ingests, which refreshes the view.
  const version = stream === "stdout" ? stdoutOffset : stderrOffset;
  const tail = useQuery({
    queryKey: ["session-log", sessionId, stream, version],
    queryFn: () => loadTail(sessionId, stream),
    placeholderData: (previous) => previous,
  });
  const lines = useMemo(() => tail.data?.lines ?? [], [tail.data]);
  const path = stream === "stdout" ? stdoutPath : stdoutPath?.replace(/stdout\.log$/, "stderr.log");

  return (
    <section className="ao-log" aria-label="Session log">
      <div className="ao-log-bar" role="tablist" aria-label="Stream">
        {(["stdout", "stderr"] as const).map((s) => (
          <button
            key={s}
            type="button"
            className="ao-tab"
            role="tab"
            aria-selected={stream === s}
            onClick={() => setStream(s)}
          >
            {s}
          </button>
        ))}
        <span className="flex-1" />
        {live ? <span className="ao-note">Following</span> : null}
      </div>
      {tail.isError ? (
        <div className="ao-note p-3">The log could not be read.</div>
      ) : lines.length === 0 ? (
        <div className="ao-note p-3">{tail.isPending ? "Loading…" : `No ${stream} output.`}</div>
      ) : (
        <LogLines lines={lines} stderr={stream === "stderr"} />
      )}
      <div className="ao-log-foot">
        <span className="min-w-0 truncate">{homePath(path)}</span>
        <span className="flex-none pl-3">
          {lines.length} lines{tail.data?.truncated ? " · last 512 KB" : ""} · virtualised
        </span>
      </div>
    </section>
  );
}
