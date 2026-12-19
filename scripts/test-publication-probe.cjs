const assert = require('node:assert/strict');
const {createHash} = require('node:crypto');
const {DatabaseSync} = require('node:sqlite');
const test = require('node:test');
const probe = require('./publication-probe.cjs');
const route = {...require('./publication-route.json'),
  komga_origin_sha256: createHash('sha256').update('http://reader').digest('hex')};

async function run(overrides = {}, libraries = [{root:'/manga', id:'en'}], status = 200) {
  const db = new DatabaseSync(':memory:');
  db.exec("CREATE TABLE settings(key,value); CREATE TABLE state(key,value); INSERT INTO state VALUES ('pipeline.komga_api_key','fixture')");
  const settings = {enabled:true, komga_enabled:true, komga_scan_enabled:true,
    library_dir:route.destination, chinese_library_dir:route.chinese_destination,
    komga_url:'http://reader', komga_library_id:'en', komga_chinese_library_id:'zh', ...overrides};
  for (const [key,value] of Object.entries(settings))
    db.prepare('INSERT INTO settings VALUES (?,?)').run('pipeline.' + key, JSON.stringify(value));
  db.exec('PRAGMA query_only=ON');
  return probe(route, db, async (url, options) => {
    assert.equal(url.href, 'http://reader/api/v1/libraries');
    assert.equal(options.redirect, 'error');
    return {ok:status === 200, status, json: async () => libraries};
  });
}

test('matching permanent library', async () => assert.equal(await run(), 'ok'));
test('isolated destination and disabled scanning', async () => {
  assert.equal(await run({library_dir:'/pipeline-library/English'}), 'publication destination');
  assert.equal(await run({komga_scan_enabled:false}), 'database settings');
});
test('reject unexpected endpoints before sending the key', async () => {
  assert.equal(await run({komga_url:'http://other'}), 'Komga endpoint');
});
test('reject invalid authentication, identities and unavailable roots', async () => {
  assert.equal(await run({}, [], 401), 'Komga authentication');
  for (const library of [{root:'/other',id:'en'}, {root:'/manga',id:'zh'},
    {root:'/manga',id:'en',unavailable:true}])
    assert.equal(await run({}, [library]), 'Komga library ID, root and availability');
  assert.notEqual(await run({komga_chinese_library_id:'en'}), 'ok');
});
