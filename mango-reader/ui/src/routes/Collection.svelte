<script lang="ts">
  import ToolLink from '../lib/ToolLink.svelte';
  import { onMount } from 'svelte';
  import { getSyncMappings, type TrackerMapping, get, getFollowedReconciliations, message, reconcileManga, type ReconciliationSummary } from '../lib/api';
  import SeriesTools from '../lib/SeriesTools.svelte';
  import { trackerIndex, resolved, collectionRows, fields, matchesText, readerBase, type Inventory } from '../lib/collection';
  import { route } from '../lib/router.svelte';
  import { ago } from '../lib/util';
  import Icon from '../lib/Icon.svelte';
  import Cover from '../lib/Cover.svelte';
  import LibraryNav from '../lib/LibraryNav.svelte';

  let data = $state<Inventory>({ libraries: [] });
  let mappings = $state<TrackerMapping[] | null>(null);
  let linksOnly = $state(false);
  let filtersOpen = $state(false);
  let covers = $state(true);
  function view(asCovers: boolean) {
    covers = asCovers;
    try { localStorage.setItem('mango.libraryLayout', covers ? 'covers' : 'list'); } catch { /* session only */ }
  }
  let expanded = $state('');
  const index = $derived(trackerIndex(mappings ?? []));
  function updateMatch(saved: TrackerMapping) {
    mappings = [...(mappings ?? []).filter(m => m.komgaSeriesId !== saved.komgaSeriesId || m.tracker !== saved.tracker), saved];
  }
  let checks = $state<ReconciliationSummary[]>([]);
  let loading = $state(true);
  let error = $state('');
  let checking = $state<number | null>(null);
  let result = $state('');
  let search = $state('');
  let language = $state('All');
  let address = $state('');
  let reader = $state('');
  let invalid = $state(false);
  let visible = $state(60);
  let field = $state<string>('');
  let genre = $state('');
  let sort = $state('title');
  let missingOnly = $state(false);
  const review = $derived(route.query.get('view') === 'review');
  const inventory = $derived(collectionRows(data, checks));
  const owned = $derived(inventory.rows.filter((row) => row.books > 0));
  const genres = $derived([...new Set(owned.flatMap(row => row.metadata?.genres ?? []))].sort());
  const scoped = $derived(owned.filter(row =>
    (language === 'All' || row.language === language) &&
    (!genre || row.metadata?.genres.includes(genre)) &&
    matchesText(row.title, row.metadata, search) &&
    (!linksOnly || !mappings || !resolved(index.get(row.id)?.anilist) || !resolved(index.get(row.id)?.mangabaka)) &&
    (!missingOnly || row.check?.status === 'missing_volume')));
  const matching = $derived.by(() => {
    const rows = scoped.filter(row => !field || (field === 'any'
      ? row.gaps.length > 0 : row.gaps.some(gap => gap === field)));
    if (sort === 'books') rows.sort((a, b) => b.books - a.books);
    if (sort === 'gaps') rows.sort((a, b) => b.gaps.length - a.gaps.length);
    return rows;
  });
  function clearFilters() {
    field = genre = search = '';
    language = 'All';
    linksOnly = missingOnly = false;
  }
  const reviewed = $derived(new Set(inventory.review.map(r => r.komgaSeriesId)));
  const empty = $derived(inventory.rows.filter(row => row.books === 0 && !reviewed.has(row.id)));
  const reviewCount = $derived(inventory.review.length + empty.length);

  async function load() {
    loading = true;
    error = '';
    const [live, saved, links] = await Promise.allSettled([get<Inventory>('/library/komga'), getFollowedReconciliations(), getSyncMappings()]);
    mappings = links.status === 'fulfilled' ? links.value : null;
    if (!mappings) linksOnly = false;
    if (live.status === 'fulfilled') data = live.value;
    else {
      data = { libraries: [] };
      error = message(live.reason);
    }
    if (saved.status === 'fulfilled') checks = saved.value;
    else { checks = []; error += ' Saved matches could not be loaded.'; }
    loading = false;
  }

  async function recheck(row: ReconciliationSummary) {
    if (checking || !row.mangaId) return;
    checking = row.mangaId;
    result = '';
    try {
      const next = await reconcileManga(row.mangaId);
      result = next.title + ' — ' + (next.lastError || next.reviewReason || next.displayStatus);
      await load();
    } catch (e) { result = message(e); }
    finally { checking = null; }
  }

  function saveReader() {
    const base = readerBase(address);
    invalid = Boolean(address.trim()) && !base;
    if (!invalid) {
      reader = base;
      try { localStorage.setItem('mango.readerBase', base); } catch { /* session only */ }
    }
  }

  onMount(() => {
    try { covers = localStorage.getItem('mango.libraryLayout') !== 'list'; } catch { /* optional */ }
    try { reader = address = readerBase(localStorage.getItem('mango.readerBase') || ''); } catch { /* optional */ }
    void load();
  });
</script>

<div class="page collection">
  <header>
    <div>
      <h1 class="display">Library</h1>
    </div>
    <button class="btn" disabled={loading || !!checking} onclick={load}><Icon name="refresh" size={16} /> Refresh</button>
  </header>
  <LibraryNav />
  {#if result}<p role="status">{result}</p>{/if}
  {#if error}<p role="alert">{error} <ToolLink tool="komga">Komga settings</ToolLink></p>{/if}
  {#each data.libraries as lib}
    {#if lib.series === null}<p role="alert">{lib.language} inventory unavailable. Totals exclude this library. <ToolLink tool="komga">Check connection</ToolLink></p>{/if}
  {/each}
  {#if loading}
    <p role="status">Checking Komga…</p>
  {:else if review}
    <h2 class="display">Check matches</h2>
    <p class="muted">Recheck a series to compare its books with MangaBaka. This does not download books or send reading progress.</p>

    {#each inventory.review as row (row.seriesId)}
      <article>
        <div>
          <strong>{row.title}</strong>
          <p>{row.lastError || row.reviewReason || (!row.komgaSeriesId ? 'No Komga series linked.' : 'Check the Komga ID and edition before acquiring more volumes.')}</p>
          <small>{row.edition} · Checked {ago(row.lastReconciledAt)}</small>
        </div>
        {#if row.mangaId}
          <div class="actions">
            <a href="#/title/{row.mangaId}" class="btn">Manage series</a>
            <button class="btn spot" disabled={!!checking} onclick={() => recheck(row)}>{checking === row.mangaId ? 'Checking…' : 'Recheck'}</button>
          </div>
        {:else}
          <ToolLink class="btn" tool="trackers">Tracker mappings</ToolLink>
        {/if}
      </article>
      {/each}
      {#each empty as row}
        <article><strong>{row.title}</strong><span>{row.language} · No books in Komga</span></article>
      {/each}
      {#if !reviewCount && !error && data.libraries.every(lib => lib.series !== null)}
        <p>No saved matches need review.</p>
      {/if}
  {:else}
    <div class="metrics">
      <button class:chosen={!field && !missingOnly && !linksOnly} onclick={clearFilters}>
        <strong>{owned.reduce((total, row) => total + row.books, 0)} books</strong>
        <span>{owned.length} series in Komga</span>
      </button>
      <button class:chosen={missingOnly} onclick={() => { clearFilters(); missingOnly = true; }}>
        <strong>{owned.filter(r => r.check?.status === 'missing_volume').length} series</strong>
        <span>Missing volumes</span>
      </button>
      <button class:chosen={!!field} onclick={() => { clearFilters(); field = 'any'; }}>
        <strong>{owned.filter(r => r.gaps.length).length} series</strong>
        <span>Metadata gaps</span>
      </button>
      <button disabled={!mappings} class:chosen={linksOnly} onclick={() => { clearFilters(); linksOnly = true; }}>
        <strong>{mappings ? owned.filter(r => !resolved(index.get(r.id)?.anilist) || !resolved(index.get(r.id)?.mangabaka)).length + ' series' : 'Unavailable'}</strong>
        <span>Tracker links to check</span>
      </button>
    </div>
    <div class="tools-row" class:filtersOpen>
      <input type="search" aria-label="Search Komga titles" placeholder="Title, creator, publisher or tag" bind:value={search} />
      <button class="btn filters" aria-expanded={filtersOpen} onclick={() => filtersOpen = !filtersOpen}>Filters</button>
      <select aria-label="Library language" bind:value={language}>
        <option value="All">All libraries</option>
        {#each data.libraries as lib}<option value={lib.language}>{lib.language}</option>{/each}
      </select>
      <select aria-label="Genre" bind:value={genre}>
        <option value="">All genres</option>
        {#each genres as label}<option value={label}>{label}</option>{/each}
      </select>
      <select aria-label="Missing metadata" bind:value={field}>
        <option value="">All metadata</option>
        <option value="any">Metadata gaps ({scoped.filter(row => row.gaps.length).length})</option>
        {#each fields as label}
          <option value={label}>Missing {label.toLowerCase()} ({scoped.filter(row => row.gaps.includes(label)).length})</option>
        {/each}
      </select>
      <select aria-label="Sort series" bind:value={sort}>
        <option value="title">Title A–Z</option>
        <option value="books">Most books</option>
        <option value="gaps">Most metadata gaps</option>
      </select>

      {#if search || genre || field || language !== 'All' || missingOnly || linksOnly}
        <button class="btn" onclick={clearFilters}>Clear filters</button>
      {/if}
    </div>
    <div class="summary">
      <strong>{matching.length} series · {matching.reduce((sum, row) => sum + row.books, 0)} books</strong>
      <div class="actions" role="group" aria-label="Library layout">
        <button class="btn pill" class:spot={covers} aria-pressed={covers} onclick={() => view(true)}>Covers</button>
        <button class="btn pill" class:spot={!covers} aria-pressed={!covers} onclick={() => view(false)}>Details</button>
      </div>
      {#if reviewCount}<a href="#/library?view=review">{reviewCount} to check</a>{/if}
    </div>
    {#if field}
      <p class="muted">These fields are missing in the Komga index. Check the edition before changing metadata. <ToolLink tool="maintenance">Library maintenance</ToolLink></p>
    {/if}
    <details class="reader-setup">
      <summary>{reader ? 'Change Komga reader address' : 'Set up reading in Komga'}</summary>
      <p>Enter the Komga home address you use in this browser. Leave it blank to remove the link.</p>
      <form onsubmit={(event) => { event.preventDefault(); saveReader(); }}>
        <input aria-label="Komga browser address" placeholder="https://komga.example.org" bind:value={address} />
        <button class="btn">Save</button>
      </form>
      {#if invalid}<p role="alert">Use an HTTP or HTTPS address without credentials, query or fragment.</p>{/if}
    </details>
    <div class="shelf" class:covers>
    {#each matching.slice(0, visible) as row (row.id)}
      {@const links = index.get(row.id)}
      {@const compact = covers && expanded !== row.id}
      <article class:compact>
        <div class="identity">
          <div class="art"><Cover src={'api/library/komga/' + encodeURIComponent(row.id) + '/cover'} title={row.title} /></div>
          <div>
            <strong>{row.title}</strong>
            <small>{row.language} · {row.books} {row.books === 1 ? 'book' : 'books'}</small>
            {#if compact}
              {#if row.check}<small>{row.check.edition}</small>{/if}
              {#if field && row.gaps.length}<small>Missing {row.gaps.join(', ').toLowerCase()}</small>{/if}
              {#if linksOnly}<small>{[!resolved(links?.anilist) && 'AniList', !resolved(links?.mangabaka) && 'MangaBaka'].filter(Boolean).join(' · ')} unconfirmed</small>{/if}
            {:else}
            {#if mappings}
              <small>{resolved(links?.anilist) ? 'AniList linked' : 'AniList unconfirmed'} · {resolved(links?.mangabaka) ? 'MangaBaka linked' : 'MangaBaka unconfirmed'}</small>
            {/if}
            {#if row.check}<small>{row.check.edition} · Checked {ago(row.check.lastReconciledAt)}</small>
            {:else if !row.conflict}<small>Volume coverage unchecked</small>{/if}
            {#if row.metadata?.creators.length}<small>{row.metadata.creators.join(', ')}</small>{/if}
            {#if row.gaps.length}<p class="gap">Missing {row.gaps.join(' · ').toLowerCase()}</p>{/if}
            {/if}
            {#if row.check?.status === 'missing_volume'}
              <p>Missing volumes {row.check.missingVolumes.join(', ')}</p>
            {:else if row.conflict || (row.check && row.check.status !== 'up_to_date')}
              <a href="#/library?view=review">Check match</a>
            {/if}
          </div>
        </div>
        <div class="actions">
          <button class="btn spot" aria-expanded={expanded === row.id}
            onclick={() => expanded = expanded === row.id ? '' : row.id}>{expanded === row.id ? 'Close' : 'Manage'}</button>
          {#if reader && !compact}<a class="btn spot" target="_blank" rel="noreferrer" href="{reader}/series/{encodeURIComponent(row.id)}">Open in Komga</a>{/if}
        </div>
        {#if expanded === row.id}
          <SeriesTools {row} mappings={mappings ? links ?? {} : null} updated={updateMatch}
            checking={!!checking} recheck={() => row.check && recheck(row.check)} />
          {#if row.check?.mangaId}<a href="#/title/{row.check.mangaId}">Series and sources</a>{/if}
        {/if}
        {#if row.metadata && !compact}
          {@const meta = row.metadata}
          <details class="metadata">
            <summary>Metadata{meta.publisher ? ' · ' + meta.publisher : ''}{meta.genres.length ? ' · ' + meta.genres.slice(0, 3).join(', ') : ''}</summary>
            <p>{meta.summary?.trim() || (meta.hasBookSummary ? 'Only a book synopsis is available.' : 'No series summary in Komga.')}</p>
            <dl>
              <dt>Publisher</dt><dd>{meta.publisher?.trim() || 'Unknown'}</dd>
              <dt>Language</dt><dd>{meta.language?.trim() || 'Unknown'}</dd>
              <dt>Genres</dt><dd>{meta.genres.join(', ') || 'None listed'}</dd>
              {#if meta.tags.length}<dt>Tags</dt><dd>{meta.tags.join(', ')}</dd>{/if}
              {#if row.check?.mangabakaId}
                <dt>Saved match</dt><dd>MangaBaka #{row.check.mangabakaId} · {row.check.edition}</dd>
              {/if}
            </dl>
          </details>
        {/if}
      </article>
    {:else}
      {#if !error}<p>{owned.length ? 'No titles match these filters.' : 'No books returned by the available libraries.'}</p>{/if}
    {/each}
    </div>
    {#if matching.length > visible}
      <button class="btn" onclick={() => visible += 60}>Show more ({matching.length - visible} remaining)</button>
    {/if}
  {/if}
</div>

<style>
  .collection { max-width: 1100px; display: grid; grid-template-columns: minmax(0, 1fr); gap: 1rem; }
  header, article, .tools-row, .summary, .actions, .identity, form { display: flex; align-items: center; flex-wrap: wrap; gap: .65rem; }
  header, article, .summary { justify-content: space-between; }
  header > div, article > div:first-child, input { flex: 1 1 16rem; min-width: 0; }
  article { background: var(--surface); border: 1px solid var(--line); padding: .85rem 1rem; border-radius: 1rem; overflow-wrap: anywhere; }
  .metadata { flex-basis: 100%; border-top: 1px solid var(--line); padding-top: .65rem; min-width: 0; }
  .metadata p { line-height: 1.55; margin-block: .8rem; white-space: pre-line; }
  .metadata dl { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: .4rem 1rem; font-size: .9rem; }
  dt { color: var(--muted); }
  dd { margin: 0; }
  .gap { font-size: .86rem; font-weight: 600; }
  .tools-row select { max-width: 100%; }
  .identity { flex-wrap: nowrap; gap: 1rem; }
  .shelf { display: grid; gap: .9rem; grid-template-columns: minmax(0, 1fr); }
  .covers { grid-template-columns: repeat(auto-fill, minmax(min(100%, 11rem), 1fr)); }
  .covers article:not(.compact) { grid-column: 1 / -1; }
  .compact { display: grid; grid-template-columns: minmax(0, 1fr); grid-template-rows: 1fr auto; align-items: start; padding: .7rem; }
  .compact .identity { display: block; }
  .compact .art { margin-bottom: .75rem; }
  .compact .actions button { width: 100%; }
  .compact .identity strong { line-height: 1.3; }
  @media (max-width: 480px) {
    .covers { grid-template-columns: repeat(2, minmax(0, 1fr)); gap: .55rem; }
    .compact { padding: .5rem; }
  }
  .art { flex: 0 0 5rem; }
  .metrics { display: grid; grid-template-columns: repeat(4, minmax(0, 1fr)); gap: .6rem; }
  .metrics button { border-radius: 1rem; padding: 1rem; text-align: left; border: 1px solid var(--line); color: inherit; background: var(--surface); cursor: pointer; }
  .metrics strong, .metrics span { display: block; }
  .metrics strong { font-size: 1.3rem; }
  .metrics span { font-size: .87rem; color: var(--muted); margin-top: .25rem; }
  .metrics .chosen { box-shadow: inset 0 0 0 2px currentColor; }
  @media (max-width: 720px) { .metrics { grid-template-columns: repeat(2, minmax(0, 1fr)); } }

  small { display: block; color: var(--muted); margin-top: .3rem; }
  p { margin: .3rem 0; overflow-wrap: anywhere; }
  summary { cursor: pointer; color: var(--muted); }
  a:not(.btn) { text-decoration: underline; text-underline-offset: .18em; }
  input, select { background: var(--surface); color: var(--ink); border: 1px solid var(--line); border-radius: .8rem; padding: .75rem; }
  .filters { display: none; }
  .reader-setup { grid-row: auto; order: 1; }
  @media (max-width: 720px) {
    .collection { gap: .7rem; }
    header > div { flex: 1 1 auto; }
    .tools-row input { flex: 1 1 9rem; }
    .filters { display: block; }
    .tools-row:not(.filtersOpen) select { display: none; }
    .metrics button { padding: .65rem; }
    .metrics strong { font-size: 1.05rem; }
    .metrics span { font-size: .78rem; }
    .summary { font-size: .8rem; }
    .summary .actions { gap: .2rem; }
    .summary button { font-size: .78rem; padding: .4rem .6rem; }
  }
  h1, h2 { margin: 0; }
</style>
