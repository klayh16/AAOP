# ADR-026: An exact allow rule may let a command AAOP cannot read through

- Status: accepted
- Date: 2026-12-24
- Amends: ADR-025
- Related: TDS §13.3, §14.5a

## Context

- ADR-025 never allows automatically a command AAOP cannot fully read: `$(…)`, backticks, `eval`, `sh -c`, `xargs`, inline scripts, `find -exec`.
- In practice agents repeat some of these word for word, for example `find src/x -maxdepth 1 -name '*.ts*' -exec sh -c 'echo "=== $1"; cat "$1"' _ {} \;`. The user wants to allow such a command after reading it once, and accepts the risk if AAOP says so plainly.
- A broad rule must not start covering these. `find *` written for `find . -name x` would otherwise also allow `find . -exec rm -rf {} \;`.

## Decision

- **A part AAOP cannot fully read is covered only by an exact allow rule:**
  - the rule is that part as written (quotes kept, runs of spaces collapsed, case ignored);
  - `*` is taken literally;
  - `Bash(…)` around it is the same rule.
- **What counts as the part as written:**
  - a command fed by a pipe is matched as its whole pipeline (`curl … | sh`, never `sh` alone);
  - a command with a here-document includes the body.
- **Broad allow rules never cover such a part.** Always ask rules still match it as usual.
- **When the exact rule exists,** the request may be allowed automatically like any other: Off mode, an Always ask match and high risk still stop it.
- **A reason that belongs to no single part** keeps the request for the user, as before. Example: a substitution only inside a here-document body.
- **The UI warns:**
  - Add rule… offers the exact command, read-only, never ticked at first;
  - it explains why AAOP cannot check the command;
  - it shows a red notice before adding, and the button reads "allow anyway".

## Consequences

- The user can stop clicking for a repeated command without weakening any existing rule.
- Any change to the command (one character, one more argument) is a new command and asks again.
- Still a convenience, not a security boundary: an exactly allowed command runs whatever it runs.
