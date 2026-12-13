export type Setting = {
  key: string;
  label: string;
  group: string;
  about: string;
  admin?: boolean;
  section?: string;
};

const entries: Setting[] = [
  { group: 'Collection', key: 'komga', label: 'Komga', about: 'Connection, English and Chinese libraries, and scans.', admin: true, section: 'komga' },
  { group: 'Collection', key: 'mangabaka', label: 'Metadata', about: 'MangaBaka enrichment and KOMF.', admin: true, section: 'metadata' },
  { group: 'Collection', key: 'trackers', label: 'Trackers', about: 'Accounts, reading progress from Komga and sync history.' },
  { group: 'Collection', key: 'opentome', label: 'Release dates', about: 'OpenTome schedules and release coverage.', admin: true, section: 'opentome' },
  { group: 'Acquisition', key: 'providers', label: 'Providers', about: 'Nyaa, TorBox, Madokami and source health.', admin: true, section: 'providers' },
  { group: 'Acquisition', key: 'automation', label: 'Automation', about: 'Simulation, approvals, automatic acquisition and watchers.', admin: true, section: 'automation' },
  { group: 'Acquisition', key: 'profiles', label: 'Profiles', about: 'Selection rules for new downloads.', admin: true, section: 'profiles' },
  { group: 'Acquisition', key: 'publication', label: 'Publication', about: 'Destinations, image optimization and pipeline activity.', admin: true, section: 'publication' },
  { group: 'Acquisition', key: 'notifications', label: 'Notifications', about: 'Delivery preferences, ntfy and event history.', admin: true },
  { group: 'Maintenance', key: 'matches', label: 'Match review', about: 'Review metadata identities and conflicting editions.', admin: true, section: 'matches' },
  { group: 'Maintenance', key: 'maintenance', label: 'Book metadata', about: 'Compare ComicInfo, review changes and restore backups.', admin: true, section: 'maintenance' },
  { group: 'Maintenance', key: 'naming', label: 'Book names', about: 'Review Komga titles, numbering and corrections.', admin: true, section: 'naming' },
  { group: 'Maintenance', key: 'diagnostics', label: 'Library health', about: 'Integrity checks, duplicate files and overlaps.', admin: true, section: 'diagnostics' },
  { group: 'Maintenance', key: 'storage', label: 'Staging storage', about: 'Temporary files, cleanup previews and recovery.', admin: true, section: 'storage' },
  { group: 'Source reading', key: 'sources', label: 'Extensions & backup', about: 'Sources, imports, exports and the solver.' },
  { group: 'Source reading', key: 'library', label: 'Source shelf', about: 'Categories and chapter updates for saved sources.' },
  { group: 'Source reading', key: 'downloads', label: 'Offline chapters', about: 'Chapters stored by Mango.' },
  { group: 'Source reading', key: 'reader', label: 'Mango reader', about: 'Reading preferences for source chapters.' },
  { group: 'Personal', key: 'appearance', label: 'Appearance', about: 'Themes, colours and print effects.' },
  { group: 'Personal', key: 'account', label: 'Account', about: 'Password, sign out and users.' },
  { group: 'Personal', key: 'about', label: 'About', about: 'Tour, version and updates.' },
];

export function settingsGroups(admin: boolean, filter = '') {
  const query = filter.trim().toLowerCase();
  const groups = new Map<string, Setting[]>();
  for (const item of entries) {
    if (item.admin && !admin) continue;
    if (![item.key, item.label, item.about, item.group].join(' ').toLowerCase().includes(query)) continue;
    if (!groups.has(item.group)) groups.set(item.group, []);
    groups.get(item.group)!.push(item);
  }
  return Array.from(groups, ([group, items]) => ({ group, items }));
}

export function settingFor(key: string, admin: boolean) {
  const match = entries.find(item => item.key === (key === 'pipeline' ? 'publication' : key));
  if (match && (!match.admin || admin)) return match;
  return entries.find(item => item.key === (admin ? 'komga' : 'appearance'))!;
}

export function toolPath(path: string, query: URLSearchParams, tool?: string) {
  const q = new URLSearchParams(query);
  q.delete('tool');
  if (tool) q.set('tool', tool);
  return path + (q.size ? '?' + q.toString() : '');
}
