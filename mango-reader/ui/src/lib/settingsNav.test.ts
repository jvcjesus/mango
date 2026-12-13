import { it, expect } from 'vitest';
import { settingsGroups, settingFor, toolPath } from './settingsNav';

it('has one address for each section and preserves the legacy pipeline link', () => {
  const entries = settingsGroups(true).flatMap(group => group.items);
  expect(new Set(entries.map(entry => entry.key)).size).toBe(entries.length);
  for (const entry of entries) expect(settingFor(entry.key, true)).toEqual(entry);
  expect(settingFor('pipeline', true).key).toBe('publication');
  expect(settingFor('opentome', true).section).toBe('opentome');
});

it('finds providers and hides administration for ordinary readers', () => {
  expect(settingsGroups(true, 'torbox')[0].items[0].key).toBe('providers');
  expect(settingsGroups(false, 'torbox')).toEqual([]);
  expect(settingFor('maintenance', false).key).toBe('appearance');
});

it('keeps the current view when opening and closing tracker settings', () => {
  const q = new URLSearchParams('view=review&lang=en');
  const path = toolPath('/library', q, 'trackers');
  const open = new URLSearchParams(path.split('?')[1]);
  expect(open.get('tool')).toBe('trackers');
  expect(toolPath('/library', open)).toBe('/library?view=review&lang=en');
  expect(q.has('tool')).toBe(false);
});
