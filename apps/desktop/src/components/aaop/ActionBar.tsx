import { Button } from "./Controls";
import { StatusBadge } from "./Status";

export interface Action {
  /** A tooltip, for example what the session cannot do while it runs. */
  title?: string | undefined;
  label: string;
  onRun: () => void;
  variant?: "secondary" | "primary" | "ghost" | "danger";
  kbd?: string;
  busy?: boolean;
  /** `false` hides the button and states why instead (TDS §7.9). */
  supported: boolean;
  reason?: string;
}

/** Capability-aware actions: supported ones are buttons; unsupported ones are one line saying why. */
export function ActionBar({ actions }: { actions: Action[] }) {
  const ok = actions.filter((a) => a.supported);
  const no = actions.filter((a) => !a.supported);
  return (
    <div className="ml-auto flex flex-wrap items-center justify-end gap-3">
      {ok.length > 0 ? (
        <div className="ao-actions">
          {ok.map((a) => (
            <Button
              key={a.label}
              variant={a.variant ?? "secondary"}
              kbd={a.kbd}
              disabled={a.busy}
              title={a.title}
              onClick={a.onRun}
            >
              {a.label}
            </Button>
          ))}
        </div>
      ) : null}
      {no.length > 0 ? (
        <div className="ao-unavailable">
          <StatusBadge status="unknown" iconOnly plain />
          {no.map((a) => `${a.label} unavailable: ${a.reason ?? "not supported"}`).join(" · ")}
        </div>
      ) : null}
    </div>
  );
}
