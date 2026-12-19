# Disposable TEST isolation and release checklist

Use this checklist when creating a disposable environment. The shared deployment named Mango TEST also handles permanent English acquisitions. Preserve its active publication configuration during routine image upgrades. See [acquisition recovery](acquisition-recovery.md#shared-publication-route) before changing mounts.

The canonical filesystem and Komga determine physical ownership. A TEST database can contain historical live paths, credentials and external job IDs. Changing the output directories alone cannot isolate retries. Keep the canonical mounts read-only at the container boundary, including during rollback. Never relabel shared media for a test deployment.

## Before deploying

1. Check the Compose project and service names. Restrict recreation to Mango with `--no-deps`. Retain the previous image under a rollback tag and record the Git revision of the candidate image.
2. Stop Mango before taking an offline snapshot. Keep a private SQLite backup outside the repository using the SQLite backup API or `VACUUM INTO`. Verify integrity, foreign keys and schema version on the snapshot. Treat backups and Compose configuration as sensitive.
3. Verify the active Compose configuration with secret values excluded. Both local language mounts must be read-only. Give each language its own writable staging directory outside the canonical trees. Check for overlapping writable host paths.
4. Point both pipeline destinations at staging. Disable publication, scheduled tracker writes and global auto-acquisition. Set operating mode to simulation and automatic dry-run to true. Keep title preferences intact. These flags do not sandbox manual external operations. Use mocked providers and separate credentials for integration testing.
5. Compare the database version against the ordered migrations in `mango-reader/src/db.rs`. Migration 051 is the current baseline. The M7 cutover document is historical.
6. Build the web UI before the Rust binary. Run UI tests, type checking, Rust tests and a container smoke test against disposable storage with no external network.

## Review and verification decisions

A review action can preview, queue, report an existing acquisition or skip an owned unit. It never establishes physical ownership. Simulation leaves proposals pending. Review shortcuts cannot authorize an ambiguous match, collection or range. Use the detailed acquisition workflow for those decisions.

For pending volume receipts, require the recorded manga and library, the mapped local root, an existing file and an exact Komga book path and unit. Recheck receipt identity inside the transaction before completing the queue item. A communication failure cannot authorize a remap. Keep unresolved receipts pending. Existing verified receipts require a separate audit before any repair.

## Acceptance after deployment

- Verify health, revision, both mount modes, staging configuration and simulation settings. Check that no external jobs or tracker mutations were initiated.
- Preview a safe proposal in an isolated fixture. Confirm the watcher and proposal remain actionable, then test a stale or skipped proposal and inspect the batch results.
- Verify a matching publication and a same-number, different-path fixture. Test an empty Komga series separately from a transport failure.
- Rehearse recovery from a stopped transfer and delayed Komga indexing with mock services. Test a single selected file from a collection with an incomplete sibling.
- For rollback, retain the read-only mounts and safe settings. Restore the previous image first if the schema is compatible. Restore a database only while stopped, after preserving subsequent work and checking settings in the restored copy. A pre-isolation backup can contain live write settings.

## Failed plans and the download queue

Mango closes unstarted child items when a plan fails before queueing. Startup repeats this check for historical failures. The parent must be failed and every item must still be pending, with no job ID, publication state, verification state or matching download. Mixed plans are left alone. The operation preserves frozen candidates, existing error messages and retry counts. It never contacts a provider, queues transfers or deletes files.

Downloads groups failed items with no job by series under **Stopped before download**. These are historical attempts. A series can later be acquired through another plan. Inspect current ownership before explicitly retrying. A retry skips completed and skipped siblings and checks the remaining configured destinations. A saved chapter can complete retrieval, while publication and verification labels depend on the corresponding receipt and Komga book evidence.

For upgrades, capture the database before the first start even if the schema version is unchanged. Check the pending count before and after a second restart. A second pass should settle zero additional items in the absence of new failures. Compare download, publication receipt and tracker mutation counts against the snapshot.
