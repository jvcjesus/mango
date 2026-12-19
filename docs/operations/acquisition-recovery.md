# Acquisition recovery and acceptance

## Workflow

1. Open Library, filter by missing volumes, choose Manage and inspect Books. The numbers on a Library card are the last saved Komga gaps. A book can still be absent from Komga while its archive is in Mango.
2. On eligible English series, choose Find missing volumes or Volumes. Mango checks that the Komga series, edition and owned numbers agree with the saved comparison. Recheck volumes and verify tracker matches if they disagree.
3. Missing shows released gaps that can be acted on. Available narrows this to volumes with saved releases. In progress includes staged archives and publications awaiting verification. Availability does not guarantee that the provider is currently reachable.
4. Use Find Volume to search for one release. All Releases allows choosing another release. Select available and Review downloads preview several volumes together. A simulation never authorizes a transfer.
5. In Activity, Downloads shows transfers and archives awaiting processing. Publication settings opens in context. With publication disabled, an archive remains staged. Enabling processing and explicitly choosing Resume processing reuses the saved archive. Check the active publication route before resuming.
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

Check the service revision and compare the mounts with the intended publication route. Stop only Mango TEST, create an offline private SQLite backup and verify integrity and foreign keys. Preserve the previous image tag. Verify the new bundle, authenticated API boundaries, archive integrity, queue, execution, receipt and tracker counts. Roll back the image if startup fails. Older versions may not understand staged rows. Stop the worker and preserve new data before considering any database restore. Never restore over a running database.

## Handoff checklist

- [x] Reproduce lost release references and the disabled-pipeline completion mismatch.
- [x] Share saved release lookup and block duplicate active volumes across explicit aliases.
- [x] Separate staged archives, pending publication and verified ownership.
- [x] Reuse the existing volume manager inside Library and test exact single and batch selection.
- [ ] Validate live retrieval through each configured provider with individually authorized fixtures.
- [x] Validate optional publication and exact Komga verification in a separate writable sandbox with an isolated Komga server.
- [ ] Measure source search latency and queue throughput at production library scale. Extend provider scoring, per-series scheduling and language-specific edition coverage only where evidence supports it.

## Provider outages

Both single-volume and series discovery replace results in a transaction. A provider error preserves the previous references for that provider so outstanding reviews can still resolve their exact selection. Fresh discovery results exclude older failed-provider entries. A later successful refresh can retire stale references. Staged byte counts come from the saved archive even when the in-memory transfer worker still has a zero-byte progress sample.

## Deployment invariant

The shared service named Mango TEST publishes English books into permanent Komga. Preserve this route across upgrades and rollbacks. Use a separate Compose project and database for disposable tests. The [route profile](../../scripts/publication-route.json) records the approved bindings independently of the proposed Compose file.

| Check | Required value |
| --- | --- |
| English host storage | `/srv/media/manga` |
| Mango | `mango-fork-test`, writable bind at `/data/local/English`, UID 10001 and GID 999 |
| Publication | `pipeline.enabled` enabled, `pipeline.library_dir` set to `/data/local/English`, isolation flag absent |
| Komga | `komga` reads the same directory at `/manga`. The configured English ID resolves to that available library. Integration and scans stay enabled. |
| Chinese media | `/srv/media/manga-chinese` mounted read-only at `/data/local/Chinese`. Output stays at `/pipeline-library/Chinese`. |
| Operational data | Preserve the existing `/data` bind, database, tracker and acquisition preferences. |

Run from the repository root with Python 3, Docker Compose v2, both services running, the candidate image built locally and a local `node:22` image. The default shared Compose file lives one directory above this checkout.

```sh
scripts/publication-preflight.py
# Check a proposed file before installing it
scripts/publication-preflight.py --compose /path/to/proposed-compose.yml
```

The check renders Compose, inspects live binds, checks runtime permissions and compares directory device and inode. It probes the candidate image without network or media mounts. A read-only SQLite helper checks settings and calls only Komga's authenticated library listing. It verifies the approved endpoint before using the stored key and refuses redirects. It never publishes a book, changes settings, requests a scan or prints credentials. Permission checks do not exercise an actual write or prove sufficient disk space.

After validation and backups use `scripts/deploy-mango-test` for an authorized image rollout. It repeats preflight, updates only Mango using the local image, waits for health and checks again. Failure before rollout blocks recreation. A failed post-check requires investigation and, if needed, rollback to the last working image with the approved route. Direct Compose commands bypass this guard.

Compare any failure with the last working configuration before deploying. Intentional relocation requires independent verification of the new host directory, permissions, Komga endpoint and library ID before updating the profile. The endpoint fingerprint is the SHA-256 of the normalized URL origin without a trailing slash. Never store credentials in the profile. Keep this deployment check outside application startup so reader downtime cannot prevent Mango from starting.

## Shared publication route

The shared Mango TEST deployment publishes English manga into the permanent Komga library. On 2026-12-12 the deployment was switched to isolation. The pre-isolation checkpoint at `5b1b0a0` captured the working route at 10:33 Eastern. The database snapshot before deploying `7357fd3` at 11:43 Eastern already contained the isolated settings. Commit `5009c7e` documented the change. The Compose file and SQLite settings are external to Git.

On 2026-12-19 the English mapping was restored. The configured `pipeline.library_dir` is `/data/local/English`, backed by the same host directory that permanent Komga sees as `/manga`. The Mango mount allows publication. The Chinese canonical mount remains read-only. Preserve the current tracker and acquisition settings separately. Never restore the entire pre-isolation database to change one destination. Leave the deployment-wide isolation flag unset for the shared publisher.

For a stranded publication, first check the target library ID, exact book path, file digest and number. Back up the configuration and databases. Preserve the source archive. Publish only to an absent destination with the existing no-replace semantics. Check the archive after copying. Run a targeted scan and validate the exact Komga book before completing the metadata handoff. Reconcile path references together. A failed execution may close only with matching completion evidence for the provider release, canonical file and verified book. Multi-item executions retain their normal aggregate handling.

## Publication verification and isolated output

A file written under a writable TEST mount cannot be discovered by scanning a separate read-only canonical tree. Compare the host source of the Mango output bind with the host source of the reader's library bind. The container paths can differ. For example, the same isolated host directory can be mounted as /data/books for Mango and /books for a disposable Komga server. Check the Komga library root with its authenticated library listing and confirm the configured library ID.

Set `MANGO_ISOLATED_PUBLICATION=1` on disposable services whose writable output is outside the configured Komga library. Mango keeps publication enabled if configured, saves the archive, and reports the missing integration under Activity. It skips publication scans and blocks retries against that unrelated library. Leave the canonical mounts read-only. The flag is an explicit deployment decision because a process inside one container cannot reliably infer the bind sources of another.

With a shared test directory and an isolated reader, configure the correct library and remove the flag on that isolated service only. Confirm the exact book URL maps back to the published file. A scan acknowledgement never establishes ownership. Retry Komga for a failed publication, or retry the metadata handoff when present. Automatic verification retries stop after five unsuccessful worker checks. A terminal failure stays stopped across restarts. Inspect file integrity, directory access, library ID and scan activity before manual retry. Preserve the existing published path and any transfer data.

The volume manager's Search all volumes command checks missing and owned volume numbers from the saved reconciliation. Refresh reloads the saved view. Search alone never approves an acquisition. Madokami uses its own filename classifier, including pack and preliminary release rules. Nyaa follows up to five RSS pages and stops on repeated results. A series search preserves saved extension references. Chapter positions cannot establish an official volume inventory.

### Reproducible acceptance

1. Create a temporary reader with no public ports, a private database and a fresh library. Mount only an isolated output folder. Create a separate Mango data directory and configure the reader with a disposable key. Leave tracker writes and automatic acquisition disabled.
2. Compare known source directories to the inventory search endpoint using a release with an alternate title. Check exact volume numbers and distinct provider IDs. Check that an owned book cannot be queued again.
3. Authorize one exact real release and watch its progress through the Downloads API. Verify the final archive with unzip, compare byte size and receipt, match the receipt book ID with the reader API and check media analysis is READY. Check the volume manager reports ownership.
4. Pause the isolated queue and select the exact corresponding releases for previously saved archives. With the sandbox stopped, attach copies of validated retrieved files only where provider IDs agree. Restart, resume, and repeat the book and receipt checks. Restart again to check for duplicate jobs.
5. Replay a private copy of the operational database against isolated output with the deployment guard active. Check the failed queue records, unverified receipts and absence of tracker writes. Keep evidence from temporary readers separate from canonical ownership.

### Rollback

Stop only the Mango TEST service. Keep the current database and archives safe. Restore the previous Compose file from the private pre-deployment backup, validate the two read-only mounts and start only Mango with docker compose up --no-deps. This release has no schema changes. The old image can resume its previous scan loop. For an operational rollback, first preserve the latest database and compare later downloads with the backup. Restore a database only while stopped, with its original ownership and permissions and without stale WAL files. Never copy test media over canonical books.
