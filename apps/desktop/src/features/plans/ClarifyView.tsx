import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQueryClient } from "@tanstack/react-query";
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { Button } from "../../components/aaop/Controls";
import {
  answerPlanQuestions,
  describeError,
  savePlanRequirements,
  skipPlanClarify,
  startPlanClarify,
  startPlanDrafting,
  type Answer,
  type Clarify,
  type PlanDetail,
  type Question,
} from "../../lib/api";

function useAct<T>(fn: (arg: T) => Promise<unknown>, success?: string) {
  const client = useQueryClient();
  return useMutation({
    mutationFn: fn,
    meta: success ? { success } : {},
    onSettled: () => void client.invalidateQueries({ queryKey: ["plans"] }),
  });
}

/** Describe › Clarify › Plan › Run, with the current step marked. */
export function PlanStages({ plan }: { plan: PlanDetail }) {
  const c = plan.clarify;
  const planning =
    plan.steps.length > 0 ||
    c?.state === "skipped" ||
    (c?.state === "done" && plan.status === "drafting");
  const current = ["draft", "drafting"].includes(plan.status) ? (planning ? 2 : 1) : 3;
  const stages = ["Describe", "Clarify", "Plan", "Run"];
  return (
    <ol className="ao-stages" aria-label="Plan stages">
      {stages.map((name, i) => (
        <li
          key={name}
          aria-current={i === current ? "step" : undefined}
          data-done={i < current || undefined}
          data-skipped={(i === 1 && c?.state === "skipped") || undefined}
        >
          {name}
          {i === 1 && c?.state === "skipped" ? " (skipped)" : ""}
        </li>
      ))}
    </ol>
  );
}

/** Whether the draft shows the interview rather than the steps. */
export function inClarify(plan: PlanDetail): boolean {
  // After a reopening, only the new (not yet approved) milestones count.
  const open = new Set(plan.milestones.filter((m) => !m.approvedAt).map((m) => m.id));
  if (plan.steps.some((s) => open.has(s.milestoneId))) return false;
  const state = plan.clarify?.state;
  if (state === "skipped") return false;
  // The planner is drafting from the requirements.
  if (state === "done" && plan.status === "drafting") return false;
  return true;
}

const COVERAGE_LABEL = { clear: "Clear", assumed: "Assumed", missing: "Missing" } as const;

/** The user's own words count when ticked and not blank. */
function note(a: Answer): string {
  return a.useOther !== false ? a.other.trim() : "";
}

function answered(a: Answer | undefined) {
  return !!a && (a.delegate || a.choice.length > 0 || note(a).length > 0);
}

/** A textarea that grows with its content, up to `max` lines, then scrolls. It measures again
 * when its text or its width changes (a narrower window wraps more lines). */
function useAutoGrow(value: string, max = 10) {
  const ref = useRef<HTMLTextAreaElement>(null);
  const fit = useCallback(() => {
    const el = ref.current;
    if (!el) return;
    el.style.height = "auto";
    const style = getComputedStyle(el);
    const line = parseFloat(style.lineHeight) || 20;
    const chrome = el.offsetHeight - el.clientHeight;
    const padding = parseFloat(style.paddingTop) + parseFloat(style.paddingBottom) || 0;
    const limit = line * max + padding;
    el.style.height = `${Math.min(el.scrollHeight, limit) + chrome}px`;
    el.style.overflowY = el.scrollHeight > limit ? "auto" : "hidden";
  }, [max]);
  useLayoutEffect(fit, [value, fit]);
  useEffect(() => {
    const el = ref.current;
    if (!el || typeof ResizeObserver === "undefined") return;
    let width = el.clientWidth;
    const observer = new ResizeObserver(() => {
      if (el.clientWidth !== width) {
        width = el.clientWidth;
        fit();
      }
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [fit]);
  return ref;
}

/** What the interviewer will get for this answer, in a few words. */
function summary(q: Question, a: Answer): string {
  if (a.delegate || !answered(a)) return "Left to the agent";
  const chosen = a.choice.map((i) => q.options[i]?.label).filter(Boolean);
  const parts = [...chosen];
  if (note(a)) parts.push(chosen.length ? "your note" : "your answer");
  return `Sent: ${parts.join(" + ")}`;
}

const EMPTY_ANSWER: Answer = { choice: [], other: "", useOther: true, delegate: false };

function QuestionCard({
  q,
  answer,
  onChange,
  readOnly = false,
}: {
  q: Question;
  answer: Answer | undefined;
  onChange?: (a: Answer) => void;
  readOnly?: boolean;
}) {
  // Each card has its own names: question ids repeat across rounds.
  const uid = useId();
  const a = { ...EMPTY_ANSWER, ...answer };
  const otherRef = useAutoGrow(a.other);
  const set = (patch: Partial<Answer>) => onChange?.({ ...a, ...patch });
  const pick = (i: number) =>
    set({
      delegate: false,
      choice: q.multi
        ? a.choice.includes(i)
          ? a.choice.filter((x) => x !== i)
          : [...a.choice, i]
        : [i],
    });
  const otherOn = !a.delegate && a.useOther !== false && a.other.trim().length > 0;
  return (
    <div
      role="group"
      aria-labelledby={`${uid}-label`}
      className="ao-question"
      data-answered={answered(a) || undefined}
    >
      <span id={`${uid}-label`} className="body font-medium">
        {q.question}
      </span>
      {q.why ? <p className="small m-0 text-ink-muted">Why it matters: {q.why}</p> : null}
      <div className="flex flex-col gap-1.5">
        {q.options.map((o, i) => (
          <label key={i} className="ao-option">
            <input
              type={q.multi ? "checkbox" : "radio"}
              name={`${uid}-choice`}
              disabled={readOnly}
              checked={!a.delegate && a.choice.includes(i)}
              onChange={() => pick(i)}
            />
            <span className="flex min-w-0 flex-col">
              <span className="body">
                {o.label}
                {q.recommended === i ? <span className="ao-recommended">Recommended</span> : null}
              </span>
              {o.description ? <span className="small text-ink-muted">{o.description}</span> : null}
            </span>
          </label>
        ))}
        <div className="ao-option ao-option-other">
          <input
            type="checkbox"
            id={`${uid}-other-on`}
            aria-label={q.options.length ? "Other / add details" : "Your answer"}
            disabled={readOnly}
            checked={otherOn}
            onChange={(e) => {
              set({ useOther: e.target.checked, delegate: false });
              if (e.target.checked) otherRef.current?.focus();
            }}
          />
          <span className="flex min-w-0 flex-1 flex-col gap-1">
            <label htmlFor={`${uid}-other-on`} className="body">
              {q.options.length ? "Other / add details" : "Your answer"}
              {q.options.length ? (
                <span className="small text-ink-faint"> · goes with your choice above</span>
              ) : null}
            </label>
            <textarea
              ref={otherRef}
              rows={1}
              aria-label={`Other answer: ${q.question}`}
              className="ao-field ao-autogrow"
              placeholder={q.options.length ? "In your words" : "Your answer"}
              disabled={readOnly}
              value={a.other}
              onChange={(e) => set({ other: e.target.value, useOther: true, delegate: false })}
            />
          </span>
        </div>
      </div>
      <label className="small flex items-center gap-2 text-ink-muted">
        <input
          type="checkbox"
          disabled={readOnly}
          checked={a.delegate}
          onChange={(e) =>
            set(
              e.target.checked
                ? { delegate: true, choice: [], useOther: false }
                : { delegate: false },
            )
          }
        />
        Let the agent decide (it is listed under Assumptions)
      </label>
      <span className="small text-ink-faint" aria-live="polite">
        {summary(q, a)}
      </span>
    </div>
  );
}

function Questions({ plan, clarify }: { plan: PlanDetail; clarify: Clarify }) {
  const round = clarify.rounds.at(-1);
  const [answers, setAnswers] = useState<Record<string, Answer>>({});
  const send = useAct(
    (finish: boolean) => answerPlanQuestions(plan.id, answers, finish),
    "Answers sent to the interviewer",
  );
  if (!round) return null;
  const count = round.questions.filter((q) => answered(answers[q.id])).length;
  const topics = [...new Set(round.questions.map((q) => q.topic || "Questions"))];
  const last = clarify.rounds.length >= 3;
  return (
    <div className="flex flex-col gap-4">
      {topics.map((topic) => (
        <section key={topic} className="flex flex-col gap-3" aria-label={topic}>
          <h3 className="label m-0 text-ink-muted">{topic}</h3>
          {round.questions
            .filter((q) => (q.topic || "Questions") === topic)
            .map((q) => (
              <QuestionCard
                key={q.id}
                q={q}
                answer={answers[q.id]}
                onChange={(a) => setAnswers((x) => ({ ...x, [q.id]: a }))}
              />
            ))}
        </section>
      ))}
      {send.error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(send.error)}
        </p>
      ) : null}
      <div className="ao-clarify-actions">
        <span className="small min-w-0 flex-1 text-ink-muted">
          {count}/{round.questions.length} answered · unanswered ones are left to the agent
        </span>
        <Button variant="ghost" disabled={send.isPending} onClick={() => send.mutate(true)}>
          Enough, write the requirements
        </Button>
        <Button variant="primary" disabled={send.isPending} onClick={() => send.mutate(last)}>
          {last ? "Send and write the requirements" : "Send answers"}
        </Button>
      </div>
    </div>
  );
}

function Requirements({ plan, clarify }: { plan: PlanDetail; clarify: Clarify }) {
  const [text, setText] = useState(clarify.requirements ?? "");
  const save = useAct((t: string) => savePlanRequirements(plan.id, t), "Requirements saved");
  const draft = useAct(() => startPlanDrafting(plan.id), "The planning agent is planning");
  const dirty = text.trim() !== (clarify.requirements ?? "").trim();
  const assumptions = /^#+\s*Assumptions/im.test(text);
  return (
    <div className="flex flex-col gap-3">
      <p className="body m-0 text-ink-muted">
        The interviewer wrote these requirements to{" "}
        <span className="mono-small">docs/plan/REQUIREMENTS.md</span> on the plan branch. Check
        them, especially <strong>Assumptions</strong>: what it decided without asking. The planning
        agent follows this file over the other documents.
      </p>
      {assumptions ? null : (
        <p className="small m-0 text-attention">No Assumptions section: nothing was assumed.</p>
      )}
      <textarea
        aria-label="Requirements"
        className="ao-field mono-small"
        rows={Math.min(28, Math.max(10, text.split("\n").length + 1))}
        value={text}
        onChange={(e) => setText(e.target.value)}
      />
      {save.error || draft.error ? (
        <p role="alert" className="small m-0 text-failed">
          {describeError(save.error ?? draft.error)}
        </p>
      ) : null}
      <div className="ao-clarify-actions">
        <div className="flex-1" />
        <Button disabled={!dirty || save.isPending} onClick={() => save.mutate(text)}>
          Save changes
        </Button>
        <Button
          variant="primary"
          disabled={dirty || draft.isPending}
          title={dirty ? "Save your changes first" : undefined}
          onClick={() => draft.mutate(undefined)}
        >
          Plan from these requirements
        </Button>
      </div>
    </div>
  );
}

/** The interview before planning (ADR-029). */
export function ClarifyView({ plan }: { plan: PlanDetail }) {
  const c = plan.clarify;
  const start = useAct(() => startPlanClarify(plan.id), "The interviewer is reading");
  const skip = useAct(() => skipPlanClarify(plan.id));
  const busy = plan.status === "drafting";
  const error = start.error ?? skip.error;
  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-auto">
      <div className="flex max-w-[860px] flex-col gap-4 px-6 py-5">
        {c?.coverage.length ? (
          <div className="flex flex-wrap items-center gap-1.5" aria-label="How clear it is">
            <span className="small mr-1 text-ink-muted">How clear it is:</span>
            {c.coverage.map((x) => (
              <span key={x.area} className={`ao-coverage ao-coverage-${x.state}`}>
                {x.area} · {COVERAGE_LABEL[x.state] ?? x.state}
              </span>
            ))}
          </div>
        ) : null}
        {error ? (
          <p role="alert" className="small m-0 text-failed">
            {describeError(error)}
          </p>
        ) : null}
        {busy ? (
          <p className="body m-0 text-ink-muted" role="status">
            {plan.statusReason ?? "The interviewer is working…"}
          </p>
        ) : !c || c.state === "failed" ? (
          <section className="ao-card" aria-label="Clarify the requirements">
            <h3 className="heading m-0">Clarify before planning</h3>
            <p className="body m-0 text-ink-muted">
              An agent reads your description and documents without changing anything, and asks what
              is still unclear: users, scope, platforms, data, edge cases, and how you will judge it
              done. Usually one to three short rounds. Your answers become{" "}
              <span className="mono-small">REQUIREMENTS.md</span>, which the plan follows.
            </p>
            {c?.note ? <p className="small m-0 text-attention">{c.note}</p> : null}
            <div className="flex flex-wrap gap-2">
              <Button
                variant="primary"
                disabled={start.isPending}
                onClick={() => start.mutate(undefined)}
              >
                {c?.state === "failed" ? "Try again" : "Ask me questions first"}
              </Button>
              <Button disabled={skip.isPending} onClick={() => skip.mutate(undefined)}>
                Skip, plan now
              </Button>
            </div>
            <span className="small text-ink-faint">
              Asking first is recommended unless your documents already settle these points.
            </span>
          </section>
        ) : c.state === "asking" ? (
          <>
            {c.note ? <p className="small m-0 text-attention">{c.note}</p> : null}
            {c.rounds.length > 1 ? (
              <details className="ao-finished">
                <summary className="small text-ink-muted">
                  Earlier rounds · {c.rounds.length - 1} answered
                </summary>
                <div className="flex flex-col gap-3">
                  {c.rounds
                    .slice(0, -1)
                    .flatMap((r) =>
                      r.questions.map((q) => (
                        <QuestionCard key={q.id} q={q} answer={r.answers[q.id]} readOnly />
                      )),
                    )}
                </div>
              </details>
            ) : null}
            <h3 className="heading m-0">
              Round {c.rounds.length} of at most 3 · {c.rounds.at(-1)?.questions.length ?? 0}{" "}
              question(s)
            </h3>
            <Questions key={c.rounds.length} plan={plan} clarify={c} />
          </>
        ) : c.state === "done" ? (
          <Requirements key={c.requirements ?? ""} plan={plan} clarify={c} />
        ) : null}
      </div>
    </div>
  );
}

/** The requirements, read-only, after planning has started. */
export function RequirementsDialog({
  text,
  open,
  onOpenChange,
}: {
  text: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  return (
    <Dialog.Root open={open} onOpenChange={onOpenChange}>
      <Dialog.Portal>
        <Dialog.Overlay className="ao-overlay" />
        <Dialog.Content className="ao-dialog ao-reopen-dialog">
          <Dialog.Title className="heading m-0">Requirements</Dialog.Title>
          <Dialog.Description className="small m-0 text-ink-muted">
            docs/plan/REQUIREMENTS.md on the plan branch, from the interview.
          </Dialog.Description>
          <pre className="ao-requirements mono-small m-0 whitespace-pre-wrap">{text}</pre>
          <div className="flex justify-end">
            <Dialog.Close asChild>
              <Button>Close</Button>
            </Dialog.Close>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
