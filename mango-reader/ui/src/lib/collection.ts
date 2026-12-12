import type { ReconciliationSummary, TrackerMapping, SyncTarget } from './api';

export type SeriesMetadata = {
  summary: string | null;
  publisher: string | null;
  language: string | null;
  creators: string[];
  genres: string[];
  tags: string[];
  hasBookSummary: boolean;
};

export const fields = ['Series summary', 'Publisher', 'Language', 'Creators', 'Genres'] as const;
export function metadataGaps(meta: SeriesMetadata) {
  const present = [meta.summary?.trim(), meta.publisher?.trim(), meta.language?.trim(),
    meta.creators.length, meta.genres.length];
  return fields.filter((_, i) => !present[i]);
}

export function matchesText(title: string, meta: SeriesMetadata | undefined, query: string) {
  const text = [title, meta?.publisher, ...(meta?.creators ?? []), ...(meta?.genres ?? []),
    ...(meta?.tags ?? [])].join(' ').toLowerCase();
  return query.trim().toLowerCase().split(/\s+/).every(word => text.includes(word));
}

export type Inventory = {
  libraries: { language: string; libraryId?: string; series: { id: string; title: string; books: number; metadata?: SeriesMetadata }[] | null }[];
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
  const rows = inventory.libraries.flatMap(({ language, libraryId, series }) => (series ?? []).flatMap((book) => {
    if (!book.id || seen.has(book.id)) return [];
    seen.add(book.id);
    const matches = byId.get(book.id) ?? [];
    const check = matches.length === 1 ? matches[0] : null;
    const gaps = book.metadata ? metadataGaps(book.metadata) : [];
    return [{ ...book, language, libraryId, check, gaps, conflict: matches.length > 1 }];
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

export type LibraryRow = ReturnType<typeof collectionRows>['rows'][number];
export type IndexedBook = {
  id: string; title: string; kind: 'volume' | 'chapter' | 'unknown'; number: number | null;
  duplicate: boolean; naming: string; suggestion: string | null;
};

export function trackerIndex(rows: TrackerMapping[]) {
  const index = new Map<string, Partial<Record<SyncTarget, TrackerMapping>>>();
  for (const row of rows) {
    const group = index.get(row.komgaSeriesId) ?? {};
    group[row.tracker] = row;
    index.set(row.komgaSeriesId, group);
  }
  return index;
}

export function resolved(mapping?: TrackerMapping) {
  return mapping?.confidence === 'resolved' && !!mapping.trackerId?.trim();
}

export function canPlan(row: LibraryRow, books: IndexedBook[]) {
  if (!row.check || row.check.status !== 'missing_volume' || !row.check.missingVolumes.length ||
      row.conflict || row.language !== 'English' || !row.check.mangabakaId ||
      !row.check.edition || row.books !== books.length || !books.length) return false;
  const owned = new Set<number>();
  for (const book of books) {
    if (book.duplicate || book.kind !== 'volume' || !book.number || book.number <= 0) return false;
    owned.add(book.number);
  }
  return row.check.ownedVolumes.length === owned.size &&
    row.check.ownedVolumes.every(n => owned.has(n)) &&
    row.check.missingVolumes.every(n => n > 0 && !owned.has(n));
}
