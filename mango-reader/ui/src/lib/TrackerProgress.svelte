<script lang="ts">
  import { onMount } from 'svelte';
  import { getSyncSchedule, runSyncDryRun, type SyncScheduleConfig, type SyncSummary } from './api';

  let schedule = $state<SyncScheduleConfig>();
  let failed = $state(false);
  let busy = $state(false);
  let result = $state<SyncSummary>();
  let error = $state(false);

  onMount(() => {
    getSyncSchedule().then(value => schedule = value).catch(() => failed = true);
  });

  async function preview() {
    busy = true;
    result = undefined;
    error = false;
    try { result = await runSyncDryRun(); }
    catch { error = true; }
    finally { busy = false; }
  }
</script>

<details>
  <summary>Komga reading progress · {failed ? 'Schedule unavailable' : !schedule ? 'Checking schedule…' : schedule.enabled ? 'Every ' + schedule.intervalHours + ' hours' : 'Automatic sync off'}</summary>
  <p>Import lists brings tracked titles into Mango without downloading books. Progress sync sends reading progress from Komga to AniList and MangaBaka.</p>
  <button class="btn" disabled={busy} onclick={preview}>{busy ? 'Checking progress…' : 'Preview progress sync'}</button>
  <p aria-live="polite">
    {#if error}Preview failed. Check the connections under Manage trackers.
    {:else if result}
      {result.totalSeries} series · {result.dryRunUpdates} proposed updates · {result.skipped} skipped · {result.errors} errors. No tracker changes made.
    {:else}Preview records a local audit without updating trackers.{/if}
  </p>
</details>

<style>
  details { margin-block: .75rem; padding: .75rem 1rem; border: 1px solid var(--line); border-radius: .75rem; }
  summary { cursor: pointer; font-weight: 600; }
  p { margin-block: .75rem; color: var(--muted); }
</style>
