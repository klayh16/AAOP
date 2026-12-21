# ADR-017: Tailwind CSS + shadcn/ui themed from the AAOP design system

- Status: accepted
- Date: 2026-12-21
- Related: TDS §3.1, §13.0

## Context

The UI design (TDS §13.0) is provisionally approved. It comes with a design system that defines tokens (colour, type, spacing, radius, elevation) for a dark and a light theme, a fixed meaning for each status colour, and the anatomy of the app's components. The TDS baseline allowed Tailwind with "a consistent accessible component library (shadcn/ui is acceptable)" without fixing one.

## Decision

- Use Tailwind CSS for styling and shadcn/ui (Radix primitives) for accessible behaviour: dialogs, menus, popovers, tooltips, tabs, the command palette.
- The design system's `tokens.json` is the only source of colour, type, spacing and radius. Map it to CSS variables per theme and reference the variables from the Tailwind config. Do not write raw hex values in components.
- Copy shadcn components into the repo and restyle them to match the design system. Never ship them with default styling.
- Build AAOP's own components (StatusBadge, TaskRow, SessionRow, TimelineItem, LogViewer, ApprovalCard, VerificationCard, ActionBar, EmptyState) on top of these primitives, following the design system's usage rules.
- Bundle the Geist and Geist Mono fonts with the app.

## Consequences

- Adds Tailwind, Radix packages and a small `cn` helper to the frontend. Each is pinned to an exact version.
- When the design changes, update the tokens first and the components second.
- This is introduced in Milestone 3, the first milestone with real screens. The Milestone 0 placeholder page stays until then.
