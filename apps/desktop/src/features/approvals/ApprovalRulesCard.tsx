import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useId, useState } from "react";
import { ApprovalSummary } from "../../components/aaop/ApprovalCard";
import { Button, Segmented } from "../../components/aaop/Controls";
import { ConfirmDialog } from "../../components/aaop/ConfirmDialog";
import { QueryState } from "../../components/aaop/EmptyState";
import {
  addApprovalRule,
  deleteApprovalRule,
  describeError,
  getAgentGuidance,
  getRuleInsights,
  getApprovalAuto,
  listApprovalRules,
  setAgentGuidance,
  setApprovalAuto,
  testApprovalRule,
  type ApprovalRule,
  type AutoMode,
  type PartVerdict,
  type RuleInsights,
  type RuleKind,
} from "../../lib/api";
import { clip, patternMatchesPart, patternProblem, shortPattern } from "../../lib/rulePattern";

const MODES: { value: AutoMode; label: string; help: string }[] = [
  { value: "off", label: "Off", help: "Every request waits for you." },
  {
    value: "rules",
    label: "My allow rules",
    help: "Allowed when every part of the command matches one of your allow rules.",
  },
  {
    value: "low",
    label: "Low risk",
    help: "Your allow rules, plus commands AAOP knows as safe when nothing in them is risky: reading, building, testing, and editing files inside the project.",
  },
];

const GROUPS: { kind: RuleKind; title: string; help: string; empty: string }[] = [
  {
    kind: "ask",
    title: "Always ask",
    help: "Matching commands count as high risk and always wait for you.",
    empty: "No always-ask rules.",
  },
  {
    kind: "allow",
    title: "Allow",
    help: "Matching parts pass when automatic approval is on (never when high risk).",
    empty: "No allow rules.",
  },
];

/**
 * Approval rules for every project (`projectId` null) or one project, with the project's
 * automatic approval and a place to try a command (ADR-025).
 */
export function ApprovalRulesCard({ projectId }: { projectId: string | null }) {
  const client = useQueryClient();
  const rules = useQuery({
    queryKey: ["approval-rules", projectId],
    queryFn: () => listApprovalRules(projectId),
  });
  const ruleList = Array.isArray(rules.data) ? rules.data : [];
  const mode = useQuery({
    queryKey: ["approval-auto", projectId],
    queryFn: () => getApprovalAuto(projectId ?? ""),
    enabled: projectId !== null,
  });
  const invalidate = () => {
    void client.invalidateQueries({ queryKey: ["approval-rules"] });
    void client.invalidateQueries({ queryKey: ["approval-auto"] });
    void client.invalidateQueries({ queryKey: ["approvals"] });
  };
  const setMode = useMutation({
    mutationFn: (m: AutoMode) => setApprovalAuto(projectId ?? "", m),
    meta: { success: "Automatic approval updated" },
    onSettled: invalidate,
  });
  const guidance = useQuery({
    queryKey: ["agent-guidance", projectId],
    queryFn: () => getAgentGuidance(projectId ?? ""),
    enabled: projectId !== null,
  });
  const setGuidance = useMutation({
    mutationFn: (on: boolean) => setAgentGuidance(projectId ?? "", on),
    meta: { success: "Agent guidance updated" },
    onSettled: () => void client.invalidateQueries({ queryKey: ["agent-guidance"] }),
  });
  const insights = useQuery({
    queryKey: ["approval-rules", "insights", projectId],
    queryFn: () => getRuleInsights(projectId ?? ""),
    enabled: projectId !== null,
  });
  const [tryText, setTryText] = useState("");
  const trial = useMutation({ mutationFn: () => testApprovalRule(projectId, tryText) });
  const tried = trial.data;
  const uid = useId();
  const current = MODES.find((m) => m.value === mode.data);
  return (
    <section className="ao-card" aria-label="Approval rules">
      <div className="flex flex-col gap-1">
        <h2 className="heading m-0">Approval rules</h2>
        <p className="ao-prose small m-0 text-ink-muted">
          Rules for {projectId ? "this project" : "every project"}.
          {projectId ? " Rules for every project (in Settings) apply here too." : ""}
        </p>
      </div>

      {projectId ? (
        <div className="flex flex-col gap-1">
          <span className="label text-ink-muted">Automatic approval</span>
          <Segmented
            label="Automatic approval"
            value={mode.data ?? "off"}
            options={MODES}
            onChange={(m) => {
              if (m !== mode.data && !setMode.isPending) setMode.mutate(m);
            }}
          />
          {current ? <p className="ao-prose small m-0 text-ink-muted">{current.help}</p> : null}
          <p className="ao-prose small m-0 text-ink-faint">
            High risk is never allowed automatically. A command AAOP cannot fully read ($(…),
            backticks, eval, inline scripts, a pipe into a shell) passes only with an allow rule for
            exactly that command. This is a convenience, not a sandbox.
          </p>
          {setMode.error ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(setMode.error)}
            </p>
          ) : null}
          <label className="ao-guidance-toggle small">
            <input
              type="checkbox"
              checked={guidance.data ?? true}
              disabled={guidance.isPending || setGuidance.isPending}
              onChange={(e) => setGuidance.mutate(e.target.checked)}
            />
            <span className="flex flex-col gap-0.5">
              <span>Guide agents toward commands AAOP can check</span>
              <span className="text-ink-muted">
                Claude Code sessions get a short note: edit files with its tools, keep commands
                plain, run checks with the project&apos;s scripts. Fewer requests then wait for you.
                Applies to sessions started after the change.
              </span>
            </span>
          </label>
          {setGuidance.error ? (
            <p role="alert" className="small m-0 text-failed">
              {describeError(setGuidance.error)}
            </p>
          ) : null}
        </div>
      ) : null}

      <QueryState query={rules} what="rules" />
      {GROUPS.map((g) => (
        <RuleGroup
          key={g.kind}
          group={g}
          projectId={projectId}
          rules={ruleList
            .filter((r) => r.kind === g.kind)
            .sort((a, b) => a.pattern.localeCompare(b.pattern))}
          parts={tried?.parts ?? null}
          insights={
            g.kind === "allow" && Array.isArray(insights.data?.usage) ? insights.data : null
          }
          onChanged={invalidate}
        />
      ))}

      <PatternHelp />

      <form
        className="flex flex-col gap-1"
        onSubmit={(e) => {
          e.preventDefault();
          if (tryText.trim()) trial.mutate();
        }}
      >
        <label htmlFor={`${uid}-try`} className="label text-ink-muted">
          Try a command
        </label>
        <div className="ao-rule-try">
          <textarea
            id={`${uid}-try`}
            className="ao-field mono-small"
            rows={2}
            placeholder="npm ci && npm run typecheck && git push origin main"
            value={tryText}
            onChange={(e) => setTryText(e.target.value)}
          />
          <Button type="submit" disabled={!tryText.trim() || trial.isPending}>
            Check
          </Button>
        </div>
      </form>
      {tried ? (
        <div className="flex flex-col gap-2" aria-label="Result">
          <p className="body m-0">
            {tried.autoAllow ? (
              <span className="text-success">Allowed automatically: {tried.autoAllow}.</span>
            ) : (
              <span>Waits for you: {tried.whyNot}.</span>
            )}
          </p>
          {tried.parts.length > 0 ? (
            <ul className="ao-part-list" aria-label="Parts">
              {tried.parts.map((p, i) => (
                <li key={i} className="ao-part-row">
                  <code className="ao-part-text" title={p.text}>
                    {p.text}
                  </code>
                  <PartLabel part={p} />
                </li>
              ))}
            </ul>
          ) : null}
          <ApprovalSummary approval={{ analysis: tried.analysis }} />
        </div>
      ) : null}
      {trial.error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(trial.error)}
        </p>
      ) : null}
    </section>
  );
}

export function PartLabel({ part }: { part: PartVerdict }) {
  switch (part.outcome) {
    case "asked":
      return (
        <span className="ao-part-label ao-part-asked">
          Always ask: <code>{shortPattern(part.rule ?? "")}</code>
        </span>
      );
    case "allowed_by_rule":
      return (
        <span className="ao-part-label ao-part-allowed">
          Allow: <code>{shortPattern(part.rule ?? "", Boolean(part.opaque))}</code>
        </span>
      );
    case "builtin_safe":
      return <span className="ao-part-label">Safe built-in (counts in Low risk)</span>;
    case "risky":
      return (
        <span className="ao-part-label ao-part-warn">
          Risky on its own{part.risk ? ` (${part.risk})` : ""}: needs an allow rule
        </span>
      );
    case "not_covered":
      return part.opaque ? (
        <span className="ao-part-label ao-part-warn">
          Can&apos;t be checked{part.opaqueReason ? ` (${part.opaqueReason})` : ""}: needs an exact
          allow rule
        </span>
      ) : (
        <span className="ao-part-label ao-part-warn">No rule matches</span>
      );
  }
}

function RuleGroup({
  group,
  projectId,
  rules,
  parts,
  insights = null,
  onChanged,
}: {
  group: (typeof GROUPS)[number];
  projectId: string | null;
  rules: ApprovalRule[];
  parts: PartVerdict[] | null;
  insights?: RuleInsights | null;
  onChanged: () => void;
}) {
  const uid = useId();
  const usage = new Map(insights?.usage.map((u) => [u.ruleId, u.count]));
  const dead = new Map(insights?.neverApplies.map((u) => [u.ruleId, u]));
  const [suggesting, setSuggesting] = useState<{ pattern: string; count: number } | null>(null);
  const adopt = useMutation({
    mutationFn: (p: string) => addApprovalRule(projectId, "allow", p, null),
    meta: { success: "Rule added" },
    onSuccess: () => setSuggesting(null),
    onSettled: onChanged,
  });
  const [pattern, setPattern] = useState("");
  const [note, setNote] = useState("");
  const [openNote, setOpenNote] = useState<string | null>(null);
  const add = useMutation({
    mutationFn: () => addApprovalRule(projectId, group.kind, pattern.trim(), note.trim() || null),
    meta: { success: "Rule added" },
    onSuccess: () => {
      setPattern("");
      setNote("");
    },
    onSettled: onChanged,
  });
  const remove = useMutation({
    mutationFn: (id: string) => deleteApprovalRule(id),
    meta: { success: "Rule removed" },
    onSettled: onChanged,
  });
  const problem = patternProblem(pattern);
  const hits =
    parts && pattern.trim()
      ? parts.filter((p) =>
          patternMatchesPart(pattern, p.text, p.opaque ? (p.suggestion ?? "") : undefined),
        )
      : null;
  const danger = group.kind === "ask";
  return (
    <section className="flex flex-col gap-1" aria-label={`${group.title} rules`}>
      <h3 className={danger ? "ao-rule-group-title ao-text-danger" : "ao-rule-group-title"}>
        {group.title} <span className="ao-rule-group-count">· {rules.length}</span>
      </h3>
      <p className="ao-prose small m-0 text-ink-faint">{group.help}</p>
      {insights && insights.suggestions.length ? (
        <div className="ao-rule-suggest" aria-label="Suggested from your approvals">
          <span className="label text-ink-muted">
            Suggested from your approvals · last {insights.days} days
          </span>
          <ul className="m-0 flex list-none flex-col p-0">
            {insights.suggestions.map((s) => (
              <li key={s.pattern} className="ao-rule-suggest-row">
                <code className="ao-rule-pattern" title={clip(s.pattern)}>
                  {s.pattern}
                </code>
                <span className="small text-ink-muted">approved by you {s.count}×</span>
                <Button size="sm" onClick={() => setSuggesting(s)}>
                  Add…
                </Button>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      <ConfirmDialog
        open={suggesting !== null}
        onOpenChange={(o) => {
          if (!o) setSuggesting(null);
        }}
        title="Add this allow rule?"
        body={
          suggesting ? (
            <>
              You approved <code className="ao-inline-code">{suggesting.pattern}</code>{" "}
              {suggesting.count} times by hand. With this rule it is allowed automatically in this
              project, unless it is high risk or an always-ask rule matches.
            </>
          ) : null
        }
        confirmLabel="Add rule"
        busy={adopt.isPending}
        onConfirm={() => suggesting && adopt.mutate(suggesting.pattern)}
      />
      {rules.length === 0 ? (
        <p className="small m-0 py-1 text-ink-faint">{group.empty}</p>
      ) : (
        <ul className="ao-rule-list">
          {rules.map((r) => {
            const open = openNote === r.id;
            return (
              <li key={r.id} className="ao-rule-row">
                <code className="ao-rule-pattern" title={clip(r.pattern)}>
                  {r.pattern}
                </code>
                {r.note ? (
                  <span
                    role="button"
                    tabIndex={0}
                    className="ao-rule-note"
                    data-open={open}
                    aria-expanded={open}
                    title={open ? "Show less" : "Show the whole note"}
                    onClick={() => setOpenNote(open ? null : r.id)}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" || e.key === " ") {
                        e.preventDefault();
                        setOpenNote(open ? null : r.id);
                      }
                    }}
                  >
                    {r.note}
                  </span>
                ) : (
                  <span className="ao-rule-spacer" />
                )}
                {insights ? (
                  <span
                    className={dead.has(r.id) ? "ao-rule-usage ao-text-warn" : "ao-rule-usage"}
                    title={dead.get(r.id)?.detail}
                  >
                    {dead.has(r.id)
                      ? dead.get(r.id)?.reason
                      : `used ${usage.get(r.id) ?? 0}× in ${insights.days} days`}
                  </span>
                ) : null}
                <Button
                  size="sm"
                  variant="ghost"
                  aria-label={`Remove rule ${shortPattern(r.pattern)}`}
                  disabled={remove.isPending}
                  onClick={() => remove.mutate(r.id)}
                >
                  Remove
                </Button>
              </li>
            );
          })}
        </ul>
      )}
      <form
        className="ao-rule-form"
        aria-label={`Add an ${group.title.toLowerCase()} rule`}
        onSubmit={(e) => {
          e.preventDefault();
          if (pattern.trim() && !problem) add.mutate();
        }}
      >
        <label htmlFor={`${uid}-pattern`} className="label text-ink-muted">
          Pattern
        </label>
        <label htmlFor={`${uid}-note`} className="label text-ink-muted">
          Note (optional)
        </label>
        <span />
        <input
          id={`${uid}-pattern`}
          className="ao-field mono-small"
          placeholder={danger ? "e.g. git push" : "e.g. npm run *"}
          aria-invalid={problem ? true : undefined}
          value={pattern}
          onChange={(e) => setPattern(e.target.value)}
        />
        <input
          id={`${uid}-note`}
          className="ao-field"
          value={note}
          onChange={(e) => setNote(e.target.value)}
        />
        <Button
          type="submit"
          variant="primary"
          disabled={!pattern.trim() || problem !== null || add.isPending}
        >
          Add
        </Button>
      </form>
      {problem ? (
        <p role="alert" className="small m-0 text-failed">
          {problem}
        </p>
      ) : hits ? (
        <p className="small m-0 text-ink-muted" aria-live="polite">
          {hits.length > 0 ? (
            <>
              Matches in the command below:{" "}
              {hits.map((h, i) => (
                <span key={i}>
                  {i > 0 ? ", " : ""}
                  <code className="ao-inline-code">{h.text}</code>
                </span>
              ))}
            </>
          ) : (
            "Matches no part of the command below."
          )}
        </p>
      ) : null}
      {add.error || remove.error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(add.error ?? remove.error)}
        </p>
      ) : null}
    </section>
  );
}

const EXAMPLES: { pattern: string; rule: string; yes: string; no: string }[] = [
  {
    pattern: "git push",
    rule: "The command, alone or with any arguments",
    yes: "git push origin main",
    no: "git pushx · echo git push",
  },
  {
    pattern: "npm run *",
    rule: "* is any text; the whole part must fit",
    yes: "npm run lint",
    no: "npx npm run lint",
  },
  {
    pattern: "*production*",
    rule: "The text anywhere in the part",
    yes: "deploy --env production",
    no: "deploy --env staging",
  },
  {
    pattern: "Write(src/*)",
    rule: "A tool, with a path from the worktree root",
    yes: "Write src/a/b.ts",
    no: "Write docs/a.md",
  },
];

function PatternHelp() {
  return (
    <details className="ao-rule-help">
      <summary>How patterns match</summary>
      <div className="flex flex-col gap-2 pt-2">
        <p className="ao-prose small m-0 text-ink-muted">
          A command is split at <code className="ao-inline-code">&&</code>,{" "}
          <code className="ao-inline-code">||</code>, <code className="ao-inline-code">;</code>,{" "}
          <code className="ao-inline-code">|</code> and new lines. Each part is matched on its own,
          after dropping a leading <code className="ao-inline-code">VAR=value</code> and
          redirections such as <code className="ao-inline-code">&gt; out.log</code>. Case does not
          matter.
        </p>
        <table className="ao-table">
          <thead>
            <tr>
              <th>Pattern</th>
              <th>Rule</th>
              <th>Matches</th>
              <th>Doesn&apos;t match</th>
            </tr>
          </thead>
          <tbody>
            {EXAMPLES.map((e) => (
              <tr key={e.pattern}>
                <td>
                  <code className="mono-small">{e.pattern}</code>
                </td>
                <td className="small">{e.rule}</td>
                <td>
                  <code className="mono-small">{e.yes}</code>
                </td>
                <td>
                  <code className="mono-small text-ink-faint">{e.no}</code>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
        <ul className="ao-prose small m-0 flex list-disc flex-col gap-1 pl-5 text-ink-muted">
          <li>
            <code className="ao-inline-code">*</code> also matches{" "}
            <code className="ao-inline-code">/</code>, so{" "}
            <code className="ao-inline-code">src/**</code> is the same as{" "}
            <code className="ao-inline-code">src/*</code>.
          </li>
          <li>
            Prefer <code className="ao-inline-code">git push</code> to{" "}
            <code className="ao-inline-code">git push*</code>: the star also matches{" "}
            <code className="ao-inline-code">git pushx</code>.
          </li>
          <li>There are no regular expressions; * is the only wildcard.</li>
          <li>
            A command AAOP cannot fully read ($(…), sh -c, xargs, find -exec, inline scripts) is
            covered only by an allow rule that is exactly that command; * counts as a plain
            character there. Add rule… on its approval card fills it in.
          </li>
        </ul>
      </div>
    </details>
  );
}
