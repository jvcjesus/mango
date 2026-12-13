# Acquisition recovery and acceptance

## Workflow

1. Open Library, filter by missing volumes, choose Manage and inspect Books. The numbers on a Library card are the last saved Komga gaps. A book can still be absent from Komga while its archive is in Mango.
2. On eligible English series, choose Find missing volumes or Volumes. Mango checks that the Komga series, edition and owned numbers agree with the saved comparison. Recheck volumes and verify tracker matches if they disagree.
3. Missing shows released gaps that can be acted on. Available narrows this to volumes with saved releases. In progress includes staged archives and publications awaiting verification. Availability does not guarantee that the provider is currently reachable.
4. Use Find Volume to search for one release. All Releases allows choosing another release. Select available and Review downloads preview several volumes together. A simulation never authorizes a transfer.
5. In Activity, Downloads shows transfers and archives awaiting processing. Publication settings opens in context. With publication disabled, an archive remains staged. Enabling processing and explicitly choosing Resume processing reuses the saved archive. Leave publication disabled on the shared TEST installation.
6. Only verified inventory establishes Komga ownership. Open in Komga uses the reader address configured in Library.

## Implementation decisions

- Approval and inspection use the existing reconciliation lookup, which understands both the catalog key and the mapped source row. A recommendation stores its series key independently of the source row ID. Exact provider identifiers, including encoded path characters, must survive the round trip.
- Active volume checks include catalog links and explicit reconciliation links. A chapter number alone does not reserve a volume. Pending proposals with active downloads are suppressed while the download exists. This does not permanently reject the recommendation or resolve a watcher.
- Live volume-manager batch requests include a selections array of volume and candidateId pairs and dryRun set to false. The server compares eligible releases with the preview before submitting them. Older clients should reload and preview again. Individual provider failures can still produce partial results.
- The disabled pipeline returns Staged. Reader-only offline saves retain the original shelf completion path. For acquisitions the downloads row retains the relative archive path and byte count. The plan needs review until processing resumes. The history event has no canonical path. A bulk queue clear preserves staged rows.
- On startup Mango compares older completed history with the exact staging path for an existing download. Repair excludes jobs with publication paths or receipts. The worker validates the retrieved archive before reuse. Invalid or absent archives require attention. Repeated restarts must leave one staged history record.
- No schema migration is needed. The existing queue, history and execution tables carry the state. No change to tracker schedules, approval defaults, source preferences or canonical mounts is required.

## Repeatable checks

Build the production UI. With playwright-core on the Node module path and CHROMIUM_PATH set to a Chromium binary, run the following from mango-reader.

```sh
node ui/tests/acquisition.cjs
```

The browser fixture intercepts requests and exercises phone and desktop layouts, exact alternative selection, batch payloads, exclusion of upcoming and staged volumes and returning from the publication settings drawer. It never contacts real providers.

For server acceptance, make a private SQLite snapshot and copy only the matching retrieved file into disposable storage. Do not bind a canonical library. Start the candidate image with external networking disabled, publication and automation disabled and simulation enabled. Check the pending queue, inspect each saved release, dry-run the staged and next volume and restart twice. Verify that no job, receipt or live tracker update was created. Destroy the disposable copy. Never print authorization responses.

## Deployment and rollback

Check the service revision and read-only canonical mounts. Stop only Mango TEST, create an offline private SQLite backup and verify integrity and foreign keys. Preserve the previous image tag. Verify the new bundle, authenticated API boundaries, archive integrity, queue, execution, receipt and tracker counts. Roll back the image if startup fails. Older versions may not understand staged rows. Stop the worker and preserve new data before considering any database restore. Never restore over a running database.

## Handoff checklist

- [x] Reproduce lost release references and the disabled-pipeline completion mismatch.
- [x] Share saved release lookup and block duplicate active volumes across explicit aliases.
- [x] Separate staged archives, pending publication and verified ownership.
- [x] Reuse the existing volume manager inside Library and test exact single and batch selection.
- [ ] Validate live retrieval through each configured provider with individually authorized fixtures.
- [ ] Validate optional publication and exact Komga verification in a separate writable sandbox with an isolated Komga server.
- [ ] Measure source search latency and queue throughput at production library scale. Extend provider scoring, per-series scheduling and language-specific edition coverage only where evidence supports it.

## Provider outages

Both single-volume and series discovery replace results in a transaction. A provider error preserves the previous references for that provider so outstanding reviews can still resolve their exact selection. Fresh discovery results exclude older failed-provider entries. A later successful refresh can retire stale references. Staged byte counts come from the saved archive even when the in-memory transfer worker still has a zero-byte progress sample.
