<script lang="ts">
  import { onMount } from 'svelte';
  import { get, message, runLibraryDryRun, setManualSyncMapping, type SeriesNormalizationItem, type SyncTarget, type TrackerMapping } from './api';
  import { canPlan, resolved, type IndexedBook, type LibraryRow } from './collection';
  import { confirm } from './confirm.svelte';
  import { planTitleMissingContent, type AcquisitionPlan } from './api';

  let { row, mappings, updated, recheck, checking }: {
    row: LibraryRow;
    mappings: Partial<Record<SyncTarget, TrackerMapping>> | null;
    updated: (mapping: TrackerMapping) => void;
    recheck: () => void; checking: boolean;
  } = $props();

  const providers = ['anilist', 'mangabaka'] as const;
  const label = (p: SyncTarget) => p === 'anilist' ? 'AniList' : 'MangaBaka';
  let tab = $state('Books');
  onMount(() => { void loadBooks(); });
  let books = $state<IndexedBook[]>([]);
  let loading = $state(false);
  let problem = $state('');
  let issuesOnly = $state(false);
  let preview = $state<SeriesNormalizationItem>();
  let previewBusy = $state(false);
  let previewError = $state('');
  let plan = $state<AcquisitionPlan>();
  let planProblem = $state('');
  async function planGaps() {
    if (!ready || !row.check?.mangaId || planning) return;
    const { mangaId, missingVolumes } = row.check;
    planning = true;
    planProblem = '';
    plan = undefined;
    try {
      const draft = await planTitleMissingContent(mangaId, true);
      if (draft.mangaId !== mangaId || !draft.isDryRun || draft.staleReason ||
          draft.missingUnits.some(n => !missingVolumes.includes(n)) ||
          draft.selectedItems.some(item => item.unitsCovered.some(n => !missingVolumes.includes(n)))) {
        planProblem = 'The plan differs from the saved gaps. Recheck volumes before proceeding.';
      } else plan = draft;
    } catch { planProblem = 'Plan unavailable. Check acquisition sources and try again.'; }
    finally { planning = false; }
  }
  let planning = $state(false);
  let editing = $state<SyncTarget>();
  let trackerId = $state('');
  let edition = $state('');
  let saving = $state(false);
  let mappingError = $state('');
  const issues = $derived(books.filter(b => b.duplicate || b.naming !== 'CANONICAL' || b.kind === 'unknown'));
  const ready = $derived(canPlan(row, books) && row.check?.mangaId && mappings && !row.conflict && !problem && !loading &&
    (!mappings.mangabaka || (resolved(mappings.mangabaka) && mappings.mangabaka.trackerId === String(row.check?.mangabakaId))));

  async function loadBooks() {
    if (loading) return;
    loading = true;
    problem = '';
    try { books = await get<IndexedBook[]>('/library/komga/' + encodeURIComponent(row.id) + '/books'); }
    catch (e) { problem = message(e); }
    finally { loading = false; }
  }

  async function compare() {
    if (!row.libraryId || row.language !== 'English' || previewBusy) return;
    previewBusy = true;
    previewError = '';
    try {
      const result = await runLibraryDryRun(row.libraryId, row.id);
      preview = result.series.find(s => s.komgaSeriesId === row.id && s.libraryId === row.libraryId);
      if (!preview) previewError = 'No matching preview returned. Check the library paths in Maintenance.';
    } catch { previewError = 'Preview unavailable. Check the Komga, staging and MangaBaka settings.'; }
    finally { previewBusy = false; }
  }

  async function saveMapping(event: SubmitEvent) {
    event.preventDefault();
    const target = editing;
    const id = trackerId.trim();
    if (!target || saving || !/^[1-9]\d*$/.test(id)) return;
    saving = true;
    mappingError = '';
    try {
      if (!await confirm({title: 'Save tracker match?', message: 'Link ' + row.title + ' to ' + label(target) + ' #' + id + '? Future syncs will use this ID. This does not update reading progress.', confirmText: 'Save match'})) return;
      const saved = await setManualSyncMapping({komgaSeriesId: row.id, tracker: target,
        trackerId: id, editionId: target === 'mangabaka' ? edition.trim() || null : null});
      preview = undefined;
      plan = undefined;
      updated(saved);
      editing = undefined;
    } catch { mappingError = 'Match could not be saved. Refresh and try again.'; }
    finally { saving = false; }
  }
</script>

<div class="series-tools">
  <div class="switches">
    {#each ['Books', 'Trackers', ...(row.language === 'English' && row.libraryId ? ['Compare metadata'] : [])] as name}
      <button class="btn pill" class:spot={tab === name} aria-expanded={tab === name}
        onclick={() => { tab = tab === name ? '' : name; if (tab === 'Books' && !books.length) void loadBooks(); }}>{name}</button>
    {/each}
  </div>
  {#if tab === 'Books'}
    {#if loading}<p role="status">Checking books in Komga…</p>
    {:else if problem}<p role="alert">{problem}</p><button class="btn" onclick={loadBooks}>Retry</button>
    {:else}
      <div class="switches">
        <strong>{books.length} indexed · {books.filter(b => b.duplicate).length} with repeated numbers</strong>
        <label><input type="checkbox" bind:checked={issuesOnly} /> Only naming issues ({issues.length})</label>
      </div>
      <ol>
        {#each issuesOnly ? issues : books as book (book.id)}
          <li>
            <strong>{book.title}</strong>
            <span>{book.kind === 'unknown' ? 'Unclassified' : book.kind + ' ' + (book.number ?? '')}</span>
            {#if book.duplicate}<b>Repeated number · check edition</b>
            {:else if book.suggestion && book.suggestion !== book.title}<span>Suggested name · {book.suggestion}</span>
            {:else if book.naming !== 'CANONICAL'}<span>{book.naming.replaceAll('_', ' ').toLowerCase()}</span>{/if}
          </li>
        {:else}<li>No books match this filter.</li>{/each}
      </ol>
      <div class="switches">
        {#if row.check?.mangaId}<button class="btn" disabled={checking} onclick={recheck}>Recheck volumes</button>{/if}
        {#if ready}<button class="btn spot" disabled={planning} onclick={planGaps}>{planning ? 'Checking sources…' : 'Preview missing volumes'}</button>
        {:else if row.check?.missingVolumes?.length}<p>Verify the edition, tracker match and volume numbers before planning.</p>{/if}
        {#if row.language === 'English'}
          <a href="#/settings/maintenance?series={encodeURIComponent(row.id)}">Review naming in Maintenance</a>
        {/if}
      </div>
      {#if planProblem}<p role="alert">{planProblem}</p>{/if}
      {#if plan && ready}
        <p role="status">Preview only · {plan.selectedItems.length} proposed downloads. Nothing queued.</p>
        {#each plan.selectedItems as item}
          <p><strong>{item.candidate.title}</strong> · {item.candidate.provider} · Volumes {item.unitsCovered.join(', ')}</p>
        {/each}
        <a href="#/title/{row.check?.mangaId}">Review sources and acquisition options</a>
      {/if}
    {/if}
  {:else if tab === 'Trackers'}
    {#if mappings}
      {#each providers as provider}
        {@const mapping = mappings[provider]}
        <div class="switches">
          <strong>{label(provider)}</strong>
          {#if mapping}
            <span>{resolved(mapping) ? '#' + mapping.trackerId : 'Needs review'} {mapping.trackerTitle || ''} {mapping.manualOverride ? '· manual' : ''}</span>
            {#if mapping.editionId}<span>Edition {mapping.editionId}</span>{/if}
          {:else}<span>No saved match</span>{/if}
          <button class="btn" disabled={saving} onclick={() => {
            editing = provider; trackerId = mapping?.trackerId || ''; edition = mapping?.editionId || ''; mappingError = '';
          }}>{mapping ? 'Edit match' : 'Link ' + label(provider)}</button>
        </div>
      {/each}
      {#if editing}
        <form onsubmit={saveMapping}>
          <label>{label(editing)} manga ID <input required pattern="[1-9][0-9]*" inputmode="numeric" bind:value={trackerId} /></label>
          {#if editing === 'mangabaka'}<label>Edition ID (optional) <input bind:value={edition} /></label>{/if}
          <button class="btn spot" disabled={saving}>Review match</button>
          <button class="btn" type="button" disabled={saving} onclick={() => editing = undefined}>Cancel</button>
        </form>
      {/if}
      {#if mappingError}<p role="alert">{mappingError}</p>{/if}
    {:else}<p>Tracker matches unavailable.</p>{/if}
    <a href="#/settings/trackers">Progress sync and history</a>
  {:else if tab === 'Compare metadata'}
    <p>Compare existing ComicInfo with MangaBaka. This saves a local preview and leaves the books unchanged.</p>
    <div class="switches">
      <button class="btn" disabled={previewBusy} onclick={compare}>{previewBusy ? 'Comparing…' : 'Preview changes'}</button>
      <a href="#/settings/maintenance?series={encodeURIComponent(row.id)}">Review corrections for this series</a>
    </div>
    {#if previewError}<p role="alert">{previewError}</p>{/if}
    {#if preview}
      {#if preview.mangabakaId}<p>Matched MangaBaka #{preview.mangabakaId}</p>{/if}
      <p role="status">{preview.needsUpdateCount} of {preview.totalBooks} books need changes · {preview.reason}</p>
      {#each preview.books.filter(b => b.diffs.length > 0) as book (book.komgaBookId)}
        <details>
          <summary>{book.bookName} · {book.diffs.length} changes</summary>
          {#each book.diffs as diff}
            <p><strong>{diff.field}</strong> · {diff.current || 'Empty'} → {diff.proposed || 'Empty'}</p>
          {/each}
        </details>
      {/each}
    {/if}
  {/if}
</div>
<style>
  .series-tools { flex: 1 0 100%; min-width: 0; }
  .switches, form { display: flex; gap: .55rem; align-items: center; flex-wrap: wrap; margin-block: .55rem; }
  .pill { font-size: .85rem; }
  ol { max-height: 24rem; overflow: auto; padding: 0; list-style: none; }
  li { padding: .65rem 0; border-bottom: 1px solid var(--line); }
  li span, li b { display: block; font-size: .87rem; margin-top: .2rem; }
  span, p { color: var(--muted); }
  a { text-decoration: underline; }
  input:not([type=checkbox]) { color: var(--ink); background: var(--surface); border: 1px solid var(--line); padding: .55rem; max-width: 100%; }
  summary { cursor: pointer; padding-block: .4rem; }
</style>
