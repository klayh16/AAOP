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

function storedFlag(key: string): boolean {
  try {
    return globalThis.localStorage?.getItem(`aaop.pane.${key}.collapsed`) === "1";
  } catch {
    return false;
  }
}

/**
 * A side pane whose width the user drags (or moves with ←/→ on the handle); double-click
 * restores the default. The width is remembered per `storageKey`. `edge` is where the handle
 * sits: "right" for a pane on the left of the screen, "left" for one on the right.
 */
/** A chevron pointing left or right, drawn like the sidebar's icons. */
export function Chevron({ to }: { to: "left" | "right" }) {
  return (
    <svg width={14} height={14} viewBox="0 0 14 14" aria-hidden="true">
      <path
        d={to === "left" ? "M8.5 3.5 5 7l3.5 3.5" : "M5.5 3.5 9 7l-3.5 3.5"}
        fill="none"
        stroke="currentColor"
        strokeWidth={1.5}
        strokeLinecap="round"
        strokeLinejoin="round"
      />
    </svg>
  );
}

/** The button a pane's header shows to fold it into a rail. */
export function CollapseButton({
  label,
  edge = "right",
  onClick,
}: {
  label: string;
  edge?: "left" | "right";
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className="ao-rail-button"
      aria-label={`Hide ${label.toLowerCase()}`}
      aria-expanded
      title={`Hide ${label.toLowerCase()}`}
      onClick={onClick}
    >
      <Chevron to={edge === "right" ? "left" : "right"} />
    </button>
  );
}

export function ResizablePane({
  storageKey,
  defaultWidth,
  min = 260,
  max = 720,
  edge = "right",
  maxShare = 0.5,
  label,
  className,
  collapsible,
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
  /**
   * The pane can fold into a thin rail (remembered per `storageKey`); `rail` is what the rail
   * shows under its "show" button. Children given as a function get `collapse` to place the
   * fold button in their own header.
   */
  collapsible?: { rail?: ReactNode; onChange?: (collapsed: boolean) => void };
  children: ReactNode | ((api: { collapse: () => void }) => ReactNode);
}) {
  const [width, setWidth] = useState(() => stored(storageKey, defaultWidth, min, max));
  const [collapsed, setCollapsed] = useState(() => Boolean(collapsible) && storedFlag(storageKey));
  const fold = (next: boolean) => {
    setCollapsed(next);
    collapsible?.onChange?.(next);
    try {
      globalThis.localStorage?.setItem(`aaop.pane.${storageKey}.collapsed`, next ? "1" : "0");
    } catch {
      // Not remembered; the pane still folds.
    }
  };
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
  if (collapsible && collapsed)
    return (
      <section aria-label={label} className={cn("ao-pane-rail", className)}>
        <button
          type="button"
          className="ao-rail-button"
          aria-label={`Show ${label.toLowerCase()}`}
          aria-expanded={false}
          title={`Show ${label.toLowerCase()}`}
          onClick={() => fold(false)}
        >
          <Chevron to={edge === "right" ? "right" : "left"} />
        </button>
        {collapsible.rail}
      </section>
    );
  return (
    <section
      aria-label={label}
      className={cn("relative flex min-w-0 flex-none flex-col", className)}
      style={{ width, maxWidth: `${Math.round(maxShare * 100)}%` }}
    >
      {typeof children === "function" ? children({ collapse: () => fold(true) }) : children}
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
