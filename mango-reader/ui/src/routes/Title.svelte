<script lang="ts">
  import AcquisitionDialog from "../lib/AcquisitionDialog.svelte";
  import SeriesSummaryCard from "../lib/SeriesSummaryCard.svelte";
  import VolumeRow from "../lib/VolumeRow.svelte";
  import TitleDiagnosticsModal from "../lib/TitleDiagnosticsModal.svelte";
  import CandidateInspectorModal from "../lib/CandidateInspectorModal.svelte";
  import VolumeManager from "../lib/VolumeManager.svelte";
  import {
    resolveSeriesSummary,
    resolveVolumePresentation,
    type VolumePresentation,
    type SeriesSummary,
  } from "../lib/volumeStatus";
  import type { ImportBook } from "../lib/importReview";
  import type { PipelineEvent, Queue, Queued } from "../lib/api";
  let unifiedAcquisition = $state<{release:string;mode: "missing"|"complete"|"specific"} | null>(null);
  import { onDestroy } from 'svelte';
  import {
    get,
    message,
    send,
    getTitleAcquisitionReleases,
    getTitleProfile,
    setTitleProfile,
    getAcquisitionProfiles,
    getTitleMissingContent,
    getTitleExecutions,
    getAcquisitionExecution,
    cancelExecution,
    retryExecution,
    getMangaFollow,
    followManga,
    unfollowManga,
    getMangaReconciliation,
    reconcileManga,
    getMangaLibraryState,
    type CanonicalLibraryReleasesSummary,
    getMangaOpenTome,
    remapMangaOpenTome,
    type OpenTomeSeriesSchedule,
    getTitleReleases,
    postTitleReleasesRefresh,
    type TitleReleaseScheduleDto,
    getMangaReleaseDiscovery,
    checkMangaReleaseDiscovery,
    retryReleaseDiscoveryTarget,
    type ReleaseDiscoveryTarget,
    getSeriesDiscovery,
    discoverVolumeCandidates,
    discoverAllMissingCandidates,
    acquireMangaVolumeCandidate,
    type ApproveCandidateRequest,
    type VolumeDiscoveryResult,
    type DiscoveredCandidate,
    type ReconciliationSummary,
    type AcquisitionProfile,
    type MissingContentSummary,
    type AcquisitionPlan,
    type AcquisitionPlanItem,
    type AcquisitionExecution,
    type AcquisitionExecutionItem,
    type ExecutionStatus,
    type ExecutionItemStatus,
    type AcquisitionCandidate,
    type AcquisitionRelease,
    type CollectionInspection,
    type Category,
    type Chapter,
    type OwnershipStatus,
    type Title,
    type TitleOwnership,
    convertToCatalogTitle,
    revertToSourceTitle,
    detachReadingSource,
    attachSourceToCatalog,
    detachSourceFromCatalog,
    putMangaAutoAcquire,
    linkMangaBaka,
  } from '../lib/api';
  import { confirm } from '../lib/confirm.svelte';
  import Cover from '../lib/Cover.svelte';
  import Icon from '../lib/Icon.svelte';
  import { keep, recall } from '../lib/keep';
  import Notice from '../lib/Notice.svelte';
  import { pref, setPref } from '../lib/prefs.svelte';
  import { back, go } from '../lib/router.svelte';
  import { toast } from '../lib/toast.svelte';
  import Tracking from '../lib/Tracking.svelte';
  import { ago, chapterShort, formatBytes, langName, parseVolume, volumeHeading, STATUS } from '../lib/util';

  const WEEK = 7 * 86400;

  type Sort = 'source' | 'number' | 'date';
  type View = { sort: Sort; down: boolean; volumes: boolean };

  const SORTS: [Sort, string][] = [
    ['source', 'Source order'],
    ['number', 'Number'],
    ['date', 'Date'],
  ];
  const DEFAULT: View = { sort: 'source', down: true, volumes: false };

  type Show = 'all' | 'unread' | 'downloaded' | 'bookmarked';

  const SHOWS: [Show, string][] = [
    ['all', 'All chapters'],
    ['unread', 'Unread'],
    ['downloaded', 'Downloaded'],
    ['bookmarked', 'Bookmarked'],
  ];

  let { id }: { id: number } = $props();

  /** The title last open, if it is this one: come back to from the reader, it shows at once. */
  function before(): Title | null {
    const was = recall<Title>('title');
    return was?.id === id ? was : null;
  }

  let title = $state<Title | null>(before());
  let loading = $state(true);
  let error = $state<string | null>(null);
  // A failed refresh keeps what is on screen and says so, instead of replacing it.
  let refreshing = $state(false);
  let refreshError = $state<string | null>(null);
  let menu = $state(false);
  let wholeText = $state(false);
  let filters = $state(false);
  // The chapter whose own menu is open.
  let opened = $state<number | null>(null);
  // What the list is narrowed to lasts as long as the page: the next title opened shows whole.
  let show = $state<Show>('all');
  // Selected uploader filter: '' means All, '__unknown__' means chapters with no uploader/scanlator,
  // or a specific scanlator/uploader string.
  function initialUploader(): string {
    return recall<string>(`title.${id}.uploader`) ?? '';
  }
  let uploader = $state(initialUploader());

  $effect(() => {
    // Whenever the title id changes, recall that title's uploader preference
    uploader = recall<string>(`title.${id}.uploader`) ?? '';
  });

  function setUploader(val: string) {
    uploader = val;
    keep(`title.${id}.uploader`, val);
  }

  let ownership = $state<TitleOwnership | null>(null);
  let refreshingOwnership = $state(false);
  let showOwnershipDetails = $state(false);
  let missingContent = $state<MissingContentSummary | null>(null);
  let loadingMissing = $state(false);
  let isFollowed = $state(false);
  let togglingFollow = $state(false);
  let reconciliation = $state<ReconciliationSummary | null>(null);
  let libraryState = $state<CanonicalLibraryReleasesSummary | null>(null);
  let reconciling = $state(false);
  let openTomeSchedule = $state<OpenTomeSeriesSchedule | null>(null);
  let openTomeLoading = $state(false);
  let releaseSchedule = $state<TitleReleaseScheduleDto | null>(null);
  let refreshingReleases = $state(false);
  let showAllUpcoming = $state(false);
  let showRecentHistory = $state(false);
  let releaseDiscoveryTargets = $state<ReleaseDiscoveryTarget[]>([]);
  let seriesDiscovery = $state<Map<number, VolumeDiscoveryResult>>(new Map());
  let discoveringVolume = $state<number | null>(null);
  let discoveringAll = $state(false);
  let expandedCandidates = $state<Set<number>>(new Set());
  let acquiringCandidates = $state<Set<string>>(new Set());
  let showDiagnosticsModal = $state(false);
  let inspectingCandidateVolume = $state<number | null>(null);

  const chapters = $derived(title?.chapters ?? []);
  const unread = $derived(chapters.filter((c) => !c.read).length);
  const saved = $derived(chapters.filter((c) => c.downloaded).length);
  const hasVolumes = $derived(
    chapters.some((c) => (c.volume !== undefined && c.volume !== null) || parseVolume(c.name) !== null) ||
    Boolean(ownership?.volumes && ownership.volumes.length > 0) ||
    Boolean(missingContent?.totalKnownVolumes)
  );
  // The order is kept for every title, on the server like the library's.
  // When trustworthy volumes exist, default to volume view unless user explicitly chose otherwise.
  // For chapter-only/manhwa titles without volume metadata, never force volume grouping.
  const savedView = $derived(pref<Partial<View>>('title.view', {}));
  const view = $derived<View>({
    sort: savedView.sort ?? 'source',
    down: savedView.down ?? true,
    volumes: hasVolumes && (savedView.volumes !== undefined ? savedView.volumes : true),
  });

  const hasUnknown = $derived(chapters.some((c) => !c.scanlator?.trim()));
  const namedGroups = $derived(
    [...new Set(chapters.map((c) => c.scanlator?.trim() ?? '').filter(Boolean))].sort((a, b) => a.localeCompare(b))
  );
  // Show uploader filter when there are multiple uploaders or a named uploader mixed with unknown releases
  const hasMultipleUploaders = $derived(namedGroups.length > 1 || (namedGroups.length >= 1 && hasUnknown));

  // If a refresh took away the selected uploader, safely fall back to ''
  const currentUploader = $derived(
    uploader && (uploader === '__unknown__' ? hasUnknown : namedGroups.includes(uploader)) ? uploader : ''
  );

  type UploaderChoice = { value: string; label: string };
  const uploaderChoices = $derived.by<UploaderChoice[]>(() => {
    const list: UploaderChoice[] = [{ value: '', label: 'All' }];
    for (const g of namedGroups) {
      list.push({ value: g, label: g });
    }
    if (hasUnknown && namedGroups.length > 0) {
      list.push({ value: '__unknown__', label: 'Unknown' });
    }
    return list;
  });

  const filtering = $derived(show !== 'all' || currentUploader !== '');
  const listed = $derived.by(() => {
    const shown: Record<Show, (c: Chapter) => boolean> = { all: () => true, unread: (c) => !c.read, downloaded: (c) => c.downloaded, bookmarked: (c) => c.bookmark };
    const list = chapters.filter((c) => {
      if (!shown[show](c)) return false;
      if (!currentUploader) return true;
      if (currentUploader === '__unknown__') return !c.scanlator?.trim();
      return c.scanlator?.trim() === currentUploader;
    });
    // Sources list the newest first, and so does every order here until it is turned round.
    if (view.sort !== 'source') {
      const key = view.sort === 'number' ? (c: Chapter) => c.number : (c: Chapter) => c.dateUpload || c.fetchedAt * 1000;
      list.sort((a, b) => key(b) - key(a));
    }
    return view.down ? list : list.reverse();
  });
  const filteredUnread = $derived(listed.filter((c) => !c.read && !c.downloaded));

  function updateCandidateStatusesFromOwnership(own: TitleOwnership | null) {
    if (!own || !nyaaReleases.length) return;
    for (const cand of nyaaReleases) {
      if (cand.release.releaseUnit.type === 'volume') {
        const vNum = cand.release.releaseUnit.value;
        const vOwn = own.volumes?.find((v) => Math.abs(v.volume - vNum) < 0.001);
        if (vOwn) {
          cand.ownershipStatus = vOwn.status;
        } else if (cand.ownershipStatus === 'acquiring') {
          cand.ownershipStatus = 'available';
        }
      } else if (cand.release.releaseUnit.type === 'chapter') {
        const cNum = cand.release.releaseUnit.value;
        const cOwn = own.chapters?.find((c) => Math.abs(c.chapter - cNum) < 0.001);
        if (cOwn) {
          cand.ownershipStatus = cOwn.status;
        } else if (cand.ownershipStatus === 'acquiring') {
          cand.ownershipStatus = 'available';
        }
      }
    }
  }

  async function loadOwnership() {
    try {
      ownership = await get<TitleOwnership>(`/manga/${id}/ownership`);
      updateCandidateStatusesFromOwnership(ownership);
      loadMissingAndProfile();
      loadTitleAcquisitions();
      loadFollowAndReconciliation();
    } catch {
      ownership = null;
    }
  }

  async function loadFollowAndReconciliation() {
    try {
      const fol = await getMangaFollow(id);
      isFollowed = fol.followed;
    } catch {
      isFollowed = false;
    }
    try {
      reconciliation = await getMangaReconciliation(id);
    } catch {
      reconciliation = null;
    }
    try {
      libraryState = await getMangaLibraryState(id);
    } catch {
      libraryState = null;
    }
    try {
      openTomeSchedule = await getMangaOpenTome(id);
    } catch {
      openTomeSchedule = null;
    }
    try {
      releaseSchedule = await getTitleReleases(id);
    } catch {
      releaseSchedule = null;
    }
    try {
      releaseDiscoveryTargets = await getMangaReleaseDiscovery(id);
    } catch {
      releaseDiscoveryTargets = [];
    }
    loadDiscovery();
  }

  async function handleRefreshReleases() {
    if (refreshingReleases) return;
    refreshingReleases = true;
    try {
      releaseSchedule = await postTitleReleasesRefresh(id);
      openTomeSchedule = await getMangaOpenTome(id);
      toast.success('Release schedule and dates refreshed');
    } catch (e: any) {
      toast.error(message(e) || 'Failed to refresh release schedule');
    } finally {
      refreshingReleases = false;
    }
  }

  async function handleOpenTomeRemap(action: 'confirm' | 'reject' | 'auto') {
    if (!openTomeSchedule) return;
    openTomeLoading = true;
    try {
      await remapMangaOpenTome(id, openTomeSchedule.workId, action);
      openTomeSchedule = await getMangaOpenTome(id);
      try {
        releaseSchedule = await getTitleReleases(id);
      } catch {
        releaseSchedule = null;
      }
      toast.success(action === 'reject' ? 'OpenTome mapping rejected' : action === 'auto' ? 'Reset to automatic matching' : 'OpenTome mapping confirmed');
    } catch {
      toast.error('Failed to update OpenTome mapping');
    } finally {
      openTomeLoading = false;
    }
  }

  async function loadDiscovery() {
    try {
      const list = await getSeriesDiscovery(id);
      const map = new Map<number, VolumeDiscoveryResult>();
      for (const item of list) {
        map.set(item.volumeNumber, item);
      }
      seriesDiscovery = map;
    } catch {
      seriesDiscovery = new Map();
    }
  }

  async function findReleasesForVolume(vol: number) {
    if (discoveringVolume !== null) return;
    discoveringVolume = vol;
    try {
      const res = await discoverVolumeCandidates(id, vol);
      const updated = new Map(seriesDiscovery);
      updated.set(vol, res);
      seriesDiscovery = updated;
      if (res.candidateCount > 0) {
        toast.success(`Found ${res.candidateCount} release candidate(s) for Volume ${vol}`);
        const updatedExp = new Set(expandedCandidates);
        updatedExp.add(vol);
        expandedCandidates = updatedExp;
      } else {
        toast.info(`No release candidates found for Volume ${vol}`);
      }
    } catch (e) {
      toast.error(`Discovery failed: ${message(e)}`);
    } finally {
      discoveringVolume = null;
    }
  }

  async function findAllMissingReleases() {
    if (discoveringAll) return;
    discoveringAll = true;
    try {
      const summary = await discoverAllMissingCandidates(id);
      const updated = new Map(seriesDiscovery);
      const updatedExp = new Set(expandedCandidates);
      for (const res of summary.results) {
        updated.set(res.volumeNumber, res);
        if (res.candidateCount > 0) {
          updatedExp.add(res.volumeNumber);
        }
      }
      seriesDiscovery = updated;
      expandedCandidates = updatedExp;
      toast.success(
        `Discovered releases for ${summary.discoveredVolumesCount} of ${summary.missingVolumesCount} missing volume(s)`
      );
    } catch (e) {
      toast.error(`Discovery failed: ${message(e)}`);
    } finally {
      discoveringAll = false;
    }
  }

  function toggleExpandedCandidates(vol: number) {
    const updated = new Set(expandedCandidates);
    if (updated.has(vol)) {
      updated.delete(vol);
    } else {
      updated.add(vol);
    }
    expandedCandidates = updated;
  }

  async function handleAcquireCandidate(volume: number, cand: DiscoveredCandidate) {
    if (acquiringCandidates.has(cand.candidateId)) return;

    if (cand.provider === 'madokami') {
      toast.info('Madokami releases are discovery-only and cannot be acquired directly.');
      return;
    }

    if (cand.matchType === 'rejected') {
      toast.error('Rejected candidates cannot be acquired.');
      return;
    }

    const req: ApproveCandidateRequest = {};

    if (cand.matchType === 'possible_match') {
      const ok = await confirm({
        title: 'Review Required for Possible Match',
        message: `"${cand.title || cand.rawTitle}" is marked as a possible match rather than an exact match for Volume ${volume}. Are you sure you want to acquire this candidate?`,
        confirmText: 'Acquire Candidate',
        danger: false,
      });
      if (!ok) return;
      req.confirmReview = true;
    } else if (cand.matchType === 'volume_range_containing_target') {
      const ok = await confirm({
        title: 'Multi-Volume Range Release',
        message: `"${cand.title || cand.rawTitle}" covers a range of volumes containing Volume ${volume}. Any volumes you already own will be protected and not republished. Proceed with acquisition?`,
        confirmText: 'Acquire Range',
        danger: false,
      });
      if (!ok) return;
      req.confirmRange = true;
    } else if (cand.matchType === 'series_pack') {
      const ok = await confirm({
        title: 'Series Pack Release',
        message: `"${cand.title || cand.rawTitle}" contains multiple volumes or an entire series pack. Any volumes you already own will be protected and not republished. Proceed with acquisition?`,
        confirmText: 'Acquire Series Pack',
        danger: false,
      });
      if (!ok) return;
      req.confirmPack = true;
    }

    const nextSet = new Set(acquiringCandidates);
    nextSet.add(cand.candidateId);
    acquiringCandidates = nextSet;

    try {
      const res = await acquireMangaVolumeCandidate(id, volume, cand.candidateId, req);
      if (res.alreadyOwned) {
        toast.info(res.message || `Volume ${volume} is already owned in Komga library`);
        await refreshOwnership();
      } else if (res.alreadyAcquiring) {
        toast.info(res.message || `Volume ${volume} is already actively being acquired`);
        await Promise.all([loadTitleAcquisitions(), loadTitleExecutions()]);
      } else {
        toast.success(res.message || `Acquisition queued for Volume ${volume}`);
        await Promise.all([
          loadTitleAcquisitions(),
          loadTitleExecutions(),
          loadMissingAndProfile(),
          refreshOwnership(),
          load(),
        ]);
      }
    } catch (e) {
      toast.error(`Acquisition failed: ${message(e)}`);
    } finally {
      const resetSet = new Set(acquiringCandidates);
      resetSet.delete(cand.candidateId);
      acquiringCandidates = resetSet;
    }
  }

  async function toggleFollow() {
    if (togglingFollow) return;
    togglingFollow = true;
    try {
      if (isFollowed) {
        await unfollowManga(id);
        isFollowed = false;
        toast.success(`Unfollowed "${title?.title}"`);
      } else {
        await followManga(id);
        isFollowed = true;
        toast.success(`Following "${title?.title}"`);
      }
    } catch (e) {
      toast.error(`Follow update failed: ${message(e)}`);
    } finally {
      togglingFollow = false;
    }
  }

  async function runReconcile() {
    if (reconciling) return;
    reconciling = true;
    try {
      reconciliation = await reconcileManga(id);
      try {
        libraryState = await getMangaLibraryState(id);
      } catch {}
      toast.success(reconciliation.displayStatus);
    } catch (e) {
      toast.error(`Reconciliation failed: ${message(e)}`);
    } finally {
      reconciling = false;
    }
  }

  async function promptLinkMangaBaka() {
    const input = window.prompt('Enter MangaBaka Series ID or URL (e.g. 3251 or https://mangabaka.com/series/3251):');
    if (!input || !input.trim()) return;
    reconciling = true;
    try {
      reconciliation = await linkMangaBaka(id, input.trim());
      try {
        libraryState = await getMangaLibraryState(id);
      } catch {}
      toast.success(reconciliation.displayStatus || 'Linked to MangaBaka series');
    } catch (e) {
      toast.error(`Failed to link MangaBaka: ${message(e)}`);
    } finally {
      reconciling = false;
    }
  }

  async function refreshOwnership() {
    refreshingOwnership = true;
    try {
      ownership = await send<TitleOwnership>('POST', `/manga/${id}/refresh-ownership`);
      try {
        libraryState = await getMangaLibraryState(id);
      } catch {}
      updateCandidateStatusesFromOwnership(ownership);
      loadMissingAndProfile();
      loadTitleAcquisitions();
      toast.success('Ownership refreshed from Komga');
    } catch (e) {
      toast.error(`Ownership refresh failed: ${message(e)}`);
    } finally {
      refreshingOwnership = false;
    }
  }

  function handleReviewRelease() {
    const target = releaseDiscoveryTargets.find((t) => t.status === 'candidate_available');
    let targetVol = target?.volumeNumber;

    if (targetVol === undefined || targetVol === null) {
      for (const [vol, disc] of seriesDiscovery.entries()) {
        if (disc.candidateCount > 0) {
          targetVol = vol;
          break;
        }
      }
    }

    if (targetVol !== undefined && targetVol !== null) {
      const updatedExp = new Set(expandedCandidates);
      updatedExp.add(targetVol);
      expandedCandidates = updatedExp;

      setTimeout(() => {
        const el = document.getElementById(`volume-${targetVol}`);
        if (el) {
          el.scrollIntoView({ behavior: 'smooth', block: 'center' });
        }
      }, 50);
    }
  }

  async function handleRetryMetadata() {
    if (!title) return;
    try {
      await act('POST', `/manga/${title.id}/retry-metadata`);
      toast.success('Triggered series metadata retry');
      loadOwnership();
    } catch (e) {
      toast.error(`Retry metadata failed: ${message(e)}`);
    }
  }

  async function handleCheckReleaseDiscovery() {
    try {
      const targets = await checkMangaReleaseDiscovery(id);
      releaseDiscoveryTargets = targets;
      toast.success(`Evaluated ${targets.length} release discovery target(s)`);
      loadDiscovery();
    } catch (e) {
      toast.error(`Release discovery check failed: ${message(e)}`);
    }
  }

  async function handleToggleAutoAcquire() {
    if (!title) return;
    const nextVal = !title.autoAcquire;
    if (nextVal) {
      const ok = await confirm({
        title: 'Enable Auto-Acquisition for this Title?',
        message: `Enable automatic acquisition for new physical releases of "${title.title}"? Only future releases published after today will qualify. Existing missing volumes must be acquired manually.`,
        confirmText: 'Enable Auto-Acquire',
      });
      if (!ok) return;
    }
    try {
      const res = await putMangaAutoAcquire(title.id, nextVal);
      title.autoAcquire = res.enabled;
      title.autoAcquireActivatedAt = res.activatedAt;
      toast.success(res.enabled ? 'Auto-acquire enabled for this title' : 'Auto-acquire disabled for this title');
    } catch (e) {
      toast.error(`Failed to update auto-acquire: ${message(e)}`);
    }
  }

  // ---------- Missing Content & Acquisition Planning ----------
  let currentProfile = $state<AcquisitionProfile | null>(null);
  let availableProfiles = $state<AcquisitionProfile[]>([]);

  // Execution state
  let titleExecutions = $state<AcquisitionExecution[]>([]);
  let activeExecution = $state<AcquisitionExecution | null>(null);
  let executionModalOpen = $state(false);
  let executionActionLoading = $state(false);
  let executionPollTimer: any = null;
  let showExecutionHistory = $state(false);

  // Active downloads and candidate items for this title
  let titleDownloads = $state<Queued[]>([]);
  let titleCandidates = $state<ImportBook[]>([]);
  let titleEvents = $state<PipelineEvent[]>([]);

  async function loadTitleAcquisitions() {
    try {
      const [freshQueue, freshEvents, freshImports] = await Promise.all([
        get<Queue>('/downloads').catch(() => null),
        get<PipelineEvent[]>('/pipeline/events').catch(() => []),
        get<ImportBook[]>('/imports').catch(() => []),
      ]);
      if (freshQueue?.queue) {
        titleDownloads = freshQueue.queue.filter(
          (q) => q.mangaId === id || (title && q.title.toLowerCase() === title.title.toLowerCase())
        );
      }
      if (freshEvents) {
        titleEvents = freshEvents.filter(
          (e) => title && e.series.toLowerCase() === title.title.toLowerCase()
        );
      }
      if (freshImports) {
        titleCandidates = freshImports.filter(
          (c) => title && c.series.toLowerCase() === title.title.toLowerCase()
        );
      }
    } catch {
      // ignore
    }
  }

  async function act(method: string, path: string, body?: unknown) {
    try {
      await send(method, path, body);
      toast.success('Action submitted');
      await Promise.all([loadTitleAcquisitions(), refreshOwnership()]);
    } catch (e) {
      toast.error(message(e));
    }
  }

  onDestroy(() => {
    if (executionPollTimer) {
      clearInterval(executionPollTimer);
      executionPollTimer = null;
    }
  });

  async function loadTitleExecutions() {
    try {
      titleExecutions = await getTitleExecutions(id);
    } catch (e) {
      // ignore
    }
  }

  async function refreshActiveExecution() {
    if (!activeExecution) return;
    try {
      const updated = await getAcquisitionExecution(activeExecution.id);
      activeExecution = updated;
      loadTitleExecutions();
      if (['COMPLETED', 'CANCELLED', 'STALE'].includes(updated.status)) {
        if (executionPollTimer) {
          clearInterval(executionPollTimer);
          executionPollTimer = null;
        }
      }
    } catch (e) {
      // ignore
    }
  }

  async function handleCancelExecution(executionId: string) {
    const ok = await confirm({
      title: 'Cancel Execution',
      message: 'Are you sure you want to cancel this acquisition execution? In-flight downloads will be safely stopped, and any published units will be preserved.',
      confirmText: 'Cancel Execution',
      danger: true,
    });
    if (!ok) return;

    executionActionLoading = true;
    try {
      const cancelled = await cancelExecution(executionId, 'User requested cancellation');
      activeExecution = cancelled;
      toast.success('Execution cancelled');
      loadTitleExecutions();
    } catch (e) {
      toast.error(message(e));
    } finally {
      executionActionLoading = false;
    }
  }

  async function handleRetryExecution(executionId: string) {
    executionActionLoading = true;
    try {
      const retried = await retryExecution(executionId);
      activeExecution = retried;
      toast.success('Retrying failed execution items');
      loadTitleExecutions();
      if (executionPollTimer) clearInterval(executionPollTimer);
      executionPollTimer = setInterval(refreshActiveExecution, 2000);
    } catch (e) {
      toast.error(message(e));
    } finally {
      executionActionLoading = false;
    }
  }

  async function loadMissingAndProfile() {
    loadingMissing = true;
    try {
      const [miss, prof, allProfs] = await Promise.all([
        getTitleMissingContent(id).catch(() => null),
        getTitleProfile(id).catch(() => null),
        getAcquisitionProfiles().catch(() => []),
      ]);
      missingContent = miss;
      currentProfile = prof;
      availableProfiles = allProfs;
      loadTitleExecutions();
    } finally {
      loadingMissing = false;
    }
  }

  async function handleProfileChange(newProfileId: string) {
    try {
      const updated = await setTitleProfile(id, newProfileId || null);
      currentProfile = updated;
      toast.success(`Acquisition profile set to "${updated.name}"`);
    } catch (e) {
      toast.error(message(e));
    }
  }

  async function openPlanModal(_dryRun = true) { unifiedAcquisition = {release:'',mode:'missing'}; }
  const ownedVolumeNumbers = $derived.by<number[]>(() => {
    const set = new Set<number>();
    if (ownership?.volumes) {
      for (const v of ownership.volumes) {
        if (v.status === 'owned') set.add(Math.round(v.volume));
      }
    }
    if (reconciliation?.ownedVolumes) {
      for (const v of reconciliation.ownedVolumes) set.add(Math.round(v));
    }
    if (libraryState?.ownedVolumes) {
      for (const v of libraryState.ownedVolumes) set.add(Math.round(v));
    }
    return Array.from(set).sort((a, b) => a - b);
  });

  const missingVolumeNumbers = $derived.by<number[]>(() => {
    if (libraryState?.missingReleasedVolumes && libraryState.missingReleasedVolumes.length > 0) {
      return libraryState.missingReleasedVolumes.map((v) => Math.round(v)).sort((a, b) => a - b);
    }
    if (reconciliation?.missingVolumes && reconciliation.missingVolumes.length > 0) {
      return reconciliation.missingVolumes.map((v) => Math.round(v)).sort((a, b) => a - b);
    }
    const total =
      libraryState?.releasedVolumesCount ??
      reconciliation?.totalOfficialVolumes ??
      ownership?.summary?.totalSourceVolumes;
    if (!total || total <= 0) return [];
    const ownedSet = new Set(ownedVolumeNumbers);
    const missing: number[] = [];
    for (let i = 1; i <= total; i++) {
      if (!ownedSet.has(i)) missing.push(i);
    }
    return missing;
  });

  // ---------- Nyaa Release Discovery & TorBox Acquisition ----------
  let nyaaReleases = $state<AcquisitionCandidate[]>([]);
  let loadingNyaa = $state(false);
  let nyaaError = $state<string | null>(null);
  let showNyaa = $state(false);
  let acquiringReleases = $state<Record<string, boolean>>({});

  // Filter & sort state
  let filterType = $state('all');
  let filterOwnership = $state('all');
  let filterUploader = $state('all');
  let filterSeeders = $state(0);
  let sortBy = $state('smart');
  let targetedUnit = $state<{ type: string; number: number } | null>(null);
  let expandedScoreBreakdown = $state<Record<string, boolean>>({});

  const discoveredUploaders = $derived.by(() => {
    const set = new Set<string>();
    for (const cand of nyaaReleases) {
      if (cand.release.uploader) {
        set.add(cand.release.uploader);
      }
    }
    return Array.from(set).sort();
  });

  async function searchNyaa(unitType?: string, unitNumber?: number) {
    showNyaa = true;
    loadingNyaa = true;
    nyaaError = null;
    if (unitType && unitNumber !== undefined) {
      targetedUnit = { type: unitType, number: unitNumber };
    }
    toast.info('Searching Nyaa releases...');
    setTimeout(() => {
      document.getElementById('nyaa-discovery-card')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    }, 60);
    try {
      nyaaReleases = await getTitleAcquisitionReleases(id, {
        unitType: targetedUnit?.type,
        unitNumber: targetedUnit?.number,
        sort: sortBy,
        filterType: filterType !== 'all' ? filterType : undefined,
        filterOwnership: filterOwnership !== 'all' ? filterOwnership : undefined,
        filterUploader: filterUploader !== 'all' ? filterUploader : undefined,
        minSeeders: filterSeeders > 0 ? filterSeeders : undefined,
      });
      if (nyaaReleases.length === 0) {
        toast.info('No matching manga literature releases found on Nyaa');
      }
    } catch (e) {
      nyaaError = message(e);
      toast.error(nyaaError);
    } finally {
      loadingNyaa = false;
    }
  }

  function clearTargetedUnit() {
    targetedUnit = null;
    searchNyaa();
  }

  async function acquireCandidate(cand: AcquisitionCandidate) { unifiedAcquisition = {release:cand.release.sourceItemId,mode:'complete'}; }
  function formatVolumeRanges(nums: number[]): string {
    if (!nums.length) return 'None';
    const sorted = [...nums].sort((a, b) => a - b);
    const ranges: string[] = [];
    let start = sorted[0];
    let end = sorted[0];
    for (let i = 1; i < sorted.length; i++) {
      if (sorted[i] === end + 1) {
        end = sorted[i];
      } else {
        ranges.push(start === end ? `v${start}` : `v${start}–${end}`);
        start = end = sorted[i];
      }
    }
    ranges.push(start === end ? `v${start}` : `v${start}–${end}`);
    return ranges.join(', ');
  }

  type VolumeGroup = {
    volume: number | null;
    label: string;
    chapters: Chapter[];
    downloadedCount: number;
    missingCount: number;
    isFullyDownloaded: boolean;
    isPartiallyDownloaded: boolean;
    isBusy: boolean;
    ownershipStatus: OwnershipStatus | null;
    ownedBookName: string | null;
    error: string | null;
    presentation: VolumePresentation | null;
  };
  const volumeGroups = $derived.by<VolumeGroup[]>(() => {
    if (!view.volumes) {
      const downloadedCount = listed.filter((c) => c.downloaded).length;
      const missingCount = listed.filter((c) => !c.downloaded).length;
      return [{
        volume: null,
        label: '',
        chapters: listed,
        downloadedCount,
        missingCount,
        isFullyDownloaded: listed.length > 0 && missingCount === 0,
        isPartiallyDownloaded: downloadedCount > 0 && missingCount > 0,
        isBusy: listed.some((c) => busyChapter[c.id]),
        ownershipStatus: null,
        ownedBookName: null,
        error: null,
        presentation: null,
      }];
    }
    const map = new Map<number | null, Chapter[]>();
    for (const c of listed) {
      const vol = c.volume !== undefined && c.volume !== null ? c.volume : parseVolume(c.name);
      const list = map.get(vol) ?? [];
      list.push(c);
      map.set(vol, list);
    }
    // Also include known volumes from Komga ownership, reconciliation, or library state
    if (ownership?.volumes) {
      for (const v of ownership.volumes) {
        if (!map.has(v.volume)) map.set(v.volume, []);
      }
    }
    if (reconciliation?.ownedVolumes) {
      for (const v of reconciliation.ownedVolumes) {
        if (!map.has(v)) map.set(v, []);
      }
    }
    if (reconciliation?.missingVolumes) {
      for (const v of reconciliation.missingVolumes) {
        if (!map.has(v)) map.set(v, []);
      }
    }
    if (reconciliation?.totalOfficialVolumes) {
      for (let i = 1; i <= reconciliation.totalOfficialVolumes; i++) {
        if (!map.has(i)) map.set(i, []);
      }
    }
    if (libraryState?.releasedVolumes) {
      for (const v of libraryState.releasedVolumes) {
        if (!map.has(v)) map.set(v, []);
      }
    }
    if (libraryState?.ownedVolumes) {
      for (const v of libraryState.ownedVolumes) {
        if (!map.has(v)) map.set(v, []);
      }
    }
    if (missingContent?.missingVolumes) {
      for (const v of missingContent.missingVolumes) {
        if (!map.has(v)) map.set(v, []);
      }
    }
    if (missingContent?.ownedVolumes) {
      for (const v of missingContent.ownedVolumes) {
        if (!map.has(v)) map.set(v, []);
      }
    }
    if (ownership?.summary?.totalSourceVolumes) {
      for (let i = 1; i <= ownership.summary.totalSourceVolumes; i++) {
        if (!map.has(i)) map.set(i, []);
      }
    }
    const entries = Array.from(map.entries());
    entries.sort(([a], [b]) => {
      if (a === null) return 1;
      if (b === null) return -1;
      return view.down ? b - a : a - b;
    });
    return entries.map(([vol, chs]) => {
      const downloadedCount = chs.filter((c) => c.downloaded).length;
      const missingCount = chs.filter((c) => !c.downloaded).length;
      const volOwnership = vol !== null ? ownership?.volumes?.find((v) => Math.abs(v.volume - vol) < 0.001) : null;
      const volQueued = vol !== null ? titleDownloads.filter((q) => q.volume != null && Math.abs(q.volume - vol) < 0.001) : [];
      const volCandidates = vol !== null ? titleCandidates.filter((c) => (c.assignedNumber != null && Math.abs(c.assignedNumber - vol) < 0.001) || (c.suggestedNumber != null && Math.abs(c.suggestedNumber - vol) < 0.001)) : [];
      const volEvents = vol !== null ? titleEvents.filter((e) => e.is_volume && Math.abs(e.number - vol) < 0.001) : [];

      const targetRel = vol !== null ? releaseDiscoveryTargets.find((t) => Math.abs(t.volumeNumber - vol) < 0.001) : null;
      const isUpcoming = vol !== null ? (
        (missingContent?.futureVolumes?.some((v) => Math.abs(v - vol) < 0.001) ?? false) ||
        targetRel?.status === 'scheduled' ||
        targetRel?.status === 'pre'
      ) : false;
      const isInterior = vol !== null ? (
        missingContent?.interiorGaps?.some((v) => Math.abs(v - vol) < 0.001) ?? false
      ) : false;

      const presentation = vol !== null ? resolveVolumePresentation({
        volume: vol,
        isOwnedInKomga: volOwnership?.status === 'owned',
        bookId: volOwnership?.bookId,
        bookName: volOwnership?.bookName,
        ownershipError: volOwnership?.error,
        queuedItems: volQueued,
        importCandidates: volCandidates,
        pipelineEvents: volEvents,
        isMissingReported: missingContent?.missingVolumes?.some((v) => Math.abs(v - vol) < 0.001) ?? false,
        isUpcoming,
        isInteriorGap: isInterior,
        releaseDate: targetRel?.releaseDate ?? null,
      }) : null;

      return {
        volume: vol,
        label: volumeHeading(vol),
        chapters: chs,
        downloadedCount,
        missingCount,
        isFullyDownloaded: chs.length > 0 && missingCount === 0,
        isPartiallyDownloaded: downloadedCount > 0 && missingCount > 0,
        isBusy: chs.some((c) => busyChapter[c.id]),
        ownershipStatus: volOwnership?.status ?? (presentation?.status === 'complete' || presentation?.status === 'owned' ? 'owned' : null),
        ownedBookName: presentation?.bookName ?? volOwnership?.bookName ?? null,
        error: presentation?.error ?? volOwnership?.error ?? null,
        presentation,
      };
    });
  });

  const seriesSummary = $derived.by<SeriesSummary | null>(() => {
    if (!ownership && !missingContent && !libraryState && !reconciliation) return null;
    const volumes = volumeGroups
      .map((g) => g.presentation)
      .filter((p): p is VolumePresentation => p !== null);

    const totalSourceVolumes =
      libraryState?.releasedVolumesCount ??
      reconciliation?.totalOfficialVolumes ??
      ownership?.summary?.totalSourceVolumes ??
      missingContent?.totalKnownVolumes ??
      null;

    const isIdentityAmbiguous =
      libraryState?.isIdentityAmbiguous ??
      (reconciliation?.status === 'review_required' ||
        reconciliation?.status === 'sync_error');

    const hasAvailableRelease =
      (seriesDiscovery.size > 0 && Array.from(seriesDiscovery.values()).some((v) => v.candidateCount > 0)) ||
      releaseDiscoveryTargets.some((t) => t.status === 'candidate_available');

    return resolveSeriesSummary({
      title: title?.title ?? '',
      volumes,
      totalExpectedVolumes: totalSourceVolumes,
      isOngoing: title?.status === 1,
      isCompleted: libraryState?.isCompleted,
      reconciliationStatus: reconciliation?.status,
      isIdentityAmbiguous,
      hasAvailableRelease,
      libraryState,
      reconciliation,
    });
  });
  const nothing = $derived(
    !chapters.length
      ? 'No chapters yet.'
      : show === 'unread' && !currentUploader
        ? 'Every chapter is read.'
        : 'No chapter fits the filter.',
  );
  // Reading goes from the bottom of the list up: the next one to read is the last unread.
  const resume = $derived(chapters.findLast((c) => !c.read) ?? null);
  const started = $derived(chapters.some((c) => c.read || c.lastPageRead > 0));

  async function load() {
    loading = !title;
    error = null;
    try {
      const fresh = await get<Title>(`/manga/${id}`);
      keep('title', fresh);
      title = fresh;
      loadOwnership();
      loadTitleAcquisitions();
      // A title only seen in a list has no details or chapters yet.
      if (!title.isCatalog && (!title.initialized || title.chapters.length === 0)) refresh();
    } catch (e) {
      error = message(e);
    }
    loading = false;
  }
  load();

  let savingLibrary = $state(false);
  let downloading = $state(false);
  let busyChapter = $state<Record<number, boolean>>({});

  let convertingCatalog = $state(false);
  async function handleConvertToCatalog() {
    if (!title) return;
    const ok = await confirm({
      title: 'Convert to Catalog Title',
      message: `Convert "${title.title}" to a catalog-native title? Its 0 extension chapters will clean up chapter bloat while preserving all physical Komga ownership, release intelligence, acquisition history, and scraped chapters for rollback.`,
      confirmText: 'Convert',
    });
    if (!ok) return;
    convertingCatalog = true;
    try {
      const resp = await convertToCatalogTitle(title.id);
      toast.success(resp.message || 'Converted to catalog title');
      go('/manga/' + resp.catalogMangaId);
    } catch (e) {
      toast.error(message(e));
    } finally {
      convertingCatalog = false;
    }
  }

  let revertingSource = $state(false);
  async function handleRevertToSource() {
    if (!title) return;
    const ok = await confirm({
      title: 'Revert to Source Primary',
      message: `Restore the source-backed manga representation as primary for "${title.title}"?`,
      confirmText: 'Restore',
    });
    if (!ok) return;
    revertingSource = true;
    try {
      const resp = await revertToSourceTitle(title.id);
      toast.success(resp.message || 'Reverted to source title');
      go('/manga/' + resp.sourceMangaId);
    } catch (e) {
      toast.error(message(e));
    } finally {
      revertingSource = false;
    }
  }

  let detachingSource = $state(false);
  async function handleDetachSource() {
    if (!title) return;
    const ok = await confirm({
      title: 'Detach Reading Source',
      message: `Detach reading source from "${title.title}"? The catalog title will remain standalone with zero reading source attached.`,
      confirmText: 'Detach',
    });
    if (!ok) return;
    detachingSource = true;
    try {
      const resp = await detachReadingSource(title.id);
      toast.success(resp.message || 'Reading source detached');
      load();
    } catch (e) {
      toast.error(message(e));
    } finally {
      detachingSource = false;
    }
  }

  let attachingSource = $state(false);
  async function handleAttachToCatalog(catId: number) {
    if (attachingSource || !title) return;
    attachingSource = true;
    try {
      await attachSourceToCatalog(catId, title.id);
      toast.success(`Attached "${title.title}" to catalog title!`);
      go('/title/' + catId);
    } catch (e) {
      toast.error(`Failed to attach to catalog: ${message(e)}`);
    } finally {
      attachingSource = false;
    }
  }

  async function handleDetachSpecificSource(sourceMangaId: number, sourceName: string) {
    if (detachingSource || !title) return;
    const ok = await confirm({
      title: 'Detach Reading Source',
      message: `Detach "${sourceName}" from this catalog title? Scraped chapters will remain preserved on the source record.`,
      confirmText: 'Detach',
    });
    if (!ok) return;
    detachingSource = true;
    try {
      const resp = await detachSourceFromCatalog(title.id, sourceMangaId);
      toast.success(resp.message || `Detached ${sourceName}`);
      load();
    } catch (e) {
      toast.error(message(e));
    } finally {
      detachingSource = false;
    }
  }

  async function refresh() {
    menu = false;
    refreshing = true;
    refreshError = null;
    try {
      if (title?.isCatalog) {
        const fresh = await get<Title>(`/manga/${id}`);
        keep('title', fresh);
        title = fresh;
        await loadOwnership();
        toast.success('Refreshed title details');
      } else {
        title = await send<Title>('POST', `/manga/${id}/refresh`);
        await loadOwnership();
        toast.success('Updated title from source');
      }
    } catch (e) {
      refreshError = message(e);
      toast.error(refreshError);
    }
    refreshing = false;
  }

  let allCategories = $state<Category[]>([]);
  get<{ categories: Category[] }>('/categories')
    .then((answer) => (allCategories = answer.categories))
    .catch(() => {});

  function toggleCategory(category: number) {
    if (!title) return;
    const t = title;
    t.categories = t.categories.includes(category) ? t.categories.filter((c) => c !== category) : [...t.categories, category];
    change(() => send('PUT', `/manga/${id}/categories`, { ids: t.categories }), true);
  }

  let note = $state('');

  async function download(list: Chapter[]) {
    if (!list.length || downloading) return;
    const ownedVols = new Set(ownership?.volumes.filter((v) => v.status === 'owned').map((v) => v.volume) ?? []);
    const downloadingOwned = list.some((c) => {
      const vol = c.volume !== undefined && c.volume !== null ? c.volume : parseVolume(c.name);
      return vol !== null && ownedVols.has(vol);
    });
    if (downloadingOwned && list.length === 1) {
      const ok = await confirm({
        title: 'Already Owned in Komga',
        message: `This release belongs to a volume already present in your canonical Komga library. Acquire anyway?`,
        confirmText: 'Acquire anyway',
        danger: false,
      });
      if (!ok) return;
    }
    downloading = true;
    for (const c of list) busyChapter[c.id] = true;
    try {
      const answer = await send<{ queued: number }>('POST', '/downloads', { chapters: list.map((c) => c.id) });
      const queuedCount = answer.queued;
      const text = queuedCount ? `${queuedCount} ${queuedCount === 1 ? 'chapter' : 'chapters'} queued for download.` : 'Already saved or queued.';
      note = text;
      toast.info(text, { action: { label: 'See downloads', run: () => (location.hash = '#/downloads') } });
    } catch (e) {
      refreshError = message(e);
      toast.error(refreshError);
    } finally {
      downloading = false;
      for (const c of list) busyChapter[c.id] = false;
    }
  }

  async function downloadVolume(grp: VolumeGroup) {
    if (downloading) return;
    if (grp.ownershipStatus === 'owned') {
      const ok = await confirm({
        title: 'Already Owned in Komga',
        message: `${grp.label} is already present in your canonical Komga library${grp.ownedBookName ? ` ("${grp.ownedBookName}")` : ''}. Are you sure you want to acquire it again?`,
        confirmText: 'Acquire anyway',
        danger: false,
      });
      if (!ok) return;
    }
    const missing = grp.chapters.filter((c) => !c.downloaded && !busyChapter[c.id]);
    if (!missing.length) return;
    for (const c of missing) busyChapter[c.id] = true;
    try {
      const answer = await send<{ queued: number }>('POST', '/downloads', { chapters: missing.map((c) => c.id) });
      const queuedCount = answer.queued;
      const volName = grp.volume !== null ? `Volume ${grp.volume}` : 'Chapters';
      if (queuedCount === missing.length) {
        const text = `Queued ${volName} (${queuedCount} ${queuedCount === 1 ? 'chapter' : 'chapters'}) for download.`;
        note = text;
        toast.info(text, { action: { label: 'See downloads', run: () => (location.hash = '#/downloads') } });
      } else if (queuedCount > 0) {
        const text = `Queued ${queuedCount} of ${missing.length} chapters for ${volName}.`;
        note = text;
        toast.info(text, { action: { label: 'See downloads', run: () => (location.hash = '#/downloads') } });
      } else {
        const text = `All chapters for ${volName} already saved or queued.`;
        note = text;
        toast.info(text);
      }
    } catch (e) {
      refreshError = message(e);
      toast.error(`Failed to queue ${grp.label}: ${refreshError}`);
    } finally {
      for (const c of missing) busyChapter[c.id] = false;
    }
  }

  async function deleteFile(chapter: Chapter) {
    const ok = await confirm({
      title: 'Delete Download?',
      message: `Delete the saved file for ${chapter.name}? You will need to download it again to read offline.`,
      confirmText: 'Delete',
      danger: true,
    });
    if (!ok) return;
    busyChapter[chapter.id] = true;
    chapter.downloaded = false;
    try {
      await change(() => send('DELETE', `/chapters/${chapter.id}/download`));
      toast.info(`Deleted saved file for ${chapter.name}`);
    } finally {
      busyChapter[chapter.id] = false;
    }
  }

  function toggleAuto() {
    if (!title) return;
    const t = title;
    t.autoDownload = !t.autoDownload;
    change(() => send('PUT', `/manga/${id}/auto-download`, { on: t.autoDownload }), true);
  }

  async function change(work: () => Promise<unknown>, keepMenu = false) {
    menu = keepMenu && menu;
    opened = null;
    refreshError = null;
    try {
      await work();
    } catch (e) {
      refreshError = message(e);
      toast.error(refreshError);
      title = await get<Title>(`/manga/${id}`).catch(() => title);
    }
  }

  async function toggleLibrary() {
    if (!title || savingLibrary) return;
    savingLibrary = true;
    const nextState = !title.inLibrary;
    title.inLibrary = nextState;
    try {
      await send('PUT', `/manga/${id}/library`, { inLibrary: nextState });
      toast.success(nextState ? `Added "${title.title}" to library` : `Removed "${title.title}" from library`);
    } catch (e) {
      title.inLibrary = !nextState;
      refreshError = message(e);
      toast.error(refreshError);
    } finally {
      savingLibrary = false;
    }
  }

  function mark(list: Chapter[], read: boolean) {
    for (const chapter of list) {
      chapter.read = read;
      chapter.lastPageRead = 0;
    }
    change(() => send('PUT', `/manga/${id}/chapters`, { ids: list.map((c) => c.id), read }));
  }

  function bookmark(chapter: Chapter) {
    chapter.bookmark = !chapter.bookmark;
    change(() => send('PUT', `/manga/${id}/chapters`, { ids: [chapter.id], bookmark: chapter.bookmark }));
  }

  function setView(patch: Partial<View>) {
    setPref('title.view', { ...view, ...patch }).catch((e) => (refreshError = message(e)));
  }

  /** "Weekly", from the days a title usually leaves between two chapters. */
  function pace(days: number): string {
    return days === 1 ? 'Daily' : days === 7 ? 'Weekly' : days >= 28 ? 'Monthly or slower' : `Every ${days} days`;
  }

  function about(chapter: Chapter): string {
    const when = chapter.dateUpload > 0 ? ago(chapter.dateUpload / 1000) : chapter.fetchedAt > 0 ? `found ${ago(chapter.fetchedAt)}` : '';
    const where = chapter.read
      ? 'read'
      : chapter.lastPageRead > 0
        ? `page ${chapter.lastPageRead + 1}${chapter.pageCount ? ` of ${chapter.pageCount}` : ''}`
        : chapter.pageCount
          ? `${chapter.pageCount} pages`
          : '';
    return [when, chapter.scanlator, where, chapter.downloaded ? 'saved' : ''].filter(Boolean).join(' · ');
  }

  function isNew(chapter: Chapter): boolean {
    return !chapter.read && chapter.lastPageRead === 0 && !!title?.addedAt && chapter.fetchedAt > title.addedAt && Date.now() / 1000 - chapter.fetchedAt < WEEK;
  }
</script>

<!-- Menus close when clicking outside or pressing Escape. -->
<svelte:window
  onclick={(e) => {
    const el = e.target as Element;
    if (opened !== null && !el.closest?.('.own')) opened = null;
    if (menu && !el.closest?.('.menu')) menu = false;
  }}
  onkeydown={(e) => {
    if (e.key === 'Escape') {
      opened = null;
      menu = false;
    }
  }}
/>

<div class="page">
  <Notice {loading} {error} retry={load} />

  {#if title}
    <div class="bar">
      <a class="btn icon lift" href="#/" aria-label="Back" onclick={(e) => (e.preventDefault(), back())}>
        <Icon name="back" stroke={3} />
      </a>
      <div class="tools">
        {#if title.webUrl}
          <a
            class="btn lift"
            href={title.webUrl}
            target="_blank"
            rel="noreferrer noopener"
            aria-label="Open on the source site"
            title="Open in WebView / Website"
          >
            <Icon name="globe" size={18} stroke={3} />
            <span class="site-label">Website</span>
          </a>
        {/if}
        <button
          class="btn lift spot-on"
          aria-pressed={title.inLibrary}
          disabled={savingLibrary}
          onclick={toggleLibrary}
        >
          {#if savingLibrary}
            <span class="spin"><Icon name="spinner" size={18} stroke={3} /></span>
          {:else}
            <Icon name="bookmark" fill={title.inLibrary} />
          {/if}
          {title.inLibrary ? 'On source shelf' : 'Save to source shelf'}
        </button>
        <button
          class="btn lift"
          class:spot-on={isFollowed}
          disabled={togglingFollow}
          onclick={toggleFollow}
          title={isFollowed ? 'Unfollow ongoing releases' : 'Follow ongoing releases'}
        >
          {#if togglingFollow}
            <span class="spin"><Icon name="spinner" size={18} stroke={3} /></span>
          {:else}
            <Icon name="bell" fill={isFollowed} />
          {/if}
          {isFollowed ? 'Following' : 'Follow'}
        </button>
        <div class="menu">
          <button class="btn icon lift" aria-label="More actions" aria-expanded={menu} onclick={() => (menu = !menu)}><Icon name="more" fill /></button>
          {#if menu}
            <div class="panel sheet">
              {#if title.webUrl}
                <a class="btn" href={title.webUrl} target="_blank" rel="noreferrer noopener">
                  <Icon name="globe" size={18} stroke={3} />Open in WebView / Website
                </a>
              {/if}
              <button class="btn" onclick={refresh}><Icon name="refresh" size={18} />Refresh from the source</button>
              <button class="btn" onclick={() => mark(chapters, true)}><Icon name="check" size={18} />Mark all read</button>
              <button class="btn" onclick={() => mark(chapters, false)}>Mark all unread</button>
              <a class="btn" href="#/search?q={encodeURIComponent(title.title)}&for={id}"><Icon name="arrow" size={18} />Move to another source</a>
              {#if title.inLibrary}
                <button class="btn" aria-pressed={title.autoDownload} onclick={toggleAuto}>
                  {#if title.autoDownload}<Icon name="check" size={18} stroke={3} />{/if}Download new chapters
                </button>
              {/if}
              {#if title.inLibrary && allCategories.length}
                <div class="cats" role="group" aria-label="Categories">
                  <span>Categories</span>
                  {#each allCategories as category (category.id)}
                    {@const inIt = title.categories.includes(category.id)}
                    <button class="btn" aria-pressed={inIt} onclick={() => toggleCategory(category.id)}>
                      {#if inIt}<Icon name="check" size={18} stroke={3} />{/if}{category.name}
                    </button>
                  {/each}
                </div>
              {/if}
            </div>
          {/if}
        </div>
      </div>
    </div>

    <div class="columns">
      <div class="about">
        <div class="hero">
          <div class="art"><Cover src={title.cover} title={title.title} tilt /></div>
          <div class="facts">
            <div class="tools">
              <span class="tag ink">{STATUS[title.status] ?? 'Unknown'}</span>
              {#if title.sourceLang}<span class="tag">{langName(title.sourceLang)}</span>{/if}
              {#if title.releaseDays && title.status !== 2 && title.status !== 4}
                <span class="tag" title="How often it gets a chapter, going by the source's dates">{pace(title.releaseDays)}</span>
              {/if}
            </div>
            <h1 class="display">{title.title}</h1>
            {#if title.isCatalog}
              <div class="catalog-header-badge">
                <span class="catalog-tag">Catalog Title</span>
                {#if title.mangabakaId}
                  <a
                    href={`https://mangabaka.com/series/${title.mangabakaId}`}
                    target="_blank"
                    rel="noopener noreferrer"
                    class="mb-link-tag"
                    title="View on MangaBaka"
                  >
                    MangaBaka #{title.mangabakaId}
                  </a>
                {/if}
              </div>
            {:else}
              <strong>{title.sourceName ?? 'Its extension is not installed'}</strong>
            {/if}
            {#if title.author || title.artist}
              <span>{[...new Set([title.author, title.artist].filter(Boolean))].join(' · ')}</span>
            {/if}
          </div>
        </div>

        {#if title.catalogMangaId}
          <div class="conversion-banner converted">
            <Icon name="info" size={20} />
            <div class="banner-text">
              <strong>Catalog Version Available</strong>
              <span>This title has a catalog-native version with clean volume ownership and release tracking.</span>
            </div>
            <div class="banner-actions">
              <a class="btn primary" href={`#/manga/${title.catalogMangaId}`}>Open Catalog Title</a>
              <button class="btn subtle" onclick={handleRevertToSource} disabled={revertingSource}>
                {revertingSource ? 'Restoring...' : 'Restore as Primary'}
              </button>
            </div>
          </div>
        {:else if !title.isCatalog}
          {#if title.suggestedCatalogMangaId}
            <div class="conversion-banner convert-prompt" style="border-left: 4px solid var(--accent, #6366f1);">
              <Icon name="puzzle" size={20} />
              <div class="banner-text">
                <strong>Catalog Record Available: {title.suggestedCatalogTitle || 'Existing Title'}</strong>
                <span>A catalog title already exists for this manga. You can attach this extension source directly to avoid creating duplicate catalog entries.</span>
              </div>
              <div class="banner-actions">
                <button
                  class="btn primary"
                  onclick={() => title?.suggestedCatalogMangaId && handleAttachToCatalog(title.suggestedCatalogMangaId)}
                  disabled={attachingSource}
                >
                  {attachingSource ? 'Attaching...' : 'Attach as Reading Source'}
                </button>
                <a class="btn subtle" href={`#/title/${title.suggestedCatalogMangaId}`}>View Catalog Title</a>
              </div>
            </div>
          {:else}
            <div class="conversion-banner convert-prompt">
              <Icon name="puzzle" size={20} />
              <div class="banner-text">
                <strong>Convert to Catalog Title</strong>
                <span>Manage this work natively with Komga volume ownership, OpenTome release schedules, and Nyaa acquisition without scraper bloat. Chapters and reading progress are preserved.</span>
              </div>
              <button class="btn primary" onclick={handleConvertToCatalog} disabled={convertingCatalog}>
                {convertingCatalog ? 'Converting...' : 'Convert to Catalog Title'}
              </button>
            </div>
          {/if}
        {/if}

        {#if !title.isCatalog || chapters.length > 0}
        <div class="stats">
          <div><span class="display">{chapters.length}</span><span>Chapters</span></div>
          <div class:hot={unread > 0}><span class="display">{unread}</span><span>Unread</span></div>
          <div><span class="display">{saved}</span><span>Saved</span></div>
        </div>
        {/if}

        {#if seriesSummary && (ownership || missingContent || libraryState || reconciliation)}
          <div class="series-summary-wrapper">
            <SeriesSummaryCard
              summary={seriesSummary}
              libraryState={libraryState}
              reconciliation={reconciliation}
              ownership={ownership}
              ownedVolumeNumbers={ownedVolumeNumbers}
              missingVolumeNumbers={missingVolumeNumbers}
              openTomeSchedule={openTomeSchedule}
              openTomeLoading={openTomeLoading}
              releaseDiscoveryTargets={releaseDiscoveryTargets}
              missingContent={missingContent}
              autoAcquire={title.autoAcquire}
              autoAcquireActivatedAt={title.autoAcquireActivatedAt}
              onToggleAutoAcquire={handleToggleAutoAcquire}
              onResolveIdentity={() => { showDiagnosticsModal = true; }}
              onLinkMangaBaka={() => { showDiagnosticsModal = true; }}
              onOpenDiagnostics={() => { showDiagnosticsModal = true; }}
              onReviewRelease={handleReviewRelease}
              onRetryMetadata={handleRetryMetadata}
              onDiscoverMissing={findAllMissingReleases}
              discoveringMissing={discoveringAll}
              onPlanMissing={() => openPlanModal(true)}
              onRefreshKomga={refreshOwnership}
              refreshingKomga={refreshingOwnership}
              onReconcile={runReconcile}
              reconciling={reconciling}
              onOpenTomeRemap={handleOpenTomeRemap}
              onSearchNyaa={() => searchNyaa()}
              searchingNyaa={loadingNyaa}
              onCheckReleaseDiscovery={handleCheckReleaseDiscovery}
            />
          </div>
        {/if}

        {#if releaseSchedule}
          <section class="title-release-schedule-card" aria-label="Release Schedule">
            <div class="schedule-head">
              <div class="schedule-title-wrap">
                <span class="schedule-icon"><Icon name="calendar" size={18} /></span>
                <h3 class="display schedule-heading">RELEASE SCHEDULE</h3>
                <span class="tag source-tag">{releaseSchedule.primarySource}</span>
                {#if releaseSchedule.confidence}
                  <span
                    class="tag conf-tag"
                    class:exact={releaseSchedule.confidence === 'exact' || releaseSchedule.confidence === 'user_confirmed'}
                    class:high={releaseSchedule.confidence === 'high'}
                    class:ambig={releaseSchedule.confidence === 'ambiguous'}
                  >
                    {releaseSchedule.confidence.toUpperCase()}
                  </span>
                {/if}
              </div>

              <div class="schedule-actions">
                {#if releaseSchedule.lastEvaluatedAt}
                  <span class="last-checked" title="Last checked with metadata provider">
                    Updated {ago(releaseSchedule.lastEvaluatedAt)}
                  </span>
                {/if}
                <button
                  class="btn pill icon-text sm"
                  onclick={handleRefreshReleases}
                  disabled={refreshingReleases}
                  title="Query OpenTome and update release schedule"
                >
                  {#if refreshingReleases}
                    <span class="spin"><Icon name="spinner" size={13} stroke={2.5} /></span>
                    <span>Refreshing...</span>
                  {:else}
                    <Icon name="refresh" size={13} />
                    <span>Refresh Dates</span>
                  {/if}
                </button>
              </div>
            </div>

            {#if releaseSchedule.nextRelease}
              {@const nr = releaseSchedule.nextRelease}
              <div class="next-release-banner">
                <div class="next-release-main">
                  <div class="nr-badge">NEXT RELEASE</div>
                  <div class="nr-title-line">
                    <span class="nr-vol">{nr.title}</span>
                    <span class="nr-date">{nr.releaseDate}</span>
                    {#if nr.daysUntil === 0}
                      <span class="countdown-badge today">Releases Today</span>
                    {:else if nr.daysUntil > 0}
                      <span class="countdown-badge in-future">In {nr.daysUntil} {nr.daysUntil === 1 ? 'day' : 'days'}</span>
                    {:else}
                      <span class="countdown-badge past">Released</span>
                    {/if}
                  </div>
                  <div class="nr-meta-line">
                    <span class="meta-item"><Icon name="book" size={12} /> {nr.format.charAt(0).toUpperCase() + nr.format.slice(1)}</span>
                    <span class="meta-item"><Icon name="globe" size={12} /> {nr.language.toUpperCase()}{nr.market ? ` · ${nr.market}` : ''}</span>
                    {#if nr.publisher}
                      <span class="meta-item">{nr.publisher}</span>
                    {/if}
                    <span class="ownership-tag" class:owned={nr.isOwned} class:missing={!nr.isOwned}>
                      {nr.isOwned ? 'Owned in Komga' : 'Missing from Komga'}
                    </span>
                  </div>
                </div>
              </div>
            {/if}

            {#if releaseSchedule.upcomingVolumes.length > 0}
              <div class="upcoming-volumes-section">
                <div class="subhead-row">
                  <span class="subhead-title">Upcoming Volumes ({releaseSchedule.upcomingVolumes.length})</span>
                  {#if releaseSchedule.upcomingVolumes.length > 3}
                    <button class="btn pill mini" onclick={() => (showAllUpcoming = !showAllUpcoming)}>
                      {showAllUpcoming ? 'Show Less' : `Show All (${releaseSchedule.upcomingVolumes.length})`}
                    </button>
                  {/if}
                </div>
                <div class="upcoming-volumes-grid">
                  {#each (showAllUpcoming ? releaseSchedule.upcomingVolumes : releaseSchedule.upcomingVolumes.slice(0, 3)) as vol (vol.title + vol.releaseDate)}
                    <div class="upcoming-vol-card" class:is-owned={vol.isOwned}>
                      <div class="uv-top">
                        <span class="uv-vol">{vol.title}</span>
                        {#if vol.daysUntil === 0}
                          <span class="uv-day today">Today</span>
                        {:else if vol.daysUntil > 0}
                          <span class="uv-day in-future">In {vol.daysUntil}d</span>
                        {:else}
                          <span class="uv-day past">Released</span>
                        {/if}
                      </div>
                      <div class="uv-date">{vol.releaseDate}</div>
                      <div class="uv-bottom">
                        <span class="uv-fmt">{vol.format}</span>
                        <span class="uv-own" class:owned={vol.isOwned}>{vol.isOwned ? 'Owned' : 'Missing'}</span>
                      </div>
                    </div>
                  {/each}
                </div>
              </div>
            {/if}

            {#if releaseSchedule.recentReleases.length > 0}
              <div class="recent-history-section">
                <div class="subhead-row">
                  <button class="btn pill mini text-btn" onclick={() => (showRecentHistory = !showRecentHistory)}>
                    <Icon name={showRecentHistory ? 'up' : 'down'} size={12} />
                    <span>Recent Publication History ({releaseSchedule.recentReleases.length} volumes)</span>
                  </button>
                </div>
                {#if showRecentHistory}
                  <div class="recent-history-list">
                    {#each releaseSchedule.recentReleases as r (r.title + r.releaseDate)}
                      <div class="recent-row">
                        <span class="rr-title">{r.title}</span>
                        <span class="rr-date">{r.releaseDate}</span>
                        <span class="rr-fmt">{r.format}</span>
                        <span class="rr-own" class:owned={r.isOwned}>{r.isOwned ? 'Owned in Komga' : 'Missing'}</span>
                      </div>
                    {/each}
                  </div>
                {/if}
              </div>
            {/if}

            {#if !releaseSchedule.nextRelease}
              <div class="no-releases-box">
                <div class="no-rel-info">
                  <Icon name="info" size={16} />
                  {#if releaseSchedule.diagnosticLabel}
                    <span class="diag-badge">{releaseSchedule.diagnosticLabel}</span>
                  {/if}
                  <span>{releaseSchedule.explanation ?? 'No upcoming releases currently announced by publishers.'}</span>
                </div>
              </div>
            {/if}

            <div class="schedule-disclaimer">
              <Icon name="info" size={11} />
              <span>Publication release dates represent official publisher book distribution schedules, distinct from digital scanlation or torrent availability.</span>
            </div>
          </section>
        {/if}

        {#if title.isCatalog}
          <div class="acquisition-hub-section">
            <div class="hub-header">
              <span class="hub-title">Acquisition Actions</span>
              <span class="hub-subtitle">Manage volume releases, reading sources, and download jobs</span>
            </div>
            <div class="hub-actions-grid">
              <button
                class="hub-action-btn primary"
                onclick={findAllMissingReleases}
                disabled={discoveringAll}
                title="Discover release candidates across providers for missing volumes"
              >
                {#if discoveringAll}
                  <span class="spin"><Icon name="spinner" size={16} stroke={3} /></span>
                  <span>Discovering...</span>
                {:else}
                  <Icon name="search" size={16} />
                  <span>Find Releases</span>
                {/if}
              </button>

              <button
                class="hub-action-btn"
                onclick={() => {
                  document.getElementById('reading-sources-section')?.scrollIntoView({ behavior: 'smooth' });
                }}
                title="Browse and jump to attached reading sources"
              >
                <Icon name="puzzle" size={16} />
                <span>Browse Source Downloads</span>
              </button>

              <button
                class="hub-action-btn"
                onclick={() => searchNyaa()}
                disabled={loadingNyaa}
                title="Query Nyaa directly for manga literature releases"
              >
                {#if loadingNyaa}
                  <span class="spin"><Icon name="spinner" size={16} stroke={3} /></span>
                  <span>Searching...</span>
                {:else}
                  <Icon name="download" size={16} />
                  <span>Search Nyaa</span>
                {/if}
              </button>

              <a class="hub-action-btn" href="#/downloads" title="View active and completed acquisition jobs">
                <Icon name="clock" size={16} />
                <span>Acquisition Queue</span>
              </a>
            </div>
          </div>
        {/if}

        <!-- Profile selector dropdown -->
        {#if availableProfiles.length > 0}
          <div class="title-profile-row">
            <span class="detail-k">Acquisition Profile:</span>
            <select
              class="input select-compact"
              value={currentProfile?.id ?? 'default'}
              onchange={(e) => handleProfileChange((e.target as HTMLSelectElement).value)}
            >
              {#each availableProfiles as prof (prof.id)}
                <option value={prof.id}>{prof.name}{prof.isDefault ? ' (Default)' : ''}</option>
              {/each}
            </select>
          </div>
        {/if}

        <!-- Execution History Section -->
        {#if titleExecutions.length > 0}
          <div class="executions-history-section">
            <button class="btn pill icon-text sm" onclick={() => (showExecutionHistory = !showExecutionHistory)}>
              <Icon name={showExecutionHistory ? 'up' : 'down'} size={14} />
              Acquisition Executions ({titleExecutions.length})
            </button>

            {#if showExecutionHistory}
              <div class="executions-history-list">
                {#each titleExecutions as exec (exec.id)}
                  <!-- svelte-ignore a11y_click_events_have_key_events -->
                  <!-- svelte-ignore a11y_no_static_element_interactions -->
                  <div class="execution-history-row" onclick={() => { activeExecution = exec; executionModalOpen = true; }}>
                    <span class="tag {exec.status === 'COMPLETED' ? 'spot' : ['PARTIAL', 'FAILED', 'CANCELLED'].includes(exec.status) ? 'warn' : ''}">
                      {exec.status === 'NEEDS_REVIEW' ? 'Needs Review' : exec.status === 'IMPORTING' ? 'Importing books' : exec.status}
                    </span>
                    <span class="muted">{new Date(exec.approvedAt * 1000).toLocaleString()}</span>
                    <span>{exec.items.length} acquisitions ({Math.round(exec.expectedTotalBytes / (1024 * 1024))} MiB)</span>
                    <span class="view-details-arrow">View Details →</span>
                  </div>
                {/each}
              </div>
            {/if}
          </div>
        {/if}

        {#if title.description}
          <p class="text" class:clamp={!wholeText}>{title.description}</p>
          {#if title.description.length > 280}
            <button class="btn more" aria-expanded={wholeText} onclick={() => (wholeText = !wholeText)}>{wholeText ? 'Less' : 'More'}</button>
          {/if}
        {/if}
        {#if title.genres.length}
          <div class="tools genres">
            {#each title.genres as genre}<span class="tag">{genre}</span>{/each}
          </div>
        {/if}
        <Tracking {id} title={title.title} />

        {#if showNyaa}
          <div id="nyaa-discovery-card" class="nyaa-discovery-card">
            <div class="nyaa-header-row">
              <div>
                <h3 class="display nyaa-title">MANUAL NYAA SEARCH</h3>
                <span class="nyaa-subtext">Direct release query results on Nyaa.</span>
              </div>
              <div class="nyaa-header-actions">
                <button class="btn pill" onclick={() => searchNyaa()} disabled={loadingNyaa}>
                  {#if loadingNyaa}
                    <span class="spin"><Icon name="spinner" size={14} stroke={3} /></span>
                  {:else}
                    <Icon name="refresh" size={14} />
                  {/if}
                  Refresh
                </button>
                <button class="btn pill" onclick={() => (showNyaa = false)}>
                  <Icon name="close" size={14} /> Close
                </button>
              </div>
            </div>

            <div class="nyaa-controls">
              <div class="nyaa-filter-bar">
                <div class="filter-group">
                  <span class="filter-label">Type:</span>
                  <div class="pill-group">
                    <button class="filter-pill" class:active={filterType === 'all'} onclick={() => { filterType = 'all'; searchNyaa(); }}>All</button>
                    <button class="filter-pill" class:active={filterType === 'volumes'} onclick={() => { filterType = 'volumes'; searchNyaa(); }}>Volumes</button>
                    <button class="filter-pill" class:active={filterType === 'collections'} onclick={() => { filterType = 'collections'; searchNyaa(); }}>Collections</button>
                    <button class="filter-pill" class:active={filterType === 'chapters'} onclick={() => { filterType = 'chapters'; searchNyaa(); }}>Chapters</button>
                  </div>
                </div>

                <div class="filter-group">
                  <span class="filter-label">Coverage:</span>
                  <div class="pill-group">
                    <button class="filter-pill" class:active={filterOwnership === 'all'} onclick={() => { filterOwnership = 'all'; searchNyaa(); }}>All</button>
                    <button class="filter-pill" class:active={filterOwnership === 'missing_only'} onclick={() => { filterOwnership = 'missing_only'; searchNyaa(); }}>Missing</button>
                    <button class="filter-pill" class:active={filterOwnership === 'owned'} onclick={() => { filterOwnership = 'owned'; searchNyaa(); }}>Owned</button>
                  </div>
                </div>

                {#if discoveredUploaders.length > 0}
                  <div class="filter-group">
                    <span class="filter-label">Uploader:</span>
                    <select class="input select-compact" bind:value={filterUploader} onchange={() => searchNyaa()}>
                      <option value="all">All Uploaders</option>
                      {#each discoveredUploaders as up}
                        <option value={up}>{up}</option>
                      {/each}
                    </select>
                  </div>
                {/if}

                <div class="filter-group">
                  <span class="filter-label">Seeders:</span>
                  <select class="input select-compact" bind:value={filterSeeders} onchange={() => searchNyaa()}>
                    <option value={0}>Any</option>
                    <option value={1}>1+ seeders</option>
                    <option value={3}>3+ seeders</option>
                    <option value={5}>5+ seeders</option>
                    <option value={10}>10+ seeders</option>
                  </select>
                </div>

                <div class="filter-group sort-group">
                  <span class="filter-label">Sort:</span>
                  <select class="input select-compact" bind:value={sortBy} onchange={() => searchNyaa()}>
                    <option value="smart">Smart Score</option>
                    <option value="coverage">Missing Coverage</option>
                    <option value="quality">Quality</option>
                    <option value="newest">Newest First</option>
                    <option value="oldest">Oldest First</option>
                    <option value="seeders">Most Seeders</option>
                    <option value="size_asc">Smallest Size</option>
                    <option value="size_desc">Largest Size</option>
                    <option value="volume_asc">Volume Asc</option>
                    <option value="volume_desc">Volume Desc</option>
                  </select>
                </div>
              </div>

              {#if targetedUnit}
                <div class="targeted-search-banner">
                  <span>Targeted Search: <strong>Volume {targetedUnit.number}</strong></span>
                  <button class="btn pill icon-text clear-btn" onclick={clearTargetedUnit}>
                    <Icon name="close" size={12} /> Clear Filter
                  </button>
                </div>
              {/if}
            </div>

            {#if nyaaError}
              <Notice error={nyaaError} retry={() => searchNyaa()} />
            {:else if loadingNyaa}
              <div class="nyaa-loading-box">
                <span class="spin"><Icon name="spinner" size={20} stroke={3} /></span>
                Searching Nyaa manga literature...
              </div>
            {:else if nyaaReleases.length === 0}
              <p class="nyaa-muted">No manga literature releases found matching this title on Nyaa.</p>
            {:else}
              <ul class="candidate-list">
                {#each nyaaReleases as cand (cand.release.sourceItemId)}
                  {@const isCollection = cand.release.releaseUnit.type === 'collection' || cand.matchType === 'collection' || cand.matchType === 'mixed_collection'}
                  <li class="candidate-item" class:owned={cand.ownershipStatus === 'owned'} class:acquiring={cand.ownershipStatus === 'acquiring'} class:failed={cand.ownershipStatus === 'failed'}>
                    <div class="candidate-main">
                      <div class="candidate-badges">
                        {#if cand.smartScore}
                          <span
                            class="tag smart-badge"
                            class:spot={cand.smartScore.summaryTag === 'BEST MATCH'}
                            class:warn={cand.smartScore.summaryTag === 'GOOD ALTERNATIVE'}
                            class:error={cand.smartScore.summaryTag === 'VARIANT' || cand.smartScore.summaryTag === 'MIXED COLLECTION'}
                          >
                            ★ {cand.smartScore.total.toFixed(0)} · {cand.smartScore.summaryTag}
                          </span>
                        {/if}
                        <span class="tag" class:spot={cand.matchType.startsWith('exact')}>
                          {cand.matchType.replace('_', ' ').toUpperCase()}
                        </span>
                        {#if cand.coverageSummary}
                          <span class="tag coverage-pill">{cand.coverageSummary}</span>
                        {/if}
                        {#if cand.isVariant}
                          <span class="tag error">VARIANT: {cand.variantName}</span>
                        {/if}
                        {#if cand.release.isTrusted}
                          <span class="tag spot">TRUSTED</span>
                        {/if}
                        {#if cand.release.isRemake}
                          <span class="tag error">REMAKE</span>
                        {/if}
                        {#if cand.ownershipStatus === 'owned'}
                          <span class="tag spot">OWNED IN KOMGA</span>
                        {:else if cand.ownershipStatus === 'acquiring'}
                          <span class="tag">ACQUIRING</span>
                        {:else if cand.ownershipStatus === 'failed'}
                          <span class="tag danger">FAILED</span>
                        {/if}
                      </div>
                      <div class="candidate-title" title={cand.release.rawTitle}>
                        <strong>{cand.release.rawTitle}</strong>
                      </div>

                      {#if cand.smartScore?.explanation}
                        <div class="candidate-explanation">
                          <span>{cand.smartScore.explanation}</span>
                          <button
                            class="btn-text-score"
                            onclick={() => {
                              expandedScoreBreakdown[cand.release.sourceItemId] = !expandedScoreBreakdown[cand.release.sourceItemId];
                            }}
                          >
                            {expandedScoreBreakdown[cand.release.sourceItemId] ? 'Hide breakdown ▴' : 'Score breakdown ▾'}
                          </button>
                        </div>
                      {/if}

                      {#if expandedScoreBreakdown[cand.release.sourceItemId] && cand.smartScore}
                        <div class="score-breakdown-panel">
                          <div class="score-col">Identity: <strong>{cand.smartScore.identity.toFixed(1)}/25</strong></div>
                          <div class="score-col">Coverage: <strong>{cand.smartScore.coverage.toFixed(1)}/25</strong></div>
                          <div class="score-col">Quality: <strong>{cand.smartScore.quality.toFixed(1)}/15</strong></div>
                          <div class="score-col">Health: <strong>{cand.smartScore.health.toFixed(1)}/15</strong></div>
                          <div class="score-col">Freshness: <strong>{cand.smartScore.freshness.toFixed(1)}/10</strong></div>
                          <div class="score-col">Efficiency: <strong>{cand.smartScore.efficiency.toFixed(1)}/10</strong></div>
                          {#if cand.smartScore.penalties < 0}
                            <div class="score-col penalty">Penalties: <strong>{cand.smartScore.penalties.toFixed(1)}</strong></div>
                          {/if}
                        </div>
                      {/if}

                      <div class="candidate-meta">
                        {#if cand.release.uploader}
                          <span>Uploader: <strong>{cand.release.uploader}</strong></span>
                          <span>·</span>
                        {/if}
                        <span>Size: <strong>{cand.release.sizeFormatted}</strong></span>
                        {#if cand.usefulEfficiencyBytes}
                          <span>·</span>
                          <span>~{Math.round(cand.usefulEfficiencyBytes / (1024 * 1024))} MB/vol</span>
                        {/if}
                        <span>·</span>
                        <span class="seeders">Seeders: <strong>{cand.release.seeders}</strong></span>
                        <span>·</span>
                        <span>Leechers: {cand.release.leechers}</span>
                      </div>
                    </div>
                    <div class="candidate-action">
                      {#if isCollection}
                        <button
                          class="btn spot pill"
                          onclick={() => unifiedAcquisition = {release:cand.release.sourceItemId,mode:'complete'}}

                        >
                          <Icon name="book" size={14} /> View Collection ({cand.unitsIncluded.length} vols)
                        </button>
                      {:else if cand.ownershipStatus === 'owned'}
                        <button class="btn pill" disabled title="Already owned in canonical library">
                          <Icon name="check" size={14} /> Owned
                        </button>
                      {:else if cand.ownershipStatus === 'acquiring'}
                        <button class="btn pill" disabled title="Currently in download or verification queue">
                          <span class="spin"><Icon name="spinner" size={14} stroke={3} /></span> Acquiring
                        </button>
                      {:else if cand.ownershipStatus === 'failed'}
                        <button
                          class="btn pill danger"
                          disabled={acquiringReleases[cand.release.sourceItemId]}
                          onclick={() => acquireCandidate(cand)}
                          title="Previous acquisition attempt failed: click to retry"
                        >
                          <Icon name="refresh" size={14} /> Failed · Retry
                        </button>
                      {:else}
                        <button
                          class="btn spot pill"
                          disabled={acquiringReleases[cand.release.sourceItemId]}
                          onclick={() => acquireCandidate(cand)}
                        >
                          {#if acquiringReleases[cand.release.sourceItemId]}
                            <span class="spin"><Icon name="spinner" size={14} stroke={3} /></span> Acquiring…
                          {:else}
                            <Icon name="download" size={14} /> Acquire with TorBox
                          {/if}
                        </button>
                      {/if}
                    </div>
                  </li>
                {/each}
              </ul>
            {/if}
          </div>
        {/if}
      </div>

      {#if title.isCatalog || (ownership?.volumes && ownership.volumes.length > 0)}
        <VolumeManager
          mangaId={id}
          title={title.title}
          isCatalog={Boolean(title.isCatalog)}
          onInspectCandidate={(vol) => {
            inspectingCandidateVolume = vol;
          }}
          onAcquireCandidate={(vol, candId) => {
            handleAcquireCandidate(vol, { candidateId: candId, title: '', rawTitle: '', matchType: 'exact_volume' } as any);
          }}
        />
      {/if}

      {#if title.isCatalog && chapters.length === 0}
        <div class="reading-section" id="reading-sources-section">
          <div class="section-head">
            <h2 class="display">READING</h2>
          </div>
          <div class="reading-card">
            {#if (title.attachedSources && title.attachedSources.length > 0) || title.sourceMangaId}
              <div class="attached-sources-list">
                {#if title.attachedSources && title.attachedSources.length > 0}
                  {#each title.attachedSources as src (src.mangaId)}
                    <div class="attached-source-row">
                      <div class="source-info-col">
                        <div class="source-title-line">
                          <span class="reading-status-label">Reading source attached:</span>
                          <strong class="source-name">{src.sourceName}</strong>
                          {#if src.isPrimary}
                            <span class="tag spot">Primary</span>
                          {/if}
                          {#if src.sourceLang}
                            <span class="tag muted">{src.sourceLang.toUpperCase()}</span>
                          {/if}
                        </div>
                        <div class="source-meta-line">
                          <span>{src.chapterCount} scraped chapter{src.chapterCount === 1 ? '' : 's'}</span>
                          {#if src.volumeCount > 0}
                            <span>· {src.volumeCount} volume{src.volumeCount === 1 ? '' : 's'}</span>
                          {/if}
                          {#if src.lastRefreshed}
                            <span class="muted">· updated {ago(src.lastRefreshed * 1000)}</span>
                          {/if}
                        </div>
                      </div>
                      <div class="source-actions-line">
                        <a class="btn primary" href={`#/manga/${src.mangaId}`}>View Scraped Chapters</a>
                        <button
                          class="btn subtle"
                          onclick={() => handleDetachSpecificSource(src.mangaId, src.sourceName)}
                          disabled={detachingSource}
                        >
                          Detach Reading Source
                        </button>
                      </div>
                    </div>
                  {/each}
                {:else if title.sourceMangaId}
                  <div class="attached-source-row">
                    <div class="source-info-col">
                      <div class="source-title-line">
                        <span class="reading-status-label">Reading source attached:</span>
                        <strong class="source-name">{title.attachedSourceName || 'Extension source'}</strong>
                        <span class="tag spot">Primary</span>
                      </div>
                      <div class="source-meta-line">
                        <span>Scraped chapters and reading state preserved on source record</span>
                      </div>
                    </div>
                    <div class="source-actions-line">
                      <a class="btn primary" href={`#/manga/${title.sourceMangaId}`}>View Scraped Chapters</a>
                      <button class="btn subtle" onclick={handleRevertToSource} disabled={revertingSource}>Revert to Source Primary</button>
                      <button class="btn subtle" onclick={handleDetachSource} disabled={detachingSource}>Detach Reading Source</button>
                    </div>
                  </div>
                {/if}
              </div>
            {:else}
              <div class="reading-empty-state">
                <p class="reading-state-title">No reading source attached.</p>
                <p class="subtext">This work is tracked natively in your Mango catalog. Physical ownership is verified via Komga, and releases are tracked via OpenTome. Reading web chapters is optional.</p>
              </div>
            {/if}
          </div>
        </div>
      {:else}
      <div class="chapters">
        <div class="section-head">
          <h2 class="display">CHAPTERS</h2>
          <div class="tools">
            <button class="btn" aria-expanded={filters} onclick={() => (filters = !filters)}>
              <Icon name="filter" size={18} />Sort &amp; filter{filtering ? ' · on' : ''}
            </button>
            <button
              class="btn icon"
              aria-label="Download the unread chapters"
              disabled={downloading || !filteredUnread.length}
              onclick={() => download(filteredUnread)}
            >
              {#if downloading}
                <span class="spin"><Icon name="spinner" size={18} stroke={3} /></span>
              {:else}
                <Icon name="download" />
              {/if}
            </button>
            <button
              class="btn icon"
              aria-label="Refresh from the source"
              disabled={refreshing}
              onclick={refresh}
            >
              {#if refreshing}
                <span class="spin"><Icon name="spinner" size={18} stroke={3} /></span>
              {:else}
                <Icon name="refresh" />
              {/if}
            </button>
          </div>
        </div>

        {#if hasMultipleUploaders}
          <div class="uploader-filter" role="group" aria-label="Filter by uploader">
            <span class="uploader-label">Uploader</span>
            {#if uploaderChoices.length <= 4}
              <div class="pills">
                {#each uploaderChoices as choice (choice.value)}
                  <button
                    class="btn pill"
                    class:spot={currentUploader === choice.value}
                    aria-pressed={currentUploader === choice.value}
                    onclick={() => setUploader(choice.value)}
                  >
                    {choice.label}
                  </button>
                {/each}
              </div>
            {:else}
              <label class="sorter">
                <span class="sr">Filter by uploader</span>
                <select class="btn" value={currentUploader} onchange={(e) => setUploader(e.currentTarget.value)}>
                  {#each uploaderChoices as choice (choice.value)}
                    <option value={choice.value}>{choice.label}</option>
                  {/each}
                </select>
              </label>
            {/if}
          </div>
        {/if}

        {#if filters}
          <div class="tools" role="group" aria-label="Sort and filter">
            <label class="sorter">
              <span class="sr">Sort by</span>
              <select class="btn" value={view.sort} onchange={(e) => setView({ sort: e.currentTarget.value as Sort })}>
                {#each SORTS as [value, label] (value)}<option {value}>{label}</option>{/each}
              </select>
            </label>
            <button class="btn icon" aria-label={view.down ? 'Sorted downwards. Sort upwards' : 'Sorted upwards. Sort downwards'} onclick={() => setView({ down: !view.down })}>
              <Icon name={view.down ? 'down' : 'up'} />
            </button>
            <label class="sorter">
              <span class="sr">Show</span>
              <select class="btn" bind:value={show}>
                {#each SHOWS as [value, label] (value)}<option {value}>{label}</option>{/each}
              </select>
            </label>
            {#if hasVolumes}
              <button
                class="btn pill"
                class:spot={view.volumes}
                aria-pressed={view.volumes}
                onclick={() => setView({ volumes: !view.volumes })}
              >
                Volumes
              </button>
            {/if}
          </div>
        {/if}

        <Notice loading={refreshing} error={refreshError} retry={refresh} />
        {#if ownership?.activeError}
          <Notice error={`Acquisition failed: ${ownership.activeError}`} retry={refreshOwnership} />
        {/if}
        {#if volumeGroups.some(g => g.presentation?.canRetryMetadata)}
          <Notice>
            <div style="display: flex; align-items: center; justify-content: space-between; width: 100%; gap: 12px; flex-wrap: wrap;">
              <span>Some volumes have completed physical acquisition but require metadata delivery.</span>
              <button
                class="btn pill warn"
                onclick={() => title && act('POST', `/manga/${title.id}/retry-metadata`)}
              >
                <Icon name="refresh" size={14} /> Retry all metadata
              </button>
            </div>
          </Notice>
        {/if}
        {#if note}<p role="status"><strong>{note}</strong> <a class="link" href="#/downloads">See downloads</a></p>{/if}

        {#each volumeGroups as grp (grp.volume ?? 'unassigned')}
          {#if grp.label}
            <div id={grp.volume !== null ? `volume-${grp.volume}` : undefined} class="volume-header" class:has-warning={Boolean(grp.presentation?.contradictionWarning)}>
              <div class="volume-info">
                <h3 class="display">{grp.label}</h3>
                {#if grp.chapters.length > 0}
                  <span class="tag">{grp.chapters.length} {grp.chapters.length === 1 ? 'chapter' : 'chapters'}</span>
                {/if}

                {#if grp.presentation}
                  <!-- Normalized status badge -->
                  <span class="status-badge status-{grp.presentation.badgeVariant}">
                    {#if grp.presentation.status === 'complete' || grp.presentation.status === 'owned'}
                      <Icon name="check" size={13} stroke={2.5} />
                    {:else if grp.presentation.status === 'acquiring' || grp.presentation.status === 'processing' || grp.presentation.status === 'metadata'}
                      <span class="spin"><Icon name="spinner" size={13} stroke={2.5} /></span>
                    {:else if grp.presentation.status === 'attention'}
                      <Icon name="info" size={13} stroke={2.5} />
                    {/if}
                    {grp.presentation.statusLabel}
                  </span>

                  <!-- Distinct physical vs metadata breakdown -->
                  <div class="sub-states">
                    <span class="sub-state physical" title="Canonical library physical state">
                      <Icon name="book" size={12} />
                      <span>{grp.presentation.physicalLabel}</span>
                    </span>
                    {#if grp.presentation.metadataState !== 'not_applicable' && grp.presentation.physicalState === 'in_library'}
                      <span
                        class="sub-state metadata"
                        class:metadata-error={grp.presentation.metadataState === 'failed'}
                        title="Komga/MangaBaka/KOMF metadata state"
                      >
                        <Icon name="info" size={12} />
                        <span>Metadata: {grp.presentation.metadataLabel}</span>
                      </span>
                    {/if}
                  </div>

                  {#if grp.volume !== null && seriesDiscovery.has(grp.volume)}
                    {@const disc = seriesDiscovery.get(grp.volume)}
                    {#if disc && disc.candidateCount > 0}
                      <button
                        class="btn pill sm candidate-toggle-btn"
                        class:spot={expandedCandidates.has(grp.volume)}
                        onclick={() => grp.volume !== null && toggleExpandedCandidates(grp.volume)}
                        title="Toggle {disc.candidateCount} discovered candidate(s)"
                      >
                        <Icon name={expandedCandidates.has(grp.volume) ? 'up' : 'down'} size={12} />
                        {disc.candidateCount} {disc.candidateCount === 1 ? 'candidate' : 'candidates'} (Top: {disc.topCandidate?.score.toFixed(0)})
                      </button>
                    {:else if disc && disc.status === 'no_candidates'}
                      <span class="tag muted sm">No releases</span>
                    {/if}
                  {/if}
                {:else}
                  <!-- Fallback when no presentation (e.g. unassigned volume) -->
                  {#if grp.ownershipStatus === 'owned'}
                    <span class="tag spot" title="Present in canonical Komga library"><Icon name="check" size={14} /> Owned in Komga</span>
                  {:else if grp.ownershipStatus === 'acquiring'}
                    <span class="tag" title="In acquisition pipeline"><span class="spin"><Icon name="spinner" size={14} stroke={3} /></span> Acquiring</span>
                  {:else if grp.ownershipStatus === 'failed'}
                    <span class="tag danger" title={grp.error ? `Acquisition failed: ${grp.error}` : 'Acquisition failed'}><Icon name="info" size={14} /> Failed</span>
                  {/if}
                {/if}

                {#if grp.isFullyDownloaded}
                  <span class="tag spot">Downloaded</span>
                {:else if grp.isPartiallyDownloaded}
                  <span class="tag">{grp.downloadedCount}/{grp.chapters.length} saved</span>
                {/if}
              </div>

              {#if grp.volume !== null}
                <div class="volume-actions">
                  {#if grp.presentation?.canRetryMetadata}
                    <button
                      class="btn pill warn"
                      onclick={() => grp.presentation?.chapterId && act('POST', `/downloads/${grp.presentation.chapterId}/retry-metadata`)}
                    >
                      <Icon name="refresh" size={14} /> Retry metadata
                    </button>
                  {/if}

                  {#if grp.presentation?.canRetryKomga}
                    <button
                      class="btn pill warn"
                      onclick={() => grp.presentation?.chapterId && act('POST', `/downloads/${grp.presentation.chapterId}/retry-komga`)}
                    >
                      <Icon name="refresh" size={14} /> Retry Komga
                    </button>
                  {/if}

                  {#if grp.presentation?.canRetryDownload}
                    <button
                      class="btn pill warn"
                      onclick={() => grp.presentation?.chapterId && act('POST', `/downloads/${grp.presentation.chapterId}/retry`)}
                    >
                      <Icon name="refresh" size={14} /> Try again
                    </button>
                  {/if}

                  {#if grp.presentation?.status === 'complete' || grp.presentation?.status === 'owned'}
                    {#if grp.chapters.length > 0}
                      <button
                        class="btn pill"
                        aria-label="Re-acquire {grp.label}"
                        disabled={downloading || grp.isBusy}
                        onclick={() => downloadVolume(grp)}
                        title="Already in Komga library. Click to re-acquire"
                      >
                        {#if grp.isBusy}
                          <span class="spin"><Icon name="spinner" size={14} stroke={3} /></span>
                        {:else}
                          <Icon name="refresh" size={14} />
                        {/if}
                        Re-acquire
                      </button>
                    {/if}
                  {:else if grp.isFullyDownloaded}
                    <span class="tag spot"><Icon name="check" size={14} /> Complete</span>
                  {:else if grp.isPartiallyDownloaded}
                    <button
                      class="btn pill"
                      aria-label="Download missing chapters for {grp.label}"
                      disabled={downloading || grp.isBusy || grp.missingCount === 0}
                      onclick={() => downloadVolume(grp)}
                    >
                      {#if grp.isBusy}
                        <span class="spin"><Icon name="spinner" size={14} stroke={3} /></span>
                      {:else}
                        <Icon name="download" size={14} />
                      {/if}
                      Missing ({grp.missingCount})
                    </button>
                  {:else if grp.chapters.length > 0}
                    <button
                      class="btn pill spot"
                      aria-label="Download {grp.label}"
                      disabled={downloading || grp.isBusy}
                      onclick={() => downloadVolume(grp)}
                    >
                      {#if grp.isBusy}
                        <span class="spin"><Icon name="spinner" size={14} stroke={3} /></span>
                      {:else}
                        <Icon name="download" size={14} />
                      {/if}
                      Download Volume
                    </button>
                  {/if}

                  {#if grp.presentation?.status !== 'owned' && grp.presentation?.status !== 'complete'}
                    <button
                      class="btn pill"
                      aria-label="Find release candidates for {grp.label}"
                      disabled={discoveringVolume === grp.volume}
                      onclick={() => grp.volume !== null && findReleasesForVolume(grp.volume)}
                      title="Discover release candidates for {grp.label}"
                    >
                      {#if discoveringVolume === grp.volume}
                        <span class="spin"><Icon name="spinner" size={14} stroke={3} /></span>
                      {:else}
                        <Icon name="search" size={14} />
                      {/if}
                      Find Releases
                    </button>
                    <button
                      class="btn mini flat inspect-cand-btn"
                      onclick={() => grp.volume !== null && (inspectingCandidateVolume = grp.volume)}
                      title="Inspect candidates and auto-acquire policy evaluation for {grp.label}"
                    >
                      <Icon name="eye" size={14} />
                      Inspect
                    </button>
                  {/if}
                </div>
              {/if}
            </div>

            <!-- Discovered candidates card list -->
            {#if grp.volume !== null && expandedCandidates.has(grp.volume)}
              {@const disc = seriesDiscovery.get(grp.volume)}
              {#if disc && disc.candidates.length > 0}
                <div class="discovered-candidates-box">
                  <div class="candidates-header">
                    <span class="cand-heading">Discovered Releases ({disc.candidates.length})</span>
                    <div style="display: flex; align-items: center; gap: 8px;">
                      <span class="cand-providers">Checked: {disc.providersChecked.join(', ')}</span>
                      <button
                        class="btn mini flat"
                        style="padding: 2px 6px; font-size: 11px;"
                        onclick={() => { inspectingCandidateVolume = grp.volume; }}
                        title="Open candidate transport & gate inspection"
                      >
                        <Icon name="eye" size={12} /> Inspect
                      </button>
                    </div>
                  </div>
                  <div class="candidates-list">
                    {#each disc.candidates as cand (cand.candidateId)}
                      <div class="candidate-row">
                        <div class="candidate-main">
                          <span class="candidate-title" title={cand.rawTitle}>{cand.title || cand.rawTitle}</span>
                          <div class="candidate-meta">
                            <span class="cand-badge match-{cand.matchType}">{cand.matchType.replace(/_/g, ' ')}</span>
                            <span class="cand-badge score-badge">Score: {cand.score.toFixed(0)}</span>
                            {#if cand.isDigital}
                              <span class="cand-badge digital-badge">Digital</span>
                            {/if}
                            {#if cand.isTrusted}
                              <span class="cand-badge trusted-badge">Trusted</span>
                            {/if}
                            {#if cand.seeders !== undefined && cand.seeders !== null}
                              <span class="cand-meta-text">{cand.seeders} seeds</span>
                            {/if}
                            {#if cand.sizeBytes}
                              <span class="cand-meta-text">{formatBytes(cand.sizeBytes)}</span>
                            {/if}
                            {#if cand.uploader}
                              <span class="cand-meta-text">by {cand.uploader}</span>
                            {/if}
                            <span class="cand-meta-text">via {cand.provider}</span>
                          </div>
                          {#if cand.scoreExplanation}
                            <div class="score-explanation">{cand.scoreExplanation}</div>
                          {/if}
                        </div>
                        <div class="candidate-actions">
                          {#if cand.provider === 'madokami'}
                            <button
                              class="btn mini cand-acquire-btn"
                              disabled
                              title="Madokami is discovery-only and cannot be acquired directly"
                            >
                              Madokami Only
                            </button>
                          {:else if cand.matchType === 'rejected'}
                            <button
                              class="btn mini cand-acquire-btn"
                              disabled
                              title="Rejected candidate cannot be acquired"
                            >
                              Rejected
                            </button>
                          {:else}
                            <button
                              class="btn mini spot cand-acquire-btn"
                              disabled={acquiringCandidates.has(cand.candidateId) || grp.ownershipStatus === 'owned'}
                              onclick={() => handleAcquireCandidate(grp.volume!, cand)}
                              title={grp.ownershipStatus === 'owned' ? 'Volume already owned in Komga' : `Acquire ${cand.title || cand.rawTitle}`}
                            >
                              {#if acquiringCandidates.has(cand.candidateId)}
                                <span class="spin"><Icon name="spinner" size={13} stroke={2.5} /></span> Acquiring…
                              {:else}
                                <Icon name="download" size={13} /> Acquire
                              {/if}
                            </button>
                          {/if}
                        </div>
                      </div>
                    {/each}
                  </div>
                </div>
              {/if}
            {/if}

            <!-- Contradiction Warning Banner -->
            {#if grp.presentation?.contradictionWarning}
              <div class="volume-warning-box">
                <Icon name="info" size={14} />
                <span>{grp.presentation.contradictionWarning}</span>
              </div>
            {/if}

            <!-- Active progress bar -->
            {#if grp.presentation?.progressPercent != null && (grp.presentation.status === 'acquiring' || grp.presentation.physicalState === 'downloading')}
              <div class="volume-progress-bar">
                <div class="fill" style:width="{grp.presentation.progressPercent}%"></div>
              </div>
            {/if}

            <!-- Empty volume notice when 0 chapters in reader source -->
            {#if grp.chapters.length === 0}
              <div class="empty-volume-notice">
                <span>No source chapters listed for this volume in the current reader source.</span>
                {#if grp.presentation?.status === 'owned' || grp.presentation?.status === 'complete'}
                  <span class="muted">Owned canonically in Komga ({grp.presentation.bookName ?? 'CBZ file present'}).</span>
                {:else}
                  <button class="btn pill sm" onclick={() => searchNyaa('volume', grp.volume ?? undefined)}>
                    <Icon name="search" size={12} /> Acquire via Nyaa
                  </button>
                {/if}
              </div>
            {/if}
          {/if}

          {#if grp.chapters.length > 0}
            <ul class="rows">
              {#each grp.chapters as chapter}
                <li class:done={chapter.read}>
                  <a class="main" href="#/read/{chapter.id}">
                    <strong>
                      {#if chapter.bookmark}<span class="kept"><Icon name="bookmark" size={14} fill /><span class="sr">Bookmarked.</span></span>{/if}
                      {#if (chapter.volume !== undefined && chapter.volume !== null ? chapter.volume : parseVolume(chapter.name)) !== null && !view.volumes}
                        <span class="tag vol">Vol. {chapter.volume ?? parseVolume(chapter.name)}</span>
                      {/if}
                      {chapter.name}
                    </strong>
                    <span>{about(chapter)}</span>
                  </a>
                  {#if isNew(chapter)}
                    <span class="tag spot">New</span>
                  {:else if !chapter.read && chapter.lastPageRead > 0 && chapter.pageCount}
                    <span class="meter" aria-hidden="true"><span style:width="{Math.round(((chapter.lastPageRead + 1) / chapter.pageCount) * 100)}%"></span></span>
                  {/if}
                  {#if chapter.downloaded}
                    <button
                      class="btn icon"
                      aria-label="Delete the saved file of {chapter.name}"
                      disabled={busyChapter[chapter.id]}
                      onclick={() => deleteFile(chapter)}
                    >
                      {#if busyChapter[chapter.id]}
                        <span class="spin"><Icon name="spinner" size={18} stroke={3} /></span>
                      {:else}
                        <Icon name="trash" />
                      {/if}
                    </button>
                  {:else}
                    <button
                      class="btn icon"
                      aria-label="Download {chapter.name}"
                      disabled={busyChapter[chapter.id]}
                      onclick={() => download([chapter])}
                    >
                      {#if busyChapter[chapter.id]}
                        <span class="spin"><Icon name="spinner" size={18} stroke={3} /></span>
                      {:else}
                        <Icon name="download" />
                      {/if}
                    </button>
                  {/if}
                  <!-- What is seldom wanted waits behind one button, so a row keeps to two. -->
                  <div class="menu own">
                    <button class="btn icon" aria-label="More for {chapter.name}" aria-expanded={opened === chapter.id} onclick={() => (opened = opened === chapter.id ? null : chapter.id)}>
                      <Icon name="more" fill />
                    </button>
                    {#if opened === chapter.id}
                      <div class="panel sheet">
                        {#if title.webUrl}
                          <a class="btn" href={title.webUrl} target="_blank" rel="noreferrer noopener">
                            <Icon name="globe" size={18} stroke={3} />Open on site
                          </a>
                        {/if}
                        <button class="btn" onclick={() => mark([chapter], !chapter.read)}>
                          <Icon name="check" size={18} stroke={3} />{chapter.read ? 'Mark unread' : 'Mark read'}
                        </button>
                        <button class="btn" onclick={() => bookmark(chapter)}>
                          <Icon name="bookmark" size={18} fill={chapter.bookmark} />{chapter.bookmark ? 'Take the bookmark off' : 'Bookmark'}
                        </button>
                      </div>
                    {/if}
                  </div>
                </li>
              {/each}
            </ul>
          {:else if grp.presentation}
            <div class="empty-volume-notice">
              <span>No reader extension chapters available for this volume.</span>
              {#if grp.presentation.status === 'owned' || grp.presentation.status === 'complete'}
                <span class="muted">Owned canonically in Komga ({grp.presentation.bookName ?? 'CBZ file present'}).</span>
              {:else}
                <button class="btn pill sm" onclick={() => searchNyaa('volume', grp.volume ?? undefined)}>
                  <Icon name="search" size={12} /> Acquire via Nyaa
                </button>
              {/if}
            </div>
          {/if}
          <ul class="rows">
            {#each grp.chapters as chapter}
              <li class:done={chapter.read}>
                <a class="main" href="#/read/{chapter.id}">
                  <strong>
                    {#if chapter.bookmark}<span class="kept"><Icon name="bookmark" size={14} fill /><span class="sr">Bookmarked.</span></span>{/if}
                    {#if (chapter.volume !== undefined && chapter.volume !== null ? chapter.volume : parseVolume(chapter.name)) !== null && !view.volumes}
                      <span class="tag vol">Vol. {chapter.volume ?? parseVolume(chapter.name)}</span>
                    {/if}
                    {chapter.name}
                  </strong>
                  <span>{about(chapter)}</span>
                </a>
                {#if isNew(chapter)}
                  <span class="tag spot">New</span>
                {:else if !chapter.read && chapter.lastPageRead > 0 && chapter.pageCount}
                  <span class="meter" aria-hidden="true"><span style:width="{Math.round(((chapter.lastPageRead + 1) / chapter.pageCount) * 100)}%"></span></span>
                {/if}
                {#if chapter.downloaded}
                  <button
                    class="btn icon"
                    aria-label="Delete the saved file of {chapter.name}"
                    disabled={busyChapter[chapter.id]}
                    onclick={() => deleteFile(chapter)}
                  >
                    {#if busyChapter[chapter.id]}
                      <span class="spin"><Icon name="spinner" size={18} stroke={3} /></span>
                    {:else}
                      <Icon name="trash" />
                    {/if}
                  </button>
                {:else}
                  <button
                    class="btn icon"
                    aria-label="Download {chapter.name}"
                    disabled={busyChapter[chapter.id]}
                    onclick={() => download([chapter])}
                  >
                    {#if busyChapter[chapter.id]}
                      <span class="spin"><Icon name="spinner" size={18} stroke={3} /></span>
                    {:else}
                      <Icon name="download" />
                    {/if}
                  </button>
                {/if}
                <!-- What is seldom wanted waits behind one button, so a row keeps to two. -->
                <div class="menu own">
                  <button class="btn icon" aria-label="More for {chapter.name}" aria-expanded={opened === chapter.id} onclick={() => (opened = opened === chapter.id ? null : chapter.id)}>
                    <Icon name="more" fill />
                  </button>
                  {#if opened === chapter.id}
                    <div class="panel sheet">
                      {#if title.webUrl}
                        <a class="btn" href={title.webUrl} target="_blank" rel="noreferrer noopener">
                          <Icon name="globe" size={18} stroke={3} />Open on site
                        </a>
                      {/if}
                      <button class="btn" onclick={() => mark([chapter], !chapter.read)}>
                        <Icon name="check" size={18} stroke={3} />{chapter.read ? 'Mark unread' : 'Mark read'}
                      </button>
                      <button class="btn" onclick={() => bookmark(chapter)}>
                        <Icon name="bookmark" size={18} fill={chapter.bookmark} />{chapter.bookmark ? 'Take the bookmark off' : 'Bookmark'}
                      </button>
                    </div>
                  {/if}
                </div>
              </li>
            {/each}
          </ul>
        {/each}
        {#if !refreshing && listed.length === 0}
          <Notice>{nothing}</Notice>
        {/if}
      </div>
      {/if}
    </div>

    <div class="dock">
      {#if resume && (!title.isCatalog || chapters.length > 0)}
        <a class="btn big spot" href="#/read/{resume.id}">
          {started ? 'Resume' : 'Start'} {chapterShort(resume)}<Icon name="arrow" size={18} stroke={3} />
        </a>
      {:else if chapters.length > 0}
        <a class="btn big" href="#/read/{chapters[chapters.length - 1].id}">Read again<Icon name="arrow" size={18} stroke={3} /></a>
      {/if}
      {#if title.webUrl && !title.isCatalog}
        <a class="btn big icon" href={title.webUrl} target="_blank" rel="noreferrer noopener" aria-label="Open on the source's site">
          <Icon name="globe" />
        </a>
      {/if}
    </div>
  {/if}
</div>

{#if executionModalOpen && activeExecution}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="modal-backdrop" onclick={() => (executionModalOpen = false)}>
    <div class="modal-content execution-modal" onclick={(e) => e.stopPropagation()}>
      <div class="modal-header">
        <div>
          <h3>Acquisition Execution</h3>
          <span class="muted">{activeExecution.title} (ID: <code>{activeExecution.id}</code>)</span>
        </div>
        <button class="btn icon close-btn" onclick={() => (executionModalOpen = false)} aria-label="Close">
          <Icon name="close" size={18} />
        </button>
      </div>

      <div class="modal-body">
        <!-- Execution Status Banner -->
        <div class="execution-status-banner">
          <div class="execution-status-row">
            <span class="tag {activeExecution.status === 'COMPLETED' ? 'spot' : ['PARTIAL', 'FAILED', 'CANCELLED', 'STALE'].includes(activeExecution.status) ? 'warn' : 'spot'}" style="font-weight: 700; font-size: 0.9rem;">
              {activeExecution.status === 'NEEDS_REVIEW' ? 'Needs Review' : activeExecution.status === 'IMPORTING' ? 'Importing books' : activeExecution.status}
            </span>
            {#if activeExecution.statusMessage}
              <span class="muted">{activeExecution.statusMessage}</span>
            {/if}
          </div>

          <!-- Phase progression breadcrumb -->
          <div class="execution-pipeline-steps">
            {#each ['APPROVED', 'PREFLIGHT', 'REVALIDATING', 'QUEUED', 'DOWNLOADING', 'VERIFYING', 'PUBLISHING', 'RECONCILING', 'COMPLETED'] as phase, idx}
              <span class="step-badge {activeExecution.status === phase ? 'current' : ''}">
                {phase}
              </span>
              {#if idx < 8}
                <span class="step-arrow">→</span>
              {/if}
            {/each}
          </div>

          {#if activeExecution.failureReason}
            <div class="execution-notice error">
              <strong>Failure:</strong> {activeExecution.failureReason}
            </div>
          {/if}
          {#if activeExecution.cancellationReason}
            <div class="execution-notice warn">
              <strong>Cancelled:</strong> {activeExecution.cancellationReason}
            </div>
          {/if}
        </div>

        <!-- Items Breakdown -->
        <h4 style="margin-top: 1rem; margin-bottom: 0.5rem;">Acquisition Items ({activeExecution.items.length})</h4>
        <div class="execution-items-list">
          {#each activeExecution.items as item (item.id)}
            <div class="execution-item-card {item.status.toLowerCase()}">
              <div class="execution-item-header">
                <span class="tag {item.status === 'COMPLETED' ? 'spot' : item.status === 'FAILED' ? 'warn' : ''}">
                  {item.status === 'NEEDS_REVIEW' ? 'Needs Review' : item.status === 'IMPORTING' ? 'Importing books' : item.status}
                </span>
                <strong class="item-candidate-title">{item.frozenCandidate.title}</strong>
                <span class="tag">{item.frozenCandidate.provider.toUpperCase()}</span>
              </div>
              <div class="item-meta-row">
                <span>Targets: <strong>{item.frozenCandidate.providerMetadata.inspectPayload ? 'Physical payload · review books in Downloads' : `Volumes ${item.expectedUnits.join(', ')}`}</strong></span>
                {#if item.frozenCandidate.size}
                  <span>Size: <strong>{Math.round(item.frozenCandidate.size / (1024 * 1024))} MiB</strong></span>
                {/if}
                {#if item.downloadJobId}
                  <span>Job ID: <strong>#{item.downloadJobId}</strong></span>
                {/if}
                {#if item.verificationState}
                  <span>Verification: <strong>{item.verificationState}</strong></span>
                {/if}
                {#if item.publicationState}
                  <span>Publication: <strong>{item.publicationState}</strong></span>
                {/if}
              </div>
              {#if item.errorMessage}
                <div class="item-error-box">
                  <Icon name="info" size={14} />
                  <span>{item.errorMessage}</span>
                </div>
              {/if}
            </div>
          {/each}
        </div>
      </div>

      <div class="modal-footer">
        {#if activeExecution && ['APPROVED', 'PREFLIGHT', 'REVALIDATING', 'QUEUED', 'DOWNLOADING', 'VERIFYING', 'PUBLISHING', 'RECONCILING'].includes(activeExecution.status)}
          <button class="btn danger" onclick={() => activeExecution && handleCancelExecution(activeExecution.id)} disabled={executionActionLoading}>
            Cancel Execution
          </button>
        {/if}
        {#if activeExecution && ['PARTIAL', 'FAILED'].includes(activeExecution.status)}
          <button class="btn spot" onclick={() => activeExecution && handleRetryExecution(activeExecution.id)} disabled={executionActionLoading}>
            Retry Failed Items
          </button>
        {/if}
        <button class="btn" onclick={() => (executionModalOpen = false)}>Close</button>
      </div>
    </div>
  </div>
{/if}

<style>
  .page {
    gap: 20px;
    padding-bottom: calc(120px + var(--safe-bottom));
  }

  .bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  /* With the menu along the bottom this screen stands alone, and its bar is the top of it: always there, for the way back. */
  :global(:root[data-nav='tabs']) .page {
    padding-top: 0;
  }

  :global(:root[data-nav='tabs']) .bar {
    position: sticky;
    top: var(--safe-top);
    z-index: 5;
    margin: 0 calc(-1 * var(--gutter));
    padding: 10px var(--gutter);
    border-bottom: 3px solid var(--ink);
    background: var(--paper);
  }

  .menu {
    position: relative;
  }

  .sheet {
    position: absolute;
    top: 52px;
    right: 0;
    z-index: 5;
    display: flex;
    flex-direction: column;
    min-width: 240px;
    max-height: 70vh;
    overflow-y: auto;
  }

  .sheet .btn {
    justify-content: flex-start;
    border-width: 0 0 2px;
  }

  .sheet .btn:last-child {
    border-bottom: 0;
  }

  .link {
    text-decoration: underline;
  }

  .cats {
    display: flex;
    flex-direction: column;
  }

  .cats span {
    padding: 10px 14px 6px;
    font-size: 11px;
    font-weight: 900;
    letter-spacing: 0.12em;
    text-transform: uppercase;
  }

  .columns {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 28px 48px;
  }

  @media (min-width: 960px) {
    .columns {
      grid-template-columns: minmax(0, 5fr) minmax(0, 7fr);
      align-items: start;
    }
  }

  .about {
    display: flex;
    flex-direction: column;
    gap: 18px;
  }

  .hero {
    display: flex;
    gap: 22px;
    padding: 6px 4px 0;
  }

  .art {
    flex: 0 0 clamp(110px, 30%, 170px);
  }

  .facts {
    display: flex;
    flex-direction: column;
    gap: 10px;
    min-width: 0;
  }

  .facts h1 {
    font-size: clamp(24px, 4.4vw, 40px);
    overflow-wrap: anywhere;
  }

  .facts strong,
  .facts > span {
    font-size: 13px;
    font-weight: 700;
  }

  .stats {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    border: 3px solid var(--ink);
    background: var(--surface);
  }

  .stats div {
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 10px 4px;
    border-right: 3px solid var(--ink);
  }

  .stats div:last-child {
    border-right: 0;
  }

  .stats .hot {
    background: var(--spot);
    color: var(--on-spot);
  }

  .stats .display {
    font-size: 22px;
    line-height: 1.15;
  }

  .stats span:last-child {
    font-size: 11px;
    font-weight: 900;
    letter-spacing: 0.1em;
    text-transform: uppercase;
  }

  .ownership-summary {
    border: 3px solid var(--ink);
    background: var(--surface);
    padding: 10px 14px;
    margin-top: 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    box-shadow: var(--sh-4);
  }

  .ownership-summary.unavailable {
    background: var(--paper-warm, var(--surface));
  }

  .ownership-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .ownership-badge-title {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
    font-weight: 900;
    letter-spacing: 0.12em;
    text-transform: uppercase;
    color: var(--ink);
  }

  .ownership-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .btn.mini {
    padding: 2px 8px;
    min-height: 26px;
    font-size: 11px;
    font-weight: 800;
    border-width: 2px;
  }

  .ownership-body {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 12px;
  }

  .ownership-metrics-row {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 16px;
  }

  .ownership-metric-col {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .ownership-metric {
    font-size: 14px;
    font-weight: 800;
    letter-spacing: 0.05em;
  }

  .ownership-metric strong {
    font-size: 18px;
    font-family: var(--display, inherit);
  }

  .ownership-expl {
    font-size: 12px;
    font-weight: 700;
    opacity: 0.75;
  }

  .ownership-details-box {
    margin-top: 6px;
    padding-top: 8px;
    border-top: 2px dashed var(--ink);
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 12px;
  }

  .detail-row {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
  }

  .detail-k {
    font-weight: 800;
    min-width: 110px;
    opacity: 0.7;
  }

  .detail-v {
    font-weight: 700;
  }

  .detail-id {
    font-size: 11px;
    opacity: 0.75;
    background: var(--paper, #f5f5f5);
    padding: 1px 4px;
  }

  .capitalize {
    text-transform: capitalize;
  }

  .text {
    font-size: 14px;
    line-height: 1.5;
    white-space: pre-line;
    overflow-wrap: anywhere;
  }

  .clamp {
    display: -webkit-box;
    overflow: hidden;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 5;
    line-clamp: 5;
  }

  .more {
    align-self: flex-start;
  }

  .genres .tag {
    letter-spacing: 0.06em;
  }

  .chapters {
    display: flex;
    flex-direction: column;
    gap: 12px;
    min-width: 0;
  }

  .chapters h2 {
    font-size: 20px;
  }

  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .done .main {
    color: var(--muted);
  }

  .done .main strong {
    font-weight: 700;
  }

  .meter {
    flex: 0 0 56px;
  }

  .sorter select {
    max-width: 220px;
  }

  .uploader-filter {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin-top: 14px;
    padding-bottom: 2px;
  }

  .uploader-label {
    font-size: 13px;
    font-weight: 700;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--muted);
  }

  .uploader-filter .pills {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
  }

  .own .sheet {
    min-width: 200px;
  }

  .kept {
    display: inline-flex;
    margin-right: 4px;
    vertical-align: -1px;
  }

  .dock {
    position: fixed;
    right: 0;
    bottom: var(--tabs);
    left: 0;
    z-index: 4;
    display: flex;
    justify-content: center;
    gap: 14px;
    padding: 14px max(var(--gutter), var(--safe-right)) calc(14px + var(--safe-bottom)) max(var(--gutter), var(--safe-left));
    border-top: 3px solid var(--ink);
    background: var(--paper);
  }

  .dock .btn:first-child {
    flex: 0 1 420px;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .volume-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 12px;
    margin-top: 16px;
    background: var(--surface);
    border: 3px solid var(--ink);
    box-shadow: 2px 2px 0 var(--ink);
  }

  .volume-info {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .volume-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .volume-header h3 {
    margin: 0;
    font-size: 14px;
    letter-spacing: 0.08em;
  }

  .tag.vol {
    display: inline-block;
    margin-right: 6px;
    padding: 1px 6px;
    font-size: 11px;
    font-weight: 900;
    background: var(--surface);
    border: 1.5px solid var(--ink);
  }

  .nyaa-discovery-card {
    border: 2px solid var(--ink);
    background: var(--paper);
    padding: 16px;
    margin: 16px 0;
    box-shadow: 3px 3px 0 var(--ink);
  }

  .nyaa-header-row {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 12px;
    flex-wrap: wrap;
    margin-bottom: 8px;
  }

  .nyaa-title {
    margin: 0;
    font-size: 15px;
    letter-spacing: 0.08em;
  }

  .nyaa-subtext {
    font-size: 12px;
    opacity: 0.75;
  }

  .nyaa-loading-box {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 16px;
    font-size: 14px;
    opacity: 0.85;
  }

  .nyaa-muted {
    font-size: 13px;
    opacity: 0.7;
    margin: 12px 0 4px;
  }

  .candidate-list {
    list-style: none;
    padding: 0;
    margin: 12px 0 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .candidate-item {
    display: flex;
    justify-content: space-between;
    align-items: center;
    gap: 16px;
    border: 1.5px solid var(--ink);
    background: var(--surface);
    padding: 12px;
    box-shadow: 2px 2px 0 var(--ink);
  }

  .candidate-item.owned {
    opacity: 0.75;
  }

  .candidate-main {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .candidate-badges {
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
  }

  .candidate-title {
    font-size: 14px;
    line-height: 1.35;
    word-break: break-word;
  }

  .candidate-meta {
    display: flex;
    gap: 8px;
    font-size: 12px;
    opacity: 0.8;
    flex-wrap: wrap;
  }

  .candidate-meta .seeders strong {
    color: var(--accent, #008800);
  }

  .candidate-action {
    flex-shrink: 0;
  }

  .nyaa-controls {
    display: flex;
    flex-direction: column;
    gap: 10px;
    margin-bottom: 14px;
    padding: 10px 12px;
    background: var(--shade);
    border: 2px solid var(--ink);
    border-radius: var(--radius);
  }

  .nyaa-filter-bar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 12px;
  }

  .filter-group {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .filter-label {
    font-size: 11px;
    font-weight: 700;
    text-transform: uppercase;
    opacity: 0.7;
    letter-spacing: 0.5px;
  }

  .pill-group {
    display: flex;
    background: var(--paper);
    border: 1px solid var(--ink);
    border-radius: 999px;
    padding: 2px;
    gap: 2px;
  }

  .filter-pill {
    background: none;
    border: none;
    font-size: 11px;
    font-weight: 600;
    padding: 2px 8px;
    border-radius: 999px;
    cursor: pointer;
    color: inherit;
    transition: all 0.15s ease;
  }

  .filter-pill.active {
    background: var(--ink);
    color: var(--paper);
  }

  .select-compact {
    padding: 3px 8px;
    font-size: 12px;
    height: auto;
    border: 1px solid var(--ink);
    border-radius: var(--radius);
    background: var(--paper);
  }

  .targeted-search-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 6px 10px;
    background: var(--paper);
    border-left: 3px solid var(--accent);
    font-size: 12px;
  }

  .smart-badge {
    font-weight: 700;
    letter-spacing: 0.5px;
  }

  .coverage-pill {
    font-size: 11px;
  }

  .candidate-explanation {
    font-size: 12px;
    color: var(--ink);
    opacity: 0.9;
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }

  .btn-text-score {
    background: none;
    border: none;
    font-size: 11px;
    color: var(--accent);
    cursor: pointer;
    text-decoration: underline;
    padding: 0;
  }

  .score-breakdown-panel {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(110px, 1fr));
    gap: 6px;
    padding: 8px 10px;
    background: var(--shade);
    border: 1px dashed var(--ink);
    border-radius: var(--radius);
    font-size: 11px;
  }

  .score-col.penalty {
    color: var(--error, #cc0000);
  }

  /* Modal Backdrop & Card */
  .modal-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1000;
    background: rgba(0, 0, 0, 0.6);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 16px;
  }

  .modal-card.collection-modal {
    background: var(--paper);
    border: 3px solid var(--ink);
    border-radius: var(--radius);
    box-shadow: 4px 4px 0 var(--ink);
    width: 100%;
    max-width: 640px;
    max-height: 85vh;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .modal-header {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    padding: 16px 20px;
    border-bottom: 2px solid var(--ink);
    background: var(--shade);
  }

  .modal-title {
    font-size: 18px;
    margin: 4px 0 2px;
    word-break: break-word;
  }

  .modal-subtext {
    font-size: 13px;
    opacity: 0.85;
  }

  .text-spot {
    color: var(--accent);
  }

  .modal-body {
    padding: 16px 20px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .mode-selector-card {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .selector-title {
    font-size: 12px;
    font-weight: 700;
    text-transform: uppercase;
    opacity: 0.7;
  }

  .mode-options {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .mode-label {
    display: flex;
    align-items: flex-start;
    gap: 10px;
    padding: 10px 12px;
    border: 2px solid var(--ink);
    border-radius: var(--radius);
    background: var(--paper);
    cursor: pointer;
    transition: all 0.15s ease;
  }

  .mode-label.selected {
    background: var(--shade);
    border-color: var(--accent);
    box-shadow: 2px 2px 0 var(--ink);
  }

  .mode-desc {
    display: block;
    font-size: 12px;
    opacity: 0.75;
    margin-top: 2px;
  }

  .collection-units-section {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .units-header-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }



  .quick-select {
    display: flex;
    gap: 6px;
    font-size: 11px;
  }

  .btn-text {
    background: none;
    border: none;
    padding: 0;
    font-size: 11px;
    color: var(--accent);
    cursor: pointer;
    text-decoration: underline;
  }

  .units-scroll-list {
    max-height: 240px;
    overflow-y: auto;
    border: 2px solid var(--ink);
    border-radius: var(--radius);
    display: flex;
    flex-direction: column;
  }

  .unit-row {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 12px;
    border-bottom: 1px solid var(--ink);
    cursor: pointer;
    font-size: 13px;
  }

  .unit-row:last-child {
    border-bottom: none;
  }

  .unit-row.unit-owned {
    opacity: 0.7;
    background: var(--shade);
  }

  .unit-row-info {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .unit-filename {
    font-size: 11px;
    opacity: 0.7;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .modal-footer {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 12px;
    padding: 12px 20px;
    border-top: 2px solid var(--ink);
    background: var(--shade);
  }

  @media (max-width: 640px) {
    .candidate-item {
      flex-direction: column;
      align-items: flex-start;
    }
    .candidate-action {
      align-self: flex-end;
    }
  }

  @media (max-width: 640px) {
    .site-label {
      display: none;
    }
  }

  /* Missing content overview & profile row */
  .missing-content-overview-row {
    margin-top: 0.75rem;
    padding-top: 0.75rem;
    border-top: 1px dashed var(--border-color, rgba(255, 255, 255, 0.15));
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    align-items: center;
    gap: 0.75rem;
  }

  .missing-status-line {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .planner-actions-row {
    display: flex;
    gap: 0.5rem;
    flex-wrap: wrap;
  }

  .title-profile-row {
    margin-top: 0.5rem;
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.85rem;
  }

  /* Plan Modal */
  .plan-modal {
    max-width: 680px;
  }

  .plan-header-banner {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
    padding-bottom: 0.75rem;
    border-bottom: 1px solid var(--border-color, rgba(255, 255, 255, 0.1));
  }

  .plan-status-badges {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }

  .plan-stale-notice {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    color: var(--spot, #ff7a00);
    font-size: 0.82rem;
  }

  .plan-items-list {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .plan-candidate-card {
    background: var(--card-bg, rgba(255, 255, 255, 0.03));
    border: 1px solid var(--border-color, rgba(255, 255, 255, 0.1));
    border-radius: 8px;
    padding: 0.85rem 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .plan-candidate-card.recommended {
    border-color: var(--spot, #ff7a00);
  }

  .plan-candidate-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }

  .candidate-checkbox-label {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    cursor: pointer;
  }

  .candidate-meta-row {
    display: flex;
    flex-wrap: wrap;
    gap: 1rem;
    font-size: 0.82rem;
    color: var(--muted, #888);
  }

  .candidate-explanations-box {
    margin-top: 0.35rem;
    display: flex;
    flex-direction: column;
    gap: 0.2rem;
    font-size: 0.8rem;
  }

  .why-rec-line {
    color: #4ade80;
  }

  .why-low-line {
    color: #f87171;
  }

  .alternatives-toggle-row {
    margin-top: 0.75rem;
  }

  .alternatives-list {
    margin-top: 0.5rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .dry-run-safety-box {
    margin-top: 1rem;
    display: flex;
    align-items: flex-start;
    gap: 0.75rem;
    padding: 0.75rem 1rem;
    background: rgba(255, 122, 0, 0.08);
    border: 1px solid rgba(255, 122, 0, 0.25);
    border-radius: 6px;
    font-size: 0.82rem;
  }

  /* Execution Modal & Progress */
  .execution-modal {
    max-width: 720px;
  }

  .execution-status-banner {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
    padding-bottom: 0.75rem;
    border-bottom: 1px solid var(--border-color, rgba(255, 255, 255, 0.1));
  }

  .execution-status-row {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }

  .execution-pipeline-steps {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.35rem;
    font-size: 0.75rem;
  }

  .step-badge {
    padding: 2px 6px;
    border-radius: 4px;
    background: rgba(255, 255, 255, 0.05);
    color: var(--muted, #888);
  }

  .step-badge.current {
    background: var(--spot, #ff7a00);
    color: #fff;
    font-weight: 700;
  }

  .step-arrow {
    color: var(--muted, #555);
  }

  .execution-notice {
    padding: 0.5rem 0.75rem;
    border-radius: 6px;
    font-size: 0.82rem;
  }

  .execution-notice.error {
    background: rgba(239, 68, 68, 0.1);
    border: 1px solid rgba(239, 68, 68, 0.3);
    color: #ef4444;
  }

  .execution-notice.warn {
    background: rgba(245, 158, 11, 0.1);
    border: 1px solid rgba(245, 158, 11, 0.3);
    color: #f59e0b;
  }

  .execution-items-list {
    display: flex;
    flex-direction: column;
    gap: 0.75rem;
  }

  .execution-item-card {
    background: var(--card-bg, rgba(255, 255, 255, 0.03));
    border: 1px solid var(--border-color, rgba(255, 255, 255, 0.1));
    border-radius: 8px;
    padding: 0.75rem 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.4rem;
  }

  .execution-item-header {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .item-candidate-title {
    flex: 1;
    font-size: 0.9rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .item-meta-row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.85rem;
    font-size: 0.8rem;
    color: var(--muted, #888);
  }

  .item-error-box {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    color: #ef4444;
    font-size: 0.8rem;
    margin-top: 0.25rem;
  }

  .inferred-badge-row {
    margin-top: -0.2rem;
    margin-bottom: 0.2rem;
  }

  /* Execution History Section */
  .executions-history-section {
    margin-top: 0.75rem;
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .executions-history-list {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .execution-history-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0.45rem 0.75rem;
    background: var(--card-bg, rgba(255, 255, 255, 0.03));
    border: 1px solid var(--border-color, rgba(255, 255, 255, 0.08));
    border-radius: 6px;
    cursor: pointer;
    font-size: 0.82rem;
  }

  .execution-history-row:hover {
    background: rgba(255, 255, 255, 0.06);
  }

  .view-details-arrow {
    color: var(--spot, #ff7a00);
    font-weight: 600;
    font-size: 0.8rem;
  }

  /* Series Summary & Normalized Volume Status */
  .series-summary-wrapper {
    margin-bottom: 1.25rem;
  }

  .volume-group-row {
    margin-top: 1.25rem;
    margin-bottom: 0.5rem;
  }

  .status-badge {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    padding: 0.2rem 0.6rem;
    border-radius: 9999px;
    font-size: 0.78rem;
    font-weight: 600;
    letter-spacing: 0.02em;
    line-height: 1.2;
  }

  .status-badge.status-complete,
  .status-badge.status-neutral {
    background: rgba(34, 197, 94, 0.15);
    color: #4ade80;
    border: 1px solid rgba(34, 197, 94, 0.3);
  }

  .status-badge.status-active {
    background: rgba(59, 130, 246, 0.15);
    color: #60a5fa;
    border: 1px solid rgba(59, 130, 246, 0.3);
  }

  .status-badge.status-waiting {
    background: rgba(245, 158, 11, 0.15);
    color: #f59e0b;
    border: 1px solid rgba(245, 158, 11, 0.3);
  }

  .status-badge.status-attention {
    background: rgba(239, 68, 68, 0.15);
    color: #f87171;
    border: 1px solid rgba(239, 68, 68, 0.3);
  }

  .sub-states {
    display: inline-flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 0.5rem;
    font-size: 0.75rem;
    color: var(--muted, #888);
  }

  .sub-state {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
  }

  .sub-state.physical {
    color: var(--fg, #e2e8f0);
  }

  .sub-state.metadata {
    color: var(--spot, #ff7a00);
  }

  .sub-state.metadata.metadata-error {
    color: #ef4444;
  }

  .volume-warning-box {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    padding: 0.5rem 0.75rem;
    background: rgba(245, 158, 11, 0.12);
    border: 1px solid rgba(245, 158, 11, 0.3);
    border-radius: 6px;
    color: #f59e0b;
    font-size: 0.8rem;
    margin: 0.25rem 0 0.5rem;
  }

  .volume-progress-bar {
    height: 4px;
    background: rgba(255, 255, 255, 0.1);
    border-radius: 2px;
    overflow: hidden;
    margin: 0.25rem 0;
  }

  .volume-progress-bar .fill {
    height: 100%;
    background: var(--spot, #ff7a00);
    border-radius: 2px;
    transition: width 0.3s ease;
  }

  .empty-volume-notice {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 0.5rem;
    padding: 0.6rem 0.9rem;
    background: rgba(255, 255, 255, 0.02);
    border: 1px dashed var(--border-color, rgba(255, 255, 255, 0.1));
    border-radius: 6px;
    font-size: 0.82rem;
    color: var(--muted, #888);
    margin: 0.35rem 0 0.75rem;
  }

  .candidate-badge {
    cursor: pointer;
    background: var(--surface-2);
    border: 1px solid var(--ink);
  }

  .candidate-toggle-btn {
    font-size: 0.8rem;
    padding: 3px 8px;
    display: inline-flex;
    align-items: center;
    gap: 4px;
  }

  .discovered-candidates-box {
    margin: 4px 0 12px;
    padding: 10px 12px;
    background: var(--surface-2, rgba(255, 255, 255, 0.03));
    border: 1px solid var(--edge, rgba(255, 255, 255, 0.1));
    border-radius: var(--radius, 6px);
  }

  .candidates-header {
    display: flex;
    justify-content: space-between;
    align-items: center;
    margin-bottom: 8px;
    font-size: 0.82rem;
    font-weight: 600;
  }

  .cand-providers {
    font-size: 0.75rem;
    color: var(--subtle, #888);
  }

  .candidates-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .candidate-row {
    padding: 8px 10px;
    background: var(--surface, rgba(0, 0, 0, 0.2));
    border: 1px solid var(--edge, rgba(255, 255, 255, 0.08));
    border-radius: 4px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
  }

  .candidate-main {
    display: flex;
    flex-direction: column;
    gap: 4px;
    flex: 1;
    min-width: 0;
  }

  .candidate-actions {
    display: flex;
    align-items: center;
    flex-shrink: 0;
  }

  .cand-acquire-btn {
    white-space: nowrap;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-size: 0.8rem;
    padding: 4px 10px;
  }

  .candidate-title {
    font-weight: 500;
    font-size: 0.88rem;
    word-break: break-all;
  }

  .candidate-meta {
    display: flex;
    gap: 6px;
    align-items: center;
    flex-wrap: wrap;
    font-size: 0.78rem;
  }

  .cand-badge {
    padding: 1px 5px;
    border-radius: 3px;
    font-size: 0.72rem;
    font-weight: 600;
    text-transform: capitalize;
  }

  .cand-badge.match-exact_volume {
    background: #10b981;
    color: white;
  }

  .cand-badge.match-volume_range_containing_target {
    background: #3b82f6;
    color: white;
  }

  .cand-badge.match-series_pack {
    background: #8b5cf6;
    color: white;
  }

  .cand-badge.match-possible_match {
    background: #f59e0b;
    color: white;
  }

  .cand-badge.score-badge {
    background: var(--surface-3, #333);
    color: var(--ink, #eee);
    border: 1px solid var(--edge, #555);
  }

  .cand-badge.digital-badge {
    background: #0284c7;
    color: white;
  }

  .cand-badge.trusted-badge {
    background: #059669;
    color: white;
  }

  .cand-meta-text {
    color: var(--subtle, #999);
  }

  .score-explanation {
    font-size: 0.74rem;
    color: var(--subtle, #888);
    font-style: italic;
    margin-top: 1px;
  }

  .catalog-header-badge {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    margin: 4px 0;
  }

  .catalog-tag {
    font-size: 11px;
    font-weight: 800;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    background: var(--spot);
    color: var(--on-spot);
    padding: 2px 8px;
    border-radius: 3px;
    border: 1px solid var(--ink);
  }

  .mb-link-tag {
    font-size: 11px;
    font-weight: 700;
    font-family: monospace;
    background: var(--paper);
    color: var(--ink);
    padding: 2px 8px;
    border-radius: 3px;
    border: 1px solid var(--ink);
    text-decoration: none;
  }

  .mb-link-tag:hover {
    background: color-mix(in srgb, var(--spot) 30%, var(--paper));
  }

  .conversion-banner {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 14px 18px;
    border: 2px solid var(--ink);
    border-radius: 4px;
    box-shadow: var(--sh-3);
    margin: 16px 0;
  }

  .conversion-banner.convert-prompt {
    background: color-mix(in srgb, var(--spot) 15%, var(--paper));
  }

  .conversion-banner.converted {
    background: #e8f4fd;
  }

  .banner-text {
    flex: 1;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .banner-text strong {
    font-size: 14px;
    font-weight: 800;
  }

  .banner-text span {
    font-size: 12px;
    color: var(--muted);
    line-height: 1.35;
  }

  .banner-actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .reading-section {
    margin-top: 24px;
  }

  .reading-card {
    background: var(--paper);
    border: 2px solid var(--ink);
    box-shadow: var(--sh-3);
    border-radius: 4px;
    padding: 20px;
    margin-top: 12px;
  }

  .reading-attached-info {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .attached-header {
    display: flex;
    align-items: baseline;
    gap: 8px;
    font-size: 15px;
  }

  .reading-status-label {
    font-weight: 600;
    color: var(--muted);
  }

  .reading-actions {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 10px;
    margin-top: 8px;
  }

  .reading-empty-state {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 12px 0;
  }

  .reading-state-title {
    font-size: 16px;
    font-weight: 800;
    margin: 0;
    color: var(--ink);
  }

  .acquisition-hub-section {
    background: var(--paper);
    border: 2px solid var(--ink);
    box-shadow: var(--sh-3);
    border-radius: 4px;
    padding: 16px;
    margin: 16px 0;
  }

  .hub-header {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin-bottom: 12px;
  }

  .hub-title {
    font-size: 14px;
    font-weight: 800;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    color: var(--ink);
  }

  .hub-subtitle {
    font-size: 12px;
    color: var(--muted);
  }

  .hub-actions-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: 10px;
  }

  .hub-action-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    padding: 10px 14px;
    border: 2px solid var(--ink);
    border-radius: 4px;
    background: var(--surface);
    color: var(--ink);
    font-weight: 700;
    font-size: 13px;
    text-decoration: none;
    cursor: pointer;
    transition: background 0.15s, transform 0.1s;
    box-shadow: 2px 2px 0 var(--ink);
  }

  .hub-action-btn:hover:not(:disabled) {
    background: var(--paper);
    transform: translateY(-1px);
  }

  .hub-action-btn.primary {
    background: var(--spot);
    color: var(--paper);
  }

  .hub-action-btn:disabled {
    opacity: 0.6;
    cursor: not-allowed;
  }

  .attached-sources-list {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .attached-source-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    padding: 12px 14px;
    background: var(--surface);
    border: 1.5px solid var(--ink);
    border-radius: 4px;
  }

  .source-info-col {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .source-title-line {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 15px;
  }

  .source-meta-line {
    font-size: 12px;
    color: var(--muted);
  }

  .source-actions-line {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  /* Release Schedule Card */
  .title-release-schedule-card {
    border: 2px solid var(--ink);
    background: var(--paper);
    padding: 1rem 1.25rem;
    display: flex;
    flex-direction: column;
    gap: 0.85rem;
    box-shadow: 3px 3px 0 var(--ink);
    margin-top: 0.5rem;
  }

  .schedule-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    flex-wrap: wrap;
    gap: 0.75rem;
  }

  .schedule-title-wrap {
    display: flex;
    align-items: center;
    gap: 0.5rem;
  }

  .schedule-icon {
    display: flex;
    align-items: center;
    color: var(--accent, #6366f1);
  }

  .schedule-heading {
    font-size: 1rem;
    font-weight: 700;
    margin: 0;
  }

  .source-tag {
    font-size: 0.75rem;
    background: var(--ink);
    color: var(--paper);
    padding: 0.15rem 0.4rem;
    border-radius: 3px;
  }

  .conf-tag {
    font-size: 0.7rem;
    font-weight: 700;
    padding: 0.15rem 0.4rem;
    border-radius: 3px;
    border: 1px solid var(--ink);
  }

  .conf-tag.exact {
    background: #10b981;
    color: #fff;
    border-color: #059669;
  }

  .conf-tag.high {
    background: #3b82f6;
    color: #fff;
    border-color: #2563eb;
  }

  .conf-tag.ambig {
    background: #f59e0b;
    color: #fff;
    border-color: #d97706;
  }

  .schedule-actions {
    display: flex;
    align-items: center;
    gap: 0.75rem;
  }

  .last-checked {
    font-size: 0.8rem;
    color: var(--muted, #666);
  }

  .next-release-banner {
    background: rgba(99, 102, 241, 0.08);
    border: 1.5px solid var(--accent, #6366f1);
    border-radius: 4px;
    padding: 0.75rem 1rem;
  }

  .next-release-main {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .nr-badge {
    font-size: 0.68rem;
    font-weight: 800;
    letter-spacing: 0.05em;
    color: var(--accent, #6366f1);
  }

  .nr-title-line {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    flex-wrap: wrap;
  }

  .nr-vol {
    font-size: 1.15rem;
    font-weight: 700;
  }

  .nr-date {
    font-size: 0.95rem;
    font-weight: 600;
    color: var(--ink);
  }

  .countdown-badge {
    font-size: 0.75rem;
    font-weight: 700;
    padding: 0.15rem 0.5rem;
    border-radius: 999px;
  }

  .countdown-badge.today {
    background: #ef4444;
    color: #fff;
  }

  .countdown-badge.in-future {
    background: var(--accent, #6366f1);
    color: #fff;
  }

  .countdown-badge.past {
    background: var(--muted, #9ca3af);
    color: #fff;
  }

  .nr-meta-line {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    font-size: 0.8rem;
    color: var(--muted, #666);
    flex-wrap: wrap;
  }

  .meta-item {
    display: inline-flex;
    align-items: center;
    gap: 0.25rem;
  }

  .ownership-tag {
    font-size: 0.7rem;
    font-weight: 600;
    padding: 0.1rem 0.4rem;
    border-radius: 3px;
  }

  .ownership-tag.owned {
    background: rgba(16, 185, 129, 0.15);
    color: #065f46;
  }

  .ownership-tag.missing {
    background: rgba(245, 158, 11, 0.15);
    color: #92400e;
  }

  .upcoming-volumes-section {
    display: flex;
    flex-direction: column;
    gap: 0.5rem;
  }

  .subhead-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .subhead-title {
    font-size: 0.85rem;
    font-weight: 700;
    color: var(--ink);
  }

  .upcoming-volumes-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(180px, 1fr));
    gap: 0.5rem;
  }

  .upcoming-vol-card {
    border: 1px solid var(--line, #ccc);
    background: rgba(0, 0, 0, 0.02);
    padding: 0.5rem 0.65rem;
    border-radius: 4px;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  .uv-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.25rem;
  }

  .uv-vol {
    font-weight: 700;
    font-size: 0.85rem;
  }

  .uv-day {
    font-size: 0.7rem;
    font-weight: 600;
    padding: 0.05rem 0.35rem;
    border-radius: 999px;
  }

  .uv-day.today {
    background: #ef4444;
    color: #fff;
  }

  .uv-day.in-future {
    background: var(--accent, #6366f1);
    color: #fff;
  }

  .uv-day.past {
    background: var(--muted, #9ca3af);
    color: #fff;
  }

  .uv-date {
    font-size: 0.8rem;
    color: var(--ink);
  }

  .uv-bottom {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 0.7rem;
    color: var(--muted, #666);
    margin-top: 0.15rem;
  }

  .uv-own.owned {
    color: #065f46;
    font-weight: 600;
  }

  .recent-history-section {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }

  .text-btn {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
    font-size: 0.8rem;
  }

  .recent-history-list {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
    padding: 0.35rem 0.5rem;
    background: rgba(0, 0, 0, 0.02);
    border-radius: 4px;
  }

  .recent-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 0.8rem;
    padding: 0.2rem 0;
    border-bottom: 1px dashed var(--line, #e5e7eb);
  }

  .recent-row:last-child {
    border-bottom: none;
  }

  .rr-title {
    font-weight: 600;
  }

  .rr-date {
    color: var(--muted, #666);
  }

  .rr-own.owned {
    color: #065f46;
    font-weight: 600;
  }

  .no-releases-box {
    background: rgba(0, 0, 0, 0.03);
    border-radius: 4px;
    padding: 0.65rem 0.85rem;
  }

  .no-rel-info {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.85rem;
    color: var(--muted, #666);
  }

  .schedule-disclaimer {
    display: flex;
    align-items: center;
    gap: 0.4rem;
    font-size: 0.7rem;
    color: var(--muted, #888);
    font-style: italic;
    border-top: 1px solid var(--line, #e5e7eb);
    padding-top: 0.4rem;
  }
</style>

{#if unifiedAcquisition && title}
<AcquisitionDialog title={title.title} initialReleaseId={unifiedAcquisition.release} initialMode={unifiedAcquisition.mode} onclose={() => unifiedAcquisition = null} onacquired={() => { refreshOwnership(); loadTitleExecutions(); }} />
{/if}

{#if title}
  <TitleDiagnosticsModal
    open={showDiagnosticsModal}
    mangaId={title.id}
    mangaTitle={title.title}
    onClose={() => { showDiagnosticsModal = false; }}
    onReconciled={() => {
      load();
      runReconcile();
    }}
  />

  <CandidateInspectorModal
    open={inspectingCandidateVolume !== null}
    mangaId={title.id}
    volume={inspectingCandidateVolume ?? 0}
    onClose={() => { inspectingCandidateVolume = null; }}
  />
{/if}
