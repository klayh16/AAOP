import type { ReactNode } from "react";
import { cn } from "../../lib/cn";

/** 48px page header (design: every artboard). */
export function PageHeader({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <header
      className={cn(
        "flex h-12 flex-none items-center gap-3 border-b border-line bg-bg-000 px-6",
        className,
      )}
    >
      {children}
    </header>
  );
}

export function Title({ children }: { children: ReactNode }) {
  return <h1 className="title m-0 truncate">{children}</h1>;
}

export function Spacer() {
  return <div className="flex-1" />;
}

export function SectionHead({
  title,
  meta,
  children,
}: {
  title: string;
  meta?: ReactNode;
  children?: ReactNode;
}) {
  return (
    <div className="flex items-center gap-2">
      <h2 className="heading m-0">{title}</h2>
      {meta !== undefined ? <span className="small text-ink-faint">{meta}</span> : null}
      <div className="flex-1" />
      {children}
    </div>
  );
}

/** Bordered list container on bg-100 (design: Overview lists). */
export function ListBox({ children, label }: { children: ReactNode; label: string }) {
  return (
    <div
      className="ao-list overflow-hidden rounded-lg border border-line bg-bg-100"
      role="grid"
      aria-label={label}
      style={{ borderTop: "1px solid var(--line)" }}
    >
      {children}
    </div>
  );
}

export function Card({
  children,
  className,
  label,
}: {
  children: ReactNode;
  className?: string;
  label?: string;
}) {
  return (
    <section className={cn("ao-card", className)} aria-label={label}>
      {children}
    </section>
  );
}

export function Field({
  label,
  htmlFor,
  hint,
  children,
}: {
  label: string;
  htmlFor?: string;
  hint?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <label className="label text-ink-muted" htmlFor={htmlFor}>
        {label}
        {hint ? <span className="text-ink-faint"> · {hint}</span> : null}
      </label>
      {children}
    </div>
  );
}

export function KeyValues({ items }: { items: [string, ReactNode][] }) {
  return (
    <dl className="ao-kv m-0">
      {items.map(([k, v]) => (
        <div key={k} className="contents">
          <dt>{k}</dt>
          <dd>{v}</dd>
        </div>
      ))}
    </dl>
  );
}
