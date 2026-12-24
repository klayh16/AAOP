# UI checklist

Every UI change follows this list before it is called done. Unit tests run in jsdom and cannot see layout, so this list is how layout gets checked.

## Before writing code

- Read the components and CSS of the closest existing screen (`components/aaop/*`, `styles/app.css`). Reuse its controls (`Button`, `Segmented`, `.ao-field`, `.ao-card`, `.ao-table`) before adding new ones.
- In the plan, write down:
  - the layout: columns and their widths, what grows and what is fixed;
  - the states: empty, one item, many items (15+), very long text, loading, error, disabled.

## Test data

- Use harsh data: Lorem Ipsum notes, long patterns, paths and commands, 0 / 1 / 15+ items.
- Run the real app with a temporary harness and its own `AAOP_DATA_DIR`. Never use the real data.

## Screenshots

- Take window screenshots at about **1100 px** and at the **widest size the screen allows**, in **light** and **dark**.
- Include at least one screenshot **after the window has been resized**. WebKit has kept stale heights after a resize (grid rows, wrapped `<button>` text).
- Window-only capture works by window id even when the window is on another Space: `screencapture -x -o -l<id>`.

## Check each screenshot

- [ ] Columns line up from row to row.
- [ ] Text never breaks one character per line; long text ends in "…" or folds, and can be opened.
- [ ] Controls on one row have the same height and sit on the same baseline. Labels line up.
- [ ] Prose lines stay under about 75 characters (`.ao-prose`).
- [ ] Button states are clear: primary for the main action, and disabled only when it truly cannot be used.
- [ ] Spacing uses the tokens (`--space-*`); there are no odd gaps or empty bands.
- [ ] Danger is red (`.ao-chip-danger`) and readable in both themes.
- [ ] The new block does not push the page's main content (such as task lists) far down.

## Report

- List the screenshot paths and the items checked.
- A screenshot with a defect means the work is not done: fix it and take the screenshot again.
