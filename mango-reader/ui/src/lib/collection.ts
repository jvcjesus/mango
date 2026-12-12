import type { ReconciliationSummary } from './api';

export type Inventory = {
  libraries: { language: string; series: { id: string; title: string; books: number }[] | null }[];
};

export function collectionRows(inventory: Inventory, checks: ReconciliationSummary[]) {
  const byId = new Map<string, ReconciliationSummary[]>();
  for (const row of checks) {
    if (!row.komgaSeriesId) continue;
    const group = byId.get(row.komgaSeriesId) ?? [];
    group.push(row);
    byId.set(row.komgaSeriesId, group);
  }
  const seen = new Set<string>();
  const rows = inventory.libraries.flatMap(({ language, series }) => (series ?? []).flatMap((book) => {
    if (!book.id || seen.has(book.id)) return [];
    seen.add(book.id);
    const matches = byId.get(book.id) ?? [];
    const check = matches.length === 1 ? matches[0] : null;
    return [{ ...book, language, check, conflict: matches.length > 1 }];
  }));
  const review = checks.filter((r) =>
    !r.komgaSeriesId || (byId.get(r.komgaSeriesId)?.length ?? 0) > 1 ||
    ['review_required', 'sync_error', 'collection_unavailable'].includes(r.status)
    || (inventory.libraries.length > 0 && inventory.libraries.every((lib) => lib.series !== null)
      && !seen.has(r.komgaSeriesId)));
  return { rows: rows.sort((a, b) => a.title.localeCompare(b.title, undefined, { numeric: true })), review };
}

// Komga's internal container hostname may be unreachable from a browser.
export function readerBase(value: string) {
  try {
    const url = new URL(value);
    if (!['https:', 'http:'].includes(url.protocol) || url.username || url.password || url.search || url.hash) return '';
    return url.href.replace(/\/+$/, '');
  } catch { return ''; }
}
