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
