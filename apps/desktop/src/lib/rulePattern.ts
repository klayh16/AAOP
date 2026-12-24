/**
 * Client copy of the rule matcher in `domain/approval_rules.rs` (`glob`, `command_matches`,
 * `matches`), used only to preview which parts a pattern would match while it is typed.
 * The backend stays the judge.
 */

function glob(pattern: string, text: string): boolean {
  const p = [...pattern];
  const t = [...text];
  let pi = 0;
  let ti = 0;
  let star = -1;
  let mark = 0;
  while (ti < t.length) {
    if (pi < p.length && p[pi] === t[ti]) {
      pi++;
      ti++;
    } else if (pi < p.length && p[pi] === "*") {
      star = pi;
      mark = ti;
      pi++;
    } else if (star >= 0) {
      pi = star + 1;
      mark++;
      ti = mark;
    } else {
      return false;
    }
  }
  while (pi < p.length && p[pi] === "*") pi++;
  return pi === p.length;
}

function commandMatches(pattern: string, command: string): boolean {
  const c = command.toLowerCase();
  return pattern.includes("*") ? glob(pattern, c) : c === pattern || c.startsWith(`${pattern} `);
}

/**
 * Whether `pattern` matches one part as the backend reports it in `parts[].text`: a command
 * (`npm run lint`) or a tool call (`Write src/a.ts`, or `Write` with no path).
 */
export function patternMatchesPart(pattern: string, part: string): boolean {
  const p = pattern.trim().toLowerCase();
  if (!p) return false;
  const tools = [
    "write",
    "edit",
    "multiedit",
    "notebookedit",
    "read",
    "glob",
    "grep",
    "ls",
    "webfetch",
    "websearch",
    "todowrite",
  ];
  const lower = part.toLowerCase();
  const firstWord = lower.split(" ")[0] ?? "";
  const isTool = tools.includes(firstWord) && /^[A-Z]/.test(part);
  const open = p.indexOf("(");
  if (open > 0 && p.endsWith(")")) {
    const tool = p.slice(0, open);
    const inner = p.slice(open + 1, -1);
    if (tool === "bash") return !isTool && commandMatches(inner, part);
    if (!isTool || firstWord !== tool) return false;
    const path = part.slice(firstWord.length + 1).toLowerCase();
    return path.length > 0 && glob(inner, path);
  }
  if (isTool) return firstWord === p;
  return commandMatches(p, part);
}

/** Why a pattern cannot be saved, mirroring `pattern_problem`. */
export function patternProblem(pattern: string): string | null {
  const p = pattern.trim();
  if (!p) return null;
  if (p === "*" || p.toLowerCase() === "bash(*)") {
    return "A rule matching everything would cover every command.";
  }
  return null;
}
