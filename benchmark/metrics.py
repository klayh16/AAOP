"""Benchmark metrics, read from a run's own AAOP database (read-only).

    python3 benchmark/metrics.py <run_dir> <results_dir>

<run_dir> is the runner's /tmp/aaop-bench-<timestamp> folder (manifest.json and d/aaop.db).
Writes to <results_dir>: aaop.db (a consistent copy), metrics.json and metrics.md.

    python3 benchmark/metrics.py --compare <results_dir_a> <results_dir_b>

prints a Markdown comparison of two earlier results.
"""
import json
import os
import sqlite3
import sys

NOT_RECORDED = "not recorded"
# The step waits for a person when a headless run ends in one of these.
NEEDS_PERSON = {"needs_you", "with_you", "conflict"}


def connect_ro(path):
    return sqlite3.connect(f"file:{path}?mode=ro", uri=True)


def one(conn, sql, args=()):
    row = conn.execute(sql, args).fetchone()
    return row[0] if row else None


def parse_json(text):
    try:
        return json.loads(text) if text else None
    except ValueError:
        return None


def task_metrics(conn, entry):
    step = conn.execute(
        "SELECT id, status, auto_retries_used, task_id FROM plan_steps WHERE plan_id = ?",
        (entry["plan_id"],),
    ).fetchone()
    if step is None:
        return {"task": entry["task"], "error": "plan step not found"}
    _step_id, step_status, auto_retries, task_id = step
    task_status, attempts = conn.execute(
        "SELECT status, attempts_used FROM tasks WHERE id = ?", (task_id,)
    ).fetchone()

    runs = conn.execute(
        "SELECT status, started_at, ended_at FROM verification_runs WHERE task_id = ?"
        " ORDER BY started_at",
        (task_id,),
    ).fetchall()
    last_check = runs[-1][0] if runs else None
    # Passed: AAOP's own verdict (task succeeded on verification evidence) and the last check.
    passed = task_status == "succeeded" and last_check == "passed"

    sessions = conn.execute(
        "SELECT s.id, ts.role, s.model_name, s.usage_json, s.started_at, s.ended_at"
        " FROM agent_sessions s JOIN task_sessions ts ON ts.session_id = s.id"
        " WHERE ts.task_id = ?",
        (task_id,),
    ).fetchall()
    session_ids = [s[0] for s in sessions]
    models = sorted({s[2] for s in sessions if s[2]})

    # Cost: one provider `result` per turn, each stored as a session.completed/failed event.
    turns = conn.execute(
        "SELECT payload_json FROM agent_events WHERE task_id = ?"
        " AND event_type IN ('session.completed', 'session.failed')",
        (task_id,),
    ).fetchall()
    costs = [
        p.get("estimated_cost_usd")
        for p in (parse_json(t[0]) or {} for t in turns)
        if isinstance(p.get("estimated_cost_usd"), (int, float))
    ]
    cost = round(sum(costs), 6) if costs else NOT_RECORDED

    # Tokens: usage_json keeps the last provider result of each session row. The runner's
    # sessions run one turn each (every attempt is a new session), so the sum is complete.
    tokens = {}
    for s in sessions:
        usage = parse_json(s[3]) or {}
        for key, value in (usage.get("tokens") or {}).items():
            if isinstance(value, (int, float)):
                tokens[key] = tokens.get(key, 0) + value

    approvals = conn.execute(
        "SELECT status, decision_source FROM approvals WHERE task_id = ?", (task_id,)
    ).fetchall()
    by_source = {}
    for status, source in approvals:
        key = f"{status}/{source or 'none'}"
        by_source[key] = by_source.get(key, 0) + 1
    person_decisions = sum(1 for _, source in approvals if source == "user")

    starts = [s[4] for s in sessions if s[4]] + [r[1] for r in runs if r[1]]
    ends = [s[5] for s in sessions if s[5]] + [r[2] for r in runs if r[2]]
    wall = seconds_between(min(starts), max(ends)) if starts and ends else None

    return {
        "task": entry["task"],
        "title": entry.get("title"),
        "fake_only": entry.get("fake_only", False),
        "passed_verification": passed,
        "final_step_status": step_status,
        "final_task_status": task_status,
        "timed_out": entry.get("timed_out", False),
        "attempts": attempts,
        "automatic_retries": auto_retries,
        "sessions": len(session_ids),
        "verification_runs": len(runs),
        "last_check": last_check,
        "approvals": len(approvals),
        "approvals_by_outcome": by_source,
        "human_decisions": person_decisions,
        "ended_needing_you": step_status in NEEDS_PERSON,
        "wall_seconds": wall,
        "runner_seconds": entry.get("runner_seconds"),
        "provider_turns": len(turns),
        "estimated_cost_usd": cost,
        "tokens": tokens or NOT_RECORDED,
        "models": models or NOT_RECORDED,
    }


def seconds_between(a, b):
    from datetime import datetime

    def parse(t):
        return datetime.fromisoformat(t.replace("Z", "+00:00"))

    return round((parse(b) - parse(a)).total_seconds(), 1)


def yes_no(v):
    return "yes" if v else "no"


def fmt_cost(v):
    return v if isinstance(v, str) else f"${v:.4f}"


def fmt_tokens(v):
    if isinstance(v, str):
        return v
    keys = ["input_tokens", "output_tokens", "cache_read_input_tokens", "cache_creation_input_tokens"]
    short = {"input_tokens": "in", "output_tokens": "out",
             "cache_read_input_tokens": "cache-r", "cache_creation_input_tokens": "cache-w"}
    return " ".join(f"{short[k]} {int(v[k])}" for k in keys if k in v) or NOT_RECORDED


def markdown(report):
    lines = [
        f"# Benchmark run {report['run']}",
        "",
        f"Provider: **{report['provider']}**. Models: {', '.join(report['models']) or NOT_RECORDED}. "
        f"Approvals answered by the runner: {report['approval_policy']}. "
        f"Automatic retries: {report['max_auto_retries']}. Reviewer: {yes_no(report['review_enabled'])}.",
        "",
        "| Task | Passed checks | Step ended | Attempts | Auto retries | Approvals | Human decisions | "
        "Ended needing you | Wall time | Cost (provider estimate) | Tokens (provider-reported) |",
        "|---|---|---|---|---|---|---|---|---|---|---|",
    ]
    for t in report["tasks"]:
        if "error" in t:
            lines.append(f"| {t['task']} | error: {t['error']} |||||||||| |")
            continue
        name = t["task"] + (" (control)" if t["fake_only"] else "")
        ended = t["final_step_status"] + (" (timed out)" if t["timed_out"] else "")
        wall = "n/a" if t["wall_seconds"] is None else f"{t['wall_seconds']}s"
        lines.append(
            f"| {name} | {yes_no(t['passed_verification'])} | {ended} | {t['attempts']} | "
            f"{t['automatic_retries']} | {t['approvals']} | {t['human_decisions']} | "
            f"{yes_no(t['ended_needing_you'])} | {wall} | {fmt_cost(t['estimated_cost_usd'])} | "
            f"{fmt_tokens(t['tokens'])} |"
        )
    s = report["summary"]
    lines += [
        "",
        f"Verified completion (excluding controls): **{s['passed']}/{s['tasks']}**. "
        f"Retries that led to a pass: {s['retry_recoveries']}/{s['tasks_with_retries']}. "
        f"Approvals: {s['approvals']}. Ended needing you: {s['ended_needing_you']}. "
        f"Total cost: {fmt_cost(s['estimated_cost_usd'])}. Wall time: {s['wall_seconds']}s.",
        "",
    ]
    return "\n".join(lines)


def summarize(tasks):
    real = [t for t in tasks if "error" not in t and not t["fake_only"]]
    costs = [t["estimated_cost_usd"] for t in real if not isinstance(t["estimated_cost_usd"], str)]
    retried = [t for t in real if t["automatic_retries"] > 0]
    return {
        "tasks": len(real),
        "passed": sum(t["passed_verification"] for t in real),
        "tasks_with_retries": len(retried),
        "retry_recoveries": sum(t["passed_verification"] for t in retried),
        "approvals": sum(t["approvals"] for t in real),
        "ended_needing_you": sum(t["ended_needing_you"] for t in real),
        "estimated_cost_usd": round(sum(costs), 6) if costs else NOT_RECORDED,
        "wall_seconds": round(sum(t["wall_seconds"] or 0 for t in real), 1),
    }


def report_run(run_dir, results_dir):
    os.makedirs(results_dir, exist_ok=True)
    with open(os.path.join(run_dir, "manifest.json"), encoding="utf-8") as f:
        manifest = json.load(f)
    src = connect_ro(os.path.join(run_dir, "d", "aaop.db"))
    copy_path = os.path.join(results_dir, "aaop.db")
    if os.path.exists(copy_path):
        sys.exit(f"{copy_path} already exists")
    dst = sqlite3.connect(copy_path)
    src.backup(dst)
    dst.close()
    with open(os.path.join(results_dir, "manifest.json"), "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=2)

    tasks = [task_metrics(src, entry) for entry in manifest["tasks"]]
    src.close()
    models = sorted({m for t in tasks if isinstance(t.get("models"), list) for m in t["models"]})
    report = {
        "schema_version": 1,
        "run": os.path.basename(os.path.normpath(results_dir)),
        "provider": manifest["provider"],
        "models": models,
        "approval_policy": manifest["approval_policy"],
        "max_auto_retries": manifest["max_auto_retries"],
        "review_enabled": manifest["review_enabled"],
        "tasks": tasks,
        "summary": summarize(tasks),
    }
    with open(os.path.join(results_dir, "metrics.json"), "w", encoding="utf-8") as f:
        json.dump(report, f, indent=2)
    md = markdown(report)
    with open(os.path.join(results_dir, "metrics.md"), "w", encoding="utf-8") as f:
        f.write(md)
    print(md)


def compare(a_dir, b_dir):
    def load(d):
        with open(os.path.join(d, "metrics.json"), encoding="utf-8") as f:
            return json.load(f)

    a, b = load(a_dir), load(b_dir)
    by_task = {t["task"]: t for t in a["tasks"] if "error" not in t}
    print(f"# {a['run']} ({a['provider']}) -> {b['run']} ({b['provider']})\n")
    print("| Task | Passed | Auto retries | Approvals | Wall time | Cost |")
    print("|---|---|---|---|---|---|")
    for t in b["tasks"]:
        if "error" in t or t["fake_only"]:
            continue
        o = by_task.get(t["task"])
        if o is None:
            print(f"| {t['task']} | new: {yes_no(t['passed_verification'])} | | | | |")
            continue
        print(
            f"| {t['task']} | {yes_no(o['passed_verification'])} -> {yes_no(t['passed_verification'])} | "
            f"{o['automatic_retries']} -> {t['automatic_retries']} | {o['approvals']} -> {t['approvals']} | "
            f"{o['wall_seconds']}s -> {t['wall_seconds']}s | "
            f"{fmt_cost(o['estimated_cost_usd'])} -> {fmt_cost(t['estimated_cost_usd'])} |"
        )
    sa, sb = a["summary"], b["summary"]
    print(
        f"\nVerified completion {sa['passed']}/{sa['tasks']} -> {sb['passed']}/{sb['tasks']}; "
        f"cost {fmt_cost(sa['estimated_cost_usd'])} -> {fmt_cost(sb['estimated_cost_usd'])}."
    )


if __name__ == "__main__":
    if len(sys.argv) == 4 and sys.argv[1] == "--compare":
        compare(sys.argv[2], sys.argv[3])
    elif len(sys.argv) == 3:
        report_run(sys.argv[1], sys.argv[2])
    else:
        sys.exit(__doc__)
