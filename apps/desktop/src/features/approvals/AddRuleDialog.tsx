import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useMemo, useState } from "react";
import { useApp } from "../../app/store";
import { Button, Segmented } from "../../components/aaop/Controls";
import {
  addApprovalRule,
  deleteApprovalRule,
  describeError,
  previewRulesForApproval,
  type ApprovalListItem,
  type AutoMode,
  type PartVerdict,
  type RuleCandidate,
  type RuleKind,
} from "../../lib/api";
import { patternProblem, shortPattern } from "../../lib/rulePattern";
import { PartLabel } from "./ApprovalRulesCard";

type Scope = "project" | "all";
interface Pick {
  checked: boolean;
  pattern: string;
}

/** A part a rule can be added for, given the kind and the project's mode. */
export function canPick(part: PartVerdict, kind: RuleKind, mode: AutoMode): boolean {
  if (!part.suggestion) return false;
  if (part.outcome === "asked" || part.outcome === "allowed_by_rule") return false;
  return !(kind === "allow" && mode === "low" && part.outcome === "builtin_safe");
}

/** Ticked at first: parts that stop the request from passing, but never a risky one. */
export function pickedAtFirst(part: PartVerdict, mode: AutoMode): boolean {
  if (part.riskLevel || part.opaque) return false;
  if (part.outcome === "not_covered") return true;
  return mode === "rules" && part.outcome === "builtin_safe";
}

/** A part that is a whole inline script: an exact rule for it will rarely match again. */
function oneOff(part: PartVerdict): boolean {
  return Boolean(part.opaqueReason?.includes("inline")) || (part.suggestion?.length ?? 0) > 200;
}

function problemOf(pattern: string): string | null {
  return pattern.trim() ? patternProblem(pattern) : "Write a pattern for each ticked part.";
}

function useDebounced<T>(value: T, ms: number): T {
  const [v, setV] = useState(value);
  useEffect(() => {
    const t = setTimeout(() => setV(value), ms);
    return () => clearTimeout(t);
  }, [value, ms]);
  return v;
}

/** Add rules for a request from its card, with a last look before anything is stored. */
export function AddRuleDialog({
  approval,
  onOpenChange,
  onAllow,
}: {
  approval: ApprovalListItem | null;
  onOpenChange: (open: boolean) => void;
  /** Allows the request once, as the card's Allow once does. */
  onAllow: (approval: ApprovalListItem) => void;
}) {
  return (
    <Dialog.Root open={approval !== null} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content
          className="ao-dialog ao-dialog-wide"
          aria-describedby={undefined}
          onOpenAutoFocus={(e) => {
            // The list loads after opening; focus the dialog itself, not whatever came first.
            e.preventDefault();
            (e.currentTarget as HTMLElement | null)?.focus();
          }}
        >
          {approval ? (
            <AddRuleBody
              key={approval.id}
              approval={approval}
              close={() => onOpenChange(false)}
              onAllow={onAllow}
            />
          ) : null}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function AddRuleBody({
  approval,
  close,
  onAllow,
}: {
  approval: ApprovalListItem;
  close: () => void;
  onAllow: (approval: ApprovalListItem) => void;
}) {
  const client = useQueryClient();
  const navigate = useApp((s) => s.navigate);
  const [kind, setKind] = useState<RuleKind>("allow");
  const [scope, setScope] = useState<Scope>("project");
  const [picks, setPicks] = useState<Record<string, Pick>>({});
  const [removing, setRemoving] = useState<string | null>(null);

  const base = useQuery({
    queryKey: ["rule-preview", approval.id, "base"],
    queryFn: () => previewRulesForApproval(approval.id, []),
  });
  const mode = base.data?.mode ?? "off";
  const hasProject = Boolean(base.data?.projectId);
  const effectiveScope: Scope = hasProject ? scope : "all";
  const parts = base.data?.verdict.parts ?? [];
  const keyOf = (p: PartVerdict, i: number) => `${i}:${p.text}`;
  const pickOf = (p: PartVerdict, i: number): Pick =>
    picks[keyOf(p, i)] ?? {
      checked: kind === "allow" && pickedAtFirst(p, mode),
      pattern: p.suggestion ?? "",
    };

  const chosen: RuleCandidate[] = parts.flatMap((p, i) => {
    const pick = pickOf(p, i);
    if (!canPick(p, kind, mode) || !pick.checked || problemOf(pick.pattern)) return [];
    return [{ kind, pattern: pick.pattern.trim(), allProjects: effectiveScope === "all" }];
  });
  const seen = new Set<string>();
  const unique = chosen.filter((c) => !seen.has(c.pattern) && seen.add(c.pattern));
  const debouncedKey = useDebounced(JSON.stringify(unique), 250);
  const debounced = useMemo(() => JSON.parse(debouncedKey) as RuleCandidate[], [debouncedKey]);
  const preview = useQuery({
    queryKey: ["rule-preview", approval.id, debounced],
    queryFn: () => previewRulesForApproval(approval.id, debounced),
    enabled: debounced.length > 0,
  });

  const refresh = () => {
    void client.invalidateQueries({ queryKey: ["rule-preview", approval.id] });
    void client.invalidateQueries({ queryKey: ["approval-rules"] });
    void client.invalidateQueries({ queryKey: ["approvals"] });
  };
  const remove = useMutation({
    meta: { success: "Removed the always-ask rule" },
    mutationFn: (id: string) => deleteApprovalRule(id),
    onSuccess: () => setRemoving(null),
    onSettled: refresh,
  });
  const where = effectiveScope === "all" ? "every project" : (base.data?.projectName ?? "project");
  const add = useMutation({
    meta: {
      success: (_: unknown, v: unknown) =>
        `Added ${unique.length} ${unique.length === 1 ? "rule" : "rules"} to ${where}${(v as { allow: boolean }).allow ? " and allowed the request" : ""}`,
    },
    mutationFn: async ({ allow }: { allow: boolean }) => {
      const projectId = effectiveScope === "all" ? null : (base.data?.projectId ?? null);
      for (const c of unique) await addApprovalRule(projectId, c.kind, c.pattern, null);
      if (allow) onAllow(approval);
    },
    onSuccess: close,
    onSettled: refresh,
  });

  const problems = parts
    .map((p, i) => {
      const pick = pickOf(p, i);
      return canPick(p, kind, mode) && pick.checked ? problemOf(pick.pattern) : null;
    })
    .filter(Boolean);
  const pending = approval.status === "pending";
  const anyOpaque =
    kind === "allow" &&
    parts.some((p, i) => p.opaque && canPick(p, kind, mode) && pickOf(p, i).checked);
  const outcome = unique.length ? preview.data?.verdict : base.data?.verdict;

  return (
    <>
      <div className="flex flex-col gap-1">
        <Dialog.Title className="heading m-0">Add rules for this request</Dialog.Title>
        <p className="small m-0 text-ink-muted">
          {hasProject
            ? `Project: ${base.data?.projectName ?? ""}`
            : "This request belongs to no project, so rules apply to every project."}
        </p>
      </div>
      {base.isError ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(base.error)}
        </p>
      ) : null}
      {base.isPending ? <p className="small m-0 text-ink-muted">Reading the request…</p> : null}

      {base.data?.blockingAsk.map((r) => (
        <div key={r.id} role="alert" className="ao-rule-block">
          <p className="small m-0">
            This request matches your always-ask rule{" "}
            <code className="ao-inline-code">{shortPattern(r.pattern)}</code> (
            {r.projectId ? "this project" : "every project"}). Allow rules never win over it.
          </p>
          {removing === r.id ? (
            <span className="flex gap-2">
              <Button size="sm" variant="ghost" onClick={() => setRemoving(null)}>
                Keep it
              </Button>
              <Button
                size="sm"
                variant="danger"
                disabled={remove.isPending}
                onClick={() => remove.mutate(r.id)}
              >
                Confirm removal
              </Button>
            </span>
          ) : (
            <Button size="sm" variant="danger" onClick={() => setRemoving(r.id)}>
              Remove this rule
            </Button>
          )}
        </div>
      ))}

      {parts.length ? (
        <ul className="ao-part-list" aria-label="Parts">
          {parts.map((p, i) => {
            const k = keyOf(p, i);
            const pick = pickOf(p, i);
            const pickable = canPick(p, kind, mode);
            const high = p.riskLevel === "high" || p.riskLevel === "critical";
            return (
              <li key={k} className="ao-rule-pick" data-dim={pickable ? undefined : "true"}>
                <input
                  type="checkbox"
                  aria-label={`Add a rule for ${p.text}`}
                  disabled={!pickable}
                  checked={pickable && pick.checked}
                  onChange={(e) =>
                    setPicks((all) => ({ ...all, [k]: { ...pick, checked: e.target.checked } }))
                  }
                />
                <span className="ao-part-text" title={p.text}>
                  {p.text}
                </span>
                {pickable ? (
                  <span className="ao-rule-pick-right">
                    <input
                      className="ao-field mono-small"
                      aria-label={`Pattern for ${p.text}`}
                      value={pick.pattern}
                      readOnly={Boolean(p.opaque)}
                      title={p.opaque ? "Only this exact command; it cannot be edited" : undefined}
                      onChange={(e) =>
                        setPicks((all) => ({
                          ...all,
                          [k]: { checked: true, pattern: e.target.value },
                        }))
                      }
                    />
                    {kind === "allow" && p.opaque ? (
                      <span className="ao-part-label ao-part-warn">
                        AAOP can&apos;t check what this runs
                        {p.opaqueReason ? ` (${p.opaqueReason})` : ""}. The rule allows only this
                        exact command; AAOP won&apos;t look inside it.
                        {oneOff(p)
                          ? " An exact script like this is rarely sent again; Allow once on the card is usually better."
                          : ""}
                      </span>
                    ) : null}
                    {kind === "allow" && high ? (
                      <span className="ao-part-label ao-part-asked">
                        High risk is never allowed automatically
                      </span>
                    ) : kind === "allow" && p.outcome === "risky" ? (
                      <span className="ao-part-label ao-part-warn">
                        Risky on its own{p.risk ? ` (${p.risk})` : ""}
                      </span>
                    ) : null}
                  </span>
                ) : kind === "allow" && mode === "low" && p.outcome === "builtin_safe" ? (
                  <span className="ao-part-label">Already safe in Low risk</span>
                ) : (
                  <PartLabel part={p} />
                )}
              </li>
            );
          })}
        </ul>
      ) : null}
      {problems.length ? (
        <p role="alert" className="small m-0 text-failed">
          {String(problems[0])}
        </p>
      ) : null}

      <div className="ao-rule-options">
        <div className="ao-rule-option">
          <span className="small text-ink-muted">Rule</span>
          <Segmented
            label="Rule kind"
            value={kind}
            onChange={setKind}
            options={[
              { value: "allow", label: "Allow" },
              { value: "ask", label: "Always ask" },
            ]}
          />
        </div>
        {hasProject ? (
          <div className="ao-rule-option">
            <span className="small text-ink-muted">Applies to</span>
            <Segmented
              label="Applies to"
              value={scope}
              onChange={setScope}
              options={[
                { value: "project", label: "This project" },
                { value: "all", label: "All projects" },
              ]}
            />
          </div>
        ) : null}
      </div>

      <div className="ao-rule-outcome" aria-label="Next time" aria-live="polite">
        {!base.data ? null : mode === "off" && kind === "allow" ? (
          <p className="small m-0 text-attention">
            Automatic approval is off for this project, so allow rules do nothing until you turn it
            on.{" "}
            {hasProject ? (
              <button
                type="button"
                className="ao-link"
                onClick={() => {
                  close();
                  navigate({
                    name: "projects",
                    projectId: base.data?.projectId ?? "",
                    view: "settings",
                  });
                }}
              >
                Open project settings
              </button>
            ) : null}
          </p>
        ) : kind === "ask" ? (
          <p className="small m-0 text-ink-muted">
            Matching requests will always ask you and count as high risk.
          </p>
        ) : preview.isError && unique.length ? (
          <p role="alert" className="small m-0 text-failed">
            {describeError(preview.error)}
          </p>
        ) : outcome?.autoAllow ? (
          <p className="small m-0 text-success">
            Next time this exact request is allowed automatically.
          </p>
        ) : outcome?.whyNot ? (
          <p className="small m-0 text-ink-muted">
            {unique.length ? "Next time it still asks you" : "Right now it asks you"}, because{" "}
            {outcome.whyNot}.
          </p>
        ) : null}
      </div>

      {anyOpaque ? (
        <div role="alert" className="ao-rule-block">
          <p className="small m-0">
            You are allowing a command AAOP cannot check. It will run without asking whenever the
            agent sends exactly this command.
          </p>
        </div>
      ) : null}
      {add.isError ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(add.error)}
        </p>
      ) : null}
      <div className="flex flex-wrap justify-end gap-2">
        <Dialog.Close asChild>
          <Button variant="ghost">Cancel</Button>
        </Dialog.Close>
        <Button
          disabled={!unique.length || add.isPending || problems.length > 0}
          onClick={() => add.mutate({ allow: false })}
        >
          {unique.length > 1 ? `Add ${unique.length} rules only` : "Add rule only"}
        </Button>
        {pending && kind === "allow" ? (
          <Button
            variant="approve"
            disabled={!unique.length || add.isPending || problems.length > 0}
            onClick={() => add.mutate({ allow: true })}
          >
            {unique.length > 1 ? `Add ${unique.length} rules and allow` : "Add rule and allow"}
            {anyOpaque ? " anyway" : ""}
          </Button>
        ) : null}
      </div>
    </>
  );
}
