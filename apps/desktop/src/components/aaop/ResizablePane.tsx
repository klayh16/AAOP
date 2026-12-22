import { useEffect, useRef, useState, type ReactNode } from "react";
import { cn } from "../../lib/cn";

const STEP = 24;

function stored(key: string, fallback: number, min: number, max: number): number {
  try {
    const value = Number(globalThis.localStorage?.getItem(`aaop.pane.${key}`));
    return Number.isFinite(value) && value >= min && value <= max ? value : fallback;
  } catch {
    return fallback;
  }
}

/**
 * A side pane whose width the user drags (or moves with ←/→ on the handle); double-click
 * restores the default. The width is remembered per `storageKey`. `edge` is where the handle
 * sits: "right" for a pane on the left of the screen, "left" for one on the right.
 */
export function ResizablePane({
  storageKey,
  defaultWidth,
  min = 260,
  max = 720,
  edge = "right",
  maxShare = 0.5,
  label,
  className,
  children,
}: {
  storageKey: string;
  defaultWidth: number;
  min?: number;
  max?: number;
  edge?: "left" | "right";
  /** The most of its container the pane may take, so the content beside it keeps room. */
  maxShare?: number;
  label: string;
  className?: string;
  children: ReactNode;
}) {
  const [width, setWidth] = useState(() => stored(storageKey, defaultWidth, min, max));
  const drag = useRef<{ x: number; width: number } | null>(null);
  const clamp = (w: number) => Math.round(Math.min(max, Math.max(min, w)));
  useEffect(() => {
    try {
      globalThis.localStorage?.setItem(`aaop.pane.${storageKey}`, String(width));
    } catch {
      // Not remembered; the pane still works.
    }
  }, [storageKey, width]);
  const sign = edge === "right" ? 1 : -1;
  return (
    <section
      aria-label={label}
      className={cn("relative flex min-w-0 flex-none flex-col", className)}
      style={{ width, maxWidth: `${Math.round(maxShare * 100)}%` }}
    >
      {children}
      <div
        role="separator"
        aria-orientation="vertical"
        aria-label={`Resize ${label}`}
        aria-valuenow={width}
        aria-valuemin={min}
        aria-valuemax={max}
        tabIndex={0}
        title="Drag to resize · double-click to reset"
        className={cn(
          "absolute top-0 z-10 h-full w-1.5 cursor-col-resize hover:bg-line focus-visible:bg-line",
          edge === "right" ? "-right-[3px]" : "-left-[3px]",
        )}
        onPointerDown={(e) => {
          drag.current = { x: e.clientX, width };
          e.currentTarget.setPointerCapture(e.pointerId);
        }}
        onPointerMove={(e) => {
          if (drag.current)
            setWidth(clamp(drag.current.width + sign * (e.clientX - drag.current.x)));
        }}
        onPointerUp={() => {
          drag.current = null;
        }}
        onDoubleClick={() => setWidth(clamp(defaultWidth))}
        onKeyDown={(e) => {
          if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
            e.preventDefault();
            const grow = (e.key === "ArrowRight" ? 1 : -1) * sign;
            setWidth((w) => clamp(w + grow * STEP));
          }
        }}
      />
    </section>
  );
}
