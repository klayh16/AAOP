import type { ReactElement } from "react";
import { cn } from "../../lib/cn";
import { statusInfo } from "../../lib/status";

/** 14px glyph in currentColor. Shape alone tells states apart; colour only reinforces. */
export function StatusIcon({ status, size = 14 }: { status: string; size?: number }): ReactElement {
  const { glyph } = statusInfo(status);
  const common = {
    width: size,
    height: size,
    viewBox: "0 0 14 14",
    className: cn("ao-sicon", glyph === "spin" && "ao-spin"),
    "aria-hidden": true,
  } as const;
  const ring = (extra: Record<string, string | number> = {}) => (
    <circle cx={7} cy={7} r={5.5} fill="none" stroke="currentColor" strokeWidth={1.5} {...extra} />
  );
  const disc = <circle cx={7} cy={7} r={6.25} fill="currentColor" />;
  switch (glyph) {
    case "empty":
      return <svg {...common}>{ring()}</svg>;
    case "dashed":
      return <svg {...common}>{ring({ strokeDasharray: "2.2 2" })}</svg>;
    case "spin":
      return <svg {...common}>{ring({ strokeDasharray: "17 18", strokeLinecap: "round" })}</svg>;
    case "half":
      return (
        <svg {...common}>
          {ring()}
          <path d="M7 3.5a3.5 3.5 0 0 1 0 7z" fill="currentColor" />
        </svg>
      );
    case "alert":
      return (
        <svg {...common}>
          {disc}
          <path
            d="M7 3.6v4.2M7 9.9v.4"
            stroke="var(--bg-000)"
            strokeWidth={1.6}
            strokeLinecap="round"
          />
        </svg>
      );
    case "pause":
      return (
        <svg {...common}>
          {ring()}
          <path
            d="M5.6 4.9v4.2M8.4 4.9v4.2"
            stroke="currentColor"
            strokeWidth={1.5}
            strokeLinecap="round"
          />
        </svg>
      );
    case "slash":
      return (
        <svg {...common}>
          {ring()}
          <path
            d="M4.8 9.2l4.4-4.4"
            stroke="currentColor"
            strokeWidth={1.5}
            strokeLinecap="round"
          />
        </svg>
      );
    case "cross":
      return (
        <svg {...common}>
          {disc}
          <path
            d="M5 5l4 4M9 5l-4 4"
            stroke="var(--bg-000)"
            strokeWidth={1.6}
            strokeLinecap="round"
          />
        </svg>
      );
    case "check":
      return (
        <svg {...common}>
          {disc}
          <path
            d="M4.4 7.2l1.8 1.8 3.5-3.7"
            fill="none"
            stroke="var(--bg-000)"
            strokeWidth={1.6}
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      );
    case "ring-check":
      return (
        <svg {...common}>
          {ring({ strokeDasharray: "2.2 2" })}
          <path
            d="M4.6 7.2l1.6 1.6 3.2-3.4"
            fill="none"
            stroke="currentColor"
            strokeWidth={1.5}
            strokeLinecap="round"
            strokeLinejoin="round"
          />
        </svg>
      );
    default:
      return (
        <svg {...common}>
          {ring({ strokeDasharray: "2.2 2" })}
          <path
            d="M5.6 5.6a1.4 1.4 0 1 1 1.9 1.3c-.4.2-.5.5-.5.9M7 9.6v.2"
            fill="none"
            stroke="currentColor"
            strokeWidth={1.3}
            strokeLinecap="round"
          />
        </svg>
      );
  }
}

export interface StatusBadgeProps {
  status: string;
  label?: string | undefined;
  reason?: string | null | undefined;
  iconOnly?: boolean;
  plain?: boolean;
  /** Heads a screen (session or task detail): bigger and outlined. */
  prominent?: boolean;
}

/** Icon + label in the status tone. The reason, when known, is the tooltip (TDS §13.7). */
export function StatusBadge({
  status,
  label,
  reason,
  iconOnly = false,
  plain = false,
  prominent = false,
}: StatusBadgeProps) {
  const info = statusInfo(status);
  const text = label ?? info.label;
  return (
    <span
      className={cn(
        "ao-badge",
        `ao-tone-${info.tone}`,
        plain && "ao-badge-plain",
        prominent && "ao-badge-prominent",
      )}
      title={reason ? `${text}: ${reason}` : text}
      aria-label={iconOnly ? text : undefined}
      role={iconOnly ? "img" : undefined}
    >
      <StatusIcon status={status} />
      {iconOnly ? null : <span>{text}</span>}
    </span>
  );
}
