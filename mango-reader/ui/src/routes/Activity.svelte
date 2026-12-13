<script lang="ts">
  import ToolLink from '../lib/ToolLink.svelte';
  import { session } from '../lib/session.svelte';
  import { untrack } from 'svelte';
  import {
    get,
    getWatchersDashboard,
    refreshWatcherById,
    executeWatchersBulkAction,
    getReviewQueue,
    approveReviewQueueItem,
    rejectReviewQueueItem,
    skipReviewQueueItem,
    batchApproveReviewQueue,
    getMonitoringActivity,
    triggerMonitoringRefresh,
    getAutomationOverview,
    message,
    type WatchersDashboardResponseDto,
    type TitleAvailabilityWatcherDto,
    type ReviewQueueItem,
    type BatchApproveReviewQueueResponse,
    type MonitoringActivityEntry,
    type AutomationOverviewMetrics,
  } from '../lib/api';
  import CandidateInspectorModal from '../lib/CandidateInspectorModal.svelte';
  import LifecycleTimeline from '../lib/LifecycleTimeline.svelte';
  import Icon from '../lib/Icon.svelte';
  import Notice from '../lib/Notice.svelte';
  import { toast } from '../lib/toast.svelte';
  import { ago, formatBytes, formatLastChecked, formatNextCheck } from '../lib/util';
  import {
    groupReviewQueueBySeries,
    calculateWatcherGroupSummary,
    type SeriesGroupedReviewQueue,
  } from '../lib/volumeStatus';
  import Downloads from './Downloads.svelte';
  import { go, route } from '../lib/router.svelte';

  // Active tab state: synchronizes with ?tab= query parameter
  type ActivityTab = 'inbox' | 'downloads' | 'monitoring' | 'history';

  const activeTab = $derived.by<ActivityTab>(() => {
    const tab = route.query.get('tab');
    if (route.path === '/downloads') return 'downloads';
    return tab === 'downloads' || tab === 'monitoring' || tab === 'history' ? tab : 'inbox';
  });

  function setTab(tab: ActivityTab) {
    go(`/activity?tab=${tab}`);
  }

  // Automation Overview metrics (M14)
  let automationOverview = $state<AutomationOverviewMetrics | null>(null);

  async function loadOverview() {
    try {
      automationOverview = await getAutomationOverview();
    } catch (_) {}
  }

  // ---------------------------------------------------------------------------
  // 1. INBOX: Series-Grouped Acquisition Inbox
  // ---------------------------------------------------------------------------
  let reviewItems = $state<ReviewQueueItem[]>([]);
  let reviewLoading = $state(false);
  let reviewError = $state<string | null>(null);
  let reviewStatusFilter = $state<string>('pending');
  let selectedReviewIds = $state(new Set<number>());
  let reviewActionBusy = $state(false);
  let rejectingItemId = $state<number | null>(null);
  let rejectReasonInput = $state('');
  let expandedSeriesGroups = $state<Record<string, boolean>>({});
  let inspectingVolumeTarget = $state<{ mangaId: number; volume: number } | null>(null);

  let reviewRequest = 0;
  let lastBatch = $state<BatchApproveReviewQueueResponse | null>(null);

  async function loadReviewQueue() {
    const request = ++reviewRequest;
    selectedReviewIds = new Set();
    reviewItems = [];
    reviewLoading = true;
    reviewError = null;
    try {
      const rows = await getReviewQueue(reviewStatusFilter === 'all' ? undefined : reviewStatusFilter);
      if (request === reviewRequest) reviewItems = rows;
    } catch (e) {
      if (request !== reviewRequest) return;
      reviewError = message(e);
    } finally {
      if (request === reviewRequest) reviewLoading = false;
    }
  }

  const ownedVolumesMap = $derived.by<Record<string, number[]>>(() => {
    const map: Record<string, number[]> = {};
    if (!watchersData?.watchers) return map;
    for (const w of watchersData.watchers) {
      if (w.isOwned || w.state === 'OWNERSHIP_DETECTED') {
        const rawKeys = [w.seriesId, w.seriesTitle, w.mangaId ? `manga:${w.mangaId}` : ''].filter((k): k is string => Boolean(k));
        const keys = Array.from(new Set(rawKeys));
        for (const k of keys) {
          if (!map[k]) map[k] = [];
          if (!map[k].includes(w.volumeNumber)) map[k].push(w.volumeNumber);
        }
      }
    }
    return map;
  });

  const totalsMap = $derived.by<Record<string, number | null>>(() => {
    const map: Record<string, number | null> = {};
    if (!watchersData?.watchers) return map;
    const seenVolumes: Record<string, Set<number>> = {};
    for (const w of watchersData.watchers) {
      const rawKeys = [w.seriesId, w.seriesTitle, w.mangaId ? `manga:${w.mangaId}` : ''].filter((k): k is string => Boolean(k));
      const keys = Array.from(new Set(rawKeys));
      for (const k of keys) {
        if (!seenVolumes[k]) seenVolumes[k] = new Set();
        seenVolumes[k].add(w.volumeNumber);
      }
    }
    for (const k in seenVolumes) {
      map[k] = seenVolumes[k].size;
    }
    return map;
  });

  const uniqueReviewItems = $derived.by<ReviewQueueItem[]>(() => {
    const seen = new Set<number>();
    const res: ReviewQueueItem[] = [];
    for (const item of reviewItems) {
      if (!seen.has(item.id)) {
        seen.add(item.id);
        res.push(item);
      }
    }
    return res;
  });

  const groupedSeriesInbox = $derived.by<SeriesGroupedReviewQueue[]>(() => {
    if (!uniqueReviewItems.length) return [];
    return groupReviewQueueBySeries(uniqueReviewItems, ownedVolumesMap, totalsMap);
  });

  const approvalLabel = $derived(automationOverview?.operatingMode === 'simulation' ? 'Simulate' : 'Approve');
  const allSafeProposals = $derived.by<ReviewQueueItem[]>(() => {
    const list: ReviewQueueItem[] = [];
    for (const g of groupedSeriesInbox) {
      for (const p of g.primaryProposals) {
        if (p.isSafeToApprove && p.status === 'pending') {
          list.push(p);
        }
      }
    }
    return list;
  });

  async function handleApproveAllSafe() {
    const ids = allSafeProposals.map((p) => p.id);
    if (ids.length === 0) return;
    await handleBatchApprove(ids);
  }

  function handleSelectAllSafe() {
    const next = new Set(selectedReviewIds);
    for (const p of allSafeProposals) {
      next.add(p.id);
    }
    selectedReviewIds = next;
  }

  async function handleApproveReviewItem(id: number) {
    reviewActionBusy = true;
    try {
      const res = await approveReviewQueueItem(id);
      if (res.status === 'queued') toast.success(res.message || 'Download queued');
      else toast.info(res.message || res.status);
      await loadReviewQueue();
    } catch (e) {
      toast.error(message(e));
    } finally {
      reviewActionBusy = false;
    }
  }

  async function handleRejectReviewItem(id: number, reason?: string) {
    reviewActionBusy = true;
    try {
      await rejectReviewQueueItem(id, reason);
      toast.info('Release candidate rejected');
      rejectingItemId = null;
      rejectReasonInput = '';
      await loadReviewQueue();
    } catch (e) {
      toast.error(message(e));
    } finally {
      reviewActionBusy = false;
    }
  }

  async function handleSkipReviewItem(id: number, reason?: string) {
    reviewActionBusy = true;
    try {
      await skipReviewQueueItem(id, reason);
      toast.info('Release candidate skipped');
      await loadReviewQueue();
    } catch (e) {
      toast.error(message(e));
    } finally {
      reviewActionBusy = false;
    }
  }

  async function handleBatchApprove(ids: number[]) {
    if (ids.length === 0) return;
    reviewActionBusy = true;
    try {
      const res = await batchApproveReviewQueue(ids);
      lastBatch = res;
      selectedReviewIds = new Set();
      await loadReviewQueue();
    } catch (e) {
      toast.error(message(e));
    } finally {
      reviewActionBusy = false;
    }
  }

  function toggleReviewSelect(id: number, checked: boolean) {
    const next = new Set(selectedReviewIds);
    if (checked) next.add(id);
    else next.delete(id);
    selectedReviewIds = next;
  }

  function toggleSeriesExpand(seriesId: string, currentVal: boolean) {
    expandedSeriesGroups = {
      ...expandedSeriesGroups,
      [seriesId]: !currentVal,
    };
  }

  // ---------------------------------------------------------------------------
  // 2. MONITORING: Availability Watchers & Discovery
  // ---------------------------------------------------------------------------
  let watchersData = $state<WatchersDashboardResponseDto | null>(null);
  let watchersLoading = $state<boolean>(false);
  let watchersError = $state<string | null>(null);
  let watchersFilter = $state<string>('ALL');
  let watchersSearch = $state<string>('');
  let watchersProviderFilter = $state<string>('ALL');
  let watchersSortField = $state<'title' | 'volume' | 'state' | 'lastChecked' | 'nextCheck'>('title');
  let watchersSortDir = $state<'asc' | 'desc'>('asc');
  let watchersPage = $state<number>(1);
  let watchersPageSize = $state<number>(25);
  let watchersViewMode = $state<'grouped' | 'flat'>('grouped');
  let expandedWatcherSeries = $state<Record<string, boolean>>({});
  let selectedWatcherIds = $state<Set<number>>(new Set());
  let refreshingWatchers = $state<Record<number, boolean>>({});
  let bulkBusy = $state(false);

  async function loadWatchers() {
    watchersLoading = true;
    watchersError = null;
    try {
      watchersData = await getWatchersDashboard();
    } catch (e) {
      watchersError = message(e);
    } finally {
      watchersLoading = false;
    }
  }

  async function handleRefreshWatcher(id: number) {
    if (refreshingWatchers[id]) return;
    refreshingWatchers[id] = true;
    try {
      const updated = await refreshWatcherById(id);
      if (updated && watchersData) {
        const idx = watchersData.watchers.findIndex((w) => w.id === id);
        if (idx !== -1) {
          watchersData.watchers[idx] = updated;
        }
        toast.success(`Checked Vol ${updated.volumeNumber}: ${updated.state}`);
      }
    } catch (e) {
      toast.error(message(e));
    } finally {
      refreshingWatchers[id] = false;
    }
  }

  async function handleCheckAllWatchers() {
    if (bulkBusy) return;
    bulkBusy = true;
    try {
      const res = await triggerMonitoringRefresh();
      toast.info(res.message);
      await loadWatchers();
    } catch (e) {
      toast.error(message(e));
    } finally {
      bulkBusy = false;
    }
  }

  const processedWatchers = $derived.by(() => {
    if (!watchersData?.watchers) return [];
    let list = watchersData.watchers.filter((w) => {
      if (watchersSearch.trim()) {
        const q = watchersSearch.toLowerCase();
        const matchTitle = (w.seriesTitle ?? '').toLowerCase().includes(q);
        const matchCand = (w.topCandidateTitle ?? '').toLowerCase().includes(q);
        if (!matchTitle && !matchCand) return false;
      }
      if (watchersFilter !== 'ALL') {
        if (watchersFilter === 'OWNED') {
          if (!w.isOwned && w.state !== 'OWNERSHIP_DETECTED') return false;
        } else if (watchersFilter === 'ELIGIBLE_CANDIDATE_FOUND') {
          if (w.isOwned || (w.state !== 'ELIGIBLE_CANDIDATE_FOUND' && w.state !== 'NOTIFIED' && (!w.candidateCount || w.candidateCount === 0) && !w.topCandidateId)) return false;
        } else if (watchersFilter === 'RELEASED_AWAITING_PROVIDER') {
          if (w.isOwned || (w.state !== 'RELEASED_AWAITING_PROVIDER' && !w.isReleased)) return false;
        } else if (watchersFilter === 'UPCOMING') {
          if (w.isOwned || (w.state !== 'UPCOMING' && w.isReleased)) return false;
        } else if (w.state !== watchersFilter) {
          return false;
        }
      }
      if (watchersProviderFilter !== 'ALL') {
        const matchLast = w.lastProviderChecked?.toLowerCase() === watchersProviderFilter.toLowerCase();
        const matchCand = w.topCandidateProvider?.toLowerCase() === watchersProviderFilter.toLowerCase();
        if (!matchLast && !matchCand) return false;
      }
      return true;
    });

    list.sort((a, b) => {
      let cmp = 0;
      if (watchersSortField === 'title') {
        cmp = (a.seriesTitle ?? '').localeCompare(b.seriesTitle ?? '');
        if (cmp === 0) cmp = a.volumeNumber - b.volumeNumber;
      } else if (watchersSortField === 'volume') {
        cmp = a.volumeNumber - b.volumeNumber;
      } else if (watchersSortField === 'state') {
        cmp = (a.state ?? '').localeCompare(b.state ?? '');
      } else if (watchersSortField === 'lastChecked') {
        cmp = (a.lastCheckedAt ?? 0) - (b.lastCheckedAt ?? 0);
      } else if (watchersSortField === 'nextCheck') {
        cmp = (a.nextCheckAt ?? 0) - (b.nextCheckAt ?? 0);
      }
      return watchersSortDir === 'asc' ? cmp : -cmp;
    });

    return list;
  });

  const groupedWatchersBySeries = $derived.by(() => {
    const map = new Map<string, TitleAvailabilityWatcherDto[]>();
    for (const w of processedWatchers) {
      const key = w.seriesTitle || `manga:${w.mangaId}` || w.seriesId;
      if (!map.has(key)) map.set(key, []);
      map.get(key)!.push(w);
    }
    return Array.from(map.entries()).map(([title, watchers]) => {
      const summary = calculateWatcherGroupSummary(watchers);
      return {
        title,
        mangaId: watchers[0].mangaId,
        seriesId: watchers[0].seriesId,
        watchers,
        ...summary,
      };
    });
  });

  const paginatedWatchers = $derived.by(() => {
    const start = (watchersPage - 1) * watchersPageSize;
    return processedWatchers.slice(start, start + watchersPageSize);
  });

  const totalWatchersPages = $derived(Math.max(1, Math.ceil(processedWatchers.length / watchersPageSize)));

  // ---------------------------------------------------------------------------
  // 3. HISTORY: Past Acquisitions & Activity Log
  // ---------------------------------------------------------------------------
  let activityEntries = $state<MonitoringActivityEntry[]>([]);
  let activityLoading = $state(false);
  let activityError = $state<string | null>(null);

  async function loadActivityHistory() {
    activityLoading = true;
    activityError = null;
    try {
      activityEntries = await getMonitoringActivity(100);
    } catch (e) {
      activityError = message(e);
    } finally {
      activityLoading = false;
    }
  }

  $effect(() => {
    const tab = activeTab;
    untrack(() => {
      if (tab === 'inbox') {
        void loadOverview();
        void loadReviewQueue();
        void loadWatchers(); // Ownership and totals inform review grouping.
      } else if (tab === 'monitoring') void loadWatchers();
      else if (tab === 'history') void loadActivityHistory();
    });
  });
</script>

<div class="page activity-page">
  <!-- Activity Header -->
  <header class="activity-header">
    <div class="activity-title-row">
      <div class="activity-title-col">
        <h1 class="display title-main">Activity</h1>
        {#if activeTab === 'inbox'}
          <p class="title-sub">{automationOverview?.operatingMode === 'simulation' ? 'Simulation is on. Approvals won’t start downloads.' : 'Review proposed downloads before approving them.'}</p>
        {/if}
      </div>

      <!-- Quick Action Controls -->
      <div class="header-actions">
        {#if session.admin}<ToolLink class="btn pill" tool="notifications">Notifications</ToolLink>{/if}
        {#if activeTab === 'inbox'}
          <button class="btn pill" onclick={loadReviewQueue} disabled={reviewLoading}>
            <Icon name="refresh" size={14} /> Refresh Inbox
          </button>
        {:else if activeTab === 'history'}
          <button class="btn pill" onclick={loadActivityHistory} disabled={activityLoading}>
            <Icon name="refresh" size={14} /> Refresh History
          </button>
        {/if}
      </div>
    </div>

    <!-- Automation Overview Grid (M14) -->
     {#if activeTab === 'inbox' && automationOverview}
      <details><summary>Automation details</summary>
      <div class="automation-overview-grid" data-testid="automation-overview">
        <div class="ov-card" class:active={automationOverview.autoAcquireEnabled}>
          <div class="ov-label">AUTOMATION ENGINE</div>
          <div class="ov-val">
            <span class="ov-mode-badge">{automationOverview.automationMode.replace(/_/g, ' ').toUpperCase()}</span>
          </div>
          <div class="ov-sub">
            {automationOverview.operatingMode === 'simulation' ? 'Simulation (Dry-Run)' : 'Normal (Live)'}
            {#if automationOverview.autoAcquireEnabled} · Master Active{:else} · Master OFF{/if}
          </div>
        </div>

        <div class="ov-card">
          <div class="ov-label">ACTIVE / DOWNLOADING</div>
          <div class="ov-val">{automationOverview.activeAcquisitionsCount}</div>
          <div class="ov-sub">In-flight acquisitions</div>
        </div>

        <div class="ov-card" class:highlight={automationOverview.pendingReviewsCount > 0}>
          <div class="ov-label">PENDING REVIEWS</div>
          <div class="ov-val">{automationOverview.pendingReviewsCount}</div>
          <div class="ov-sub">Proposals awaiting review</div>
        </div>

        <div class="ov-card">
          <div class="ov-label">VERIFYING IN KOMGA</div>
          <div class="ov-val">{automationOverview.awaitingVerificationCount}</div>
          <div class="ov-sub">Published · index pending</div>
        </div>

        <div class="ov-card" class:warn={automationOverview.blockedAcquisitionsCount > 0}>
          <div class="ov-label">BLOCKED / FAILED</div>
          <div class="ov-val">{automationOverview.blockedAcquisitionsCount}</div>
          <div class="ov-sub">Requires manual attention</div>
        </div>

        <div class="ov-card ov-card-providers">
          <div class="ov-label">PROVIDER HEALTH</div>
          <div class="ov-providers">
            {#each automationOverview.providerHealth as p}
              <span class="ov-prov-chip" class:healthy={p.status === 'healthy'} class:unconf={p.status === 'unconfigured'} class:dis={p.status === 'disabled'} title={p.details}>
                {p.provider}: {p.status}
              </span>
            {/each}
          </div>
        </div>
      </div>
      </details>
    {/if}

    <!-- Primary Subnavigation Tabs (M13.2 / M15) -->
    <div class="activity-tabs" role="tablist" aria-label="Activity Subnavigation">
      <button
        class="activity-tab-btn"
        class:active={activeTab === 'inbox'}
        role="tab"
        aria-selected={activeTab === 'inbox'}
        onclick={() => setTab('inbox')}
      >
        <Icon name="bookmark" size={16} />
        <span>Reviews</span>
        {#if activeTab === 'inbox' && !watchersLoading && !watchersError && allSafeProposals.length > 0}
          <span class="tab-badge">{allSafeProposals.length} ready</span>
        {/if}
      </button>

      <button
        class="activity-tab-btn"
        class:active={activeTab === 'downloads'}
        role="tab"
        aria-selected={activeTab === 'downloads'}
        onclick={() => setTab('downloads')}
      >
        <Icon name="download" size={16} />
        <span>Downloads</span>
      </button>

      <button
        class="activity-tab-btn"
        class:active={activeTab === 'history'}
        role="tab"
        aria-selected={activeTab === 'history'}
        onclick={() => setTab('history')}
      >
        <Icon name="book" size={16} />
        <span>Log</span>
      </button>

      <button
        class="activity-tab-btn"
        class:active={activeTab === 'monitoring'}
        role="tab"
        aria-selected={activeTab === 'monitoring'}
        onclick={() => setTab('monitoring')}
      >
        <Icon name="refresh" size={16} />
        <span>Watchers</span>
      </button>
    </div>
  </header>

  <!-- TAB 1: ACQUISITION INBOX -->
  {#if activeTab === 'inbox'}
    <div class="tab-pane inbox-pane" data-testid="acquisition-inbox">
      <!-- Filter Toolbar -->
      <div class="inbox-toolbar">
        <div class="filter-pills" role="tablist" aria-label="Proposal Status">
          {#each ['pending', 'approved', 'rejected', 'skipped', 'all'] as st}
            <button
              class="btn pill sm"
              class:spot={reviewStatusFilter === st}
              onclick={() => {
                reviewStatusFilter = st;
                loadReviewQueue();
              }}
            >
              {st.toUpperCase()}
            </button>
          {/each}
        </div>

        <div class="inbox-quick-actions">
          {#if reviewStatusFilter === 'pending' && allSafeProposals.length > 0}
            <button
              class="btn sm spot icon-text"
              onclick={handleApproveAllSafe}
              disabled={reviewActionBusy}
              title="Approve all next missing volumes ready for acquisition"
            >
              <Icon name="check" size={14} /> {approvalLabel} all ready ({allSafeProposals.length})
            </button>
            <button
              class="btn sm subtle"
              onclick={handleSelectAllSafe}
              title="Select all next missing volumes ready for acquisition"
            >
              Select All Ready
            </button>
          {/if}

          {#if selectedReviewIds.size > 0}
            <div class="batch-bar">
              <span class="batch-count">{selectedReviewIds.size} selected</span>
              <button
                class="btn spot sm icon-text"
                onclick={() => handleBatchApprove(Array.from(selectedReviewIds))}
                disabled={reviewActionBusy}
              >
                <Icon name="check" size={14} /> {approvalLabel} selected
              </button>
              <button class="btn subtle sm" onclick={() => selectedReviewIds = new Set()}>
                Clear
              </button>
            </div>
          {/if}
        </div>
      </div>

      {#if lastBatch}
        <section class="panel review-results" aria-label="Approval results">
          <div class="batch-header">
            <strong role="status">{lastBatch.message}</strong>
            <button class="btn subtle sm" onclick={() => lastBatch = null}>Dismiss</button>
          </div>
          <ul>
            {#each lastBatch.results as result}
              <li><strong>Vol. {result.volumeNumber}</strong> · {result.status.replaceAll('_', ' ')} — {result.message}</li>
            {/each}
          </ul>
        </section>
      {/if}

      <Notice loading={reviewLoading} error={reviewError} retry={loadReviewQueue} />

      {#if !reviewLoading && !reviewError}
        {#if groupedSeriesInbox.length === 0}
          <div class="panel empty-inbox-panel">
            <Icon name="check" size={28} />
            <h3 class="display">No proposals</h3>
            <p class="muted">
              {reviewStatusFilter === 'pending'
                ? 'No downloads are waiting for review.'
                : `No proposals match status "${reviewStatusFilter}".`}
            </p>
          </div>
        {:else}
          {#if reviewStatusFilter === 'pending' && !watchersLoading && !allSafeProposals.length}
            <p class="muted">No proposals are ready for approval. Check ownership and earlier volumes in <a href="#/library">Library</a>.</p>
          {/if}
          <div class="series-groups-list">
            {#each groupedSeriesInbox as group (group.seriesId)}
              {@const isExpanded = expandedSeriesGroups[group.seriesId] ?? (group.primaryProposals.length === 0)}
              <div class="series-group-card">
                <!-- Series Group Header -->
                <div class="group-header">
                  <div class="group-title-col">
                    <div class="group-title-row">
                      {#if group.mangaId}
                        <a href={`#/title/${group.mangaId}`} class="group-title-link">
                          <h2 class="display group-title">{group.seriesTitle}</h2>
                        </a>
                      {:else}
                        <h2 class="display group-title">{group.seriesTitle}</h2>
                      {/if}
                      {#if group.inLibrary}
                        <span class="tag spot library-membership-tag">
                          <Icon name="check" size={12} /> IN MANGO LIBRARY
                        </span>
                      {:else}
                        <span class="tag warn library-membership-tag">
                          <Icon name="bookmark" size={12} /> TRACKED ONLY
                        </span>
                      {/if}
                      {#if group.ownershipStatus === 'unmapped_to_komga'}
                        <span class="tag warn komga-unconfirmed-tag">
                          <Icon name="alert" size={12} /> UNMAPPED TO KOMGA
                        </span>
                      {:else if group.ownershipStatus === 'unknown_ownership'}
                        <span class="tag warn komga-unconfirmed-tag">
                          <Icon name="alert" size={12} /> OWNERSHIP UNKNOWN · SYNC REQUIRED
                        </span>
                      {:else if group.ownershipStatus === 'confirmed_owned'}
                        <span class="tag spot komga-confirmed-tag">
                          <Icon name="check" size={12} /> ALL {group.ownedCount} VOLUMES OWNED
                        </span>
                      {:else}
                        <span class="tag spot">
                          {group.ownedCount}{group.totalOfficialCount ? ` / ${group.totalOfficialCount}` : ''} OWNED IN KOMGA
                        </span>
                        <span class="tag spot komga-confirmed-tag">
                          <Icon name="check" size={12} /> KOMGA CONFIRMED
                        </span>
                      {/if}
                      {#if group.nextMissingVolume != null}
                        <span class="tag next-missing-tag">
                          <Icon name="arrow" size={12} /> NEXT MISSING: VOL {group.nextMissingVolume}
                        </span>
                      {/if}
                    </div>

                    <div class="group-meta-row">
                      {#if group.monitorOrigins && group.monitorOrigins.length > 0}
                        <span class="group-meta-pill origins-pill">
                          Monitored: {group.monitorOrigins.join(', ')}
                        </span>
                      {:else}
                        <span class="group-meta-pill origins-pill">
                          Monitored: Followed Series
                        </span>
                      {/if}
                      <span class="group-meta-pill">
                        Eligibility: {group.eligibilityReason}
                      </span>
                      {#if group.lastReconciledAt}
                        <span class="group-meta-pill">
                          Reconciled: {new Date(group.lastReconciledAt * 1000).toLocaleDateString()}
                        </span>
                      {/if}
                      {#if group.missingCount != null && group.missingCount > 0}
                        <span class="group-meta-pill warn">
                          {group.missingCount} missing
                        </span>
                      {/if}
                      <span class="group-meta-pill">
                        <strong>{group.pendingCount}</strong> pending proposal{group.pendingCount === 1 ? '' : 's'}
                      </span>
                      {#if group.outOfOrderCount > 0}
                        <span class="group-meta-pill warn">
                          {group.outOfOrderCount} out-of-order
                        </span>
                      {/if}
                      {#if group.mangaId}
                        <a href={`#/title/${group.mangaId}`} class="view-series-link">
                          <Icon name="book" size={13} /> View Series Workspace
                        </a>
                      {/if}
                    </div>
                  </div>

                  <div class="group-header-actions">
                    {#if group.primaryProposals.length > 0}
                      <button
                        class="btn sm spot"
                        onclick={() => handleApproveReviewItem(group.primaryProposals[0].id)}
                        disabled={reviewActionBusy || !group.primaryProposals[0].isSafeToApprove}
                        title={`Approve Volume ${group.primaryProposals[0].volumeNumber}`}
                      >
                        <Icon name="check" size={14} /> {approvalLabel} next (Vol {group.primaryProposals[0].volumeNumber})
                      </button>
                    {/if}
                  </div>
                </div>

                <!-- Primary Actionable Proposals (Next Missing in Sequence) -->
                <div class="proposals-container">
                  {#if group.primaryProposals.length > 0}
                    <div class="primary-proposals-section">
                      <div class="section-label-row">
                        <span class="section-label primary-label">
                          <Icon name="check" size={13} /> Next volumes
                        </span>
                      </div>

                      <div class="proposals-list">
                        {#each group.primaryProposals as prop (prop.id)}
                          <div class="proposal-card primary-card">
                            <div class="prop-check-col">
                              <input
                                type="checkbox"
                                disabled={reviewActionBusy || !prop.isSafeToApprove} checked={selectedReviewIds.has(prop.id)}
                                onchange={(e) => toggleReviewSelect(prop.id, e.currentTarget.checked)}
                                aria-label={`Select Volume ${prop.volumeNumber}`}
                              />
                            </div>

                            <div class="prop-info-col">
                              <div class="prop-top-line">
                                <strong class="prop-vol">Volume {prop.volumeNumber}</strong>
                                <span class="provider-pill {prop.provider}">{prop.provider.toUpperCase()}</span>
                                <span class="score-pill">{Math.round(prop.qualityScore)}% Match</span>
                                <span class="conf-pill">{prop.confidence} Confidence</span>
                                {#if prop.fileSizeBytes}
                                  <span class="size-pill">{formatBytes(prop.fileSizeBytes)}</span>
                                {/if}
                              </div>

                              <p class="prop-title" title={prop.rawTitle || prop.title}>
                                {prop.title || prop.rawTitle}
                              </p>

                              <p class="prop-ordering-note">
                                <Icon name="info" size={13} />
                                {prop.selectionReason || prop.orderingExplanation || 'Next sequential volume in library'}
                              </p>
                              {#if prop.confidenceReason}
                                <p class="prop-confidence-detail text-xs text-muted" style="margin-top: 2px;">
                                  Match details: {prop.confidenceReason}
                                </p>
                              {/if}
                            </div>

                            <div class="prop-actions-col">
                              <button
                                class="btn sm subtle"
                                onclick={() => {
                                  inspectingVolumeTarget = {
                                    mangaId: prop.mangaId || 0,
                                    volume: prop.volumeNumber,
                                  };
                                }}
                                title="Inspect candidate file details"
                              >
                                <Icon name="search" size={13} /> Inspect
                              </button>
                              <button
                                class="btn sm spot"
                                onclick={() => handleApproveReviewItem(prop.id)}
                                disabled={reviewActionBusy || !prop.isSafeToApprove}
                                title={prop.isSafeToApprove ? 'Approve candidate for acquisition' : 'Check ownership and earlier missing volumes before approval'}
                              >
                                <Icon name="check" size={13} /> {approvalLabel}
                              </button>
                              <button
                                class="btn sm subtle"
                                onclick={() => handleSkipReviewItem(prop.id)}
                                disabled={reviewActionBusy}
                                title="Skip for now"
                              >
                                Skip
                              </button>
                              <button
                                class="btn sm subtle danger-text"
                                onclick={() => (rejectingItemId = prop.id)}
                                disabled={reviewActionBusy}
                                title="Reject candidate"
                              >
                                Reject
                              </button>
                            </div>
                          </div>
                        {/each}
                      </div>
                    </div>
                  {/if}

                  <!-- Out of Order Proposals Section (Collapsible) -->
                  {#if group.outOfOrderProposals.length > 0}
                    <div class="secondary-proposals-section">
                      <div class="expand-header-row">
                        <button
                          class="btn text sm expand-toggle-btn"
                          onclick={() => toggleSeriesExpand(group.seriesId, isExpanded)}
                        >
                          <Icon name={isExpanded ? 'up' : 'down'} size={13} />
                          <span>
                            {isExpanded ? 'Hide' : 'Show'} {group.outOfOrderCount} Gated / Out-of-Order Volume{group.outOfOrderCount === 1 ? '' : 's'}
                            (Volumes {group.outOfOrderProposals.map((p) => p.volumeNumber).join(', ')})
                          </span>
                        </button>
                      </div>

                      {#if isExpanded}
                        <div class="proposals-list out-of-order-list">
                          {#each group.outOfOrderProposals as prop (prop.id)}
                            <div class="proposal-card out-of-order-card">
                              <div class="prop-check-col">
                                <input
                                  type="checkbox"
                                  disabled={reviewActionBusy || !prop.isSafeToApprove} checked={selectedReviewIds.has(prop.id)}
                                  onchange={(e) => toggleReviewSelect(prop.id, e.currentTarget.checked)}
                                  aria-label={`Select Volume ${prop.volumeNumber}`}
                                />
                              </div>

                              <div class="prop-info-col">
                                <div class="prop-top-line">
                                  <strong class="prop-vol">Volume {prop.volumeNumber}</strong>
                                  <span class="provider-pill {prop.provider}">{prop.provider.toUpperCase()}</span>
                                  <span class="score-pill">{Math.round(prop.qualityScore)}% Match</span>
                                  <span class="tag warn">Out of Order</span>
                                </div>

                                <p class="prop-title">{prop.title || prop.rawTitle}</p>

                                <p class="prop-ordering-warning">
                                  <Icon name="alert" size={13} />
                                  {prop.selectionReason || prop.orderingExplanation || 'Earlier missing volumes detected'}
                                </p>
                                {#if prop.confidenceReason}
                                  <p class="prop-confidence-detail text-xs text-muted" style="margin-top: 2px;">
                                    Match details: {prop.confidenceReason}
                                  </p>
                                {/if}
                              </div>

                              <div class="prop-actions-col">
                                <button
                                  class="btn sm subtle"
                                  onclick={() => {
                                    inspectingVolumeTarget = {
                                      mangaId: prop.mangaId || 0,
                                      volume: prop.volumeNumber,
                                    };
                                  }}
                                >
                                  <Icon name="search" size={13} /> Inspect
                                </button>
                                <button
                                  class="btn sm subtle"
                                  onclick={() => handleApproveReviewItem(prop.id)}
                                  disabled={reviewActionBusy || !prop.isSafeToApprove}
                                >
                                  Approve
                                </button>
                                <button
                                  class="btn sm subtle"
                                  onclick={() => handleSkipReviewItem(prop.id)}
                                  disabled={reviewActionBusy}
                                >
                                  Skip
                                </button>
                              </div>
                            </div>
                          {/each}
                        </div>
                      {/if}
                    </div>
                  {/if}

                  <!-- Resolved / Filtered Proposals (Approved, Rejected, Skipped, etc.) -->
                  {#if group.otherProposals.length > 0}
                    <div class="other-proposals-section">
                      <div class="section-label-row">
                        <span class="section-label other-label">
                          <Icon name="bookmark" size={13} /> {reviewStatusFilter === 'all' ? 'Resolved / Historical' : reviewStatusFilter.toUpperCase()} Proposals
                        </span>
                      </div>

                      <div class="proposals-list other-list">
                        {#each group.otherProposals as prop (prop.id)}
                          <div class="proposal-card other-card status-{prop.status}">
                            <div class="prop-info-col">
                              <div class="prop-top-line">
                                <strong class="prop-vol">Volume {prop.volumeNumber}</strong>
                                <span class="provider-pill {prop.provider}">{prop.provider.toUpperCase()}</span>
                                <span class="tag status-pill status-{prop.status}">{prop.status.toUpperCase()}</span>
                                {#if prop.qualityScore}
                                  <span class="score-pill">{Math.round(prop.qualityScore)}% Match</span>
                                {/if}
                                {#if prop.fileSizeBytes}
                                  <span class="size-pill">{formatBytes(prop.fileSizeBytes)}</span>
                                {/if}
                              </div>

                              <p class="prop-title">{prop.title || prop.rawTitle}</p>

                              {#if prop.statusReason}
                                <p class="prop-status-reason">
                                  <Icon name="info" size={13} /> {prop.statusReason}
                                </p>
                              {/if}
                            </div>

                            <div class="prop-actions-col">
                              <button
                                class="btn sm subtle"
                                onclick={() => {
                                  inspectingVolumeTarget = {
                                    mangaId: prop.mangaId || 0,
                                    volume: prop.volumeNumber,
                                  };
                                }}
                              >
                                <Icon name="search" size={13} /> Inspect
                              </button>
                            </div>
                          </div>
                        {/each}
                      </div>
                    </div>
                  {/if}
                </div>
              </div>
            {/each}
          </div>
        {/if}
      {/if}
    </div>

  <!-- TAB 2: DOWNLOADS & QUEUE -->
  {:else if activeTab === 'downloads'}
    <div class="tab-pane downloads-pane" data-testid="downloads-center">
      <Downloads />
    </div>

  <!-- TAB 3: MONITORING & WATCHERS -->
  {:else if activeTab === 'monitoring'}
    <div class="tab-pane monitoring-pane" data-testid="watchers-dashboard">
      <Notice loading={watchersLoading} error={watchersError} retry={loadWatchers} />

      {#if !watchersLoading && !watchersError && watchersData}
        <!-- Stats Summary Bar -->
        <div class="stat-grid watchers-stat-grid">
          <button type="button" class="stat-card" class:selected={watchersFilter === 'ALL'} onclick={() => { watchersFilter = 'ALL'; watchersPage = 1; }}>
            <span class="stat-val">{watchersData.summary.totalWatchers}</span>
            <span class="stat-lbl">Total Watchers</span>
          </button>
          <button type="button" class="stat-card" class:selected={watchersFilter === 'UPCOMING'} onclick={() => { watchersFilter = 'UPCOMING'; watchersPage = 1; }}>
            <span class="stat-val" style="color: var(--status-info, #2563eb);">{watchersData.summary.upcomingCount}</span>
            <span class="stat-lbl">Upcoming</span>
          </button>
          <button type="button" class="stat-card" class:selected={watchersFilter === 'RELEASED_AWAITING_PROVIDER'} onclick={() => { watchersFilter = 'RELEASED_AWAITING_PROVIDER'; watchersPage = 1; }}>
            <span class="stat-val" style="color: var(--status-warn, #d97706);">{watchersData.summary.releasedAwaitingCount}</span>
            <span class="stat-lbl">Awaiting Upload</span>
          </button>
          <button type="button" class="stat-card" class:selected={watchersFilter === 'ELIGIBLE_CANDIDATE_FOUND'} onclick={() => { watchersFilter = 'ELIGIBLE_CANDIDATE_FOUND'; watchersPage = 1; }}>
            <span class="stat-val" style="color: var(--spot, #ff7a00);">{watchersData.summary.candidateFoundCount + (watchersData.summary.notifiedCount || 0)}</span>
            <span class="stat-lbl">Candidates Found</span>
          </button>
          <button type="button" class="stat-card" class:selected={watchersFilter === 'OWNED'} onclick={() => { watchersFilter = 'OWNED'; watchersPage = 1; }}>
            <span class="stat-val" style="color: var(--status-ok, #16a34a);">{watchersData.summary.ownedCount}</span>
            <span class="stat-lbl">Owned / Complete</span>
          </button>
        </div>

        <!-- Filter & Search Toolbar -->
        <div class="table-toolbar">
          <div class="toolbar-left">
            <input
              type="search"
              class="field search-field"
              placeholder="Search series or candidates…"
              bind:value={watchersSearch}
              oninput={() => watchersPage = 1}
            />

            <!-- Group by Series Toggle (M13.2) -->
            <div class="view-toggle" role="group" aria-label="Watchers grouping layout">
              <button
                class="btn pill sm"
                class:spot={watchersViewMode === 'grouped'}
                onclick={() => (watchersViewMode = 'grouped')}
              >
                Group by Series
              </button>
              <button
                class="btn pill sm"
                class:spot={watchersViewMode === 'flat'}
                onclick={() => (watchersViewMode = 'flat')}
              >
                All Volumes
              </button>
            </div>
          </div>

          <div class="bulk-actions-group">
            <button class="btn mini" onclick={handleCheckAllWatchers} disabled={bulkBusy}>
              <Icon name="refresh" size={12} /> Check All
            </button>
          </div>
        </div>

        <!-- Grouped Series View (M13.2) -->
        {#if watchersViewMode === 'grouped'}
          <div class="watchers-series-list">
            {#each groupedWatchersBySeries as item (item.title)}
              {@const isExp = expandedWatcherSeries[item.title]}
              <div class="watcher-series-card">
                <!-- svelte-ignore a11y_click_events_have_key_events -->
                <!-- svelte-ignore a11y_no_static_element_interactions -->
                <div class="wsc-header" onclick={() => {
                  expandedWatcherSeries = {
                    ...expandedWatcherSeries,
                    [item.title]: !expandedWatcherSeries[item.title],
                  };
                }}>
                  <div class="wsc-title-col">
                    <strong class="wsc-title">{item.title}</strong>
                    <span class="wsc-stats">
                      {item.totalCount} tracked volume{item.totalCount === 1 ? '' : 's'} · {item.ownedCount} owned · {item.candidateFoundCount} candidates
                    </span>
                  </div>

                  <div class="wsc-actions">
                    <button class="btn pill sm">
                      <Icon name={isExp ? 'arrow' : 'forward'} size={12} />
                      {isExp ? 'Collapse' : 'Expand Volumes'}
                    </button>
                  </div>
                </div>

                {#if isExp}
                  <div class="wsc-volumes-table-wrap">
                    <table class="data-table font-small">
                      <thead>
                        <tr>
                          <th>Volume</th>
                          <th>Status</th>
                          <th>Best Candidate</th>
                          <th>Last Checked</th>
                          <th>Actions</th>
                        </tr>
                      </thead>
                      <tbody>
                        {#each item.watchers as w (w.id)}
                          <tr>
                            <td><strong>Vol {w.volumeNumber}</strong></td>
                            <td><span class="status-pill {w.state}">{w.state}</span></td>
                            <td>
                              {#if w.topCandidateTitle}
                                <span>{w.topCandidateTitle}</span>
                              {:else}
                                <span class="muted">None discovered</span>
                              {/if}
                            </td>
                            <td><span class="muted">{formatLastChecked(w.lastCheckedAt)}</span></td>
                            <td>
                              <button
                                class="btn mini subtle"
                                onclick={() => handleRefreshWatcher(w.id)}
                                disabled={refreshingWatchers[w.id]}
                              >
                                Check
                              </button>
                            </td>
                          </tr>
                        {/each}
                      </tbody>
                    </table>
                  </div>
                {/if}
              </div>
            {/each}
          </div>
        {:else}
          <!-- Flat Table View -->
          <div class="data-table-wrap">
            <table class="data-table font-small">
              <thead>
                <tr>
                  <th>Series Title</th>
                  <th>Vol</th>
                  <th>Status</th>
                  <th>Best Candidate</th>
                  <th>Last Checked</th>
                  <th>Actions</th>
                </tr>
              </thead>
              <tbody>
                {#each paginatedWatchers as w (w.id)}
                  <tr>
                    <td><strong>{w.seriesTitle || `Manga #${w.mangaId}`}</strong></td>
                    <td>Vol {w.volumeNumber}</td>
                    <td><span class="status-pill {w.state}">{w.state}</span></td>
                    <td>{w.topCandidateTitle || 'None'}</td>
                    <td>{formatLastChecked(w.lastCheckedAt)}</td>
                    <td>
                      <button
                        class="btn mini subtle"
                        onclick={() => handleRefreshWatcher(w.id)}
                        disabled={refreshingWatchers[w.id]}
                      >
                        Check
                      </button>
                    </td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      {/if}
    </div>

  <!-- TAB 4: HISTORY & AUDIT -->
  {:else if activeTab === 'history'}
    <div class="tab-pane history-pane" data-testid="activity-history">
      <Notice loading={activityLoading} error={activityError} retry={loadActivityHistory} />

      {#if !activityLoading && !activityError}
        {#if activityEntries.length === 0}
          <div class="panel empty-history-panel">
            <p class="muted">No monitoring activity recorded yet.</p>
          </div>
        {:else}
          <div class="data-table-wrap">
            <table class="data-table font-small">
              <thead>
                <tr>
                  <th>Timestamp</th>
                  <th>Series</th>
                  <th>Vol</th>
                  <th>Action</th>
                  <th>Source</th>
                  <th>Details</th>
                </tr>
              </thead>
              <tbody>
                {#each activityEntries as entry (entry.id)}
                  <tr>
                    <td><span class="muted">{ago(entry.createdAt)}</span></td>
                    <td><strong>{entry.seriesTitle}</strong></td>
                    <td>Vol {entry.volumeNumber}</td>
                    <td><span class="tag">{entry.action}</span></td>
                    <td>{entry.source}</td>
                    <td>{entry.details || '—'}</td>
                  </tr>
                {/each}
              </tbody>
            </table>
          </div>
        {/if}
      {/if}
    </div>
  {/if}
</div>

{#if inspectingVolumeTarget}
  <CandidateInspectorModal
    open={true}
    mangaId={inspectingVolumeTarget.mangaId}
    volume={inspectingVolumeTarget.volume}
    onClose={() => { inspectingVolumeTarget = null; }}
  />
{/if}

<style>
  .review-results { padding: 1rem; overflow-wrap: anywhere; }
  .review-results .batch-header { display: flex; align-items: center; justify-content: space-between; gap: 1rem; }
  .review-results ul { padding-left: 1.25rem; max-height: 16rem; overflow: auto; }
  .review-results li { padding-block: .3rem; }

  .activity-page {
    max-width: var(--page-max-width, 1560px);
    margin: 0 auto;
    padding: 1.5rem var(--gutter);
  }

  .activity-header {
    border-bottom: 3px solid var(--ink);
    padding-bottom: 1rem;
    margin-bottom: 1.5rem;
  }

  .activity-title-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    margin-bottom: 1.25rem;
  }

  .title-main {
    font-size: 2rem;
    line-height: 1;
    margin: 0 0 0.4rem 0;
  }

  .title-sub {
    font-size: 0.9rem;
    color: var(--muted);
    margin: 0;
  }

  .activity-tabs {
    flex-wrap: wrap;
    display: flex;
    gap: 0.5rem;
    overflow-x: auto;
    padding-bottom: 2px;
  }

  .activity-tab-btn {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 0.55rem 1.1rem;
    border: 2px solid var(--ink);
    background: var(--surface);
    color: var(--ink);
    font-size: 0.85rem;
    font-weight: 800;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    cursor: pointer;
    box-shadow: var(--sh-3);
    transition: all 0.12s ease;
  }

  .activity-tab-btn:hover {
    transform: translate(-1px, -1px);
    box-shadow: var(--sh-4);
  }

  .activity-tab-btn.active {
    background: var(--ink);
    color: var(--paper);
  }

  .tab-badge {
    background: var(--spot);
    color: var(--ink);
    font-size: 10px;
    font-weight: 900;
    padding: 1px 6px;
    border-radius: 999px;
    border: 1px solid var(--ink);
  }

  /* Inbox Styles */
  .inbox-toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    margin-bottom: 1.25rem;
  }

  .filter-pills {
    display: flex;
    gap: 0.35rem;
    flex-wrap: wrap;
  }

  .inbox-quick-actions {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    flex-wrap: wrap;
  }

  .batch-bar {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }

  .batch-count {
    font-size: 0.85rem;
    font-weight: 700;
  }

  .series-groups-list {
    display: flex;
    flex-direction: column;
    gap: 1.5rem;
  }

  .series-group-card {
    border: 2px solid var(--ink);
    background: var(--surface);
    box-shadow: var(--sh-4);
  }

  .group-header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 1.1rem 1.25rem;
    background: var(--shade);
    border-bottom: 2px solid var(--ink);
  }

  .group-title-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.75rem;
    margin-bottom: 0.35rem;
  }

  .group-title-link {
    text-decoration: none;
    color: var(--ink);
  }

  .group-title-link:hover {
    text-decoration: underline;
  }

  .group-title {
    font-size: 1.35rem;
    margin: 0;
  }

  .next-missing-tag {
    background: var(--spot);
    color: var(--ink);
    border: 1.5px solid var(--ink);
    font-weight: 900;
    font-size: 11px;
    letter-spacing: 0.05em;
  }

  .group-meta-row {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.75rem;
    font-size: 0.82rem;
  }

  .group-meta-pill {
    color: var(--muted);
  }

  .group-meta-pill.warn {
    color: var(--status-warn, #d97706);
    font-weight: 700;
  }

  .view-series-link {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--ink);
    font-weight: 700;
    text-decoration: underline;
  }

  .proposals-container {
    padding: 1rem 1.25rem;
    display: flex;
    flex-direction: column;
    gap: 1rem;
  }

  .section-label-row {
    margin-bottom: 0.65rem;
  }

  .primary-label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: 0.8rem;
    font-weight: 800;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--status-ok, #166534);
  }

  .proposals-list {
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
  }

  .proposal-card {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.85rem;
    padding: 0.85rem 1rem;
    border: 1.5px solid var(--ink);
    background: var(--paper);
  }

  .primary-card {
    border-left: 5px solid var(--status-ok, #16a34a);
  }

  .out-of-order-card {
    border-left: 5px solid var(--status-warn, #d97706);
    opacity: 0.9;
  }

  .prop-check-col {
    display: flex;
    align-items: center;
  }

  .prop-info-col {
    flex: 1 1 350px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .prop-top-line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }

  .prop-vol {
    font-size: 1rem;
    color: var(--ink);
  }

  .provider-pill {
    font-size: 10px;
    font-weight: 800;
    padding: 1px 6px;
    border-radius: 2px;
    border: 1px solid var(--ink);
    background: var(--surface);
  }

  .score-pill {
    font-size: 10px;
    font-weight: 800;
    padding: 1px 6px;
    border-radius: 2px;
    background: var(--shade-2);
  }

  .conf-pill, .size-pill {
    font-size: 10px;
    color: var(--muted);
  }

  .prop-title {
    font-size: 0.88rem;
    font-weight: 600;
    margin: 0;
    color: var(--ink);
  }

  .prop-ordering-note {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: 0.78rem;
    color: var(--muted);
    margin: 0;
  }

  .prop-ordering-warning {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: 0.78rem;
    color: var(--status-warn, #d97706);
    font-weight: 700;
    margin: 0;
  }

  .prop-actions-col {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-wrap: wrap;
  }

  .expand-header-row {
    padding-top: 0.5rem;
    border-top: 1px solid var(--line);
  }

  .expand-toggle-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-weight: 700;
    cursor: pointer;
  }

  .other-proposals-section {
    display: flex;
    flex-direction: column;
    gap: 0.65rem;
    padding-top: 0.5rem;
    border-top: 1px solid var(--line);
  }

  .other-card {
    opacity: 0.9;
    border-left: 4px solid var(--muted);
  }

  .other-card.status-approved {
    border-left-color: var(--status-ok, #16a34a);
  }

  .other-card.status-rejected {
    border-left-color: var(--status-bad, #dc2626);
  }

  .other-card.status-skipped {
    border-left-color: var(--status-warn, #d97706);
  }

  .prop-status-reason {
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: 0.78rem;
    color: var(--muted);
    margin: 0;
  }

  .empty-inbox-panel {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.75rem;
    padding: 3rem 1rem;
    text-align: center;
  }

  /* Watchers Tab Styles */
  .watchers-stat-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
    gap: 0.75rem;
    margin-bottom: 1.25rem;
  }

  .table-toolbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    margin-bottom: 1rem;
  }

  .toolbar-left {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.75rem;
    flex: 1;
  }

  .search-field {
    min-width: 220px;
  }

  .view-toggle {
    display: inline-flex;
    gap: 4px;
  }

  .watchers-series-list {
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
  }

  .watcher-series-card {
    border: 2px solid var(--ink);
    background: var(--surface);
  }

  .wsc-header {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.75rem;
    padding: 0.85rem 1rem;
    cursor: pointer;
  }

  .wsc-header:hover {
    background: var(--shade);
  }

  .wsc-title-col {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .wsc-title {
    font-size: 1.05rem;
    color: var(--ink);
  }

  .wsc-stats {
    font-size: 0.8rem;
    color: var(--muted);
  }

  .wsc-volumes-table-wrap {
    border-top: 1.5px solid var(--ink);
    overflow-x: auto;
  }

  .data-table-wrap {
    border: 2px solid var(--ink);
    overflow-x: auto;
    background: var(--surface);
  }

  .data-table {
    width: 100%;
    border-collapse: collapse;
    font-size: 0.82rem;
  }

  .data-table th, .data-table td {
    padding: 8px 12px;
    border-bottom: 1px solid var(--line);
    text-align: left;
  }

  .data-table th {
    background: var(--shade);
    font-weight: 800;
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }

  .status-pill {
    display: inline-block;
    padding: 1px 6px;
    border-radius: 999px;
    font-size: 10px;
    font-weight: 800;
    border: 1px solid var(--ink);
  }

  .status-pill.ELIGIBLE_CANDIDATE_FOUND {
    background: var(--spot);
    color: var(--ink);
  }

  .status-pill.OWNED {
    background: #dcfce7;
    color: #166534;
  }

  .status-pill.RELEASED_AWAITING_PROVIDER {
    background: #fef3c7;
    color: #92400e;
  }

  .danger-text {
    color: var(--status-error, #c62828);
  }

  /* Automation Overview Grid (M14) */
  .automation-overview-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
    gap: 0.75rem;
    margin-bottom: 1.25rem;
  }

  .ov-card {
    background: var(--surface);
    border: 2px solid var(--ink);
    padding: 0.65rem 0.85rem;
    box-shadow: var(--sh-2);
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .ov-card.highlight {
    border-color: var(--accent);
  }

  .ov-card.warn {
    border-color: var(--status-warn, #d97706);
  }

  .ov-card.active {
    border-color: #16a34a;
  }

  .ov-label {
    font-size: 0.68rem;
    font-weight: 700;
    letter-spacing: 0.05em;
    color: var(--muted);
  }

  .ov-val {
    font-size: 1.15rem;
    font-weight: 800;
    color: var(--ink);
    line-height: 1.2;
  }

  .ov-sub {
    font-size: 0.72rem;
    color: var(--muted);
  }

  .ov-mode-badge {
    font-size: 0.78rem;
    font-weight: 700;
    padding: 2px 6px;
    background: var(--surface-2);
    border-radius: var(--radius-sm);
  }

  .ov-card-providers {
    grid-column: span 1;
  }

  .ov-providers {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: 2px;
  }

  .ov-prov-chip {
    font-size: 0.7rem;
    font-weight: 600;
    padding: 1px 6px;
    border-radius: var(--radius-pill);
    background: var(--surface-2);
    border: 1px solid var(--border);
  }

  .ov-prov-chip.healthy {
    background: rgba(34, 197, 94, 0.15);
    color: #15803d;
    border-color: rgba(34, 197, 94, 0.4);
  }

  .ov-prov-chip.unconf {
    background: rgba(245, 158, 11, 0.15);
    color: #b45309;
    border-color: rgba(245, 158, 11, 0.4);
  }

  .ov-prov-chip.dis {
    opacity: 0.6;
  }
</style>
