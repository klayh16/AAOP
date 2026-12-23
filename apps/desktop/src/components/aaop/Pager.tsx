import { Button } from "./Controls";

/** "1–50 of 340 · ‹ Newer · Older ›" (or Prev/Next). Hidden when everything fits on one page. */
export function Pager({
  page,
  pageSize,
  total,
  onPage,
  newer = "Prev",
  older = "Next",
}: {
  page: number;
  pageSize: number;
  total: number;
  onPage: (page: number) => void;
  newer?: string;
  older?: string;
}) {
  if (total <= pageSize) return null;
  const first = page * pageSize + 1;
  const last = Math.min(total, (page + 1) * pageSize);
  const lastPage = Math.max(0, Math.ceil(total / pageSize) - 1);
  return (
    <nav className="flex items-center gap-2" aria-label="Pages">
      <span className="small text-ink-faint">
        {first}–{last} of {total}
      </span>
      <div className="flex-1" />
      <Button size="sm" variant="ghost" disabled={page <= 0} onClick={() => onPage(page - 1)}>
        ‹ {newer}
      </Button>
      <Button
        size="sm"
        variant="ghost"
        disabled={page >= lastPage}
        onClick={() => onPage(page + 1)}
      >
        {older} ›
      </Button>
    </nav>
  );
}
