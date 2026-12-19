// Run after npm run build with playwright-core and Chromium available.
// No requests leave this fixture. All download calls are intercepted.
const { chromium } = require('playwright-core');
const assert = require('node:assert/strict');
const path = require('node:path');

async function exercise(browser, width) {
  const page = await browser.newPage({viewport: {width, height: 850}});
  page.setDefaultTimeout(6000);
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  const title = 'Example';
  const series = {
    title, seriesId: 'manga:3', mangaId: 3, komgaSeriesId: 'a', mangabakaId: 8,
    edition: 'standard', status: 'missing_volume', lastReconciledAt: 1720000000,
    ownedVolumes: [1, 2], missingVolumes: [3, 4], futureVolumes: [5],
  };
  const releases = ['First', 'Alternate'].map(name => ({
    candidateId: 'madokami:/' + name + '%21', title: name + ' v03', provider: 'madokami',
    score: 91, totalScore: 91, transport: 'http', isDigital: true, matchType: 'exact_volume',
    sizeBytes: 123456, autoAcquireEligible: true, warnings: [], reasons: [],
  }));
  const volumes = ['owned', 'owned', 'candidate_available', 'staged', 'unreleased'].map((status, i) => ({
    volumeNumber: i + 1, label: 'Vol. ' + (i + 1), isOwned: i < 2, inProgress: i === 3,
    activeStage: i === 3 ? 'staged' : null, displayStatus: status, edition: 'standard',
    isAuthoritative: true, candidateCount: i === 2 ? 2 : 0,
    topCandidateTitle: i === 2 ? releases[0].title : null,
    opentomeStatus: i === 4 ? 'upcoming' : 'released',
  }));
  const data = {
    auth: {login: false, signedIn: true, admin: true}, settings: {'tour.done': true},
    'library/komga': {libraries: [{language: 'English', libraryId: 'en', series: [{id:'a',title,books:2}]}]},
    'library/komga/a/books': [1,2].map(number => ({
      id: String(number), kind: 'volume', number, title: 'Book '+number, naming: 'CANONICAL',
    })),
    'reconciliation/followed': [series],
    'settings/acquisition': {operatingMode: 'normal', autoAcquireDryRun: false},
    'manga/3/discover-missing': {seriesId:series.seriesId,results:[
      {candidateCount:1,providerErrors:{}},{candidateCount:0,providerErrors:{nyaa:'offline'}}]},
    'pipeline/config': {enabled: false, komga_library_id: 'en'},
    'manga/3/volumes-manager': {...series, isAuthoritative:true, totalOfficialVolumes:5, ownedCount:2,
      inProgressCount:1, unreleasedCount:1, volumes},
    'manga/3/volumes/3/candidates/inspect': {
      seriesId:series.seriesId, volumeNumber:3, candidatesCount:2, candidates:releases, topCandidate:releases[0],
    },
    'manga/3/volumes-manager/plan': {
      canExecute:true, estimatedTotalBytes:123456, totalSelected:1, eligibleCount:1, blockedCount:0,
      items:[{isEligible:true, volumeNumber:3, status:'ELIGIBLE', candidateId:releases[0].candidateId,
        candidateTitle:releases[0].title, provider:'madokami', sizeBytes:123456, reason:'Ready'}],
    },
    'manga/3/volumes-manager/acquire': {message:'Batch queued',queuedCount:1,results:[{volumeNumber:3,message:'Queued'}]},
    downloads: {paused:false, simulation:false, stoppedPlans:[], queue:[{
      state:'staged',stage:'staged',volume:4,title,chapterId:7,chapterName:'Volume 4',
      backendType:'madokami',bytesDownloaded:1280000,
    }]},
    'monitoring/overview': {operatingMode:'simulation', automationMode:'off', providerHealth:[]},
    'availability/watchers/dashboard': {watchers:[],summary:{}},
    updates:{items:[],errors:[],status:{running:false}},
  };
  const single = 'manga/3/volumes/3/candidates/'+encodeURIComponent(releases[1].candidateId)+'/acquire';
  data[single] = {status:'queued',message:'Selected release queued'};
  const writes = [];
  await page.route('**/*', async route => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.origin !== 'http://localhost') return route.abort();
    if (!url.pathname.startsWith('/api/')) {
      return route.fulfill({path:path.join(__dirname,'../dist',url.pathname === '/' ? 'index.html' : url.pathname)});
    }
    const key = url.pathname.slice(5);
    if (request.method() !== 'GET') writes.push([key,request.postDataJSON()]);
    return route.fulfill({json:data[key] ?? []});
  });
  const button = name => page.getByRole('button',{name,exact:true}).click();
  async function check(label) {
    await page.getByText(label).first().waitFor();
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width, label);
  }
  await page.goto('http://localhost/');
  await button('Manage');
  await button('Volumes');
  await check('In progress (1)');
  await check('Missing (1)');
  await check('Awaiting processing');
  await button('Search all volumes');
  await check('Releases found for 1 of 2 volumes checked. Incomplete results.');
  assert.deepEqual(writes.pop(),['manga/3/discover-missing',{}]);
  await button('Select available');
  await button('Review downloads (1)');
  await button('Download 1 Volume');
  await check('Batch queued');
  assert.deepEqual(writes.pop(), ['manga/3/volumes-manager/acquire',{
    selectedVolumes:[3],selections:[{volume:3,candidateId:releases[0].candidateId}],dryRun:false,
  }]);
  await button('Find Volume 3');
  await button('All Releases');
  await page.getByText('Review Acquisition',{exact:true}).last().click();
  await check('Alternate v03');
  await button('Download Volume 3');
  await check('Download queued');
  assert.deepEqual(writes.pop(), [single,{dryRun:false}]);
  assert.deepEqual(writes, [['manga/3/volumes-manager/plan',{selectedVolumes:[3],isDryRun:true}]]);
  await page.goto('http://localhost/#/downloads');
  await check('Awaiting processing');
  await page.getByText('Publication settings',{exact:true}).first().click();
  await check('Permanent Library Paths');
  await page.keyboard.press('Escape');
  await check('Resume processing');
  assert.deepEqual(errors, []);
  await page.close();
  console.log('Acquisition workflow passed at '+width+'px');
}

(async () => {
  const browser = await chromium.launch({executablePath:process.env.CHROMIUM_PATH});
  try {
    for (const width of [390,1280]) await exercise(browser,width);
  } finally {
    await browser.close();
  }
})();
