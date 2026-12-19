// Only fixed stage names are returned, including on fetch and SQLite failures.
const {DatabaseSync} = require('node:sqlite');
const {createHash} = require('node:crypto');

async function probe(route, db, request = fetch) {
  const get = name => JSON.parse(db.prepare('SELECT value FROM settings WHERE key=?')
    .get('pipeline.' + name).value);
  if (!['enabled', 'komga_enabled', 'komga_scan_enabled'].every(k => get(k) === true))
    return 'database settings';
  if (get('library_dir') !== route.destination || get('chinese_library_dir') !== route.chinese_destination)
    return 'publication destination';
  const id = get('komga_library_id');
  const chinese = get('komga_chinese_library_id');
  const url = new URL(get('komga_url'));
  if (url.href !== url.origin + '/' ||
      createHash('sha256').update(url.origin).digest('hex') !== route.komga_origin_sha256)
    return 'Komga endpoint';
  const key = db.prepare("SELECT value FROM state WHERE key='pipeline.komga_api_key'").get()?.value;
  if (!key) return 'Komga authentication';
  try {
    const response = await request(new URL('/api/v1/libraries', url), {
      headers: {'X-API-Key': key}, redirect: 'error', signal: AbortSignal.timeout(7000)
    });
    if ([401, 403].includes(response.status)) return 'Komga authentication';
    if (!response.ok) return 'Komga connectivity';
    const libraries = await response.json();
    const matches = libraries.filter(l => l.root === route.reader_root);
    if (!id || id === chinese || matches.length !== 1 ||
        matches[0].id !== id || matches[0].unavailable)
      return 'Komga library ID, root and availability';
    return 'ok';
  } catch {
    return 'Komga connectivity';
  }
}

module.exports = probe;
if (require.main === module || module.id === '[stdin]') {
  (async () => {
    const db = new DatabaseSync('/data/mango.db', {readOnly: true});
    console.log(await probe(JSON.parse(process.argv[2]), db));
  })().catch(() => console.log('database settings'));
}
