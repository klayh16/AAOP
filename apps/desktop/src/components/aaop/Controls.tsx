import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from "react";
import { cn } from "../../lib/cn";

export function Kbd({ children }: { children: ReactNode }) {
  return <kbd className="ao-kbd">{children}</kbd>;
}

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: "secondary" | "primary" | "ghost" | "danger" | "approve";
  size?: "sm" | "md";
  kbd?: string | undefined;
  icon?: ReactNode;
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { variant = "secondary", size = "md", kbd, icon, className, children, type = "button", ...rest },
  ref,
) {
  return (
    <button
      ref={ref}
      type={type}
      className={cn("ao-btn", `ao-btn-${variant}`, size === "sm" && "ao-btn-sm", className)}
      {...rest}
    >
      {icon}
      {children}
      {kbd ? <Kbd>{kbd}</Kbd> : null}
    </button>
  );
});

export function Chip({ children, title }: { children: ReactNode; title?: string }) {
  return (
    <span className="ao-chip" title={title}>
      {children}
    </span>
  );
}

/** Tab-like toggle buttons used for list filters (design: `.ao-tab`). */
export function Segmented<T extends string>({
  value,
  options,
  onChange,
  label,
}: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
  label: string;
}) {
  return (
    <div role="tablist" aria-label={label} className="flex flex-wrap gap-1">
      {options.map((o) => (
        <button
          key={o.value}
          type="button"
          role="tab"
          className="ao-tab"
          aria-selected={o.value === value}
          onClick={() => onChange(o.value)}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}
