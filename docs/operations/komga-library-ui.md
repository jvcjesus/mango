# Komga library and review workflows

Mango opens the live Komga Library for administrators. Other accounts keep their source shelf. The inventory endpoint reads only the configured English and Chinese libraries. It returns series identifiers, names and book counts. A library that cannot be read is excluded from the totals and marked unavailable. Counts describe the Komga index. They do not prove physical verification of a new acquisition.

Saved reconciliation results are joined by exact Komga series ID. The missing volumes filter only reports saved gaps. Title similarity alone cannot attach a gap to a row. The browser renders the first 60 matches and searches the full response. Reader links use an optional browser-local Komga root URL. The internal service address and credentials stay on the server.

## TEST walkthrough

1. Open Library and compare totals with both configured libraries in Komga. Try the language and missing volume filters. In Check matches, review conflicting or unavailable identities before approving downloads. Recheck updates local evidence and can record events. It does not approve downloads.
2. Save an extension title to Source shelf and inspect Chapter updates. Confirm the Komga count stays unchanged.
3. In Lists, Import lists refreshes the personal catalog. Expand Komga reading progress to preview proposed changes and record a local audit. Use Manage trackers to inspect history, mappings and schedules. Leave live sync and scheduling off on TEST.
4. Activity groups acquisition reviews, downloads, watchers and the log. Verify simulation mode before exercising any approval. Watcher checks may contact real providers.
5. Notifications opens delivery settings. Event history defaults to unresolved action requests and failed acquisitions. Open events includes informational releases. All events includes resolved entries. Filtering does not acknowledge events or change outbound delivery preferences.

The previous dashboard remains at `#/home`. Existing `#/downloads` and `#/updates` links open the corresponding Activity views. Source chapter updates are at `#/chapters`.

## Organizing metadata

Use the Library metadata filter to see missing series summaries, publishers, language codes, creators or genres. The counts follow the current search, genre, library and missing-volume filters. Sort by most metadata gaps to prioritize review. Expand Metadata to inspect the indexed description and related fields. A missing value in the index is a review signal. It does not prove that a file needs rewriting.

The inventory projection uses Komga's display title with the folder name as fallback. Reconciliation identity stays tied to the series ID. The projection excludes deleted series, uses book-level credits, and combines book and series tags through the existing shared genre and tag policy. Book synopsis availability is recorded separately. Volume descriptions never fill missing series summaries. Language comes from metadata even when a library has a language label.

This view makes no per-book requests or tracker writes. It does not change ComicInfo, metadata locks or the canonical library. Use an explicit maintenance preview before considering any file changes. Keep Chinese-library normalization separate until its metadata policy is validated.

## Covers, books and series management

Covers is the default layout. Details exposes edition, tracker and metadata fields across the list. The layout preference stays in this browser. The summary filters count series with saved volume gaps, incomplete indexed metadata, or one or more unconfirmed tracker links. Unchecked series do not count as complete.

Manage loads the series from Komga on demand. Both thumbnails and book lists require administrator access and a matching series ID in a configured manga library. The thumbnail proxy accepts bounded raster responses. Book lists reject mismatched IDs, inconsistent counts and cross-library responses. Number collisions are checked separately for chapters and volumes. Two books sharing a number may be different editions. Investigate them before taking any action.

The Trackers panel displays saved mappings and asks for confirmation before changing a local match. Progress previews in Lists show the proposed progress by tracker. A manual mapping influences future synchronization. It does not push progress immediately.

For English series, Manage opens Books, Volumes for eligible series, Trackers, Metadata and Book names in Library. Metadata and Book names reuse the maintenance forms with the current series ID. Preview changes once and select individual books. Library-wide journals and rollback remain in Settings under Maintenance. Changing scope clears old selections and ignores stale results. The single-series path also scopes naming audits. Existing confirmation, backup, validation and rollback rules apply. Never enable live changes on TEST.

The missing-volume preview uses the existing ID-based dry run only when saved volumes agree with classified Komga books. It rejects ambiguous ownership, repeated numbers and conflicting links. Check sources and approve acquisitions separately. No catalog import or book lookup queues a download.

Notifications includes an action-only preset. It updates the draft preferences until Save is pressed. It leaves delivery settings and event history intact.

Library inspection and volume reconciliation share the same release classifier. A Komga sort number is insufficient evidence of a volume. Chapter, unclassified and repeated volume entries put the volume check into review and suppress new missing-volume suggestions. This avoids treating a chapter as a replacement for an absent volume. Saved checks from older versions retain their previous result until a recheck runs.

## Navigation and settings

Use Library for Komga inventory, Lists for tracked titles, Discover for sources and Activity for work in progress. Contextual settings open over the current page using the tool query parameter. Keeping the page mounted preserves filters and expanded series during a visit. Back or Escape dismisses the panel. A full reload restores the address, but transient form state is lost.

The Settings index groups controls by task and assigns each group member a distinct URL. The old pipeline URL opens publication settings. Each page requests its own data, avoiding an integrity audit on unrelated visits. Provider and automation saves send separate acquisition patches. Komga, publication and metadata retain the server's full configuration contract.

For acceptance, filter Library, manage one English series, open sync history and dismiss it. Verify the filter and title are intact. Check each preview against that series and confirm no books start selected. Use desktop search and the phone section picker to switch between Komga and Metadata. Do not apply corrections or initiate tracker writes during acceptance.

See [Acquisition recovery and acceptance](acquisition-recovery.md) for release selection, staging and verification.
