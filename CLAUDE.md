# CLAUDE.md

`TECHNICAL_DESIGN_SOLUTION.md` is the source of truth. Read the relevant sections before changing anything, and follow §22 (Coding-Agent Instructions).

## Hard rules

- Work one milestone at a time (§19). Do not start a milestone before the previous one is complete, tested and approved by the user.
- Process execution is always executable + argv + cwd. Never build shell strings or call `sh -c` / `cmd /C`.
- Never fake provider integration. A fake provider exists only in tests or an explicitly labelled demo mode.
- Do not assume provider CLI flags. Probe the installed version and check the official docs; record findings in `docs/provider-notes/`.
- A provider's final message is not proof of success. Task success needs verification evidence bound to an artifact fingerprint.
- Never log environment values, API keys, tokens or the contents of copied files such as `.env`.
- Any departure from an ADR gets a short ADR in `docs/adr/` and an update to the TDS.
- UI changes follow `docs/ui-checklist.md`: harsh data, screenshots at two widths in light and dark, each screenshot checked before calling it done.
- After each milestone, report: files changed, decisions, tests run and not run, limitations, next milestone.

## Diagrams

The TDS contains mermaid diagrams; PNGs live in `docs/diagrams/`. After editing a diagram, re-render it, for example:

```sh
npx -y @mermaid-js/mermaid-cli -i diagram.mmd -o docs/diagrams/<name>.png -s 2 -b white
```

## Git

Personal project: commits use the local identity configured in this repo. Do not push unless asked.
