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
