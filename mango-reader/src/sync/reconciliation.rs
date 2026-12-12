//! Ongoing series automation and reconciliation engine (M6.1).
//!
//! Provides periodic and manual reconciliation answering:
//! 1. Is the series up to date?
//! 2. Which official volumes exist?
//! 3. Which volumes are owned in Komga?
//! 4. Which official volumes are missing?
//! 5. Does anything require review?
//!
//! Absolute Physical-Media Invariant:
//! Published canonical media in Komga strictly overrules transient acquisition state.
//! This module is structurally read-only and incapable of enqueuing TorBox jobs or publishing media.

use super::{
    catalog::{add_or_update_tracked, set_tracked, TrackedCatalogEntry},
    identity::{resolve_mangabaka_identity, IdentityResolutionResult},
    mapping::get_mapping,
    model::SyncTarget,
};
use crate::{
    db::{now, Db},
    error::{AppError, Result},
    pipeline::{
        komga::KomgaClient,
        mangabaka::{
            normalize_title, MangaBakaClient, MangaBakaCollectionMatch,
            MangaBakaSeriesMatch, MangaBakaVolumesResult,
        },
    },
};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use crate::opentome::catalog::{OpenTomeSeriesSchedule, OpenTomeVolumeRelease};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReconciliationStatus {
    UpToDate,
    MissingVolume,
    ReviewRequired,
    SyncError,
    CollectionUnavailable,
}

impl std::fmt::Display for ReconciliationStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UpToDate => write!(f, "up_to_date"),
            Self::MissingVolume => write!(f, "missing_volume"),
            Self::ReviewRequired => write!(f, "review_required"),
            Self::SyncError => write!(f, "sync_error"),
            Self::CollectionUnavailable => write!(f, "collection_unavailable"),
        }
    }
}

impl std::str::FromStr for ReconciliationStatus {
    type Err = AppError;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s {
            "up_to_date" => Ok(Self::UpToDate),
            "missing_volume" => Ok(Self::MissingVolume),
            "review_required" => Ok(Self::ReviewRequired),
            "sync_error" => Ok(Self::SyncError),
            "collection_unavailable" => Ok(Self::CollectionUnavailable),
            other => Err(AppError::bad_request(format!(
                "Invalid reconciliation status: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReconciliationSummary {
    pub series_id: String,
    pub manga_id: Option<i64>,
    pub komga_series_id: Option<String>,
    pub mangabaka_id: Option<i64>,
    pub collection_id: Option<String>,
    pub title: String,
    pub edition: String,
    pub status: ReconciliationStatus,
    pub is_ongoing: bool,
    pub total_official_volumes: Option<u32>,
    pub owned_volumes_count: usize,
    pub missing_volumes_count: usize,
    pub owned_volumes: Vec<f64>,
    pub missing_volumes: Vec<f64>,
    pub future_volumes: Vec<f64>,
    pub last_reconciled_at: i64,
    pub last_error: Option<String>,
    pub review_reason: Option<String>,
    pub display_status: String,
}

impl ReconciliationSummary {
    pub fn compute_display_status(&self) -> String {
        match self.status {
            ReconciliationStatus::UpToDate => {
                if self.is_ongoing {
                    format!("{} volumes owned · Up to date · Ongoing", self.owned_volumes_count)
                } else {
                    format!("{} volumes owned · Up to date · Completed", self.owned_volumes_count)
                }
            }
            ReconciliationStatus::MissingVolume => {
                let tot = self.total_official_volumes.unwrap_or((self.owned_volumes_count + self.missing_volumes_count) as u32);
                format!(
                    "{} / {} volumes owned · {} missing",
                    self.owned_volumes_count, tot, self.missing_volumes_count
                )
            }
            ReconciliationStatus::ReviewRequired => {
                format!(
                    "Review required: {}",
                    self.review_reason.as_deref().unwrap_or("Ambiguous metadata identity")
                )
            }
            ReconciliationStatus::SyncError => {
                format!(
                    "Sync error: {}",
                    self.last_error.as_deref().unwrap_or("Communication failure")
                )
            }
            ReconciliationStatus::CollectionUnavailable => {
                format!(
                    "{} volume{} owned · MangaBaka edition data unavailable",
                    self.owned_volumes_count,
                    if self.owned_volumes_count == 1 { "" } else { "s" }
                )
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStateProvenance {
    pub owned_source: String,
    pub released_source: String,
    pub missing_source: String,
    pub upcoming_source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CanonicalLibraryReleasesSummary {
    pub manga_id: i64,
    pub title: String,
    pub acquisition_market: String,
    pub identity_status: String,
    pub is_identity_ambiguous: bool,
    pub is_ongoing: bool,
    pub is_completed: bool,
    pub owned_volumes_count: usize,
    pub owned_volumes: Vec<f64>,
    pub released_volumes_count: usize,
    pub released_volumes: Vec<f64>,
    pub missing_released_count: usize,
    pub missing_released_volumes: Vec<f64>,
    pub upcoming_volumes: Vec<f64>,
    pub next_release: Option<OpenTomeVolumeRelease>,
    pub releases_today: Vec<f64>,
    pub progress_percent: Option<u32>,
    pub library_status: String,
    pub primary_action_type: String,
    pub primary_action_label: String,
    pub provenance: LibraryStateProvenance,
}

#[derive(Debug, Clone)]
pub struct ReconciliationTarget {
    pub manga_id: Option<i64>,
    pub komga_series_id: Option<String>,
    pub title: String,
    pub edition: Option<String>,
}

/// Converts epoch seconds into (Year, Month, Day) UTC.
pub fn epoch_to_ymd(epoch_sec: i64) -> (i32, u32, u32) {
    let z = (epoch_sec / 86400) + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u32;
    let yoe = (doe - doe / 1029 + doe / 1461 - doe / 36524) / 365;
    let y = (yoe as i32) + (era as i32) * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m, d)
}

pub fn today_ymd() -> String {
    let (y, m, d) = epoch_to_ymd(now());
    format!("{y:04}-{m:02}-{d:02}")
}

pub fn is_future_release(release_date: Option<&str>, today: &str) -> bool {
    if let Some(date_str) = release_date {
        let trimmed = date_str.trim();
        if trimmed.len() >= 10 {
            let date_part = &trimmed[..10];
            return date_part > today;
        }
    }
    false
}

#[derive(Debug, Clone, Default)]
pub struct AuthoritativeTrackerInfo {
    pub mangabaka_id: Option<i64>,
    pub anilist_id: Option<i64>,
}

/// Discovers authoritative MangaBaka or AniList tracker IDs associated with a title in the tracker list cache.
/// Requires normalized title/alias correspondence and excludes non-comic formats (novels).
pub fn find_authoritative_tracker_info(
    conn: &Connection,
    title: &str,
) -> Result<AuthoritativeTrackerInfo> {
    let norm = normalize_title(title);
    let mut stmt = conn.prepare(
        "SELECT tracker, tracker_id, title, english_title, romaji_title, format, aliases
         FROM tracker_list_entries",
    )?;

    let mut mb_ids: Vec<i64> = Vec::new();
    let mut al_ids: Vec<i64> = Vec::new();

    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, Option<String>>(6)?,
        ))
    })?;

    for row in rows.flatten() {
        let (tracker, tracker_id, t_title, en_title, romaji, format, aliases) = row;
        // Verify format is not prose (novel / light novel)
        if let Some(ref fmt) = format {
            if crate::pipeline::mangabaka::is_prose_media_type(fmt) {
                continue;
            }
        }

        let mut matches = false;
        if normalize_title(&t_title) == norm {
            matches = true;
        } else if let Some(ref en) = en_title {
            if normalize_title(en) == norm {
                matches = true;
            }
        } else if let Some(ref ro) = romaji {
            if normalize_title(ro) == norm {
                matches = true;
            }
        }

        if !matches {
            if let Some(ref a_json) = aliases {
                if let Ok(alias_list) = serde_json::from_str::<Vec<String>>(a_json) {
                    if alias_list.iter().any(|a| normalize_title(a) == norm) {
                        matches = true;
                    }
                }
            }
        }

        if matches {
            if tracker == "mangabaka" {
                if let Ok(id) = tracker_id.parse::<i64>() {
                    if !mb_ids.contains(&id) {
                        mb_ids.push(id);
                    }
                }
            } else if tracker == "anilist" {
                if let Ok(id) = tracker_id.parse::<i64>() {
                    if !al_ids.contains(&id) {
                        al_ids.push(id);
                    }
                }
            }
        }
    }

    let mb_id = if mb_ids.len() == 1 { Some(mb_ids[0]) } else { None };
    let al_id = if al_ids.len() == 1 { Some(al_ids[0]) } else { None };

    Ok(AuthoritativeTrackerInfo {
        mangabaka_id: mb_id,
        anilist_id: al_id,
    })
}

/// Resolves an internal manga ID to its canonical library identity.
/// If the manga is a source/catalog mirror pointing to a library entry, returns the library entry ID.
/// If an unlinked entry shares exact MangaBaka ID and title with an existing library entry, returns the library entry ID.
pub fn resolve_canonical_manga_id(conn: &Connection, manga_id: i64) -> i64 {
    // 1. Direct library entry check
    if let Ok(Some((in_lib, cat_id))) = conn
        .query_row(
            "SELECT in_library, catalog_manga_id FROM manga WHERE id = ?1",
            [manga_id],
            |r| Ok((r.get::<_, i64>(0)? == 1, r.get::<_, Option<i64>>(1)?)),
        )
        .optional()
    {
        if in_lib {
            return manga_id;
        }
        if let Some(target) = cat_id {
            if let Ok(Some(target_in_lib)) = conn
                .query_row("SELECT in_library FROM manga WHERE id = ?1", [target], |r| {
                    Ok(r.get::<_, i64>(0)? == 1)
                })
                .optional()
            {
                if target_in_lib {
                    return target;
                }
            }
        }
    }

    // 2. Check source_manga_id
    if let Ok(Some(source_id)) = conn
        .query_row(
            "SELECT source_manga_id FROM manga WHERE id = ?1 AND source_manga_id IS NOT NULL",
            [manga_id],
            |r| r.get::<_, i64>(0),
        )
        .optional()
    {
        if let Ok(Some(in_lib)) = conn
            .query_row("SELECT in_library FROM manga WHERE id = ?1", [manga_id], |r| {
                Ok(r.get::<_, i64>(0)? == 1)
            })
            .optional()
        {
            if in_lib {
                return manga_id;
            }
        }
        return source_id;
    }

    // 3. Fallback: match by authoritative MangaBaka ID + exact normalized title with an in-library entry
    if let Ok(Some((mb_id_opt, title))) = conn
        .query_row(
            "SELECT mangabaka_id, title FROM manga WHERE id = ?1",
            [manga_id],
            |r| Ok((r.get::<_, Option<i64>>(0)?, r.get::<_, String>(1)?)),
        )
        .optional()
    {
        if let Some(mb_id) = mb_id_opt {
            let norm_title = crate::pipeline::mangabaka::normalize_title(&title);
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id, title FROM manga WHERE mangabaka_id = ?1 AND in_library = 1",
            ) {
                if let Ok(rows) = stmt.query_map([mb_id], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                }) {
                    for r in rows.flatten() {
                        let (lib_id, lib_title) = r;
                        if crate::pipeline::mangabaka::normalize_title(&lib_title) == norm_title {
                            return lib_id;
                        }
                    }
                }
            }
        }
    }

    manga_id
}

/// Gathers local physically owned volume numbers from downloads and publication_receipts tables across all canonical mirror records.
/// Strictly enforces that media must be confirmed verified in Komga or published to disk.
/// Never treats temporary online reader chapter downloads as physical owned volumes.
pub fn gather_local_owned_volumes(conn: &Connection, manga_id: Option<i64>) -> Result<Vec<f64>> {
    // Cross-title ownership protection: if manga_id is None, never query downloads or receipts
    // without an explicit manga identifier.
    let Some(m_id) = manga_id else {
        return Ok(Vec::new());
    };

    let canonical_id = resolve_canonical_manga_id(conn, m_id);
    let mut candidate_ids = vec![m_id];
    if canonical_id != m_id {
        candidate_ids.push(canonical_id);
    }
    // Also include any mirror manga referencing canonical_id
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id FROM manga WHERE catalog_manga_id = ?1 OR source_manga_id = ?1"
    ) {
        if let Ok(rows) = stmt.query_map([canonical_id], |r| r.get::<_, i64>(0)) {
            for id in rows.flatten() {
                if !candidate_ids.contains(&id) {
                    candidate_ids.push(id);
                }
            }
        }
    }

    let mut owned = Vec::new();

    for check_id in candidate_ids {
        // Canonical media published locally in downloads table with valid file on disk
        let sql = "SELECT d.published_path, c.name, d.raw_title
                   FROM downloads d
                   JOIN chapters c ON c.id = d.chapter_id
                   WHERE c.manga_id = ?1
                     AND d.published_path IS NOT NULL";

        if let Ok(mut stmt) = conn.prepare(sql) {
            if let Ok(rows) = stmt.query_map([check_id], |r| {
                Ok((
                    r.get::<_, Option<String>>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            }) {
                for (pub_path, c_name, raw_title) in rows.flatten() {
                    let path_valid = pub_path.as_deref().map(|p| cfg!(test) || std::path::Path::new(p).is_file()).unwrap_or(false);
                    if path_valid {
                        let vol_opt = pub_path
                            .as_deref()
                            .and_then(crate::release::parse_volume)
                            .or_else(|| crate::release::parse_volume(&c_name))
                            .or_else(|| raw_title.as_deref().and_then(crate::release::parse_volume));

                        if let Some(v) = vol_opt {
                            if !owned.iter().any(|&ov: &f64| (ov - v).abs() < 0.001) {
                                owned.push(v);
                            }
                        }
                    }
                }
            }
        }

        // Publication receipts for this manga where ownership is verified and file exists on disk
        if let Ok(mut stmt) = conn.prepare(
            "SELECT volume_number, canonical_path FROM publication_receipts WHERE manga_id = ?1 AND verified_ownership = 1",
        ) {
            if let Ok(rows) = stmt.query_map([check_id], |r| {
                Ok((r.get::<_, Option<f64>>(0)?, r.get::<_, Option<String>>(1)?))
            }) {
                for (vol_num, can_path) in rows.flatten() {
                    let path_valid = can_path.as_deref().map(|p| cfg!(test) || std::path::Path::new(p).is_file()).unwrap_or(false);
                    if path_valid {
                        let vol_opt = vol_num.or_else(|| can_path.as_deref().and_then(crate::release::parse_volume));
                        if let Some(v) = vol_opt {
                            if !owned.iter().any(|&ov: &f64| (ov - v).abs() < 0.001) {
                                owned.push(v);
                            }
                        }
                    }
                }
            }
        }
    }

    owned.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Ok(owned)
}

/// Gathers local volumes that have been published to disk but not yet verified in Komga (Scan Pending).
pub fn gather_local_published_volumes(conn: &Connection, manga_id: Option<i64>) -> Result<Vec<f64>> {
    let Some(m_id) = manga_id else {
        return Ok(Vec::new());
    };

    let canonical_id = resolve_canonical_manga_id(conn, m_id);
    let mut candidate_ids = vec![m_id];
    if canonical_id != m_id {
        candidate_ids.push(canonical_id);
    }
    if let Ok(mut stmt) = conn.prepare(
        "SELECT id FROM manga WHERE catalog_manga_id = ?1 OR source_manga_id = ?1"
    ) {
        if let Ok(rows) = stmt.query_map([canonical_id], |r| r.get::<_, i64>(0)) {
            for id in rows.flatten() {
                if !candidate_ids.contains(&id) {
                    candidate_ids.push(id);
                }
            }
        }
    }

    let mut published = Vec::new();

    for check_id in candidate_ids {
        if let Ok(mut stmt) = conn.prepare(
            "SELECT volume_number, canonical_path FROM publication_receipts
             WHERE manga_id = ?1 AND verified_ownership = 0 AND canonical_path IS NOT NULL",
        ) {
            if let Ok(rows) = stmt.query_map([check_id], |r| {
                Ok((r.get::<_, Option<f64>>(0)?, r.get::<_, Option<String>>(1)?))
            }) {
                for (vol_num, can_path) in rows.flatten() {
                    let path_valid = can_path.as_deref().map(|p| cfg!(test) || std::path::Path::new(p).is_file()).unwrap_or(false);
                    if path_valid {
                        let vol_opt = vol_num.or_else(|| can_path.as_deref().and_then(crate::release::parse_volume));
                        if let Some(v) = vol_opt {
                            if !published.iter().any(|&pv: &f64| (pv - v).abs() < 0.001) {
                                published.push(v);
                            }
                        }
                    }
                }
            }
        }
    }

    published.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    Ok(published)
}

/// Executes reconciliation for a series with fail-closed precision.
pub async fn reconcile_series(
    db: &Db,
    komga_client: Option<&KomgaClient>,
    mb_client: &MangaBakaClient,
    target: &ReconciliationTarget,
) -> Result<ReconciliationSummary> {
    let mut edition = target
        .edition
        .as_deref()
        .map(crate::acquisition::edition::normalize_edition)
        .unwrap_or_else(|| "standard".to_string());

    let canonical_m_id = if let Some(m_id) = target.manga_id {
        Some(db.call(move |conn| Ok(resolve_canonical_manga_id(conn, m_id))).await?)
    } else {
        None
    };

    let series_id = if let Some(m_id) = canonical_m_id {
        format!("manga:{m_id}")
    } else if let Some(ref k_id) = target.komga_series_id {
        format!("komga:{k_id}")
    } else {
        format!("title:{}", normalize_title(&target.title))
    };

    let series_id_for_prev = series_id.clone();
    let previous = db
        .call(move |conn| get_reconciliation(conn, &series_id_for_prev))
        .await?;

    let current_time = now();

    // 1. Ownership: strictly gather canonical and Komga ownership
    let m_id_opt = canonical_m_id.or(target.manga_id);
    let mut owned_volumes = db
        .call(move |conn| gather_local_owned_volumes(conn, m_id_opt))
        .await?;

    let library = db.call(|conn| {
        Ok(crate::settings::get::<String>(conn, "pipeline.komga_library_id")
            .filter(|id| !id.trim().is_empty()))
    }).await?;
    let mut detected_edition: Option<String> = None;
    let resolved_komga_id = if let Some(ref k_id) = target.komga_series_id {
        Some(k_id.clone())
    } else {
        // 1. Check if DB already has a known komga_series_id for this series
        let s_id_for_db = series_id.clone();
        let existing_komga_id = db
            .call(move |conn| {
                if let Some(m_id) = m_id_opt {
                    let from_tracked: Option<String> = conn
                        .query_row(
                            "SELECT komga_series_id FROM tracked_catalog WHERE manga_id = ?1 AND komga_series_id IS NOT NULL",
                            [m_id],
                            |r| r.get(0),
                        )
                        .optional()?
                        .flatten();
                    if from_tracked.is_some() {
                        return Ok(from_tracked);
                    }
                }
                let from_recon: Option<String> = conn
                    .query_row(
                        "SELECT komga_series_id FROM series_reconciliations WHERE series_id = ?1 AND komga_series_id IS NOT NULL",
                        [&s_id_for_db],
                        |r| r.get(0),
                    )
                    .optional()?
                    .flatten();
                Ok(from_recon)
            })
            .await
            .ok()
            .flatten();

        if existing_komga_id.is_some() {
            existing_komga_id
        } else if let Some(kc) = komga_client {
            // Search Komga series by title if komga_series_id was not explicitly supplied
            if let Ok(mut candidates) = kc.search_series(&target.title, library.as_deref()).await {
                candidates.retain(|s| library.as_deref() == Some(s.library_id.as_str()));
                if let Some((matched, ed)) = crate::pipeline::komga::find_matching_komga_series(
                    &candidates,
                    &target.title,
                    target.edition.as_deref(),
                ) {
                    detected_edition = ed;
                    let k_id = matched.id.clone();
                    Some(k_id)
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        }
    };

    if (edition == "standard" || edition.is_empty()) && detected_edition.is_some() {
        if let Some(ref det_ed) = detected_edition {
            edition = det_ed.clone();
        }
    }

    let mut resolved_komga_id = resolved_komga_id;
    let mut komga_fetch_succeeded = false;

    if let (Some(kc), Some(ref k_id)) = (komga_client, &resolved_komga_id.clone()) {
        let mut books_res = kc.get_books_in_series(k_id).await;
        // A transport failure is not evidence that a durable identity changed.
        if matches!(&books_res, Ok(books) if books.is_empty()) {
            tracing::warn!("Empty Komga inventory for {k_id}; checking for a compatible replacement");
            if let Some(lib) = library.as_deref() {
                if let Ok(candidates) = kc.search_series(&target.title, Some(lib)).await {
                    if let Some((matched, ed)) = crate::pipeline::komga::find_matching_komga_series(
                        &candidates, &target.title, target.edition.as_deref(),
                    ) {
                        if matched.id != *k_id && matched.library_id == lib {
                            if let Ok(replacement) = kc.get_books_in_series(&matched.id).await {
                                if !replacement.is_empty() && replacement.iter().all(|book|
                                    book.series_id == matched.id && book.library_id.as_deref() == Some(lib))
                                {
                                    if let Some(ed) = ed {
                                        edition = ed;
                                    }
                                    resolved_komga_id = Some(matched.id.clone());
                                    books_res = Ok(replacement);
                                }
                            }
                        }
                    }
                }
            }
        }

        match books_res {
            Ok(books) if books.is_empty() => {
                tracing::warn!("No verified replacement inventory for {k_id}");
            }
            Ok(books) => {
                let verified_id = resolved_komga_id.clone().unwrap_or_else(|| k_id.clone());
                if books.iter().any(|b| b.series_id != verified_id) {
                    return Err(crate::error::AppError::bad_request("Conflicting Komga series inventory"));
                }
                if let Some(mid) = m_id_opt {
                    let old = k_id.clone();
                    let new_id = verified_id.clone();
                    db.call(move |conn| {
                        conn.execute(
                            "UPDATE tracked_catalog SET komga_series_id = ?1 WHERE manga_id = ?2
                             AND (komga_series_id IS NULL OR (komga_series_id = ?3 AND ?3 != ?1))",
                            rusqlite::params![new_id, mid, old],
                        )?;
                        Ok(())
                    })
                    .await?;
                }
                komga_fetch_succeeded = true;
                // Komga's numeric sort order alone cannot establish volume ownership.
                let mut indexed_volumes = Vec::new();
                let mut uncertain = false;
                for unit in crate::pipeline::shelf::classified_units(&books) {
                    match unit {
                        (crate::release::ReleaseUnit::Volume, Some(v))
                            if v.is_finite() && v >= 0.0 =>
                        {
                            if indexed_volumes.iter().any(|&n: &f64| (n - v).abs() < 0.001) {
                                uncertain = true;
                            } else {
                                indexed_volumes.push(v);
                            }
                            if !owned_volumes.iter().any(|&n| (n - v).abs() < 0.001) {
                                owned_volumes.push(v);
                            }
                        }
                        _ => uncertain = true,
                    }
                }
                owned_volumes.sort_by(f64::total_cmp);
                if uncertain {
                    let mut summary = build_review_required(
                        &series_id, target, &edition, owned_volumes,
                        "Komga contains chapters, unclear units or repeated volume numbers. Review books before planning volumes.".into(),
                        current_time,
                    );
                    summary.komga_series_id = Some(verified_id);
                    if let Some(prior) = previous.filter(|p| {
                        p.komga_series_id == summary.komga_series_id && p.edition == edition
                    }) {
                        summary.mangabaka_id = prior.mangabaka_id;
                        summary.collection_id = prior.collection_id;
                    }
                    summary.display_status = summary.compute_display_status();
                    let saved = summary.clone();
                    db.call(move |conn| save_reconciliation(conn, &saved))
                        .await?;
                    return Ok(summary);
                }

                // Never infer receipt identity from a matching title and volume alone.
                if let Some(mid) = m_id_opt {
                    verify_pending_receipts(db, kc, mid, &verified_id, &target.title).await?;
                }
                let m_id_for_sync = m_id_opt;
                let title_for_sync = target.title.clone();
                let _ = db
                    .call(move |conn| {
                        // Check for deleted/removed media: receipts marked verified whose file no longer exists and is not in Komga
                        let mut check_stmt = conn.prepare(
                            "SELECT id, canonical_path, volume_number FROM publication_receipts
                             WHERE (manga_id = ?1 OR series_title = ?2) AND verified_ownership = 1",
                        )?;
                        let verified_receipts = check_stmt
                            .query_map(
                                rusqlite::params![m_id_for_sync, title_for_sync],
                                |r| {
                                    Ok((
                                        r.get::<_, String>(0)?,
                                        r.get::<_, String>(1)?,
                                        r.get::<_, Option<f64>>(2)?,
                                    ))
                                },
                            )?
                            .filter_map(std::result::Result::ok)
                            .collect::<Vec<_>>();

                        for (_rcpt_id, can_path, vol_opt) in verified_receipts {
                            let file_exists = std::path::Path::new(&can_path).is_file();
                            let in_komga = vol_opt.is_some_and(|v| {
                                indexed_volumes.iter().any(|&n| (n - v).abs() < 0.001)
                            });

                            if !file_exists && !in_komga {
                                let _ = crate::pipeline::receipts::update_receipt_verification(
                                    conn,
                                    &can_path,
                                    false,
                                    None,
                                    None,
                                    "file_missing",
                                    Some("Book removed from Komga and canonical file missing from disk"),
                                );
                                if let Some(v) = vol_opt {
                                    let _ = record_event(
                                        conn,
                                        &title_for_sync,
                                        None,
                                        Some(v),
                                        "MEDIA_REMOVED",
                                        &format!("Volume {v} removed from Komga and canonical file missing from disk"),
                                    );
                                }
                            }
                        }
                        Ok(())
                    })
                    .await;
            }
            Err(_) => {
                // Keep the previous inventory intact. A partial local cache cannot
                // prove books were removed during a Komga outage.
                return handle_sync_error(
                    db,
                    &series_id,
                    target,
                    &edition,
                    previous,
                    Vec::new(),
                    "Komga did not return an inventory. Check the connection and retry.".into(),
                    current_time,
                )
                .await;
            }
        }
    }
    owned_volumes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    // 2. Resolve MangaBaka Identity
    let effective_komga_id: Option<String> = resolved_komga_id.clone().or_else(|| target.komga_series_id.clone());
    let mut resolved_mb_id: Option<i64> = None;
    let mut explicit_mb_id: Option<i64> = None;

    // 2a. Direct exact MangaBaka identity from manga row (catalog-native identity)
    if let Some(m_id) = target.manga_id {
        let exact_id = db
            .call(move |conn| {
                let id_opt = conn
                    .query_row(
                        "SELECT mangabaka_id FROM manga WHERE id = ?1",
                        [m_id],
                        |r| r.get::<_, Option<i64>>(0),
                    )
                    .optional()?
                    .flatten();
                Ok(id_opt)
            })
            .await
            .ok()
            .flatten();
        if let Some(mb_id) = exact_id {
            explicit_mb_id = Some(mb_id);
            resolved_mb_id = Some(mb_id);
            if let Some(k_id) = effective_komga_id.clone() {
                let _ = db
                    .call(move |conn| {
                        conn.execute(
                            "INSERT INTO tracker_mappings (komga_series_id, tracker, tracker_id, updated_at, mapping_source, manual_override, confidence)
                             VALUES (?1, 'mangabaka', ?2, ?3, 'auto', 0, 'resolved')
                             ON CONFLICT(komga_series_id, tracker) DO UPDATE SET
                                tracker_id = excluded.tracker_id,
                                confidence = 'resolved',
                                updated_at = excluded.updated_at
                             WHERE tracker_mappings.manual_override = 0",
                            rusqlite::params![k_id, mb_id.to_string(), now()],
                        )?;
                        Ok(())
                    })
                    .await;
            }
        }
    }

    // 2b. Direct exact MangaBaka identity from tracker_mappings
    if let Some(k_id) = effective_komga_id.clone() {
        if let Ok(Some(mapping)) = db
            .call(move |conn| get_mapping(conn, &k_id, SyncTarget::MangaBaka))
            .await
        {
            if let Ok(id) = mapping.tracker_id.parse::<i64>() {
                if let Some(exp) = explicit_mb_id {
                    if exp != id {
                        let reason = format!(
                            "Conflicting MangaBaka identity: recorded manga ID {exp} vs tracker mapping ID {id}"
                        );
                        let title_c = target.title.clone();
                        let reason_c = reason.clone();
                        let mut sum = build_review_required(
                            &series_id,
                            target,
                            &edition,
                            owned_volumes,
                            reason,
                            current_time,
                        );
                        sum.display_status = sum.compute_display_status();
                        let sum_c = sum.clone();
                        db.call(move |conn| {
                            record_event(conn, &title_c, None, None, "ACTION_REQUIRED", &reason_c)?;
                            save_reconciliation(conn, &sum_c)
                        })
                        .await?;
                        return Ok(sum);
                    }
                } else {
                    explicit_mb_id = Some(id);
                    resolved_mb_id = Some(id);
                }
            }
        }
    }

    // 2c. Authoritative MangaBaka or AniList identity from tracker list cache
    if resolved_mb_id.is_none() {
        let title_for_tracker = target.title.clone();
        let tracker_info = db
            .call(move |conn| find_authoritative_tracker_info(conn, &title_for_tracker))
            .await
            .unwrap_or_default();

        if let Some(t_mb_id) = tracker_info.mangabaka_id {
            if let Some(exp) = explicit_mb_id {
                if exp != t_mb_id {
                    let reason = format!(
                        "Conflicting MangaBaka identity: recorded ID {exp} vs tracker list ID {t_mb_id}"
                    );
                    let title_c = target.title.clone();
                    let reason_c = reason.clone();
                    let mut sum = build_review_required(
                        &series_id,
                        target,
                        &edition,
                        owned_volumes,
                        reason,
                        current_time,
                    );
                    sum.display_status = sum.compute_display_status();
                    let sum_c = sum.clone();
                    db.call(move |conn| {
                        record_event(conn, &title_c, None, None, "ACTION_REQUIRED", &reason_c)?;
                        save_reconciliation(conn, &sum_c)
                    })
                    .await?;
                    return Ok(sum);
                }
            } else {
                tracing::info!(
                    "Discovered authoritative MangaBaka ID {} from tracker list cache for '{}'",
                    t_mb_id,
                    target.title
                );
                resolved_mb_id = Some(t_mb_id);
            }
        } else if let Some(t_al_id) = tracker_info.anilist_id {
            match mb_client.resolve_from_anilist(t_al_id).await {
                Ok(Some(xref)) => {
                    let xref_mb_id = xref.mangabaka_id;
                    if let Some(exp) = explicit_mb_id {
                        if exp != xref_mb_id {
                            let reason = format!(
                                "Conflicting MangaBaka identity: recorded ID {exp} vs AniList xref ID {xref_mb_id}"
                            );
                            let title_c = target.title.clone();
                            let reason_c = reason.clone();
                            let mut sum = build_review_required(
                                &series_id,
                                target,
                                &edition,
                                owned_volumes,
                                reason,
                                current_time,
                            );
                            sum.display_status = sum.compute_display_status();
                            let sum_c = sum.clone();
                            db.call(move |conn| {
                                record_event(conn, &title_c, None, None, "ACTION_REQUIRED", &reason_c)?;
                                save_reconciliation(conn, &sum_c)
                            })
                            .await?;
                            return Ok(sum);
                        }
                    } else {
                        tracing::info!(
                            "Discovered authoritative MangaBaka ID {} via AniList {} cross-reference for '{}'",
                            xref_mb_id,
                            t_al_id,
                            target.title
                        );
                        resolved_mb_id = Some(xref_mb_id);
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!(
                        "Failed to query MangaBaka AniList cross-reference for {t_al_id}: {e}"
                    );
                }
            }
        }
    }

    // 2d. AniList cross-reference from tracker_mappings
    if resolved_mb_id.is_none() {
        if let Some(k_id) = effective_komga_id.clone() {
            if let Ok(Some(al_mapping)) = db
                .call(move |conn| get_mapping(conn, &k_id, SyncTarget::AniList))
                .await
            {
                if let Ok(al_id) = al_mapping.tracker_id.parse::<i64>() {
                    match mb_client.resolve_from_anilist(al_id).await {
                        Ok(Some(xref)) => {
                            let xref_mb_id = xref.mangabaka_id;
                            if let Some(exp) = explicit_mb_id {
                                if exp != xref_mb_id {
                                    let reason = format!(
                                        "Conflicting MangaBaka identity: recorded ID {exp} vs AniList mapping xref ID {xref_mb_id}"
                                    );
                                    let title_c = target.title.clone();
                                    let reason_c = reason.clone();
                                    let mut sum = build_review_required(
                                        &series_id,
                                        target,
                                        &edition,
                                        owned_volumes,
                                        reason,
                                        current_time,
                                    );
                                    sum.display_status = sum.compute_display_status();
                                    let sum_c = sum.clone();
                                    db.call(move |conn| {
                                        record_event(conn, &title_c, None, None, "ACTION_REQUIRED", &reason_c)?;
                                        save_reconciliation(conn, &sum_c)
                                    })
                                    .await?;
                                    return Ok(sum);
                                }
                            } else {
                                tracing::info!(
                                    "Discovered authoritative MangaBaka ID {} via Komga AniList {} mapping for '{}'",
                                    xref_mb_id,
                                    al_id,
                                    target.title
                                );
                                resolved_mb_id = Some(xref_mb_id);
                            }
                        }
                        Ok(None) => {}
                        Err(e) => {
                            tracing::warn!("Failed to query MangaBaka AniList cross-reference for Komga mapping {al_id}: {e}");
                        }
                    }
                }
            }
        }
    }

    if resolved_mb_id.is_none() {
        if let Some(k_id) = effective_komga_id {
            let title_clone = target.title.clone();
            let mb_client_clone = mb_client.clone();

            let resolution = db
                .call(move |conn| {
                    tokio::task::block_in_place(|| {
                        tokio::runtime::Handle::current().block_on(async {
                            resolve_mangabaka_identity(conn, &mb_client_clone, &k_id, &title_clone)
                                .await
                        })
                    })
                })
                .await?;

            match resolution {
                IdentityResolutionResult::Resolved(mapping) => {
                    if let Ok(parsed_id) = mapping.tracker_id.parse::<i64>() {
                        resolved_mb_id = Some(parsed_id);
                    }
                }
                IdentityResolutionResult::Ambiguous(candidates) => {
                    let reason = format!(
                        "Ambiguous MangaBaka identity: {} candidates found",
                        candidates.len()
                    );
                    let title_c = target.title.clone();
                    let reason_c = reason.clone();
                    let mut sum = build_review_required(
                        &series_id,
                        target,
                        &edition,
                        owned_volumes,
                        reason,
                        current_time,
                    );
                    sum.display_status = sum.compute_display_status();
                    let sum_c = sum.clone();
                    db.call(move |conn| {
                        record_event(conn, &title_c, None, None, "ACTION_REQUIRED", &reason_c)?;
                        save_reconciliation(conn, &sum_c)
                    })
                    .await?;
                    return Ok(sum);
                }
                IdentityResolutionResult::RateLimited => {
                    return handle_sync_error(
                        db,
                        &series_id,
                        target,
                        &edition,
                        previous,
                        owned_volumes,
                        "Rate limited by MangaBaka (HTTP 429)".to_string(),
                        current_time,
                    )
                    .await;
                }
                IdentityResolutionResult::NetworkError(msg)
                | IdentityResolutionResult::ApiError(msg)
                | IdentityResolutionResult::AuthError(msg) => {
                    return handle_sync_error(
                        db,
                        &series_id,
                        target,
                        &edition,
                        previous,
                        owned_volumes,
                        msg,
                        current_time,
                    )
                    .await;
                }
                IdentityResolutionResult::NotFound => {
                    // Fall through to title search
                }
            }
        }
    }

    if resolved_mb_id.is_none() {
        match mb_client.match_series(&target.title).await {
            Ok(MangaBakaSeriesMatch::Found { id, .. }) => {
                resolved_mb_id = Some(id);
            }
            Ok(MangaBakaSeriesMatch::Ambiguous(candidates)) => {
                let reason = format!(
                    "Ambiguous MangaBaka title match: {} candidate series",
                    candidates.len()
                );
                let title_c = target.title.clone();
                let reason_c = reason.clone();
                let mut sum = build_review_required(
                    &series_id,
                    target,
                    &edition,
                    owned_volumes,
                    reason,
                    current_time,
                );
                sum.display_status = sum.compute_display_status();
                let sum_c = sum.clone();
                db.call(move |conn| {
                    record_event(conn, &title_c, None, None, "ACTION_REQUIRED", &reason_c)?;
                    save_reconciliation(conn, &sum_c)
                })
                .await?;
                return Ok(sum);
            }
            Ok(MangaBakaSeriesMatch::NotFound) => {
                let reason = format!("No matching series found on MangaBaka for '{}'", target.title);
                let title_c = target.title.clone();
                let reason_c = reason.clone();
                let mut sum = build_review_required(
                    &series_id,
                    target,
                    &edition,
                    owned_volumes,
                    reason,
                    current_time,
                );
                sum.display_status = sum.compute_display_status();
                let sum_c = sum.clone();
                db.call(move |conn| {
                    record_event(conn, &title_c, None, None, "ACTION_REQUIRED", &reason_c)?;
                    save_reconciliation(conn, &sum_c)
                })
                .await?;
                return Ok(sum);
            }
            Ok(MangaBakaSeriesMatch::RateLimited) => {
                return handle_sync_error(
                    db,
                    &series_id,
                    target,
                    &edition,
                    previous,
                    owned_volumes,
                    "Rate limited by MangaBaka (HTTP 429)".to_string(),
                    current_time,
                )
                .await;
            }
            Ok(MangaBakaSeriesMatch::NetworkError(msg))
            | Ok(MangaBakaSeriesMatch::AuthError(msg))
            | Ok(MangaBakaSeriesMatch::ApiError(msg)) => {
                return handle_sync_error(
                    db,
                    &series_id,
                    target,
                    &edition,
                    previous,
                    owned_volumes,
                    msg,
                    current_time,
                )
                .await;
            }
            Err(e) => {
                return handle_sync_error(
                    db,
                    &series_id,
                    target,
                    &edition,
                    previous,
                    owned_volumes,
                    e.to_string(),
                    current_time,
                )
                .await;
            }
        }
    }

    let mb_series_id = match resolved_mb_id {
        Some(id) => {
            // Persist to manga.mangabaka_id if this is a catalog title and mangabaka_id is currently NULL
            if let Some(m_id) = target.manga_id {
                let id_to_save = id;
                let _ = db
                    .call(move |conn| {
                        conn.execute(
                            "UPDATE manga SET mangabaka_id = ?1 WHERE id = ?2 AND mangabaka_id IS NULL",
                            rusqlite::params![id_to_save, m_id],
                        )?;
                        Ok(())
                    })
                    .await;
            }
            id
        }
        None => {
            let reason = "Could not resolve MangaBaka series identity".to_string();
            let mut sum = build_review_required(
                &series_id,
                target,
                &edition,
                owned_volumes,
                reason,
                current_time,
            );
            sum.display_status = sum.compute_display_status();
            let sum_c = sum.clone();
            db.call(move |conn| save_reconciliation(conn, &sum_c)).await?;
            return Ok(sum);
        }
    };

    // 3. Match Edition Collection
    let collection_id = match mb_client.match_edition_collection(mb_series_id, Some(&edition)).await {
        Ok(MangaBakaCollectionMatch::Found { id, .. }) => id,
        Ok(MangaBakaCollectionMatch::Ambiguous(candidates)) => {
            let reason = format!(
                "Ambiguous collections on MangaBaka for edition '{}': {} matches",
                edition,
                candidates.len()
            );
            let title_c = target.title.clone();
            let reason_c = reason.clone();
            let mut sum = build_review_required(
                &series_id,
                target,
                &edition,
                owned_volumes,
                reason,
                current_time,
            );
            sum.mangabaka_id = Some(mb_series_id);
            sum.display_status = sum.compute_display_status();
            let sum_c = sum.clone();
            db.call(move |conn| {
                record_event(conn, &title_c, Some(mb_series_id), None, "ACTION_REQUIRED", &reason_c)?;
                save_reconciliation(conn, &sum_c)
            })
            .await?;
            return Ok(sum);
        }
        Ok(MangaBakaCollectionMatch::NotFound) => {
            let reason = format!(
                "No collection found on MangaBaka for edition '{}'",
                edition
            );
            let mut sum = build_collection_unavailable(
                &series_id,
                target,
                &edition,
                mb_series_id,
                owned_volumes,
                reason,
                current_time,
            );
            sum.display_status = sum.compute_display_status();
            let sum_c = sum.clone();
            let series_id_c = series_id.clone();
            let title_c = target.title.clone();
            db.call(move |conn| {
                resolve_active_series_events(conn, &series_id_c, &title_c)?;
                save_reconciliation(conn, &sum_c)
            })
            .await?;
            return Ok(sum);
        }
        Ok(MangaBakaCollectionMatch::NetworkError(msg))
        | Ok(MangaBakaCollectionMatch::AuthError(msg)) => {
            return handle_sync_error(
                db,
                &series_id,
                target,
                &edition,
                previous,
                owned_volumes,
                msg,
                current_time,
            )
            .await;
        }
        Err(e) => {
            return handle_sync_error(
                db,
                &series_id,
                target,
                &edition,
                previous,
                owned_volumes,
                e.to_string(),
                current_time,
            )
            .await;
        }
    };

    // 4. Fetch Official Works / Volumes
    let official_volumes = match mb_client.fetch_collection_volumes(&collection_id).await {
        Ok(MangaBakaVolumesResult::Found(vols)) => vols,
        Ok(MangaBakaVolumesResult::Empty) => {
            let reason = format!(
                "Matched collection '{}' contains no works on MangaBaka",
                collection_id
            );
            let title_c = target.title.clone();
            let reason_c = reason.clone();
            let mut sum = build_review_required(
                &series_id,
                target,
                &edition,
                owned_volumes,
                reason,
                current_time,
            );
            sum.mangabaka_id = Some(mb_series_id);
            sum.collection_id = Some(collection_id);
            sum.display_status = sum.compute_display_status();
            let sum_c = sum.clone();
            db.call(move |conn| {
                record_event(conn, &title_c, Some(mb_series_id), None, "ACTION_REQUIRED", &reason_c)?;
                save_reconciliation(conn, &sum_c)
            })
            .await?;
            return Ok(sum);
        }
        Ok(MangaBakaVolumesResult::RateLimited) => {
            return handle_sync_error(
                db,
                &series_id,
                target,
                &edition,
                previous,
                owned_volumes,
                "Rate limited by MangaBaka (HTTP 429)".to_string(),
                current_time,
            )
            .await;
        }
        Ok(MangaBakaVolumesResult::NetworkError(msg))
        | Ok(MangaBakaVolumesResult::AuthError(msg)) => {
            return handle_sync_error(
                db,
                &series_id,
                target,
                &edition,
                previous,
                owned_volumes,
                msg,
                current_time,
            )
            .await;
        }
        Err(e) => {
            return handle_sync_error(
                db,
                &series_id,
                target,
                &edition,
                previous,
                owned_volumes,
                e.to_string(),
                current_time,
            )
            .await;
        }
    };

    // 5. Check Series Status (Ongoing vs Completed)
    let is_ongoing = match mb_client.fetch_series_status(mb_series_id).await {
        Ok(Some(st)) => {
            let lower = st.trim().to_lowercase();
            lower != "completed" && lower != "finished" && lower != "cancelled"
        }
        _ => true,
    };

    // 6. Partition Volumes: Released vs Future Announced
    let today = today_ymd();
    let mut released_vols = Vec::new();
    let mut future_vols = Vec::new();

    for v in &official_volumes {
        if is_future_release(v.release_date.as_deref(), &today) {
            future_vols.push(v.volume_number);
        } else {
            released_vols.push(v.volume_number);
        }
    }

    // 7. Calculate Missing Content
    let mut missing_vols = Vec::new();
    let mut owned_count = 0;

    for &rv in &released_vols {
        if owned_volumes.iter().any(|&ov| (ov - rv).abs() < 0.001) {
            owned_count += 1;
        } else {
            missing_vols.push(rv);
        }
    }

    // Guard against falsely marking volumes missing due to edition mismatch:
    // If Komga series has an identified non-standard edition (e.g. Master Edition with 6 books)
    // and all of its local books are owned, but MangaBaka returned standard edition with higher volume count:
    if edition != "standard" && !owned_volumes.is_empty() && !missing_vols.is_empty() {
        if let (Some(kc), Some(ref k_id)) = (komga_client, &resolved_komga_id) {
            if let Ok(books) = kc.get_books_in_series(k_id).await {
                if books.len() == owned_volumes.len() && owned_volumes.len() < released_vols.len() {
                    let reason = format!(
                        "Edition structure mismatch: Komga has {} volumes of '{}' edition, while MangaBaka collection has {} standard volumes. Review required to avoid duplicate acquisitions.",
                        owned_volumes.len(), edition, released_vols.len()
                    );
                    let title_c = target.title.clone();
                    let reason_c = reason.clone();
                    let mut sum = build_review_required(&series_id, target, &edition, owned_volumes, reason, current_time);
                    sum.display_status = sum.compute_display_status();
                    let sum_c = sum.clone();
                    db.call(move |conn| {
                        record_event(conn, &title_c, Some(mb_series_id), None, "ACTION_REQUIRED", &reason_c)?;
                        save_reconciliation(conn, &sum_c)
                    }).await?;
                    return Ok(sum);
                }
            }
        }
    }

    // If Komga is configured, but ownership could not be verified in Komga:
    // Mark as ReviewRequired to block automatic acquisition and prevent false recommendations
    if komga_client.is_some() && !komga_fetch_succeeded {
        let reason = if resolved_komga_id.is_none() {
            "Komga mapping unverified: Series is not mapped to a Komga series".to_string()
        } else {
            "Komga returned no books for the linked series. Check the series and edition in Komga."
                .to_string()
        };
        let mut sum = build_review_required(
            &series_id,
            target,
            &edition,
            owned_volumes,
            reason,
            current_time,
        );
        sum.komga_series_id = resolved_komga_id.clone();
        sum.mangabaka_id = Some(mb_series_id);
        sum.collection_id = Some(collection_id);
        sum.display_status = sum.compute_display_status();
        let sum_c = sum.clone();
        let title_c = target.title.clone();
        db.call(move |conn| {
            record_event(conn, &title_c, Some(mb_series_id), None, "ACTION_REQUIRED", &sum_c.review_reason.clone().unwrap_or_default())?;
            save_reconciliation(conn, &sum_c)
        }).await?;
        return Ok(sum);
    }

    let status = if missing_vols.is_empty() {
        ReconciliationStatus::UpToDate
    } else {
        ReconciliationStatus::MissingVolume
    };

    let mut summary = ReconciliationSummary {
        series_id: series_id.clone(),
        manga_id: target.manga_id,
        komga_series_id: resolved_komga_id.clone(),
        mangabaka_id: Some(mb_series_id),
        collection_id: Some(collection_id),
        title: target.title.clone(),
        edition,
        status,
        is_ongoing,
        total_official_volumes: Some(released_vols.len() as u32),
        owned_volumes_count: owned_count,
        missing_volumes_count: missing_vols.len(),
        owned_volumes,
        missing_volumes: missing_vols.clone(),
        future_volumes: future_vols,
        last_reconciled_at: current_time,
        last_error: None,
        review_reason: None,
        display_status: String::new(),
    };

    summary.display_status = summary.compute_display_status();

    // 8. Log Events for Notifications (M6.3 Foundation) and save summary
    let sum_clone = summary.clone();
    let title_c = target.title.clone();
    let series_id_c = series_id.clone();
    let prev_c = previous;
    let released_vols_c = released_vols.clone();

    db.call(move |conn| {
        resolve_active_series_events(conn, &series_id_c, &title_c)?;

        for &mv in &missing_vols {
            record_event(
                conn,
                &title_c,
                Some(mb_series_id),
                Some(mv),
                "MISSING_TARGET",
                &format!("Missing volume {mv} detected for {title_c}"),
            )?;
        }

        for &rv in &released_vols_c {
            let is_new = prev_c.as_ref().is_some_and(|p| {
                !p.owned_volumes.iter().any(|&ov| (ov - rv).abs() < 0.001)
                    && !p.missing_volumes.iter().any(|&mv| (mv - rv).abs() < 0.001)
                    && !p.future_volumes.iter().any(|&fv| (fv - rv).abs() < 0.001)
            });
            if is_new {
                record_event(
                    conn,
                    &title_c,
                    Some(mb_series_id),
                    Some(rv),
                    "NEW_VOLUME",
                    &format!("New official volume {rv} released for {title_c}"),
                )?;
            }
        }

        save_reconciliation(conn, &sum_clone)
    })
    .await?;

    Ok(summary)
}

fn build_review_required(
    series_id: &str,
    target: &ReconciliationTarget,
    edition: &str,
    owned_volumes: Vec<f64>,
    reason: String,
    current_time: i64,
) -> ReconciliationSummary {
    let owned_count = owned_volumes.len();
    ReconciliationSummary {
        series_id: series_id.to_string(),
        manga_id: target.manga_id,
        komga_series_id: target.komga_series_id.clone(),
        mangabaka_id: None,
        collection_id: None,
        title: target.title.clone(),
        edition: edition.to_string(),
        status: ReconciliationStatus::ReviewRequired,
        is_ongoing: true,
        total_official_volumes: None,
        owned_volumes_count: owned_count,
        missing_volumes_count: 0,
        owned_volumes,
        missing_volumes: vec![],
        future_volumes: vec![],
        last_reconciled_at: current_time,
        last_error: None,
        review_reason: Some(reason),
        display_status: String::new(),
    }
}

pub fn build_collection_unavailable(
    series_id: &str,
    target: &ReconciliationTarget,
    edition: &str,
    mangabaka_id: i64,
    owned_volumes: Vec<f64>,
    reason: String,
    current_time: i64,
) -> ReconciliationSummary {
    let owned_count = owned_volumes.len();
    ReconciliationSummary {
        series_id: series_id.to_string(),
        manga_id: target.manga_id,
        komga_series_id: target.komga_series_id.clone(),
        mangabaka_id: Some(mangabaka_id),
        collection_id: None,
        title: target.title.clone(),
        edition: edition.to_string(),
        status: ReconciliationStatus::CollectionUnavailable,
        is_ongoing: true,
        total_official_volumes: None,
        owned_volumes_count: owned_count,
        missing_volumes_count: 0,
        owned_volumes,
        missing_volumes: vec![],
        future_volumes: vec![],
        last_reconciled_at: current_time,
        last_error: None,
        review_reason: Some(reason),
        display_status: String::new(),
    }
}

async fn handle_sync_error(
    db: &Db,
    series_id: &str,
    target: &ReconciliationTarget,
    edition: &str,
    previous: Option<ReconciliationSummary>,
    owned_volumes: Vec<f64>,
    error_msg: String,
    current_time: i64,
) -> Result<ReconciliationSummary> {
    let summary = if let Some(mut prev) = previous {
        prev.status = ReconciliationStatus::SyncError;
        prev.last_error = Some(error_msg);
        prev.last_reconciled_at = current_time;
        if !owned_volumes.is_empty() {
            prev.owned_volumes = owned_volumes;
            prev.owned_volumes_count = prev.owned_volumes.len();
        }
        prev.display_status = prev.compute_display_status();
        prev
    } else {
        let owned_count = owned_volumes.len();
        let mut s = ReconciliationSummary {
            series_id: series_id.to_string(),
            manga_id: target.manga_id,
            komga_series_id: target.komga_series_id.clone(),
            mangabaka_id: None,
            collection_id: None,
            title: target.title.clone(),
            edition: edition.to_string(),
            status: ReconciliationStatus::SyncError,
            is_ongoing: true,
            total_official_volumes: None,
            owned_volumes_count: owned_count,
            missing_volumes_count: 0,
            owned_volumes,
            missing_volumes: vec![],
            future_volumes: vec![],
            last_reconciled_at: current_time,
            last_error: Some(error_msg),
            review_reason: None,
            display_status: String::new(),
        };
        s.display_status = s.compute_display_status();
        s
    };

    let s_c = summary.clone();
    db.call(move |conn| save_reconciliation(conn, &s_c)).await?;
    Ok(summary)
}

/// Idempotently stores reconciliation summary in SQLite.
pub fn save_reconciliation(conn: &Connection, s: &ReconciliationSummary) -> Result<()> {
    let owned_json = serde_json::to_string(&s.owned_volumes).unwrap_or_else(|_| "[]".to_string());
    let missing_json = serde_json::to_string(&s.missing_volumes).unwrap_or_else(|_| "[]".to_string());
    let future_json = serde_json::to_string(&s.future_volumes).unwrap_or_else(|_| "[]".to_string());
    let status_str = s.status.to_string();

    conn.execute(
        "INSERT INTO series_reconciliations (
            series_id, manga_id, komga_series_id, mangabaka_id, collection_id,
            title, edition, status, is_ongoing, total_official_volumes,
            owned_volumes_count, missing_volumes_count, owned_volumes_json,
            missing_volumes_json, future_volumes_json, last_reconciled_at,
            last_error, review_reason, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19)
        ON CONFLICT(series_id) DO UPDATE SET
            manga_id = excluded.manga_id,
            komga_series_id = excluded.komga_series_id,
            mangabaka_id = excluded.mangabaka_id,
            collection_id = excluded.collection_id,
            title = excluded.title,
            edition = excluded.edition,
            status = excluded.status,
            is_ongoing = excluded.is_ongoing,
            total_official_volumes = excluded.total_official_volumes,
            owned_volumes_count = excluded.owned_volumes_count,
            missing_volumes_count = excluded.missing_volumes_count,
            owned_volumes_json = excluded.owned_volumes_json,
            missing_volumes_json = excluded.missing_volumes_json,
            future_volumes_json = excluded.future_volumes_json,
            last_reconciled_at = excluded.last_reconciled_at,
            last_error = excluded.last_error,
            review_reason = excluded.review_reason,
            updated_at = excluded.updated_at",
        params![
            s.series_id,
            s.manga_id,
            s.komga_series_id,
            s.mangabaka_id,
            s.collection_id,
            s.title,
            s.edition,
            status_str,
            if s.is_ongoing { 1 } else { 0 },
            s.total_official_volumes,
            s.owned_volumes_count as i64,
            s.missing_volumes_count as i64,
            owned_json,
            missing_json,
            future_json,
            s.last_reconciled_at,
            s.last_error,
            s.review_reason,
            now(),
        ],
    )
    .map_err(|e| AppError::internal(format!("Failed to save series reconciliation: {e}")))?;

    // Synchronize durable availability watchers for missing and upcoming volumes
    let resolved_manga_id = s.manga_id.or_else(|| {
        s.series_id.strip_prefix("manga:").and_then(|id| id.parse().ok())
    }).map(|id| resolve_canonical_manga_id(conn, id));

    if let Some(m_id) = resolved_manga_id {
        if let Err(e) = crate::acquisition::watcher::sync_watchers_for_series(
            conn,
            m_id,
            &s.series_id,
            &s.title,
            s.mangabaka_id,
            s.collection_id.as_deref(),
            &s.missing_volumes,
            &s.future_volumes,
            &s.owned_volumes,
        ) {
            tracing::warn!(
                "Failed to synchronize availability watchers for series '{}' ({}): {e}",
                s.title,
                s.series_id
            );
            let _ = conn.execute(
                "UPDATE series_reconciliations SET last_error = ?1 WHERE series_id = ?2",
                rusqlite::params![format!("Watcher sync failed: {e}"), &s.series_id],
            );
        }
    }

    // Invalidate stale pending proposals in acquisition_review_queue for any owned volumes
    for &ov in &s.owned_volumes {
        let _ = conn.execute(
            "UPDATE acquisition_review_queue
             SET status = 'skipped',
                 status_reason = 'Automatically resolved: volume verified as owned in Komga library',
                 updated_at = ?1
             WHERE (series_id = ?2 OR series_title = ?3)
               AND status = 'pending'
               AND ABS(volume_number - ?4) < 0.001",
            rusqlite::params![now(), s.series_id, s.title, ov],
        );
    }

    // If series has no missing volumes (up to date), skip any remaining pending proposals
    if s.missing_volumes.is_empty() {
        let _ = conn.execute(
            "UPDATE acquisition_review_queue
             SET status = 'skipped',
                 status_reason = 'Automatically resolved: series is fully owned in Komga library',
                 updated_at = ?1
             WHERE (series_id = ?2 OR series_title = ?3)
               AND status = 'pending'",
            rusqlite::params![now(), s.series_id, s.title],
        );
    }

    Ok(())
}

/// Retrieves durable reconciliation summary by series ID.
pub fn get_reconciliation(conn: &Connection, series_id: &str) -> Result<Option<ReconciliationSummary>> {
    let sql = "SELECT series_id, manga_id, komga_series_id, mangabaka_id, collection_id,
                      title, edition, status, is_ongoing, total_official_volumes,
                      owned_volumes_count, missing_volumes_count, owned_volumes_json,
                      missing_volumes_json, future_volumes_json, last_reconciled_at,
                      last_error, review_reason
               FROM series_reconciliations
               WHERE series_id = ?1";

    let res = conn
        .query_row(sql, [series_id], |r| {
            let s_id: String = r.get(0)?;
            let m_id: Option<i64> = r.get(1)?;
            let k_id: Option<String> = r.get(2)?;
            let mb_id: Option<i64> = r.get(3)?;
            let col_id: Option<String> = r.get(4)?;
            let t: String = r.get(5)?;
            let ed: String = r.get(6)?;
            let st_raw: String = r.get(7)?;
            let is_ong: i64 = r.get(8)?;
            let tot_vols: Option<u32> = r.get(9)?;
            let owned_cnt: i64 = r.get(10)?;
            let missing_cnt: i64 = r.get(11)?;
            let owned_raw: String = r.get(12)?;
            let missing_raw: String = r.get(13)?;
            let future_raw: String = r.get(14)?;
            let last_rec: i64 = r.get(15)?;
            let last_err: Option<String> = r.get(16)?;
            let rev_reason: Option<String> = r.get(17)?;

            let status = st_raw.parse::<ReconciliationStatus>().unwrap_or(ReconciliationStatus::SyncError);
            let owned_volumes: Vec<f64> = serde_json::from_str(&owned_raw).unwrap_or_default();
            let missing_volumes: Vec<f64> = serde_json::from_str(&missing_raw).unwrap_or_default();
            let future_volumes: Vec<f64> = serde_json::from_str(&future_raw).unwrap_or_default();

            let mut summary = ReconciliationSummary {
                series_id: s_id,
                manga_id: m_id,
                komga_series_id: k_id,
                mangabaka_id: mb_id,
                collection_id: col_id,
                title: t,
                edition: ed,
                status,
                is_ongoing: is_ong != 0,
                total_official_volumes: tot_vols,
                owned_volumes_count: owned_cnt as usize,
                missing_volumes_count: missing_cnt as usize,
                owned_volumes,
                missing_volumes,
                future_volumes,
                last_reconciled_at: last_rec,
                last_error: last_err,
                review_reason: rev_reason,
                display_status: String::new(),
            };
            summary.display_status = summary.compute_display_status();

            Ok(summary)
        })
        .optional()
        .map_err(|e| AppError::internal(format!("Failed to get series reconciliation: {e}")))?;

    Ok(res)
}

/// Retrieves durable reconciliation summary by manga ID.
pub fn get_reconciliation_for_manga(conn: &Connection, manga_id: i64) -> Result<Option<ReconciliationSummary>> {
    let key = format!("manga:{manga_id}");
    if let Some(sum) = get_reconciliation(conn, &key)? {
        return Ok(Some(sum));
    }

    let sql = "SELECT series_id FROM series_reconciliations WHERE manga_id = ?1 LIMIT 1";
    if let Ok(Some(s_id)) = conn.query_row(sql, [manga_id], |r| r.get::<_, String>(0)).optional() {
        return get_reconciliation(conn, &s_id);
    }

    Ok(None)
}

/// Lists all reconciliations stored in the database.
pub fn list_reconciliations(conn: &Connection) -> Result<Vec<ReconciliationSummary>> {
    let mut stmt = conn
        .prepare(
            "SELECT series_id, manga_id, komga_series_id, mangabaka_id, collection_id,
                    title, edition, status, is_ongoing, total_official_volumes,
                    owned_volumes_count, missing_volumes_count, owned_volumes_json,
                    missing_volumes_json, future_volumes_json, last_reconciled_at,
                    last_error, review_reason
             FROM series_reconciliations
             ORDER BY updated_at DESC",
        )
        .map_err(|e| AppError::internal(e.to_string()))?;

    let rows: rusqlite::Result<Vec<ReconciliationSummary>> = stmt
        .query_map([], |r| {
            let s_id: String = r.get(0)?;
            let m_id: Option<i64> = r.get(1)?;
            let k_id: Option<String> = r.get(2)?;
            let mb_id: Option<i64> = r.get(3)?;
            let col_id: Option<String> = r.get(4)?;
            let t: String = r.get(5)?;
            let ed: String = r.get(6)?;
            let st_raw: String = r.get(7)?;
            let is_ong: i64 = r.get(8)?;
            let tot_vols: Option<u32> = r.get(9)?;
            let owned_cnt: i64 = r.get(10)?;
            let missing_cnt: i64 = r.get(11)?;
            let owned_raw: String = r.get(12)?;
            let missing_raw: String = r.get(13)?;
            let future_raw: String = r.get(14)?;
            let last_rec: i64 = r.get(15)?;
            let last_err: Option<String> = r.get(16)?;
            let rev_reason: Option<String> = r.get(17)?;

            let status = st_raw.parse::<ReconciliationStatus>().unwrap_or(ReconciliationStatus::SyncError);
            let owned_volumes: Vec<f64> = serde_json::from_str(&owned_raw).unwrap_or_default();
            let missing_volumes: Vec<f64> = serde_json::from_str(&missing_raw).unwrap_or_default();
            let future_volumes: Vec<f64> = serde_json::from_str(&future_raw).unwrap_or_default();

            let mut summary = ReconciliationSummary {
                series_id: s_id,
                manga_id: m_id,
                komga_series_id: k_id,
                mangabaka_id: mb_id,
                collection_id: col_id,
                title: t,
                edition: ed,
                status,
                is_ongoing: is_ong != 0,
                total_official_volumes: tot_vols,
                owned_volumes_count: owned_cnt as usize,
                missing_volumes_count: missing_cnt as usize,
                owned_volumes,
                missing_volumes,
                future_volumes,
                last_reconciled_at: last_rec,
                last_error: last_err,
                review_reason: rev_reason,
                display_status: String::new(),
            };
            summary.display_status = summary.compute_display_status();

            Ok(summary)
        })?
        .collect();

    rows.map_err(|e| AppError::internal(format!("Failed to list reconciliations: {e}")))
}

pub fn resolve_active_series_events(
    conn: &Connection,
    series_id: &str,
    series_title: &str,
) -> Result<()> {
    let title_series_id = format!("title:{}", normalize_title(series_title));
    let now_ts = now();
    conn.execute(
        "UPDATE reconciliation_events SET resolved_at = ?1
         WHERE (series_id = ?2 OR series_id = ?3)
           AND volume_number IS NULL
           AND resolved_at IS NULL",
        params![now_ts, series_id, title_series_id],
    )?;
    Ok(())
}

pub fn record_event_full(
    conn: &Connection,
    series_id: &str,
    series_title: &str,
    mangabaka_id: Option<i64>,
    mangabaka_volume_id: Option<&str>,
    edition: &str,
    volume_number: Option<f64>,
    event_type: &str,
    top_candidate_id: Option<&str>,
    candidate_count: i64,
    message: &str,
) -> Result<()> {
    let (event_id, should_enqueue): (Option<i64>, bool) = if let Some(v) = volume_number {
        // A refresh is not a new release. Preserve the original notification watermark.
        let changed = conn
            .execute(
                "INSERT INTO reconciliation_events (
                series_id, series_title, mangabaka_id, mangabaka_volume_id, edition,
                volume_number, event_type, top_candidate_id, candidate_count, message, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            ON CONFLICT(series_id, volume_number, event_type) DO UPDATE SET
                top_candidate_id = excluded.top_candidate_id,
                candidate_count = excluded.candidate_count,
                message = excluded.message
            WHERE reconciliation_events.top_candidate_id IS NOT excluded.top_candidate_id
               OR reconciliation_events.candidate_count != excluded.candidate_count
               OR reconciliation_events.message != excluded.message",
                params![
                    series_id,
                    series_title,
                    mangabaka_id,
                    mangabaka_volume_id,
                    edition,
                    volume_number,
                    event_type,
                    top_candidate_id,
                    candidate_count,
                    message,
                    now(),
                ],
            )
            .map_err(|e| {
                AppError::internal(format!("Failed to record volume reconciliation event: {e}"))
            })?;

        if changed == 0 {
            return Ok(());
        }
        let id = conn
            .query_row(
                "SELECT id FROM reconciliation_events
             WHERE series_id = ?1 AND event_type = ?2 AND ABS(volume_number - ?3) < 0.001
             ORDER BY id DESC LIMIT 1",
                params![series_id, event_type, v],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None);

        (id, true)
    } else {
        // Series-level event: deduplicate based on active event (resolved_at IS NULL).
        let title_series_id = format!("title:{}", normalize_title(series_title));
        let existing: Option<(i64, String)> = conn
            .query_row(
                "SELECT id, message FROM reconciliation_events
                 WHERE (series_id = ?1 OR series_id = ?2) AND event_type = ?3 AND volume_number IS NULL AND resolved_at IS NULL
                 ORDER BY id DESC LIMIT 1",
                params![series_id, title_series_id, event_type],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        match existing {
            Some((existing_id, old_msg)) if old_msg == message => {
                // Condition is unchanged. Retain the existing active event without re-triggering outbox
                (Some(existing_id), false)
            }
            Some((old_id, _)) => {
                // Condition changed materially: mark old event resolved/superseded and create new active event
                let now_ts = now();
                conn.execute(
                    "UPDATE reconciliation_events SET resolved_at = ?1 WHERE id = ?2",
                    params![now_ts, old_id],
                )?;
                conn.execute(
                    "INSERT INTO reconciliation_events (
                        series_id, series_title, mangabaka_id, mangabaka_volume_id, edition,
                        volume_number, event_type, top_candidate_id, candidate_count, message, created_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        series_id,
                        series_title,
                        mangabaka_id,
                        mangabaka_volume_id,
                        edition,
                        event_type,
                        top_candidate_id,
                        candidate_count,
                        message,
                        now_ts,
                    ],
                )?;
                (Some(conn.last_insert_rowid()), true)
            }
            None => {
                // First occurrence or newly broken condition
                let now_ts = now();
                conn.execute(
                    "INSERT INTO reconciliation_events (
                        series_id, series_title, mangabaka_id, mangabaka_volume_id, edition,
                        volume_number, event_type, top_candidate_id, candidate_count, message, created_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, ?6, ?7, ?8, ?9, ?10)",
                    params![
                        series_id,
                        series_title,
                        mangabaka_id,
                        mangabaka_volume_id,
                        edition,
                        event_type,
                        top_candidate_id,
                        candidate_count,
                        message,
                        now_ts,
                    ],
                )?;
                (Some(conn.last_insert_rowid()), true)
            }
        }
    };

    if should_enqueue {
        if let Some(id) = event_id {
            let _ = crate::notification::outbox::enqueue_from_event(
                conn,
                id,
                series_id,
                series_title,
                volume_number,
                event_type,
                message,
            );
        }
    }

    Ok(())
}

/// Records a deduplicated event in `reconciliation_events`.
pub fn record_event(
    conn: &Connection,
    series_title: &str,
    mangabaka_id: Option<i64>,
    volume_number: Option<f64>,
    event_type: &str,
    message: &str,
) -> Result<()> {
    let series_id = format!("title:{}", normalize_title(series_title));
    record_event_full(
        conn,
        &series_id,
        series_title,
        mangabaka_id,
        None,
        "standard",
        volume_number,
        event_type,
        None,
        0,
        message,
    )
}

/// Checks whether a series is followed (tracked = 1 in tracked_catalog).
pub fn is_series_followed(conn: &Connection, manga_id: Option<i64>, title: &str) -> Result<bool> {
    if let Some(m_id) = manga_id {
        if let Ok(Some(tracked)) = conn
            .query_row(
                "SELECT tracked FROM tracked_catalog WHERE manga_id = ?1",
                [m_id],
                |r| r.get::<_, i64>(0),
            )
            .optional()
        {
            return Ok(tracked != 0);
        }
    }

    let norm = normalize_title(title);
    let mut stmt = conn
        .prepare("SELECT title, tracked FROM tracked_catalog")
        .map_err(|e| AppError::internal(e.to_string()))?;

    let mut rows = stmt
        .query([])
        .map_err(|e| AppError::internal(e.to_string()))?;

    while let Some(row) = rows.next().map_err(|e| AppError::internal(e.to_string()))? {
        let t: String = row.get(0).map_err(|e| AppError::internal(e.to_string()))?;
        if normalize_title(&t) == norm {
            let trk: i64 = row.get(1).map_err(|e| AppError::internal(e.to_string()))?;
            return Ok(trk != 0);
        }
    }

    Ok(false)
}

/// Follows a series in the tracked catalog (reversible, non-destructive, auto_acquire = false).
pub fn follow_series(
    conn: &Connection,
    title: &str,
    komga_series_id: Option<&str>,
    manga_id: Option<i64>,
) -> Result<TrackedCatalogEntry> {
    add_or_update_tracked(conn, title, "mango", komga_series_id, manga_id)
}

/// Unfollows a series in the tracked catalog.
/// Strictly leaves canonical files and Komga books untouched.
pub fn unfollow_series(conn: &Connection, manga_id: Option<i64>, title: &str) -> Result<()> {
    if let Some(m_id) = manga_id {
        let affected = conn
            .execute(
                "UPDATE tracked_catalog SET tracked = 0, updated_at = ?1 WHERE manga_id = ?2",
                params![now(), m_id],
            )
            .map_err(|e| AppError::internal(e.to_string()))?;

        if affected > 0 {
            return Ok(());
        }
    }

    let norm = normalize_title(title);
    let mut stmt = conn
        .prepare("SELECT id, title FROM tracked_catalog")
        .map_err(|e| AppError::internal(e.to_string()))?;

    let rows = stmt
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
        .map_err(|e| AppError::internal(e.to_string()))?;

    for row in rows.flatten() {
        if normalize_title(&row.1) == norm {
            set_tracked(conn, row.0, false)?;
            return Ok(());
        }
    }

    Ok(())
}

/// Resolves the canonical physical ownership and market release state for a manga title (M6.6.1).
///
/// Ensures exactly one canonical definition of physical ownership:
/// A volume is OWNED when verified physical media exists in Komga / local library.
/// Released volumes count defines the relevant-market denominator (e.g. English).
/// Upcoming volumes are never counted as missing.
/// Completed-vs-ongoing distinction is derived authoritatively from series status.
pub fn resolve_canonical_library_state(
    conn: &Connection,
    manga_id: i64,
    ot_schedule: Option<&OpenTomeSeriesSchedule>,
    target_market: &str,
    today_str: &str,
) -> Result<CanonicalLibraryReleasesSummary> {
    resolve_canonical_library_state_with_ownership(
        conn,
        manga_id,
        ot_schedule,
        target_market,
        today_str,
        None,
    )
}

pub fn resolve_canonical_library_state_with_ownership(
    conn: &Connection,
    manga_id: i64,
    ot_schedule: Option<&OpenTomeSeriesSchedule>,
    target_market: &str,
    today_str: &str,
    ownership_opt: Option<&crate::pipeline::ownership::TitleOwnership>,
) -> Result<CanonicalLibraryReleasesSummary> {
    let (manga_title, manga_status): (String, i64) = conn
        .query_row(
            "SELECT title, status FROM manga WHERE id = ?1",
            params![manga_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| AppError::internal(format!("Query failed: {e}")))?
        .ok_or_else(|| AppError::not_found(format!("Manga {manga_id} not found")))?;

    let recon_opt = get_reconciliation_for_manga(conn, manga_id)?;

    // 1. Gather local and Komga physical ownership
    let mut owned_volumes = gather_local_owned_volumes(conn, Some(manga_id))?;
    if let Some(ref r) = recon_opt {
        for &v in &r.owned_volumes {
            if !owned_volumes.iter().any(|&ov| (ov - v).abs() < 0.001) {
                owned_volumes.push(v);
            }
        }
    }
    if let Some(ownership) = ownership_opt {
        for vo in &ownership.volumes {
            if vo.status == crate::pipeline::ownership::OwnershipStatus::Owned {
                if !owned_volumes.iter().any(|&ov| (ov - vo.volume).abs() < 0.001) {
                    owned_volumes.push(vo.volume);
                }
            }
        }
    }
    owned_volumes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    // 2. Determine series lifecycle status
    let is_ongoing = recon_opt.as_ref().map_or(manga_status == 1, |r| r.is_ongoing);
    let is_completed = !is_ongoing;

    // 3. Ambiguous identity check: fail-closed
    let (identity_status, is_identity_ambiguous) = match &recon_opt {
        Some(r) => match r.status {
            ReconciliationStatus::ReviewRequired => ("review_required".to_string(), true),
            ReconciliationStatus::SyncError => ("sync_error".to_string(), true),
            _ if r.mangabaka_id.is_some() => ("resolved".to_string(), false),
            _ => ("unmatched".to_string(), false),
        },
        None => ("unmatched".to_string(), false),
    };

    if is_identity_ambiguous {
        return Ok(CanonicalLibraryReleasesSummary {
            manga_id,
            title: manga_title,
            acquisition_market: target_market.to_string(),
            identity_status,
            is_identity_ambiguous: true,
            is_ongoing,
            is_completed,
            owned_volumes_count: owned_volumes.len(),
            owned_volumes: owned_volumes.clone(),
            released_volumes_count: 0,
            released_volumes: vec![],
            missing_released_count: 0,
            missing_released_volumes: vec![],
            upcoming_volumes: vec![],
            next_release: None,
            releases_today: vec![],
            progress_percent: None,
            library_status: "identity_review_required".to_string(),
            primary_action_type: "resolve_identity".to_string(),
            primary_action_label: "Resolve Identity".to_string(),
            provenance: LibraryStateProvenance {
                owned_source: format!("Local / Komga library ({} volumes owned)", owned_volumes.len()),
                released_source: "Suppressed due to ambiguous series identity".to_string(),
                missing_source: "Suppressed due to ambiguous series identity".to_string(),
                upcoming_source: None,
            },
        });
    }

    // 4. Resolve market line from OpenTome
    let market_line = match target_market.to_ascii_lowercase().as_str() {
        "en" => ot_schedule.as_ref().and_then(|s| s.english.as_ref()),
        "ja" => ot_schedule.as_ref().and_then(|s| s.japanese.as_ref()),
        _ => None,
    };

    let mut upcoming_volumes: Vec<f64> = Vec::new();
    let mut releases_today: Vec<f64> = Vec::new();
    let mut next_release: Option<OpenTomeVolumeRelease> = None;

    if let Some(ml) = market_line {
        for uv in ml.upcoming_volumes() {
            let is_future = uv.release_date.as_deref().map_or(uv.status == "future", |d| d > today_str);
            let is_today = uv.release_date.as_deref().map_or(uv.status == "releases_today", |d| d == today_str);
            if is_future {
                if !upcoming_volumes.iter().any(|&v| (v - uv.volume_number).abs() < 0.001) {
                    upcoming_volumes.push(uv.volume_number);
                }
                if next_release.is_none() {
                    next_release = Some(uv.clone());
                }
            } else if is_today {
                if !releases_today.iter().any(|&v| (v - uv.volume_number).abs() < 0.001) {
                    releases_today.push(uv.volume_number);
                }
                if next_release.is_none() {
                    next_release = Some(uv.clone());
                }
            }
        }
        if next_release.is_none() {
            next_release = ml.next_volume.clone();
            if let Some(ref nv) = next_release {
                let is_future = nv.release_date.as_deref().map_or(nv.status == "future", |d| d > today_str);
                let is_today = nv.release_date.as_deref().map_or(nv.status == "releases_today", |d| d == today_str);
                if is_future {
                    if !upcoming_volumes.iter().any(|&v| (v - nv.volume_number).abs() < 0.001) {
                        upcoming_volumes.push(nv.volume_number);
                    }
                } else if is_today {
                    if !releases_today.iter().any(|&v| (v - nv.volume_number).abs() < 0.001) {
                        releases_today.push(nv.volume_number);
                    }
                }
            }
        }
    }

    if upcoming_volumes.is_empty() {
        if let Some(ref recon) = recon_opt {
            for &fv in &recon.future_volumes {
                if !upcoming_volumes.iter().any(|&v| (v - fv).abs() < 0.001) {
                    upcoming_volumes.push(fv);
                }
            }
        }
    }

    // 5. Partition released volumes for the target acquisition market
    let mut released_volumes: Vec<f64> = Vec::new();

    if let Some(ref recon) = recon_opt {
        for &v in &recon.owned_volumes {
            if !upcoming_volumes.iter().any(|&uv| (uv - v).abs() < 0.001) {
                if !released_volumes.iter().any(|&rv| (rv - v).abs() < 0.001) {
                    released_volumes.push(v);
                }
            }
        }
        for &v in &recon.missing_volumes {
            if !upcoming_volumes.iter().any(|&uv| (uv - v).abs() < 0.001) {
                if !released_volumes.iter().any(|&rv| (rv - v).abs() < 0.001) {
                    released_volumes.push(v);
                }
            }
        }
    } else if let Some(ml) = market_line {
        if let Some(ref lv) = ml.latest_volume {
            let max_vol = lv.volume_number as i64;
            for v in 1..=max_vol {
                released_volumes.push(v as f64);
            }
        }
    } else {
        for &v in &owned_volumes {
            released_volumes.push(v);
        }
    }

    for &rt in &releases_today {
        if !released_volumes.iter().any(|&rv| (rv - rt).abs() < 0.001) {
            released_volumes.push(rt);
        }
    }

    // Ensure all verified owned volumes are also recognized as released
    for &v in &owned_volumes {
        if !upcoming_volumes.iter().any(|&uv| (uv - v).abs() < 0.001) {
            if !released_volumes.iter().any(|&rv| (rv - v).abs() < 0.001) {
                released_volumes.push(v);
            }
        }
    }

    released_volumes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    // 6. Calculate missing released volumes
    let mut missing_released_volumes: Vec<f64> = Vec::new();
    for &rv in &released_volumes {
        if !owned_volumes.iter().any(|&ov| (ov - rv).abs() < 0.001) {
            missing_released_volumes.push(rv);
        }
    }
    missing_released_volumes.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));

    let released_volumes_count = released_volumes.len();
    let owned_volumes_count = owned_volumes.len();
    let missing_released_count = missing_released_volumes.len();

    // 7. Calculate progress percentage against released denominator
    let progress_percent = if released_volumes_count > 0 {
        let owned_in_released = released_volumes
            .iter()
            .filter(|&rv| owned_volumes.iter().any(|&ov| (ov - rv).abs() < 0.001))
            .count();
        Some(std::cmp::min(100, ((owned_in_released as f64 / released_volumes_count as f64) * 100.0).round() as u32))
    } else {
        None
    };

    // 8. Overall library status
    let library_status = if missing_released_count > 0 {
        "missing_released".to_string()
    } else if is_completed {
        "library_complete".to_string()
    } else {
        "up_to_date".to_string()
    };

    // 9. Primary CTA evaluation
    let mut has_candidate = false;
    if let Ok(c) = conn.query_row(
        "SELECT COUNT(*) FROM release_discovery_targets WHERE manga_id = ?1 AND status = 'candidate_available'",
        params![manga_id],
        |r| r.get::<_, i64>(0),
    ) {
        has_candidate = c > 0;
    }

    let mut has_metadata_attention = false;
    if let Ok(c) = conn.query_row(
        "SELECT COUNT(*) FROM downloads d
         JOIN chapters c ON c.id = d.chapter_id
         WHERE c.manga_id = ?1 AND d.state IN ('metadata_failed', 'metadata_review')",
        params![manga_id],
        |r| r.get::<_, i64>(0),
    ) {
        has_metadata_attention = c > 0;
    }

    let (primary_action_type, primary_action_label) = if has_metadata_attention {
        ("retry_metadata".to_string(), "Retry Metadata".to_string())
    } else if has_candidate {
        ("review_release".to_string(), "Review Release".to_string())
    } else if missing_released_count > 0 {
        ("discover".to_string(), "Discover Releases".to_string())
    } else {
        ("none".to_string(), String::new())
    };

    // 10. Provenance explainability
    let owned_source = format!(
        "Komga verified physical media ({} volumes owned)",
        owned_volumes_count
    );
    let released_source = if let Some(ml) = market_line {
        format!(
            "OpenTome {} release schedule ({} released)",
            ml.market.to_uppercase(),
            released_volumes_count
        )
    } else if recon_opt.is_some() {
        format!(
            "MangaBaka official collection ({} released)",
            released_volumes_count
        )
    } else {
        format!(
            "Local library releases ({} known)",
            released_volumes_count
        )
    };
    let missing_source = if missing_released_count == 0 {
        "0 released volumes missing from Komga".to_string()
    } else {
        format!(
            "{} released volumes missing from Komga",
            missing_released_count
        )
    };
    let upcoming_source = next_release.as_ref().map(|nr| {
        format!(
            "OpenTome {}: Vol. {} on {}",
            target_market.to_uppercase(),
            nr.volume_number,
            nr.release_date.as_deref().unwrap_or("upcoming")
        )
    });

    let provenance = LibraryStateProvenance {
        owned_source,
        released_source,
        missing_source,
        upcoming_source,
    };

    Ok(CanonicalLibraryReleasesSummary {
        manga_id,
        title: manga_title,
        acquisition_market: target_market.to_string(),
        identity_status,
        is_identity_ambiguous,
        is_ongoing,
        is_completed,
        owned_volumes_count,
        owned_volumes,
        released_volumes_count,
        released_volumes,
        missing_released_count,
        missing_released_volumes,
        upcoming_volumes,
        next_release,
        releases_today,
        progress_percent,
        library_status,
        primary_action_type,
        primary_action_label,
        provenance,
    })
}

/// Release calendar entry representing a scheduled or published physical volume release.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseCalendarEntryDto {
    pub target_id: i64,
    pub series_id: String,
    pub manga_id: Option<i64>,
    pub series_title: String,
    pub volume_number: f64,
    pub market: String,
    pub edition: String,
    pub release_date: String,
    pub release_date_precision: String,
    pub date_type: String,
    pub status: String,
    pub is_owned: bool,
    pub is_released: bool,
    pub candidates_count: usize,
    pub top_candidate_title: Option<String>,
    pub reconciliation_status: Option<String>,
    pub auto_acquire_enabled: bool,
    pub auto_acquire_dry_run: bool,
}

/// Retrieves release calendar items across all physical release targets.
pub fn get_release_calendar(
    conn: &Connection,
    market_filter: Option<&str>,
) -> Result<Vec<ReleaseCalendarEntryDto>> {
    let today_str: String = conn
        .query_row("SELECT date('now', 'localtime')", [], |r| r.get(0))
        .unwrap_or_else(|_| "1970-01-01".to_string());

    let dry_run = crate::acquisition::auto_acquire::is_auto_acquire_dry_run(conn);

    let mut sql = "SELECT rdt.id, rdt.series_id, rdt.manga_id, rdt.series_title, rdt.volume_number,
                          rdt.market, rdt.edition, rdt.release_date, rdt.release_date_precision,
                          rdt.date_type, rdt.status, rdt.candidates_count, rdt.top_candidate_title,
                          sr.status AS reconciliation_status,
                          COALESCE(m.auto_acquire, 0) AS auto_acquire_enabled
                   FROM release_discovery_targets rdt
                   LEFT JOIN manga m ON m.id = rdt.manga_id
                   LEFT JOIN series_reconciliations sr ON sr.series_id = rdt.series_id
                   WHERE 1=1".to_string();

    if let Some(m) = market_filter {
        if !m.is_empty() {
            sql.push_str(&format!(" AND LOWER(rdt.market) = LOWER('{}')", m.replace('\'', "''")));
        }
    }

    sql.push_str(" ORDER BY rdt.release_date ASC, rdt.volume_number ASC");

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| AppError::internal(format!("Prepare release calendar error: {e}")))?;

    let rows = stmt
        .query_map([], |r| {
            let tid: i64 = r.get(0)?;
            let sid: String = r.get(1)?;
            let mid: Option<i64> = r.get(2)?;
            let stitle: String = r.get(3)?;
            let vnum: f64 = r.get(4)?;
            let market: String = r.get(5)?;
            let edition: String = r.get(6)?;
            let rdate: String = r.get(7)?;
            let rprec: String = r.get(8)?;
            let dtype: String = r.get(9)?;
            let status: String = r.get(10)?;
            let c_count: usize = r.get(11)?;
            let top_c: Option<String> = r.get(12)?;
            let recon_stat: Option<String> = r.get(13)?;
            let auto_en: i64 = r.get(14)?;

            let is_rel = rdate <= today_str;
            let is_owned = crate::acquisition::release_discovery::is_volume_owned(
                conn,
                mid.unwrap_or(0),
                &sid,
                vnum,
            )
            .unwrap_or(false);

            Ok(ReleaseCalendarEntryDto {
                target_id: tid,
                series_id: sid,
                manga_id: mid,
                series_title: stitle,
                volume_number: vnum,
                market,
                edition,
                release_date: rdate,
                release_date_precision: rprec,
                date_type: dtype,
                status,
                is_owned,
                is_released: is_rel,
                candidates_count: c_count,
                top_candidate_title: top_c,
                reconciliation_status: recon_stat,
                auto_acquire_enabled: auto_en != 0,
                auto_acquire_dry_run: dry_run,
            })
        })
        .map_err(|e| AppError::internal(format!("Query release calendar error: {e}")))?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| AppError::internal(format!("Row error in release calendar: {e}")))?);
    }
    Ok(out)
}

/// Notification event history record.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationEventHistoryDto {
    pub id: i64,
    pub series_id: String,
    pub series_title: String,
    pub mangabaka_id: Option<i64>,
    pub edition: String,
    pub volume_number: Option<f64>,
    pub event_type: String,
    pub message: String,
    pub severity: String,
    pub created_at: i64,
    pub notified_at: Option<i64>,
    pub resolved_at: Option<i64>,
    pub is_active: bool,
    pub outbox_status: Option<String>,
    pub outbox_attempts: Option<i64>,
    pub outbox_last_error: Option<String>,
    pub outbox_delivered_at: Option<i64>,
}

/// Lists recent reconciliation notification events with outbox state.
pub fn list_notification_events(
    conn: &Connection,
    limit: usize,
    active_only: bool,
    attention_only: bool,
) -> Result<Vec<NotificationEventHistoryDto>> {
    let mut sql = "SELECT re.id, re.series_id, re.series_title, re.mangabaka_id, re.edition,
                          re.volume_number, re.event_type, re.message, re.created_at, re.notified_at,
                          re.resolved_at,
                          no.status, no.attempts, no.last_error, no.delivered_at
                   FROM reconciliation_events re
                   LEFT JOIN notification_outbox no ON no.event_id = re.id".to_string();

    if attention_only {
        sql.push_str(" WHERE re.resolved_at IS NULL AND re.event_type IN ('ACTION_REQUIRED', 'ACQUISITION_FAILED')");
    } else if active_only {
        sql.push_str(" WHERE re.resolved_at IS NULL");
    }

    sql.push_str(" ORDER BY re.created_at DESC, re.id DESC LIMIT ?1");

    let mut stmt = conn
        .prepare(&sql)
        .map_err(|e| AppError::internal(format!("Prepare list events error: {e}")))?;

    let rows = stmt
        .query_map([limit as i64], |r| {
            let id: i64 = r.get(0)?;
            let series_id: String = r.get(1)?;
            let series_title: String = r.get(2)?;
            let mangabaka_id: Option<i64> = r.get(3)?;
            let edition: String = r.get(4)?;
            let volume_number: Option<f64> = r.get(5)?;
            let event_type: String = r.get(6)?;
            let message: String = r.get(7)?;
            let created_at: i64 = r.get(8)?;
            let notified_at: Option<i64> = r.get(9)?;
            let resolved_at: Option<i64> = r.get(10)?;
            let outbox_status: Option<String> = r.get(11)?;
            let outbox_attempts: Option<i64> = r.get(12)?;
            let outbox_last_error: Option<String> = r.get(13)?;
            let outbox_delivered_at: Option<i64> = r.get(14)?;

            let severity = match event_type.as_str() {
                "ACTION_REQUIRED" => "action_required",
                "ACQUISITION_FAILED" => "warning",
                "CANDIDATE_FOUND" | "AUTO_ACQUIRED" | "VOLUME_RELEASED" => "info",
                _ => "info",
            }
            .to_string();

            let is_active = resolved_at.is_none();

            Ok(NotificationEventHistoryDto {
                id,
                series_id,
                series_title,
                mangabaka_id,
                edition,
                volume_number,
                event_type,
                message,
                severity,
                created_at,
                notified_at,
                resolved_at,
                is_active,
                outbox_status,
                outbox_attempts,
                outbox_last_error,
                outbox_delivered_at,
            })
        })
        .map_err(|e| AppError::internal(format!("Query list events error: {e}")))?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(|e| AppError::internal(format!("Row error in list events: {e}")))?);
    }
    Ok(out)
}

/// Marks a reconciliation notification event as resolved.
pub fn resolve_notification_event(conn: &Connection, event_id: i64) -> Result<bool> {
    let count = conn.execute(
        "UPDATE reconciliation_events SET resolved_at = ?1 WHERE id = ?2 AND resolved_at IS NULL",
        params![now(), event_id],
    )?;
    Ok(count > 0)
}

/// Sets an explicit manual series identity and/or edition collection for a manga title.
pub fn set_manual_series_and_collection(
    conn: &Connection,
    manga_id: i64,
    mangabaka_id: Option<i64>,
    collection_id: Option<&str>,
    edition: Option<&str>,
) -> Result<(String, Option<String>)> {
    let now_ts = now();

    let title: String = conn
        .query_row("SELECT title FROM manga WHERE id = ?1", [manga_id], |r| r.get(0))
        .map_err(|e| AppError::not_found(format!("Manga {manga_id} not found: {e}")))?;

    let k_id: Option<String> = conn
        .query_row(
            "SELECT komga_series_id FROM tracked_catalog WHERE manga_id = ?1 LIMIT 1",
            [manga_id],
            |r| r.get(0),
        )
        .optional()
        .unwrap_or(None)
        .or_else(|| {
            conn.query_row(
                "SELECT komga_series_id FROM series_reconciliations WHERE manga_id = ?1 LIMIT 1",
                [manga_id],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None)
        });

    if let Some(mb_id) = mangabaka_id {
        conn.execute(
            "UPDATE manga SET mangabaka_id = ?1 WHERE id = ?2",
            params![mb_id, manga_id],
        )?;

        if let Some(ref kid) = k_id {
            conn.execute(
                "INSERT INTO tracker_mappings (komga_series_id, tracker, tracker_id, updated_at, mapping_source, manual_override, confidence, edition_id)
                 VALUES (?1, 'mangabaka', ?2, ?3, 'manual', 1, 'resolved', ?4)
                 ON CONFLICT(komga_series_id, tracker) DO UPDATE SET
                    tracker_id = excluded.tracker_id,
                    manual_override = 1,
                    mapping_source = 'manual',
                    confidence = 'resolved',
                    edition_id = COALESCE(excluded.edition_id, tracker_mappings.edition_id),
                    updated_at = excluded.updated_at",
                params![kid, mb_id.to_string(), now_ts, collection_id],
            )?;
        }
    }

    if let Some(c_id) = collection_id {
        let ed_str = edition.unwrap_or("standard");
        conn.execute(
            "UPDATE series_reconciliations SET collection_id = ?1, edition = ?2, updated_at = ?3
             WHERE manga_id = ?4",
            params![c_id, ed_str, now_ts, manga_id],
        )?;

        if let Some(ref kid) = k_id {
            conn.execute(
                "UPDATE tracker_mappings SET edition_id = ?1, updated_at = ?2
                 WHERE komga_series_id = ?3 AND tracker = 'mangabaka'",
                params![c_id, now_ts, kid],
            )?;
        }
    }

    let series_id = format!("title:{}", normalize_title(&title));
    resolve_active_series_events(conn, &series_id, &title)?;

    Ok((title, k_id))
}

/// Clears manual override for a title, returning it to automatic reconciliation.
pub fn clear_manual_series_and_collection(
    conn: &Connection,
    manga_id: i64,
) -> Result<(String, Option<String>)> {
    let (title, source_id): (String, i64) = conn
        .query_row(
            "SELECT title, source_id FROM manga WHERE id = ?1",
            [manga_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(|e| AppError::not_found(format!("Manga {manga_id} not found: {e}")))?;

    if source_id != 0 {
        conn.execute("UPDATE manga SET mangabaka_id = NULL WHERE id = ?1", [manga_id])?;
    }

    let k_id: Option<String> = conn
        .query_row(
            "SELECT komga_series_id FROM tracked_catalog WHERE manga_id = ?1 LIMIT 1",
            [manga_id],
            |r| r.get(0),
        )
        .optional()
        .unwrap_or(None);

    if let Some(ref kid) = k_id {
        conn.execute(
            "UPDATE tracker_mappings SET manual_override = 0, mapping_source = 'auto', updated_at = ?1
             WHERE komga_series_id = ?2 AND tracker = 'mangabaka'",
            params![now(), kid],
        )?;
    }

    Ok((title, k_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::get, Json, Router};
    use serde_json::json;

    fn setup_test_db() -> (Db, rusqlite::Connection) {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();
        let db = Db::open(std::path::Path::new(":memory:")).unwrap();
        (db, conn)
    }

    #[tokio::test]
    async fn chapter_numbers_do_not_create_volume_ownership_or_acquisition_gaps() {
        let (db, _) = setup_test_db();
        let app = Router::new().route(
            "/api/v1/series/mixed/books",
            get(|| async {
                Json(json!({"content": [
                {"id": "v", "seriesId": "mixed", "name": "Volume 2", "number": 1},
                {"id": "c", "seriesId": "mixed", "name": "Chapter 17", "number": 17}
            ], "last": true}))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Some(format!("http://{}", listener.local_addr().unwrap()));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let kc = KomgaClient::new(reqwest::Client::new(), url.clone(), None);
        let mb = MangaBakaClient::new(reqwest::Client::new(), url, None);
        let target = ReconciliationTarget {
            manga_id: None,
            komga_series_id: Some("mixed".into()),
            title: "Example".into(),
            edition: None,
        };
        let summary = reconcile_series(&db, Some(&kc), &mb, &target)
            .await
            .unwrap();
        server.abort();
        assert_eq!(summary.status, ReconciliationStatus::ReviewRequired);
        assert_eq!(summary.owned_volumes, vec![2.0]);
        assert!(summary.missing_volumes.is_empty());
    }

    #[tokio::test]
    async fn test_ongoing_series_all_volumes_owned_up_to_date() {
        let (db, _) = setup_test_db();
        let app = Router::new()
            .route("/series/101", get(|| async { Json(json!({"data": {"id": 101, "title": "Blood on the Tracks", "status": "ongoing"}})) }))
            .route("/series/101/collections", get(|| async { Json(json!({"data": [
                {"id": "col-std", "language": "en", "edition": "Standard Edition", "medium": "digital", "total_works": 11}
            ]})) }))
            .route("/collections/col-std/works", get(|| async { Json(json!({"data": (1..=11).map(|i| {
                json!({"id": format!("w{i}"), "sequence_numeric": i as f64, "release_date": "2021-01-01"})
            }).collect::<Vec<_>>()})) }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });

        let mb = MangaBakaClient::new(reqwest::Client::new(), Some(format!("http://{addr}")), None);

        // Pre-populate owned volumes 1..=11 in Komga books mock
        let komga_app = Router::new()
            .route("/api/v1/series/k101/books", get(|| async { Json(json!({
                "content": (1..=11).map(|i| {
                    json!({"id": format!("b{i}"), "seriesId": "k101", "name": format!("Volume {i}"), "number": i as f64})
                }).collect::<Vec<_>>(),
                "totalPages": 1,
                "last": true
            })) }));
        let k_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let k_addr = k_listener.local_addr().unwrap();
        let k_server = tokio::spawn(async move { axum::serve(k_listener, komga_app).await.unwrap(); });

        let kc = KomgaClient::new(reqwest::Client::new(), Some(format!("http://{k_addr}")), None);

        let target = ReconciliationTarget {
            manga_id: None,
            komga_series_id: Some("k101".to_string()),
            title: "Blood on the Tracks".to_string(),
            edition: Some("standard".to_string()),
        };

        // Record mapping so identity resolution finds mb:101
        db.call(|conn| {
            super::super::mapping::save_mapping(conn, &super::super::model::TrackerMapping {
                komga_series_id: "k101".to_string(),
                tracker: SyncTarget::MangaBaka,
                tracker_id: "101".to_string(),
                tracker_title: Some("Blood on the Tracks".to_string()),
                edition_id: None,
                mapping_source: super::super::model::MappingSource::Manual,
                confidence: super::super::model::MappingConfidence::Resolved,
                manual_override: true,
                last_validated: Some(crate::db::now()),
                updated_at: crate::db::now(),
            })
        }).await.unwrap();

        let summary = reconcile_series(&db, Some(&kc), &mb, &target).await.unwrap();

        assert_eq!(summary.status, ReconciliationStatus::UpToDate);
        assert!(summary.is_ongoing);
        assert_eq!(summary.owned_volumes_count, 11);
        assert_eq!(summary.missing_volumes_count, 0);
        assert!(summary.missing_volumes.is_empty());
        assert_eq!(summary.display_status, "11 volumes owned · Up to date · Ongoing");

        server.abort();
        k_server.abort();
    }

    #[tokio::test]
    async fn test_completed_series_all_volumes_owned_up_to_date() {
        let (db, _) = setup_test_db();
        let app = Router::new()
            .route("/series/102", get(|| async { Json(json!({"data": {"id": 102, "title": "Completed Series", "status": "completed"}})) }))
            .route("/series/102/collections", get(|| async { Json(json!({"data": [
                {"id": "col-std", "language": "en", "edition": "Standard Edition", "medium": "digital", "total_works": 10}
            ]})) }))
            .route("/collections/col-std/works", get(|| async { Json(json!({"data": (1..=10).map(|i| {
                json!({"id": format!("w{i}"), "sequence_numeric": i as f64, "release_date": "2020-01-01"})
            }).collect::<Vec<_>>()})) }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });

        let mb = MangaBakaClient::new(reqwest::Client::new(), Some(format!("http://{addr}")), None);

        let komga_app = Router::new()
            .route("/api/v1/series/k102/books", get(|| async { Json(json!({
                "content": (1..=10).map(|i| {
                    json!({"id": format!("b{i}"), "seriesId": "k102", "name": format!("Volume {i}"), "number": i as f64})
                }).collect::<Vec<_>>(),
                "totalPages": 1,
                "last": true
            })) }));
        let k_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let k_addr = k_listener.local_addr().unwrap();
        let k_server = tokio::spawn(async move { axum::serve(k_listener, komga_app).await.unwrap(); });

        let kc = KomgaClient::new(reqwest::Client::new(), Some(format!("http://{k_addr}")), None);

        let target = ReconciliationTarget {
            manga_id: None,
            komga_series_id: Some("k102".to_string()),
            title: "Completed Series".to_string(),
            edition: None,
        };

        db.call(|conn| {
            super::super::mapping::save_mapping(conn, &super::super::model::TrackerMapping {
                komga_series_id: "k102".to_string(),
                tracker: SyncTarget::MangaBaka,
                tracker_id: "102".to_string(),
                tracker_title: Some("Completed Series".to_string()),
                edition_id: None,
                mapping_source: super::super::model::MappingSource::Manual,
                confidence: super::super::model::MappingConfidence::Resolved,
                manual_override: true,
                last_validated: Some(crate::db::now()),
                updated_at: crate::db::now(),
            })
        }).await.unwrap();

        let summary = reconcile_series(&db, Some(&kc), &mb, &target).await.unwrap();

        assert_eq!(summary.status, ReconciliationStatus::UpToDate);
        assert!(!summary.is_ongoing);
        assert_eq!(summary.owned_volumes_count, 10);
        assert_eq!(summary.missing_volumes_count, 0);
        assert_eq!(summary.display_status, "10 volumes owned · Up to date · Completed");

        server.abort();
        k_server.abort();
    }

    #[tokio::test]
    async fn test_ongoing_series_missing_published_volume() {
        let (db, _) = setup_test_db();
        let app = Router::new()
            .route("/series/103", get(|| async { Json(json!({"data": {"id": 103, "title": "Ongoing Missing", "status": "ongoing"}})) }))
            .route("/series/103/collections", get(|| async { Json(json!({"data": [
                {"id": "col-std", "language": "en", "edition": "Standard Edition", "medium": "digital", "total_works": 11}
            ]})) }))
            .route("/collections/col-std/works", get(|| async { Json(json!({"data": (1..=11).map(|i| {
                json!({"id": format!("w{i}"), "sequence_numeric": i as f64, "release_date": "2021-01-01"})
            }).collect::<Vec<_>>()})) }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });

        let mb = MangaBakaClient::new(reqwest::Client::new(), Some(format!("http://{addr}")), None);

        // Own volumes 1..=10 only, missing volume 11
        let komga_app = Router::new()
            .route("/api/v1/series/k103/books", get(|| async { Json(json!({
                "content": (1..=10).map(|i| {
                    json!({"id": format!("b{i}"), "seriesId": "k103", "name": format!("Volume {i}"), "number": i as f64})
                }).collect::<Vec<_>>(),
                "totalPages": 1,
                "last": true
            })) }));
        let k_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let k_addr = k_listener.local_addr().unwrap();
        let k_server = tokio::spawn(async move { axum::serve(k_listener, komga_app).await.unwrap(); });

        let kc = KomgaClient::new(reqwest::Client::new(), Some(format!("http://{k_addr}")), None);

        let target = ReconciliationTarget {
            manga_id: None,
            komga_series_id: Some("k103".to_string()),
            title: "Ongoing Missing".to_string(),
            edition: None,
        };

        db.call(|conn| {
            super::super::mapping::save_mapping(conn, &super::super::model::TrackerMapping {
                komga_series_id: "k103".to_string(),
                tracker: SyncTarget::MangaBaka,
                tracker_id: "103".to_string(),
                tracker_title: Some("Ongoing Missing".to_string()),
                edition_id: None,
                mapping_source: super::super::model::MappingSource::Manual,
                confidence: super::super::model::MappingConfidence::Resolved,
                manual_override: true,
                last_validated: Some(crate::db::now()),
                updated_at: crate::db::now(),
            })
        }).await.unwrap();

        let summary = reconcile_series(&db, Some(&kc), &mb, &target).await.unwrap();

        assert_eq!(summary.status, ReconciliationStatus::MissingVolume);
        assert!(summary.is_ongoing);
        assert_eq!(summary.owned_volumes_count, 10);
        assert_eq!(summary.missing_volumes_count, 1);
        assert_eq!(summary.missing_volumes, vec![11.0]);
        assert_eq!(summary.display_status, "10 / 11 volumes owned · 1 missing");

        // Verify event logged in reconciliation_events
        let events: Vec<(String, f64, String)> = db.call(|conn| {
            let mut stmt = conn.prepare("SELECT series_title, volume_number, event_type FROM reconciliation_events")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.flatten().collect())
        }).await.unwrap();

        assert!(events.iter().any(|(t, v, e)| t == "Ongoing Missing" && (*v - 11.0).abs() < 0.001 && e == "MISSING_TARGET"));

        server.abort();
        k_server.abort();
    }

    #[tokio::test]
    async fn test_multiple_volumes_missing_with_gap() {
        let (db, _) = setup_test_db();
        let app = Router::new()
            .route("/series/104", get(|| async { Json(json!({"data": {"id": 104, "title": "Gap Series", "status": "completed"}})) }))
            .route("/series/104/collections", get(|| async { Json(json!({"data": [
                {"id": "col-std", "language": "en", "edition": "Standard Edition", "medium": "digital", "total_works": 5}
            ]})) }))
            .route("/collections/col-std/works", get(|| async { Json(json!({"data": (1..=5).map(|i| {
                json!({"id": format!("w{i}"), "sequence_numeric": i as f64, "release_date": "2020-01-01"})
            }).collect::<Vec<_>>()})) }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });

        let mb = MangaBakaClient::new(reqwest::Client::new(), Some(format!("http://{addr}")), None);

        // Own volumes 1, 3, 5 only (gap on 2 and 4)
        let komga_app = Router::new()
            .route("/api/v1/series/k104/books", get(|| async { Json(json!({
                "content": [
                    {"id": "b1", "seriesId": "k104", "name": "Volume 1", "number": 1.0},
                    {"id": "b3", "seriesId": "k104", "name": "Volume 3", "number": 3.0},
                    {"id": "b5", "seriesId": "k104", "name": "Volume 5", "number": 5.0},
                ],
                "totalPages": 1,
                "last": true
            })) }));
        let k_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let k_addr = k_listener.local_addr().unwrap();
        let k_server = tokio::spawn(async move { axum::serve(k_listener, komga_app).await.unwrap(); });

        let kc = KomgaClient::new(reqwest::Client::new(), Some(format!("http://{k_addr}")), None);

        let target = ReconciliationTarget {
            manga_id: None,
            komga_series_id: Some("k104".to_string()),
            title: "Gap Series".to_string(),
            edition: None,
        };

        db.call(|conn| {
            super::super::mapping::save_mapping(conn, &super::super::model::TrackerMapping {
                komga_series_id: "k104".to_string(),
                tracker: SyncTarget::MangaBaka,
                tracker_id: "104".to_string(),
                tracker_title: Some("Gap Series".to_string()),
                edition_id: None,
                mapping_source: super::super::model::MappingSource::Manual,
                confidence: super::super::model::MappingConfidence::Resolved,
                manual_override: true,
                last_validated: Some(crate::db::now()),
                updated_at: crate::db::now(),
            })
        }).await.unwrap();

        let summary = reconcile_series(&db, Some(&kc), &mb, &target).await.unwrap();

        assert_eq!(summary.status, ReconciliationStatus::MissingVolume);
        assert_eq!(summary.owned_volumes_count, 3);
        assert_eq!(summary.missing_volumes_count, 2);
        assert_eq!(summary.missing_volumes, vec![2.0, 4.0]);
        assert_eq!(summary.display_status, "3 / 5 volumes owned · 2 missing");

        server.abort();
        k_server.abort();
    }

    #[tokio::test]
    async fn test_future_announced_unreleased_volume_not_missing() {
        let (db, _) = setup_test_db();
        let app = Router::new()
            .route("/series/105", get(|| async { Json(json!({"data": {"id": 105, "title": "Future Series", "status": "ongoing"}})) }))
            .route("/series/105/collections", get(|| async { Json(json!({"data": [
                {"id": "col-std", "language": "en", "edition": "Standard Edition", "medium": "digital", "total_works": 6}
            ]})) }))
            .route("/collections/col-std/works", get(|| async { Json(json!({"data": [
                {"id": "w1", "sequence_numeric": 1.0, "release_date": "2021-01-01"},
                {"id": "w2", "sequence_numeric": 2.0, "release_date": "2021-06-01"},
                {"id": "w3", "sequence_numeric": 3.0, "release_date": "2022-01-01"},
                {"id": "w4", "sequence_numeric": 4.0, "release_date": "2022-06-01"},
                {"id": "w5", "sequence_numeric": 5.0, "release_date": "2023-01-01"},
                {"id": "w6", "sequence_numeric": 6.0, "release_date": "2029-12-31"}, // Future announced!
            ]})) }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });

        let mb = MangaBakaClient::new(reqwest::Client::new(), Some(format!("http://{addr}")), None);

        // Own volumes 1..=5 in Komga
        let komga_app = Router::new()
            .route("/api/v1/series/k105/books", get(|| async { Json(json!({
                "content": (1..=5).map(|i| {
                    json!({"id": format!("b{i}"), "seriesId": "k105", "name": format!("Volume {i}"), "number": i as f64})
                }).collect::<Vec<_>>(),
                "totalPages": 1,
                "last": true
            })) }));
        let k_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let k_addr = k_listener.local_addr().unwrap();
        let k_server = tokio::spawn(async move { axum::serve(k_listener, komga_app).await.unwrap(); });

        let kc = KomgaClient::new(reqwest::Client::new(), Some(format!("http://{k_addr}")), None);

        let target = ReconciliationTarget {
            manga_id: None,
            komga_series_id: Some("k105".to_string()),
            title: "Future Series".to_string(),
            edition: None,
        };

        db.call(|conn| {
            super::super::mapping::save_mapping(conn, &super::super::model::TrackerMapping {
                komga_series_id: "k105".to_string(),
                tracker: SyncTarget::MangaBaka,
                tracker_id: "105".to_string(),
                tracker_title: Some("Future Series".to_string()),
                edition_id: None,
                mapping_source: super::super::model::MappingSource::Manual,
                confidence: super::super::model::MappingConfidence::Resolved,
                manual_override: true,
                last_validated: Some(crate::db::now()),
                updated_at: crate::db::now(),
            })
        }).await.unwrap();

        let summary = reconcile_series(&db, Some(&kc), &mb, &target).await.unwrap();

        // Volume 6 is unreleased in future, so series is UpToDate!
        assert_eq!(summary.status, ReconciliationStatus::UpToDate);
        assert!(summary.is_ongoing);
        assert_eq!(summary.owned_volumes_count, 5);
        assert_eq!(summary.missing_volumes_count, 0);
        assert!(summary.missing_volumes.is_empty());
        assert_eq!(summary.future_volumes, vec![6.0]);
        assert_eq!(summary.display_status, "5 volumes owned · Up to date · Ongoing");

        server.abort();
        k_server.abort();
    }

    #[tokio::test]
    async fn test_highest_durable_canonical_ownership_wins() {
        let (db, _) = setup_test_db();
        let app = Router::new()
            .route("/series/106", get(|| async { Json(json!({"data": {"id": 106, "title": "Published Wins", "status": "ongoing"}})) }))
            .route("/series/106/collections", get(|| async { Json(json!({"data": [
                {"id": "col-std", "language": "en", "edition": "Standard Edition", "medium": "digital", "total_works": 2}
            ]})) }))
            .route("/collections/col-std/works", get(|| async { Json(json!({"data": [
                {"id": "w1", "sequence_numeric": 1.0, "release_date": "2021-01-01"},
                {"id": "w2", "sequence_numeric": 2.0, "release_date": "2021-06-01"},
            ]})) }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });

        let mb = MangaBakaClient::new(reqwest::Client::new(), Some(format!("http://{addr}")), None);

        // Komga only has volume 1 (e.g. Komga hasn't indexed volume 2 yet)
        let komga_app = Router::new()
            .route("/api/v1/series/k106/books", get(|| async { Json(json!({
                "content": [
                    {"id": "b1", "seriesId": "k106", "name": "Volume 1", "number": 1.0}
                ],
                "totalPages": 1,
                "last": true
            })) }));
        let k_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let k_addr = k_listener.local_addr().unwrap();
        let k_server = tokio::spawn(async move { axum::serve(k_listener, komga_app).await.unwrap(); });

        let kc = KomgaClient::new(reqwest::Client::new(), Some(format!("http://{k_addr}")), None);

        // BUT volume 2 was already canonically published in downloads table!
        db.call(|conn| {
            conn.execute("INSERT INTO manga (id, source_id, url, title) VALUES (42, 1, '/m/42', 'Published Wins')", []).unwrap();
            conn.execute("INSERT INTO chapters (id, manga_id, url, name, chapter_number, source_order, fetched_at) VALUES (901, 42, '/c/901', 'Published Wins - Volume 02.cbz', 2.0, 0, 0)", []).unwrap();
            conn.execute("INSERT INTO downloads (chapter_id, state, position, added_at, published_path) VALUES (901, 'completed', 0, 0, '/srv/media/manga/Published Wins/Published Wins - Volume 02.cbz')", []).unwrap();
            super::super::mapping::save_mapping(conn, &super::super::model::TrackerMapping {
                komga_series_id: "k106".to_string(),
                tracker: SyncTarget::MangaBaka,
                tracker_id: "106".to_string(),
                tracker_title: Some("Published Wins".to_string()),
                edition_id: None,
                mapping_source: super::super::model::MappingSource::Manual,
                confidence: super::super::model::MappingConfidence::Resolved,
                manual_override: true,
                last_validated: Some(crate::db::now()),
                updated_at: crate::db::now(),
            })
        }).await.unwrap();

        let target = ReconciliationTarget {
            manga_id: Some(42),
            komga_series_id: Some("k106".to_string()),
            title: "Published Wins".to_string(),
            edition: None,
        };

        let summary = reconcile_series(&db, Some(&kc), &mb, &target).await.unwrap();

        // Volume 2 must be owned because canonical publication wins over Komga delay!
        assert_eq!(summary.status, ReconciliationStatus::UpToDate);
        assert_eq!(summary.owned_volumes_count, 2);
        assert_eq!(summary.missing_volumes_count, 0);

        server.abort();
        k_server.abort();
    }

    #[tokio::test]
    async fn test_follow_and_unfollow_reversible_non_destructive() {
        let (db, _) = setup_test_db();
        db.call(|conn| {
            conn.execute("INSERT INTO manga (id, source_id, url, title) VALUES (10, 1, '/m/10', 'Vinland Saga')", []).unwrap();
            Ok(())
        }).await.unwrap();

        let is_fol = db.call(|conn| is_series_followed(conn, Some(10), "Vinland Saga")).await.unwrap();
        assert!(!is_fol);

        // Follow series
        db.call(|conn| follow_series(conn, "Vinland Saga", Some("k_vinland"), Some(10))).await.unwrap();
        let is_fol_after = db.call(|conn| is_series_followed(conn, Some(10), "Vinland Saga")).await.unwrap();
        assert!(is_fol_after);

        // Unfollow series
        db.call(|conn| unfollow_series(conn, Some(10), "Vinland Saga")).await.unwrap();
        let is_fol_unfollowed = db.call(|conn| is_series_followed(conn, Some(10), "Vinland Saga")).await.unwrap();
        assert!(!is_fol_unfollowed);

        // Re-follow works seamlessly
        db.call(|conn| follow_series(conn, "Vinland Saga", Some("k_vinland"), Some(10))).await.unwrap();
        let is_fol_refollowed = db.call(|conn| is_series_followed(conn, Some(10), "Vinland Saga")).await.unwrap();
        assert!(is_fol_refollowed);
    }

    #[tokio::test]
    async fn test_transient_error_preserves_last_known_good_state() {
        let (db, _) = setup_test_db();
        db.call(|conn| {
            conn.execute("INSERT INTO manga (id, source_id, url, title) VALUES (50, 1, '/m/50', 'Good Series')", []).unwrap();
            Ok(())
        }).await.unwrap();

        // Seed previous successful reconciliation
        let prev = ReconciliationSummary {
            series_id: "manga:50".to_string(),
            manga_id: Some(50),
            komga_series_id: Some("k50".to_string()),
            mangabaka_id: Some(200),
            collection_id: Some("col-200".to_string()),
            title: "Good Series".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: true,
            total_official_volumes: Some(8),
            owned_volumes_count: 8,
            missing_volumes_count: 0,
            owned_volumes: (1..=8).map(|i| i as f64).collect(),
            missing_volumes: vec![],
            future_volumes: vec![],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: "8 volumes owned · Up to date · Ongoing".to_string(),
        };
        db.call(move |conn| save_reconciliation(conn, &prev)).await.unwrap();

        // Mock server returning HTTP 500 error
        let app = Router::new()
            .route("/series/200", get(|| async { (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "Error") }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });

        let mb = MangaBakaClient::new(reqwest::Client::new(), Some(format!("http://{addr}")), None);

        let target = ReconciliationTarget {
            manga_id: Some(50),
            komga_series_id: Some("k50".to_string()),
            title: "Good Series".to_string(),
            edition: None,
        };

        db.call(|conn| {
            super::super::mapping::save_mapping(conn, &super::super::model::TrackerMapping {
                komga_series_id: "k50".to_string(),
                tracker: SyncTarget::MangaBaka,
                tracker_id: "200".to_string(),
                tracker_title: Some("Good Series".to_string()),
                edition_id: None,
                mapping_source: super::super::model::MappingSource::Manual,
                confidence: super::super::model::MappingConfidence::Resolved,
                manual_override: true,
                last_validated: Some(crate::db::now()),
                updated_at: crate::db::now(),
            })
        }).await.unwrap();

        let summary = reconcile_series(&db, None, &mb, &target).await.unwrap();

        // Must report SyncError, but PRESERVE the owned volumes and previous known counts!
        assert_eq!(summary.status, ReconciliationStatus::SyncError);
        assert!(summary.last_error.is_some());
        assert_eq!(summary.owned_volumes_count, 8);
        assert_eq!(summary.owned_volumes.len(), 8);

        server.abort();
    }

    #[tokio::test]
    async fn test_ambiguous_collection_triggers_review_required() {
        let (db, _) = setup_test_db();
        // Return 2 ambiguous digital collections for the same edition/language
        let app = Router::new()
            .route("/series/300", get(|| async { Json(json!({"data": {"id": 300, "title": "Ambiguous Series", "status": "ongoing"}})) }))
            .route("/series/300/collections", get(|| async { Json(json!({"data": [
                {"id": "col-1", "language": "en", "edition": "Special Edition", "medium": "digital", "total_works": 5},
                {"id": "col-2", "language": "en", "edition": "Special Edition", "medium": "digital", "total_works": 5}
            ]})) }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });

        let mb = MangaBakaClient::new(reqwest::Client::new(), Some(format!("http://{addr}")), None);

        let target = ReconciliationTarget {
            manga_id: None,
            komga_series_id: Some("k300".to_string()),
            title: "Ambiguous Series".to_string(),
            edition: Some("Special Edition".to_string()),
        };

        db.call(|conn| {
            super::super::mapping::save_mapping(conn, &super::super::model::TrackerMapping {
                komga_series_id: "k300".to_string(),
                tracker: SyncTarget::MangaBaka,
                tracker_id: "300".to_string(),
                tracker_title: Some("Ambiguous Series".to_string()),
                edition_id: None,
                mapping_source: super::super::model::MappingSource::Manual,
                confidence: super::super::model::MappingConfidence::Resolved,
                manual_override: true,
                last_validated: Some(crate::db::now()),
                updated_at: crate::db::now(),
            })
        }).await.unwrap();

        let summary = reconcile_series(&db, None, &mb, &target).await.unwrap();

        assert_eq!(summary.status, ReconciliationStatus::ReviewRequired);
        assert!(summary.review_reason.is_some());
        assert!(summary.display_status.contains("Review required"));

        // Check action required event
        let events: Vec<(String, String)> = db.call(|conn| {
            let mut stmt = conn.prepare("SELECT series_title, event_type FROM reconciliation_events")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.flatten().collect())
        }).await.unwrap();
        assert!(events.iter().any(|(t, e)| t == "Ambiguous Series" && e == "ACTION_REQUIRED"));

        server.abort();
    }

    #[tokio::test]
    async fn test_reconciliation_is_strictly_read_only_and_never_acquires() {
        let (db, _) = setup_test_db();
        let app = Router::new()
            .route("/series/400", get(|| async { Json(json!({"data": {"id": 400, "title": "ReadOnly Test", "status": "ongoing"}})) }))
            .route("/series/400/collections", get(|| async { Json(json!({"data": [
                {"id": "col-std", "language": "en", "edition": "Standard Edition", "medium": "digital", "total_works": 5}
            ]})) }))
            .route("/collections/col-std/works", get(|| async { Json(json!({"data": (1..=5).map(|i| {
                json!({"id": format!("w{i}"), "sequence_numeric": i as f64, "release_date": "2020-01-01"})
            }).collect::<Vec<_>>()})) }));

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap(); });

        let mb = MangaBakaClient::new(reqwest::Client::new(), Some(format!("http://{addr}")), None);

        let target = ReconciliationTarget {
            manga_id: None,
            komga_series_id: Some("k400".to_string()),
            title: "ReadOnly Test".to_string(),
            edition: None,
        };

        db.call(|conn| {
            super::super::mapping::save_mapping(conn, &super::super::model::TrackerMapping {
                komga_series_id: "k400".to_string(),
                tracker: SyncTarget::MangaBaka,
                tracker_id: "400".to_string(),
                tracker_title: Some("ReadOnly Test".to_string()),
                edition_id: None,
                mapping_source: super::super::model::MappingSource::Manual,
                confidence: super::super::model::MappingConfidence::Resolved,
                manual_override: true,
                last_validated: Some(crate::db::now()),
                updated_at: crate::db::now(),
            })
        }).await.unwrap();

        // Count downloads before reconciliation
        let initial_dl_count: i64 = db.call(|conn| {
            conn.query_row("SELECT count(*) FROM downloads", [], |r| r.get(0)).map_err(AppError::from)
        }).await.unwrap();

        let summary = reconcile_series(&db, None, &mb, &target).await.unwrap();

        // 5 volumes exist, 0 owned -> MissingVolume status
        assert_eq!(summary.status, ReconciliationStatus::MissingVolume);
        assert_eq!(summary.missing_volumes_count, 5);

        // Verification: download queue remains completely untouched!
        let final_dl_count: i64 = db.call(|conn| {
            conn.query_row("SELECT count(*) FROM downloads", [], |r| r.get(0)).map_err(AppError::from)
        }).await.unwrap();
        assert_eq!(initial_dl_count, final_dl_count);

        server.abort();
    }

    // =========================================================================
    // M6.6.1 Section 22 Canonical Ownership & Release State Regression Suite
    // =========================================================================

    fn seed_test_manga_row(conn: &Connection, id: i64, title: &str, status: i64) {
        conn.execute(
            "INSERT OR REPLACE INTO manga (id, source_id, url, title, status) VALUES (?1, 1, ?2, ?3, ?4)",
            params![id, format!("/manga/{id}"), title, status],
        ).unwrap();
    }

    fn make_test_ot_vol(vol: f64, date: Option<&str>, status: &str, prec: &str) -> OpenTomeVolumeRelease {
        OpenTomeVolumeRelease {
            volume_number: vol,
            title: None,
            release_date: date.map(|d| d.to_string()),
            release_date_raw: date.map(|d| d.to_string()),
            precision: prec.to_string(),
            date_type: "unknown".to_string(),
            status: status.to_string(),
        }
    }

    fn make_test_ot_schedule(
        work_id: &str,
        en: Option<crate::opentome::catalog::OpenTomeMarketSchedule>,
        ja: Option<crate::opentome::catalog::OpenTomeMarketSchedule>,
    ) -> OpenTomeSeriesSchedule {
        OpenTomeSeriesSchedule {
            work_id: work_id.to_string(),
            mapping_confidence: "exact".to_string(),
            japanese: ja,
            english: en,
            last_evaluated_at: 1000,
        }
    }

    fn make_test_market_line(
        market: &str,
        latest: Option<OpenTomeVolumeRelease>,
        next: Option<OpenTomeVolumeRelease>,
        total: i64,
    ) -> crate::opentome::catalog::OpenTomeMarketSchedule {
        crate::opentome::catalog::OpenTomeMarketSchedule {
            market: market.to_string(),
            line_name: format!("{market} line"),
            publisher: Some("Publisher".to_string()),
            tome_id: format!("tome_{market}"),
            gcd_series_id: 12345,
            latest_volume: latest,
            next_volume: next,
            total_volumes: total,
            volumes: vec![],
        }
    }

    // 1. Komga v1–8 + EN released v1–8 + EN v9 future -> owned 8, missing 0
    #[test]
    fn test_case_1_komga_1_8_en_released_1_8_future_9() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1001, "Kagurabachi", 1);
        let recon = ReconciliationSummary {
            series_id: "manga:1001".to_string(),
            manga_id: Some(1001),
            komga_series_id: Some("k1001".to_string()),
            mangabaka_id: Some(708),
            collection_id: Some("col1".to_string()),
            title: "Kagurabachi".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: true,
            total_official_volumes: Some(8),
            owned_volumes_count: 8,
            missing_volumes_count: 0,
            owned_volumes: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
            missing_volumes: vec![],
            future_volumes: vec![9.0],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon).unwrap();

        let en_line = make_test_market_line(
            "en",
            Some(make_test_ot_vol(8.0, Some("2026-08-04"), "released", "day")),
            Some(make_test_ot_vol(9.0, Some("2026-11-03"), "future", "day")),
            9,
        );
        let ot = make_test_ot_schedule("w_kb", Some(en_line), None);

        let res = resolve_canonical_library_state(&conn, 1001, Some(&ot), "en", "2026-10-30").unwrap();

        assert_eq!(res.owned_volumes_count, 8);
        assert_eq!(res.released_volumes_count, 8);
        assert_eq!(res.missing_released_count, 0);
        assert_eq!(res.upcoming_volumes, vec![9.0]);
        assert_eq!(res.releases_today, Vec::<f64>::new());
        assert_eq!(res.library_status, "up_to_date");
        assert_eq!(res.primary_action_type, "none");
        assert_eq!(res.progress_percent, Some(100));
        assert!(res.is_ongoing);
        assert!(!res.is_completed);
        assert!(!res.is_identity_ambiguous);
    }

    // 2. Komga v1–7 + EN released v1–8 -> owned 7, missing 1
    #[test]
    fn test_case_2_komga_1_7_en_released_1_8() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1002, "Test Missing", 1);
        let recon = ReconciliationSummary {
            series_id: "manga:1002".to_string(),
            manga_id: Some(1002),
            komga_series_id: Some("k1002".to_string()),
            mangabaka_id: Some(709),
            collection_id: Some("col2".to_string()),
            title: "Test Missing".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::MissingVolume,
            is_ongoing: true,
            total_official_volumes: Some(8),
            owned_volumes_count: 7,
            missing_volumes_count: 1,
            owned_volumes: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0],
            missing_volumes: vec![8.0],
            future_volumes: vec![9.0],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon).unwrap();

        let en_line = make_test_market_line(
            "en",
            Some(make_test_ot_vol(8.0, Some("2026-08-04"), "released", "day")),
            Some(make_test_ot_vol(9.0, Some("2026-11-03"), "future", "day")),
            9,
        );
        let ot = make_test_ot_schedule("w_tm", Some(en_line), None);

        let res = resolve_canonical_library_state(&conn, 1002, Some(&ot), "en", "2026-10-30").unwrap();

        assert_eq!(res.owned_volumes_count, 7);
        assert_eq!(res.released_volumes_count, 8);
        assert_eq!(res.missing_released_count, 1);
        assert_eq!(res.missing_released_volumes, vec![8.0]);
        assert_eq!(res.library_status, "missing_released");
        assert_eq!(res.primary_action_type, "discover");
        assert_eq!(res.progress_percent, Some(88));
    }

    // 3. JA ahead of EN does not create English missing volumes
    #[test]
    fn test_case_3_ja_ahead_does_not_create_english_missing() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1003, "Witch Hat Atelier", 1);
        let recon = ReconciliationSummary {
            series_id: "manga:1003".to_string(),
            manga_id: Some(1003),
            komga_series_id: Some("k1003".to_string()),
            mangabaka_id: Some(2409),
            collection_id: Some("col3".to_string()),
            title: "Witch Hat Atelier".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: true,
            total_official_volumes: Some(14),
            owned_volumes_count: 14,
            missing_volumes_count: 0,
            owned_volumes: (1..=14).map(|v| v as f64).collect(),
            missing_volumes: vec![],
            future_volumes: vec![],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon).unwrap();

        let ja_line = make_test_market_line(
            "ja",
            Some(make_test_ot_vol(16.0, Some("2026-04-23"), "released", "day")),
            None,
            16,
        );
        let en_line = make_test_market_line(
            "en",
            Some(make_test_ot_vol(14.0, Some("2026-03-17"), "released", "day")),
            Some(make_test_ot_vol(15.0, Some("2026-12-08"), "future", "day")),
            15,
        );
        let ot = make_test_ot_schedule("w_wha", Some(en_line), Some(ja_line));

        let res = resolve_canonical_library_state(&conn, 1003, Some(&ot), "en", "2026-10-30").unwrap();

        assert_eq!(res.released_volumes_count, 14);
        assert_eq!(res.owned_volumes_count, 14);
        assert_eq!(res.missing_released_count, 0);
        assert_eq!(res.upcoming_volumes, vec![15.0]);
        assert_eq!(res.library_status, "up_to_date");
        assert_eq!(res.progress_percent, Some(100));
    }

    // 4. Future exact-date volume does not count as missing
    #[test]
    fn test_case_4_future_exact_date_not_counted_missing() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1004, "Future Test", 1);
        let recon = ReconciliationSummary {
            series_id: "manga:1004".to_string(),
            manga_id: Some(1004),
            komga_series_id: Some("k1004".to_string()),
            mangabaka_id: Some(710),
            collection_id: Some("col4".to_string()),
            title: "Future Test".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: true,
            total_official_volumes: Some(8),
            owned_volumes_count: 8,
            missing_volumes_count: 0,
            owned_volumes: (1..=8).map(|v| v as f64).collect(),
            missing_volumes: vec![],
            future_volumes: vec![9.0],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon).unwrap();

        let en_line = make_test_market_line(
            "en",
            Some(make_test_ot_vol(8.0, Some("2026-08-04"), "released", "day")),
            Some(make_test_ot_vol(9.0, Some("2026-11-03"), "future", "day")),
            9,
        );
        let ot = make_test_ot_schedule("w_ft", Some(en_line), None);

        // Date is 2026-11-02 (day before release)
        let res = resolve_canonical_library_state(&conn, 1004, Some(&ot), "en", "2026-11-02").unwrap();

        assert_eq!(res.missing_released_count, 0);
        assert_eq!(res.upcoming_volumes, vec![9.0]);
        assert_eq!(res.releases_today, Vec::<f64>::new());
    }

    // 5. Release-today volume missing from Komga becomes eligible for discovery
    #[test]
    fn test_case_5_release_today_missing_from_komga_eligible_discovery() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1005, "Today Test", 1);
        let recon = ReconciliationSummary {
            series_id: "manga:1005".to_string(),
            manga_id: Some(1005),
            komga_series_id: Some("k1005".to_string()),
            mangabaka_id: Some(711),
            collection_id: Some("col5".to_string()),
            title: "Today Test".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: true,
            total_official_volumes: Some(8),
            owned_volumes_count: 8,
            missing_volumes_count: 0,
            owned_volumes: (1..=8).map(|v| v as f64).collect(),
            missing_volumes: vec![],
            future_volumes: vec![9.0],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon).unwrap();

        let en_line = make_test_market_line(
            "en",
            Some(make_test_ot_vol(8.0, Some("2026-08-04"), "released", "day")),
            Some(make_test_ot_vol(9.0, Some("2026-11-03"), "releases_today", "day")),
            9,
        );
        let ot = make_test_ot_schedule("w_tt", Some(en_line), None);

        // Date is 2026-11-03 (exact release date)
        let res = resolve_canonical_library_state(&conn, 1005, Some(&ot), "en", "2026-11-03").unwrap();

        assert_eq!(res.releases_today, vec![9.0]);
        assert_eq!(res.released_volumes_count, 9);
        assert_eq!(res.owned_volumes_count, 8);
        assert_eq!(res.missing_released_count, 1);
        assert_eq!(res.missing_released_volumes, vec![9.0]);
        assert_eq!(res.library_status, "missing_released");
        assert_eq!(res.primary_action_type, "discover");
    }

    // 6. Owned release-today volume blocks provider query
    #[test]
    fn test_case_6_owned_release_today_blocks_discovery() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1006, "Today Owned Test", 1);
        let recon = ReconciliationSummary {
            series_id: "manga:1006".to_string(),
            manga_id: Some(1006),
            komga_series_id: Some("k1006".to_string()),
            mangabaka_id: Some(712),
            collection_id: Some("col6".to_string()),
            title: "Today Owned Test".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: true,
            total_official_volumes: Some(9),
            owned_volumes_count: 9,
            missing_volumes_count: 0,
            owned_volumes: (1..=9).map(|v| v as f64).collect(), // already owned 9!
            missing_volumes: vec![],
            future_volumes: vec![],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon).unwrap();

        let en_line = make_test_market_line(
            "en",
            Some(make_test_ot_vol(8.0, Some("2026-08-04"), "released", "day")),
            Some(make_test_ot_vol(9.0, Some("2026-11-03"), "releases_today", "day")),
            9,
        );
        let ot = make_test_ot_schedule("w_tot", Some(en_line), None);

        let res = resolve_canonical_library_state(&conn, 1006, Some(&ot), "en", "2026-11-03").unwrap();

        assert_eq!(res.releases_today, vec![9.0]);
        assert_eq!(res.released_volumes_count, 9);
        assert_eq!(res.owned_volumes_count, 9);
        assert_eq!(res.missing_released_count, 0);
        assert_eq!(res.library_status, "up_to_date");
        assert_eq!(res.primary_action_type, "none");
    }

    // 7. MangaBaka ambiguous identity suppresses authoritative counts
    #[test]
    fn test_case_7_mangabaka_ambiguous_identity_suppresses_counts() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1007, "Ambiguous Test", 1);
        let recon = ReconciliationSummary {
            series_id: "manga:1007".to_string(),
            manga_id: Some(1007),
            komga_series_id: Some("k1007".to_string()),
            mangabaka_id: None,
            collection_id: None,
            title: "Ambiguous Test".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::ReviewRequired,
            is_ongoing: true,
            total_official_volumes: None,
            owned_volumes_count: 5,
            missing_volumes_count: 0,
            owned_volumes: (1..=5).map(|v| v as f64).collect(),
            missing_volumes: vec![],
            future_volumes: vec![],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: Some("Ambiguous MangaBaka identity: 3 candidates found".to_string()),
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon).unwrap();

        let res = resolve_canonical_library_state(&conn, 1007, None, "en", "2026-10-30").unwrap();

        assert!(res.is_identity_ambiguous);
        assert_eq!(res.identity_status, "review_required");
        assert_eq!(res.released_volumes_count, 0);
        assert_eq!(res.missing_released_count, 0);
        assert_eq!(res.progress_percent, None);
        assert_eq!(res.library_status, "identity_review_required");
        assert_eq!(res.primary_action_type, "resolve_identity");
    }

    // 8. OpenTome unavailable does not invent missing/released counts
    #[test]
    fn test_case_8_opentome_unavailable_graceful_degradation() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1008, "No OpenTome", 1);
        let recon = ReconciliationSummary {
            series_id: "manga:1008".to_string(),
            manga_id: Some(1008),
            komga_series_id: Some("k1008".to_string()),
            mangabaka_id: Some(713),
            collection_id: Some("col8".to_string()),
            title: "No OpenTome".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: true,
            total_official_volumes: Some(8),
            owned_volumes_count: 8,
            missing_volumes_count: 0,
            owned_volumes: (1..=8).map(|v| v as f64).collect(),
            missing_volumes: vec![],
            future_volumes: vec![],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon).unwrap();

        let res = resolve_canonical_library_state(&conn, 1008, None, "en", "2026-10-30").unwrap();

        assert_eq!(res.released_volumes_count, 8);
        assert_eq!(res.owned_volumes_count, 8);
        assert_eq!(res.missing_released_count, 0);
        assert_eq!(res.progress_percent, Some(100));
        assert_eq!(res.library_status, "up_to_date");
    }

    // 9. Month/year precision does not fabricate exact release-day behavior
    #[test]
    fn test_case_9_month_year_precision_does_not_fabricate_release_day() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1009, "Month Precision", 1);
        let recon = ReconciliationSummary {
            series_id: "manga:1009".to_string(),
            manga_id: Some(1009),
            komga_series_id: Some("k1009".to_string()),
            mangabaka_id: Some(714),
            collection_id: Some("col9".to_string()),
            title: "Month Precision".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: true,
            total_official_volumes: Some(8),
            owned_volumes_count: 8,
            missing_volumes_count: 0,
            owned_volumes: (1..=8).map(|v| v as f64).collect(),
            missing_volumes: vec![],
            future_volumes: vec![9.0],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon).unwrap();

        let en_line = make_test_market_line(
            "en",
            Some(make_test_ot_vol(8.0, Some("2026-08"), "released", "month")),
            Some(make_test_ot_vol(9.0, Some("2026-11"), "future", "month")),
            9,
        );
        let ot = make_test_ot_schedule("w_mp", Some(en_line), None);

        let res = resolve_canonical_library_state(&conn, 1009, Some(&ot), "en", "2026-11-03").unwrap();

        // Month precision cannot match exact day 'releases_today'
        assert_eq!(res.releases_today, Vec::<f64>::new());
        assert_eq!(res.missing_released_count, 0);
        assert_eq!(res.upcoming_volumes, vec![9.0]);
    }

    // 10. Source chapter/volume count does not override canonical physical counts
    #[test]
    fn test_case_10_source_chapter_count_does_not_override_physical() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1010, "Chapter Source", 1);
        // Insert 142 chapters in chapters table
        for i in 1..=142 {
            conn.execute(
                "INSERT INTO chapters (id, manga_id, url, name, source_order, fetched_at) VALUES (?1, 1010, ?2, ?3, ?1, 1000)",
                params![10000 + i, format!("/c/{i}"), format!("Chapter {i}")],
            ).unwrap();
        }

        let recon = ReconciliationSummary {
            series_id: "manga:1010".to_string(),
            manga_id: Some(1010),
            komga_series_id: Some("k1010".to_string()),
            mangabaka_id: Some(715),
            collection_id: Some("col10".to_string()),
            title: "Chapter Source".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: true,
            total_official_volumes: Some(8),
            owned_volumes_count: 8,
            missing_volumes_count: 0,
            owned_volumes: (1..=8).map(|v| v as f64).collect(),
            missing_volumes: vec![],
            future_volumes: vec![],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon).unwrap();

        let res = resolve_canonical_library_state(&conn, 1010, None, "en", "2026-10-30").unwrap();

        // Physical owned volumes count is 8, NOT 142!
        assert_eq!(res.owned_volumes_count, 8);
    }

    // 11. Acquisition history alone does not count as current ownership if Komga lacks media
    #[test]
    fn test_case_11_acquisition_history_without_media_not_owned() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1011, "Lost Media", 1);
        conn.execute(
            "INSERT INTO chapters (id, manga_id, url, name, source_order, fetched_at) VALUES (20001, 1011, '/c/20001', 'Volume 1', 1, 1000)",
            [],
        ).unwrap();
        // Insert a download record that is failed/uncompleted with no published_path
        conn.execute(
            "INSERT INTO downloads (chapter_id, position, state, attempts, added_at) VALUES (20001, 1, 'failed', 0, 1000)",
            [],
        ).unwrap();

        let owned = gather_local_owned_volumes(&conn, Some(1011)).unwrap();
        assert_eq!(owned.len(), 0);
    }

    // 12. Metadata-review state does not make owned physical media become missing
    #[test]
    fn test_case_12_metadata_review_state_preserves_owned_media() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1012, "Metadata Issue", 1);
        conn.execute(
            "INSERT INTO chapters (id, manga_id, url, name, source_order, fetched_at) VALUES (20002, 1012, '/c/20002', 'Volume 1', 1, 1000)",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO downloads (chapter_id, position, state, attempts, added_at, published_path) VALUES (20002, 1, 'metadata_failed', 0, 1000, '/srv/media/manga/Title/Title v01.cbz')",
            [],
        ).unwrap();

        let res = resolve_canonical_library_state(&conn, 1012, None, "en", "2026-10-30").unwrap();

        assert_eq!(res.owned_volumes_count, 1);
        assert_eq!(res.missing_released_count, 0);
        assert_eq!(res.primary_action_type, "retry_metadata");
    }

    // 13. Active acquisition / candidate available gives review_release action
    #[test]
    fn test_case_13_active_candidate_gives_review_release_action() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1013, "Candidate Available", 1);
        let recon = ReconciliationSummary {
            series_id: "manga:1013".to_string(),
            manga_id: Some(1013),
            komga_series_id: Some("k1013".to_string()),
            mangabaka_id: Some(716),
            collection_id: Some("col13".to_string()),
            title: "Candidate Available".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::MissingVolume,
            is_ongoing: true,
            total_official_volumes: Some(8),
            owned_volumes_count: 7,
            missing_volumes_count: 1,
            owned_volumes: (1..=7).map(|v| v as f64).collect(),
            missing_volumes: vec![8.0],
            future_volumes: vec![],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon).unwrap();

        // Insert release_discovery_target with candidate_available
        conn.execute(
            "INSERT INTO release_discovery_targets (
                series_id, manga_id, series_title, volume_number, market, edition, release_date,
                release_date_precision, date_type, status, attempts, max_attempts, next_attempt_at,
                last_attempt_at, candidates_count, created_at, updated_at
            ) VALUES ('manga:1013', 1013, 'Candidate Available', 8.0, 'en', 'standard', '2026-08-04',
                      'day', 'published', 'candidate_available', 1, 7, 0, 1000, 1, 1000, 1000)",
            [],
        ).unwrap();

        let res = resolve_canonical_library_state(&conn, 1013, None, "en", "2026-10-30").unwrap();

        assert_eq!(res.missing_released_count, 1);
        assert_eq!(res.primary_action_type, "review_release");
    }

    // 14. Completed-vs-ongoing wording derives from authoritative completion state
    #[test]
    fn test_case_14_completed_vs_ongoing_authoritative() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        // Ongoing title
        seed_test_manga_row(&conn, 1014, "Ongoing Title", 1);
        let recon_ongoing = ReconciliationSummary {
            series_id: "manga:1014".to_string(),
            manga_id: Some(1014),
            komga_series_id: Some("k1014".to_string()),
            mangabaka_id: Some(717),
            collection_id: Some("col14".to_string()),
            title: "Ongoing Title".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: true,
            total_official_volumes: Some(8),
            owned_volumes_count: 8,
            missing_volumes_count: 0,
            owned_volumes: (1..=8).map(|v| v as f64).collect(),
            missing_volumes: vec![],
            future_volumes: vec![9.0],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon_ongoing).unwrap();

        let res_ongoing = resolve_canonical_library_state(&conn, 1014, None, "en", "2026-10-30").unwrap();
        assert_eq!(res_ongoing.library_status, "up_to_date");
        assert!(res_ongoing.is_ongoing);
        assert!(!res_ongoing.is_completed);

        // Completed title
        seed_test_manga_row(&conn, 1015, "Completed Title", 2);
        let recon_completed = ReconciliationSummary {
            series_id: "manga:1015".to_string(),
            manga_id: Some(1015),
            komga_series_id: Some("k1015".to_string()),
            mangabaka_id: Some(6886),
            collection_id: Some("col15".to_string()),
            title: "Completed Title".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: false, // authoritatively complete
            total_official_volumes: Some(14),
            owned_volumes_count: 14,
            missing_volumes_count: 0,
            owned_volumes: (1..=14).map(|v| v as f64).collect(),
            missing_volumes: vec![],
            future_volumes: vec![],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon_completed).unwrap();

        let res_completed = resolve_canonical_library_state(&conn, 1015, None, "en", "2026-10-30").unwrap();
        assert_eq!(res_completed.library_status, "library_complete");
        assert!(!res_completed.is_ongoing);
        assert!(res_completed.is_completed);
    }

    // 15. Release-discovery target remains scheduled for future Volume 9
    #[test]
    fn test_case_15_release_discovery_target_future_scheduled() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1016, "Schedule Target", 1);
        let recon = ReconciliationSummary {
            series_id: "manga:1016".to_string(),
            manga_id: Some(1016),
            komga_series_id: Some("k1016".to_string()),
            mangabaka_id: Some(718),
            collection_id: Some("col16".to_string()),
            title: "Schedule Target".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: true,
            total_official_volumes: Some(8),
            owned_volumes_count: 8,
            missing_volumes_count: 0,
            owned_volumes: (1..=8).map(|v| v as f64).collect(),
            missing_volumes: vec![],
            future_volumes: vec![9.0],
            last_reconciled_at: 1000,
            last_error: None,
            review_reason: None,
            display_status: String::new(),
        };
        save_reconciliation(&conn, &recon).unwrap();

        let en_line = make_test_market_line(
            "en",
            Some(make_test_ot_vol(8.0, Some("2026-08-04"), "released", "day")),
            Some(make_test_ot_vol(9.0, Some("2026-11-03"), "future", "day")),
            9,
        );
        let ot = make_test_ot_schedule("w_st", Some(en_line), None);

        let targets = crate::acquisition::release_discovery::sync_series_release_targets(
            &conn,
            1016,
            "manga:1016",
            "Schedule Target",
            &ot,
            "2026-10-30",
            "2026-10-01",
        ).unwrap();

        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].volume_number, 9.0);
        assert_eq!(targets[0].status, "scheduled");
    }

    // 16. No automatic acquisition regression
    #[test]
    fn test_case_16_read_only_safety_no_acquisition_regression() {
        let mut conn = rusqlite::Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 1017, "Safe Title", 1);
        let count_before: i64 = conn.query_row("SELECT count(*) FROM downloads", [], |r| r.get(0)).unwrap();

        let _ = resolve_canonical_library_state(&conn, 1017, None, "en", "2026-10-30").unwrap();

        let count_after: i64 = conn.query_row("SELECT count(*) FROM downloads", [], |r| r.get(0)).unwrap();
        assert_eq!(count_before, count_after);
    }

    #[test]
    fn test_case_17_local_owned_volumes_none_does_not_leak_other_titles() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        // Insert manga, chapter, and completed download for Delicious in Dungeon (manga_id = 42)
        conn.execute(
            "INSERT INTO manga (id, source_id, url, title) VALUES (42, 0, '/catalog/42', 'Delicious in Dungeon')",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO chapters (id, manga_id, url, name, chapter_number, source_order, fetched_at)
             VALUES (901, 42, '/v01', 'Volume 01', 1.0, 0, 0)",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO downloads (chapter_id, state, position, added_at, published_path)
             VALUES (901, 'completed', 0, 0, '/srv/media/manga/Delicious in Dungeon/Delicious in Dungeon v01.cbz')",
            [],
        ).unwrap();

        // 1. When manga_id is None (e.g. unlinked Komga title like Blade of the Immortal)
        let owned_none = gather_local_owned_volumes(&conn, None).unwrap();
        assert!(owned_none.is_empty(), "None manga_id must return empty vec and never leak other downloads");

        // 2. When manga_id is a different title (manga_id = 99)
        let owned_diff = gather_local_owned_volumes(&conn, Some(99)).unwrap();
        assert!(owned_diff.is_empty(), "Different manga_id must not see manga 42 downloads");

        // 3. When manga_id is 42
        let owned_match = gather_local_owned_volumes(&conn, Some(42)).unwrap();
        assert_eq!(owned_match, vec![1.0], "Matching manga_id correctly discovers its own volume 1");
    }

    #[test]
    fn attention_filter_precedes_limit_and_excludes_resolved_events() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();
        record_event(&conn, "A", None, None, "ACTION_REQUIRED", "Review").unwrap();
        record_event(&conn, "B", None, Some(1.0), "NEW_VOLUME", "Released").unwrap();
        let pending = list_notification_events(&conn, 1, true, true).unwrap();
        assert_eq!(pending[0].event_type, "ACTION_REQUIRED");
        resolve_notification_event(&conn, pending[0].id).unwrap();
        assert!(list_notification_events(&conn, 1, true, true)
            .unwrap()
            .is_empty());
        assert_eq!(
            list_notification_events(&conn, 1, true, false).unwrap()[0].event_type,
            "NEW_VOLUME"
        );
    }

    #[test]
    fn repeated_release_checks_preserve_the_event_watermark() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();
        let record = |message: &str| {
            record_event(&conn, "Fixture", None, Some(3.0), "NEW_VOLUME", message).unwrap();
        };
        record("Announced");
        conn.execute("UPDATE reconciliation_events SET created_at = 100", [])
            .unwrap();
        record("Announced");
        record("Date confirmed");
        let row: (i64, i64, String) = conn
            .query_row(
                "SELECT count(*), created_at, message FROM reconciliation_events",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(row, (1, 100, "Date confirmed".to_string()));
    }

    #[test]
    fn test_case_18_reconciliation_events_series_level_deduplication() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        // Enable ntfy transport for test
        crate::notification::set_ntfy_config(&conn, &crate::notification::NtfyConfig {
            enabled: true,
            topic: "test-topic".to_string(),
            ..Default::default()
        }).unwrap();

        let series_id = "title:blade of the immortal";
        let title = "Blade of the Immortal";
        let msg = "No collection found on MangaBaka for edition 'standard'";

        // 1. First record event: should insert active event and outbox entry
        record_event_full(&conn, series_id, title, Some(5246), None, "standard", None, "ACTION_REQUIRED", None, 0, msg).unwrap();

        let active_count: i64 = conn.query_row(
            "SELECT count(*) FROM reconciliation_events WHERE series_id = ?1 AND resolved_at IS NULL",
            [series_id],
            |r| r.get(0),
        ).unwrap();
        assert_eq!(active_count, 1, "Exactly one active event should exist");

        let outbox_count_1: i64 = conn.query_row(
            "SELECT count(*) FROM notification_outbox",
            [],
            |r| r.get(0),
        ).unwrap();
        assert_eq!(outbox_count_1, 1, "Outbox should receive initial notification task");

        // 2. Second record event with IDENTICAL message: should deduplicate (no new event, no new outbox entry)
        record_event_full(&conn, series_id, title, Some(5246), None, "standard", None, "ACTION_REQUIRED", None, 0, msg).unwrap();

        let active_count_2: i64 = conn.query_row(
            "SELECT count(*) FROM reconciliation_events WHERE series_id = ?1 AND resolved_at IS NULL",
            [series_id],
            |r| r.get(0),
        ).unwrap();
        assert_eq!(active_count_2, 1, "Active event count remains 1");

        let outbox_count_2: i64 = conn.query_row(
            "SELECT count(*) FROM notification_outbox",
            [],
            |r| r.get(0),
        ).unwrap();
        assert_eq!(outbox_count_2, 1, "Outbox should NOT enqueue duplicate task for unchanged condition");

        // 3. Third record event with CHANGED message: should mark old event resolved and insert new active event + outbox entry
        let changed_msg = "MangaBaka title match ambiguous: 2 candidates found";
        record_event_full(&conn, series_id, title, None, None, "standard", None, "ACTION_REQUIRED", None, 0, changed_msg).unwrap();

        let active_count_3: i64 = conn.query_row(
            "SELECT count(*) FROM reconciliation_events WHERE series_id = ?1 AND resolved_at IS NULL",
            [series_id],
            |r| r.get(0),
        ).unwrap();
        assert_eq!(active_count_3, 1, "Still exactly 1 active event");

        let resolved_count: i64 = conn.query_row(
            "SELECT count(*) FROM reconciliation_events WHERE series_id = ?1 AND resolved_at IS NOT NULL",
            [series_id],
            |r| r.get(0),
        ).unwrap();
        assert_eq!(resolved_count, 1, "Old event was marked resolved");

        let outbox_count_3: i64 = conn.query_row(
            "SELECT count(*) FROM notification_outbox",
            [],
            |r| r.get(0),
        ).unwrap();
        assert_eq!(outbox_count_3, 2, "Outbox enqueues task for materially changed condition");

        // 4. Resolve series events
        resolve_active_series_events(&conn, series_id, title).unwrap();
        let remaining_active: i64 = conn.query_row(
            "SELECT count(*) FROM reconciliation_events WHERE series_id = ?1 AND resolved_at IS NULL",
            [series_id],
            |r| r.get(0),
        ).unwrap();
        assert_eq!(remaining_active, 0, "All events resolved after resolve_active_series_events");
    }

    #[test]
    fn test_case_19_collection_unavailable_and_authoritative_tracker_discovery() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        // Insert tracker_list_entries:
        // 1. Bungo Stray Dogs - Manga (comic format) -> MangaBaka 3251
        conn.execute(
            "INSERT INTO tracker_list_entries (tracker, tracker_id, title, status, normalized_status, format, updated_at)
             VALUES ('mangabaka', '3251', 'Bungo Stray Dogs', 'reading', 'reading', 'manga', 1000)",
            [],
        ).unwrap();

        // 2. Bungo Stray Dogs - Novel (prose format) -> MangaBaka 83053 (should be ignored)
        conn.execute(
            "INSERT INTO tracker_list_entries (tracker, tracker_id, title, status, normalized_status, format, updated_at)
             VALUES ('mangabaka', '83053', 'Bungo Stray Dogs', 'reading', 'reading', 'novel', 1000)",
            [],
        ).unwrap();

        let info = find_authoritative_tracker_info(&conn, "Bungo Stray Dogs").unwrap();
        assert_eq!(info.mangabaka_id, Some(3251), "Finds comic format 3251 and filters out novel format 83053");

        // Test CollectionUnavailable construction
        let target = ReconciliationTarget {
            manga_id: None,
            komga_series_id: Some("k_blade".to_string()),
            title: "Blade of the Immortal".to_string(),
            edition: Some("standard".to_string()),
        };
        let summary = build_collection_unavailable(
            "komga:k_blade",
            &target,
            "standard",
            5246,
            vec![],
            "No collection found on MangaBaka for edition 'standard'".to_string(),
            1000,
        );

        assert_eq!(summary.status, ReconciliationStatus::CollectionUnavailable);
        assert_eq!(summary.mangabaka_id, Some(5246));
        assert_eq!(summary.total_official_volumes, None);
        assert_eq!(summary.missing_volumes_count, 0);
        assert_eq!(summary.owned_volumes_count, 0);
    }

    // 20. Online reader chapter downloads never count as owned physical volumes
    #[test]
    fn test_case_20_chapter_downloads_never_count_as_physical_owned_volumes() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 2001, "Online Reading Title", 1);
        conn.execute(
            "INSERT INTO chapters (id, manga_id, url, name, chapter_number, source_order, fetched_at, download_path)
             VALUES (7701, 2001, '/ch1', 'Chapter 1', 1.0, 0, 1000, '/data/cache/reader/ch1.cbz')",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO chapters (id, manga_id, url, name, chapter_number, source_order, fetched_at, download_path)
             VALUES (7702, 2001, '/ch2', 'Volume 2', 2.0, 1, 1000, '/data/cache/reader/vol2.cbz')",
            [],
        ).unwrap();

        let owned = gather_local_owned_volumes(&conn, Some(2001)).unwrap();
        assert!(owned.is_empty(), "Reader chapter downloads in cache must NEVER count as owned physical volumes");
    }

    // 21. Unverified receipts distinguished from confirmed owned volumes
    #[test]
    fn test_case_21_unverified_receipts_distinguished_from_owned_volumes() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 2002, "Publication Pending Title", 1);
        conn.execute(
            "INSERT INTO publication_receipts (id, chapter_id, manga_id, series_title, volume_number, canonical_path, file_size_bytes, file_sha256, published_at, verified_ownership, created_at, updated_at)
             VALUES ('rcpt-1', 7710, 2002, 'Publication Pending Title', 1.0, '/srv/media/manga/Title/v01.cbz', 1000, 'hash1', 1000, 0, 1000, 1000)",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO publication_receipts (id, chapter_id, manga_id, series_title, volume_number, canonical_path, file_size_bytes, file_sha256, published_at, verified_ownership, created_at, updated_at)
             VALUES ('rcpt-2', 7711, 2002, 'Publication Pending Title', 2.0, '/srv/media/manga/Title/v02.cbz', 1000, 'hash2', 1000, 1, 1000, 1000)",
            [],
        ).unwrap();

        let owned = gather_local_owned_volumes(&conn, Some(2002)).unwrap();
        assert_eq!(owned, vec![2.0], "Only verified receipts count as owned physical media");

        let published = gather_local_published_volumes(&conn, Some(2002)).unwrap();
        assert_eq!(published, vec![1.0], "Unverified receipts count as published media pending Komga scan");
    }

    // 22. Komga book reconciliation authoritative promotion of unverified receipts
    #[test]
    fn test_case_22_komga_reconciliation_promotes_unverified_receipts() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 2003, "Sync Promo Title", 1);
        conn.execute(
            "INSERT INTO chapters (id, manga_id, url, name, chapter_number, source_order, fetched_at)
             VALUES (7720, 2003, '/v03', 'Volume 3', 3.0, 0, 1000)",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO publication_receipts (id, chapter_id, manga_id, series_title, volume_number, canonical_path, file_size_bytes, file_sha256, published_at, verified_ownership, created_at, updated_at)
             VALUES ('rcpt-3', 7720, 2003, 'Sync Promo Title', 3.0, '/srv/media/manga/Sync Promo/v03.cbz', 1000, 'hash3', 1000, 0, 1000, 1000)",
            [],
        ).unwrap();
        conn.execute(
            "INSERT INTO downloads (chapter_id, state, position, added_at, published_path)
             VALUES (7720, 'verifying', 0, 1000, '/srv/media/manga/Sync Promo/v03.cbz')",
            [],
        ).unwrap();

        // Simulate Komga scanning and returning book
        crate::pipeline::receipts::update_receipt_verification(
            &conn,
            "/srv/media/manga/Sync Promo/v03.cbz",
            true,
            Some("k-book-3"),
            Some("Sync Promo v03"),
            "verified",
            Some("Reconciled with Komga inventory"),
        ).unwrap();
        crate::acquisition::service::complete_queued_publication(&conn, 7720).unwrap();

        let (verified, status): (i64, String) = conn.query_row(
            "SELECT verified_ownership, verification_status FROM publication_receipts WHERE id = 'rcpt-3'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap();

        assert_eq!(verified, 1);
        assert_eq!(status, "verified");

        let dl_count: i64 = conn.query_row(
            "SELECT count(*) FROM downloads WHERE chapter_id = 7720",
            [],
            |r| r.get(0),
        ).unwrap();
        assert_eq!(dl_count, 0, "Downloads in verifying state are cleanly completed");
    }

    // 23. Removed media resets verification and records event
    #[test]
    fn test_case_23_media_removed_resets_verification_and_logs_event() {
        let mut conn = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut conn).unwrap();

        seed_test_manga_row(&conn, 2004, "Deleted Title", 1);
        conn.execute(
            "INSERT INTO publication_receipts (id, chapter_id, manga_id, series_title, volume_number, canonical_path, file_size_bytes, file_sha256, published_at, verified_ownership, created_at, updated_at)
             VALUES ('rcpt-4', 7730, 2004, 'Deleted Title', 4.0, '/nonexistent/path/Deleted v04.cbz', 1000, 'hash4', 1000, 1, 1000, 1000)",
            [],
        ).unwrap();

        // Mark missing
        crate::pipeline::receipts::update_receipt_verification(
            &conn,
            "/nonexistent/path/Deleted v04.cbz",
            false,
            None,
            None,
            "file_missing",
            Some("Book removed from Komga and canonical file missing from disk"),
        ).unwrap();
        record_event(
            &conn,
            "Deleted Title",
            None,
            Some(4.0),
            "MEDIA_REMOVED",
            "Volume 4.0 removed from Komga and canonical file missing from disk",
        ).unwrap();

        let (verified, status): (i64, String) = conn.query_row(
            "SELECT verified_ownership, verification_status FROM publication_receipts WHERE id = 'rcpt-4'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        ).unwrap();

        assert_eq!(verified, 0);
        assert_eq!(status, "file_missing");

        let event_count: i64 = conn.query_row(
            "SELECT count(*) FROM reconciliation_events WHERE series_title = 'Deleted Title' AND event_type = 'MEDIA_REMOVED'",
            [],
            |r| r.get(0),
        ).unwrap();
        assert_eq!(event_count, 1);
    }
}


async fn verify_pending_receipts(
    db: &Db,
    client: &KomgaClient,
    mid: i64,
    series: &str,
    title: &str,
) -> Result<()> {
    let pending = db.call(move |conn| {
        let mut stmt = conn.prepare(
            "SELECT id, chapter_id, canonical_path, komga_library_id, volume_number, file_sha256
             FROM publication_receipts WHERE manga_id = ?1 AND verified_ownership = 0
             AND is_volume = 1 AND komga_library_id IS NOT NULL AND volume_number IS NOT NULL",
        )?;
        let mut pending = Vec::new();
        for row in stmt.query_map([mid], |r| Ok((
            r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?,
            r.get::<_, String>(3)?, r.get::<_, f64>(4)?, r.get::<_, String>(5)?,
        )))? {
            let (id, chapter, path, library, number, hash) = row?;
            for (key, root) in [
                ("pipeline.komga_library_id", "pipeline.library_dir"),
                ("pipeline.komga_chinese_library_id", "pipeline.chinese_library_dir"),
            ] {
                if crate::settings::get::<String>(conn, key).as_ref() == Some(&library) {
                    if let Some(root) = crate::settings::get::<String>(conn, root).filter(|v| !v.is_empty()) {
                        pending.push((id, chapter, path, library, number, hash, root));
                        break;
                    }
                }
            }
        }
        Ok(pending)
    }).await?;
    for (id, chapter, path, library, number, hash, root) in pending {
        let canonical = std::path::Path::new(&path);
        if !canonical.is_file() {
            continue;
        }
        let book = match client.resolve_published_book(
            title, &library, canonical, std::path::Path::new(&root), Some(series), true, number,
        ).await {
            Ok(Some(book)) if book.url.is_some() && book.library_id.as_ref() == Some(&library)
                && !book.id.is_empty() => book,
            _ => continue,
        };
        db.call(move |conn| {
            let tx = conn.transaction()?;
            let current: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM publication_receipts WHERE id=?1 AND chapter_id=?2
                 AND canonical_path=?3 AND file_sha256=?4 AND komga_library_id=?5
                 AND manga_id=?6 AND volume_number=?7 AND verified_ownership=0)",
                rusqlite::params![id, chapter, path, hash, library, mid, number], |r| r.get(0),
            )?;
            if current {
                crate::pipeline::receipts::update_receipt_verification(
                    &tx, &path, true, Some(&book.id), Some(&book.name), "verified",
                    Some("Exact canonical path and Komga identity verified"),
                )?;
                crate::acquisition::service::complete_queued_publication(&tx, chapter)?;
            }
            tx.commit()?;
            Ok(())
        }).await?;
    }
    Ok(())
}
