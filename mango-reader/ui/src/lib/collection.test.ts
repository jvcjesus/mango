import { expect, it } from 'vitest';
import { collectionRows, readerBase, metadataGaps, matchesText } from './collection';
import type { ReconciliationSummary } from './api';

const check = (id: string) => ({ komgaSeriesId: id, title: 'Title', status: 'up_to_date' } as ReconciliationSummary);
const series = [{ id: 'a', title: 'Title', books: 3 }, { id: 'b', title: 'Title', books: 2 }];
const libraries = [{ language: 'English', series }];

it('joins by Komga identity only and never assigns an ambiguous match', () => {
  const { rows, review } = collectionRows({ libraries }, [check('a'), check('a'), check('gone')]);
  expect(rows[0].conflict).toBe(true);
  expect(rows.every((r) => r.check === null)).toBe(true);
  expect(review).toHaveLength(3);
});
it('does not infer missing books from an unavailable library', () => {
  const result = collectionRows({ libraries: [...libraries, { language: 'Chinese', series: null }] }, [check('gone')]);
  expect(result.review).toHaveLength(0);
});
it('keeps browser reader addresses free of credentials, tokens and script URLs', () => {
  expect(readerBase('https://reader.invalid/komga/')).toBe('https://reader.invalid/komga');
  for (const url of ['javascript:alert(1)', 'https://a:b@example.org', 'https://reader.invalid/?key=x']) {
    expect(readerBase(url)).toBe('');
  }
});

const meta = {
  summary: ' ', hasBookSummary: true, publisher: 'Publisher', language: null,
  creators: ['Example Author'], genres: ['Drama'], tags: ['Period piece'],
};

it('distinguishes series metadata gaps from book summaries and library language', () => {
  expect(metadataGaps(meta)).toEqual(['Series summary', 'Language']);
  expect(metadataGaps({ ...meta, summary: 'Description', language: 'zh', tags: [] })).toEqual([]);
});

it('combines search terms across the title, creators, genres and tags', () => {
  expect(matchesText('Title', meta, 'AUTHOR title Drama period')).toBe(true);
  expect(matchesText('Title', meta, 'author horror')).toBe(false);
});
