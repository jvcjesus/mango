<script lang="ts">
  import { onMount } from 'svelte';
  import { get, getFollowedReconciliations, message, reconcileManga, type ReconciliationSummary } from '../lib/api';
  import { collectionRows, fields, matchesText, readerBase, type Inventory } from '../lib/collection';
  import { route } from '../lib/router.svelte';
  import { ago } from '../lib/util';
  import Icon from '../lib/Icon.svelte';
  import Cover from '../lib/Cover.svelte';
  import LibraryNav from '../lib/LibraryNav.svelte';

  let data = $state<Inventory>({ libraries: [] });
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
    missingOnly = false;
  }
  const reviewed = $derived(new Set(inventory.review.map(r => r.komgaSeriesId)));
  const empty = $derived(inventory.rows.filter(row => row.books === 0 && !reviewed.has(row.id)));
  const reviewCount = $derived(inventory.review.length + empty.length);

  async function load() {
    loading = true;
    error = '';
    const [live, saved] = await Promise.allSettled([get<Inventory>('/library/komga'), getFollowedReconciliations()]);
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
    try { reader = address = readerBase(localStorage.getItem('mango.readerBase') || ''); } catch { /* optional */ }
    void load();
  });
</script>

<div class="page collection">
  <header>
    <div>
      <h1 class="display">Library</h1>
      <p class="muted">Books indexed by Komga. Find tracked titles in <a href="#/lists">Lists</a>.</p>
    </div>
    <button class="btn" disabled={loading || !!checking} onclick={load}><Icon name="refresh" size={16} /> Refresh</button>
  </header>
  <LibraryNav />
  {#if error}<p role="alert">{error} <a href="#/settings/komga">Komga settings</a></p>{/if}
  {#each data.libraries as lib}
    {#if lib.series === null}<p role="alert">{lib.language} inventory unavailable. Totals exclude this library. <a href="#/settings/komga">Check connection</a></p>{/if}
  {/each}
  {#if loading}
    <p role="status">Checking Komga…</p>
  {:else if review}
    <h2 class="display">Check matches</h2>
    <p class="muted">Recheck a series to compare its books with MangaBaka. This does not download books or send reading progress.</p>
    {#if result}<p role="status">{result}</p>{/if}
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
          <a class="btn" href="#/settings/trackers">Tracker mappings</a>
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
    <div class="tools-row">
      <input type="search" aria-label="Search Komga titles" placeholder="Title, creator, publisher or tag" bind:value={search} />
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
      <button class="btn pill" aria-pressed={missingOnly} class:spot={missingOnly} onclick={() => missingOnly = !missingOnly}>Missing volumes</button>
      {#if search || genre || field || language !== 'All' || missingOnly}
        <button class="btn" onclick={clearFilters}>Clear filters</button>
      {/if}
    </div>
    <div class="summary">
      <strong>{matching.length} series · {matching.reduce((sum, row) => sum + row.books, 0)} books</strong>
      {#if reviewCount}<a href="#/library?view=review">{reviewCount} to check</a>{/if}
    </div>
    {#if field}
      <p class="muted">These fields are missing in the Komga index. Check the edition before changing metadata. <a href="#/settings/maintenance">Library maintenance</a></p>
    {/if}
    <details>
      <summary>{reader ? 'Change Komga reader address' : 'Set up reading in Komga'}</summary>
      <p>Enter the Komga home address you use in this browser. Leave it blank to remove the link.</p>
      <form onsubmit={(event) => { event.preventDefault(); saveReader(); }}>
        <input aria-label="Komga browser address" placeholder="https://komga.example.org" bind:value={address} />
        <button class="btn">Save</button>
      </form>
      {#if invalid}<p role="alert">Use an HTTP or HTTPS address without credentials, query or fragment.</p>{/if}
    </details>
    {#each matching.slice(0, visible) as row (row.id)}
      <article>
        <div class="identity">
          <div class="art"><Cover src={row.check?.mangaId ? 'api/manga/' + row.check.mangaId + '/cover' : null} title={row.title} /></div>
          <div>
            <strong>{row.title}</strong>
            <small>{row.language} · {row.books} {row.books === 1 ? 'book' : 'books'}</small>
            {#if row.metadata?.creators.length}<small>{row.metadata.creators.join(', ')}</small>{/if}
            {#if row.gaps.length}<p class="gap">Missing {row.gaps.join(' · ').toLowerCase()}</p>{/if}
            {#if row.check?.status === 'missing_volume'}
              <p>Missing volumes {row.check.missingVolumes.join(', ')}</p>
            {:else if row.conflict || (row.check && row.check.status !== 'up_to_date')}
              <a href="#/library?view=review">Check match</a>
            {/if}
          </div>
        </div>
        <div class="actions">
          {#if row.check?.mangaId}<a class="btn" href="#/title/{row.check.mangaId}">Manage series</a>{/if}
          {#if reader}<a class="btn spot" target="_blank" rel="noreferrer" href="{reader}/series/{encodeURIComponent(row.id)}">Open in Komga</a>{/if}
        </div>
        {#if row.metadata}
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
  .art { flex: 0 0 3rem; }
  small { display: block; color: var(--muted); margin-top: .3rem; }
  p { margin: .3rem 0; overflow-wrap: anywhere; }
  summary { cursor: pointer; color: var(--muted); }
  a:not(.btn) { text-decoration: underline; text-underline-offset: .18em; }
  input, select { background: var(--surface); color: var(--ink); border: 1px solid var(--line); border-radius: .8rem; padding: .75rem; }
  h1, h2 { margin: 0; }
</style>
