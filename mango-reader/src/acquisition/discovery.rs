//! Source-agnostic release discovery layer for logical missing volumes.
//!
//! Evaluates logical missing volumes identified by MangaBaka/Komga reconciliation against
//! registered release discovery providers (Nyaa, Madokami), normalizes and ranks candidates,
//! and persists discovery status and candidate pools without ever triggering downloads or
//! mutating media.

use super::providers::{
    CandidateMatchType, MadokamiReleaseProvider, NyaaReleaseProvider, ProviderStatus,
    ReleaseCandidate, ReleaseProvider, ReleaseQuery,
};
use crate::db::{now, Db};
use crate::error::{AppError, Result};
use crate::sync::reconciliation::{get_reconciliation, record_event_full, ReconciliationStatus};
use reqwest::Client;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Failed providers have not disproved their earlier results. Preserve those
/// exact references for open reviews, without promoting them to fresh matches.
fn prune_refreshed_providers(
    conn: &Connection,
    series: &str,
    volume: f64,
    errors: &HashMap<String, String>,
    series_search: bool,
) -> Result<()> {
    conn.execute(
        "DELETE FROM discovered_release_candidates
         WHERE series_id = ?1 AND ABS(volume_number - ?2) < 0.001
           AND (?4=0 OR provider IN ('madokami','nyaa')) AND provider NOT IN (SELECT key FROM json_each(?3))",
        params![series, volume, serde_json::to_string(errors)?, series_search],
    )?;
    Ok(())
}

/// Result of release discovery for a single logical volume.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VolumeDiscoveryResult {
    pub series_id: String,
    pub volume_number: f64,
    /// One of: "found", "no_candidates", "owned", "acquiring", "unreleased", "review_required"
    pub status: String,
    pub candidate_count: usize,
    pub top_candidate: Option<ReleaseCandidate>,
    pub candidates: Vec<ReleaseCandidate>,
    pub providers_checked: Vec<String>,
    pub provider_errors: HashMap<String, String>,
    pub last_discovered_at: i64,
}

/// Summary of discovery run across all missing volumes for a series.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeriesDiscoverySummary {
    pub series_id: String,
    pub missing_volumes_count: usize,
    pub discovered_volumes_count: usize,
    pub results: Vec<VolumeDiscoveryResult>,
}

/// Retrieves persisted discovery status and candidates for a logical volume.
pub fn get_volume_discovery(
    conn: &Connection,
    series_id: &str,
    volume_number: f64,
) -> Result<Option<VolumeDiscoveryResult>> {
    let status_row: Option<(i64, String, usize, String, Option<String>)> = conn
        .query_row(
            "SELECT last_discovered_at, status, candidate_count, providers_checked, provider_errors
             FROM volume_discovery_status
             WHERE series_id = ?1 AND ABS(volume_number - ?2) < 0.001",
            params![series_id, volume_number],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(|e| AppError::internal(format!("Failed to query volume discovery status: {e}")))?;

    let Some((last_discovered_at, status, candidate_count, providers_json, errors_json)) =
        status_row
    else {
        return Ok(None);
    };

    let providers_checked: Vec<String> = serde_json::from_str(&providers_json).unwrap_or_default();
    let provider_errors: HashMap<String, String> =
        errors_json.and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();

    let mut stmt = conn
        .prepare(
            "SELECT candidate_id, provider, provider_item_id, title, raw_title, match_type,
                    size_bytes, uploader, is_trusted, is_digital, score, score_explanation,
                    download_url, magnet_url, info_hash, seeders, leechers, published_at,
                    confidence, confidence_reason, language, edition, format, resolution, publisher, ranking_breakdown_json
             FROM discovered_release_candidates
             WHERE series_id = ?1 AND ABS(volume_number - ?2) < 0.001
               AND (discovered_at >= ?3 OR provider NOT IN (SELECT key FROM json_each(?4)))
             ORDER BY score DESC",
        )
        .map_err(|e| AppError::internal(format!("Failed to prepare candidates query: {e}")))?;

    let candidates: Vec<ReleaseCandidate> = stmt
        .query_map(params![series_id, volume_number, last_discovered_at, serde_json::to_string(&provider_errors)?], |r| {
            let match_str: String = r.get(5)?;
            let rb_json: Option<String> = r.get(25)?;
            let ranking_breakdown = rb_json.and_then(|j| serde_json::from_str(&j).ok());
            Ok(ReleaseCandidate {
                candidate_id: r.get(0)?,
                provider: r.get(1)?,
                provider_item_id: r.get(2)?,
                title: r.get(3)?,
                raw_title: r.get(4)?,
                match_type: CandidateMatchType::from_str(&match_str),
                target_volume: Some(volume_number),
                target_chapter: None,
                size_bytes: r.get(6)?,
                uploader: r.get(7)?,
                is_trusted: r.get::<_, i64>(8)? != 0,
                is_digital: r.get::<_, i64>(9)? != 0,
                score: r.get(10)?,
                score_explanation: r.get(11)?,
                download_url: r.get(12)?,
                magnet_url: r.get(13)?,
                info_hash: r.get(14)?,
                seeders: r.get(15)?,
                leechers: r.get(16)?,
                published_at: r.get(17)?,
                confidence: r.get(18)?,
                confidence_reason: r.get(19)?,
                language: r.get(20)?,
                edition: r.get(21)?,
                format: r.get(22)?,
                resolution: r.get(23)?,
                publisher: r.get(24)?,
                ranking_breakdown,
            })
        })
        .map_err(|e| AppError::internal(format!("Failed to query candidates: {e}")))?
        .filter_map(|r| r.ok())
        .collect();

    let top_candidate = candidates.first().cloned();

    Ok(Some(VolumeDiscoveryResult {
        series_id: series_id.to_string(),
        volume_number,
        status,
        candidate_count,
        top_candidate,
        candidates,
        providers_checked,
        provider_errors,
        last_discovered_at,
    }))
}

/// Retrieves all persisted volume discovery results for a series.
pub fn list_series_discovery(
    conn: &Connection,
    series_id: &str,
) -> Result<Vec<VolumeDiscoveryResult>> {
    let mut stmt = conn
        .prepare(
            "SELECT volume_number FROM volume_discovery_status
             WHERE series_id = ?1
             ORDER BY volume_number ASC",
        )
        .map_err(|e| AppError::internal(format!("Failed to prepare status list query: {e}")))?;

    let vol_numbers: Vec<f64> = stmt
        .query_map([series_id], |r| r.get(0))
        .map_err(|e| AppError::internal(format!("Failed to query volume numbers: {e}")))?
        .filter_map(|r| r.ok())
        .collect();

    let mut results = Vec::new();
    for v in vol_numbers {
        if let Some(res) = get_volume_discovery(conn, series_id, v)? {
            results.push(res);
        }
    }
    Ok(results)
}

/// Checks whether an active download exists for this series and volume.
fn is_volume_actively_acquiring(
    conn: &Connection,
    series_id: &str,
    title: &str,
    volume_number: f64,
) -> Result<bool> {
    let manga_id: Option<i64> = if let Some(stripped) = series_id.strip_prefix("manga:") {
        stripped.parse().ok()
    } else {
        None
    };

    let sql = "SELECT c.name, d.raw_title FROM downloads d
               JOIN chapters c ON d.chapter_id = c.id
               JOIN manga m ON c.manga_id = m.id
               WHERE (m.title = ?1 OR (?2 IS NOT NULL AND m.id = ?2))
                 AND d.state != 'completed'";

    let mut stmt = match conn.prepare(sql) {
        Ok(s) => s,
        Err(_) => return Ok(false),
    };

    let rows = stmt
        .query_map(params![title, manga_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        })
        .map_err(|e| AppError::internal(format!("Failed to query downloads: {e}")))?;

    for (c_name, raw_title) in rows.flatten() {
        if let Some(v) = crate::release::parse_volume(&c_name) {
            if (v - volume_number).abs() < 0.001 {
                return Ok(true);
            }
        }
        if let Some(raw) = raw_title {
            if let Some(v) = crate::release::parse_volume(&raw) {
                if (v - volume_number).abs() < 0.001 {
                    return Ok(true);
                }
            }
        }
    }

    Ok(false)
}

/// Discovers release candidates for a specific logical volume without mutating media or enqueuing jobs.
pub async fn discover_for_volume(
    db: &Db,
    http: Client,
    series_id: &str,
    volume_number: f64,
) -> Result<VolumeDiscoveryResult> {
    discover_for_volume_with_opts(db, http, series_id, volume_number, false).await
}

/// Discovers release candidates with optional cache bypass.
pub async fn discover_for_volume_with_opts(
    db: &Db,
    http: Client,
    series_id: &str,
    volume_number: f64,
    force_refresh: bool,
) -> Result<VolumeDiscoveryResult> {
    let s_id = series_id.to_string();

    // Cache check: if within 3600s TTL and not forced, return cached candidate pool
    if !force_refresh {
        let s_id_cached = series_id.to_string();
        let cached = db
            .call(move |conn| get_volume_discovery(conn, &s_id_cached, volume_number))
            .await?;
        if let Some(cached_res) = cached {
            let age = now() - cached_res.last_discovered_at;
            if age >= 0 && age < 3600 && cached_res.status != "no_candidates" {
                return Ok(cached_res);
            }
        }
    }

    // 1. Fetch reconciliation summary to enforce pre-flight invariants
    let reconciliation = db
        .call(move |conn| get_reconciliation(conn, &s_id))
        .await?
        .ok_or_else(|| AppError::not_found(format!("Series reconciliation not found for {series_id}")))?;

    let series_title = reconciliation.title.clone();
    let current_time = now();

    // Pre-flight check A: Review required or collection unavailable
    if reconciliation.status == ReconciliationStatus::ReviewRequired {
        return Ok(VolumeDiscoveryResult {
            series_id: series_id.to_string(),
            volume_number,
            status: "review_required".to_string(),
            candidate_count: 0,
            top_candidate: None,
            candidates: Vec::new(),
            providers_checked: Vec::new(),
            provider_errors: HashMap::new(),
            last_discovered_at: current_time,
        });
    }

    if reconciliation.status == ReconciliationStatus::CollectionUnavailable {
        return Ok(VolumeDiscoveryResult {
            series_id: series_id.to_string(),
            volume_number,
            status: "collection_unavailable".to_string(),
            candidate_count: 0,
            top_candidate: None,
            candidates: Vec::new(),
            providers_checked: Vec::new(),
            provider_errors: HashMap::new(),
            last_discovered_at: current_time,
        });
    }

    // Pre-flight check B: Already owned in Komga
    if reconciliation
        .owned_volumes
        .iter()
        .any(|&ov| (ov - volume_number).abs() < 0.001)
    {
        return Ok(VolumeDiscoveryResult {
            series_id: series_id.to_string(),
            volume_number,
            status: "owned".to_string(),
            candidate_count: 0,
            top_candidate: None,
            candidates: Vec::new(),
            providers_checked: Vec::new(),
            provider_errors: HashMap::new(),
            last_discovered_at: current_time,
        });
    }

    // Pre-flight check C: Future unreleased volume
    if reconciliation
        .future_volumes
        .iter()
        .any(|&fv| (fv - volume_number).abs() < 0.001)
    {
        return Ok(VolumeDiscoveryResult {
            series_id: series_id.to_string(),
            volume_number,
            status: "unreleased".to_string(),
            candidate_count: 0,
            top_candidate: None,
            candidates: Vec::new(),
            providers_checked: Vec::new(),
            provider_errors: HashMap::new(),
            last_discovered_at: current_time,
        });
    }

    // Pre-flight check D: Actively acquiring in downloads queue
    let s_id_c = series_id.to_string();
    let title_c = series_title.clone();
    let is_acquiring = db
        .call(move |conn| is_volume_actively_acquiring(conn, &s_id_c, &title_c, volume_number))
        .await?;
    if is_acquiring {
        return Ok(VolumeDiscoveryResult {
            series_id: series_id.to_string(),
            volume_number,
            status: "acquiring".to_string(),
            candidate_count: 0,
            top_candidate: None,
            candidates: Vec::new(),
            providers_checked: Vec::new(),
            provider_errors: HashMap::new(),
            last_discovered_at: current_time,
        });
    }

    // 2. Query configured providers
    let (nyaa_enabled, nyaa_url, nyaa_cat, mado_enabled, mado_url, mado_user, mado_pass, keiyoushi_enabled) = db
        .call(|conn| {
            let n_enabled = crate::db::state(conn, "acquisition.nyaa_enabled")?
                .map(|s| s.parse::<bool>().unwrap_or(true))
                .unwrap_or(true);
            let n_url = crate::db::state(conn, "acquisition.nyaa_url")?;
            let n_cat = crate::db::state(conn, "acquisition.nyaa_category")?;

            let m_enabled = crate::db::state(conn, "acquisition.madokami_enabled")?
                .map(|s| s.parse::<bool>().unwrap_or(true))
                .unwrap_or(true);
            let m_url = crate::db::state(conn, "acquisition.madokami_url")?;
            let m_user = crate::db::state(conn, "acquisition.madokami_username")?
                .or_else(|| std::env::var("MADOKAMI_USERNAME").ok());
            let m_pass = crate::db::state(conn, "acquisition.madokami_password")?
                .or_else(|| std::env::var("MADOKAMI_PASSWORD").ok());

            let k_enabled = crate::db::state(conn, "acquisition.keiyoushi_enabled")?
                .map(|s| s.parse::<bool>().unwrap_or(true))
                .unwrap_or(true);

            Ok((n_enabled, n_url, n_cat, m_enabled, m_url, m_user, m_pass, k_enabled))
        })
        .await?;

    let nyaa_provider = NyaaReleaseProvider::new(http.clone(), nyaa_url, nyaa_cat, nyaa_enabled);
    let madokami_provider = MadokamiReleaseProvider::new(
        http.clone(),
        mado_url,
        mado_user,
        mado_pass,
        mado_enabled,
    );
    let keiyoushi_provider = crate::acquisition::keiyoushi::KeiyoushiReleaseProvider::new(db.clone(), keiyoushi_enabled);

    let query = ReleaseQuery {
        series_title: series_title.clone(),
        target_volume: Some(volume_number),
        target_chapter: None,
        preferred_edition: Some(reconciliation.edition.clone()),
    };

    let mut candidates = Vec::new();
    let mut providers_checked = Vec::new();
    let mut provider_errors = HashMap::new();

    // Query providers concurrently
    let (nyaa_res, mado_res, keiyo_res) = tokio::join!(
        nyaa_provider.search_releases(&query),
        madokami_provider.search_releases(&query),
        keiyoushi_provider.search_releases(&query)
    );

    providers_checked.push("nyaa".to_string());
    match nyaa_res {
        Ok(res) => {
            candidates.extend(res);
        }
        Err(e) => {
            provider_errors.insert("nyaa".to_string(), e.to_string());
        }
    }

    providers_checked.push("madokami".to_string());
    let madokami_health = madokami_provider.check_health().await;
    if let Some(msg) = madokami_health.message {
        if madokami_health.status != ProviderStatus::Available {
            provider_errors.insert("madokami".to_string(), msg);
        }
    }
    match mado_res {
        Ok(res) => {
            candidates.extend(res);
        }
        Err(e) => {
            provider_errors.insert("madokami".to_string(), e.to_string());
        }
    }

    providers_checked.push("keiyoushi".to_string());
    match keiyo_res {
        Ok(res) => {
            candidates.extend(res);
        }
        Err(e) => {
            provider_errors.insert("keiyoushi".to_string(), e.to_string());
        }
    }

    // Deduplicate candidates across providers (e.g. by candidate_id or info_hash)
    let mut deduped: Vec<ReleaseCandidate> = Vec::new();
    let mut seen_keys = std::collections::HashSet::new();
    for c in candidates {
        let key = c
            .info_hash
            .clone()
            .unwrap_or_else(|| c.candidate_id.clone());
        if seen_keys.insert(key) {
            deduped.push(c);
        }
    }

    super::providers::score_and_rank_candidates(&mut deduped, Some(volume_number));

    // Evaluate M10 confidence classification and quality ranking breakdown for each candidate
    let s_id_cand = series_id.to_string();
    for c in &mut deduped {
        let (conf, conf_reason) = super::matching::evaluate_candidate_confidence(
            &c.raw_title,
            &series_title,
            &[],
            Some(volume_number),
            c.match_type,
            c.is_digital,
            c.is_trusted,
            &c.provider,
            c.seeders,
            "en",
        );
        c.confidence = Some(conf.as_str().to_string());
        c.confidence_reason = Some(conf_reason);

        let lang = if let Some(foreign) = super::matching::detect_foreign_language(&c.raw_title, "en") {
            foreign.to_string()
        } else {
            "en".to_string()
        };
        c.language = Some(lang);

        let persisted = crate::acquisition::approval::PersistedCandidate {
            series_id: s_id_cand.clone(),
            volume_number,
            candidate_id: c.candidate_id.clone(),
            provider: c.provider.clone(),
            provider_item_id: c.provider_item_id.clone(),
            title: c.title.clone(),
            raw_title: c.raw_title.clone(),
            match_type: c.match_type.as_str().to_string(),
            size_bytes: c.size_bytes,
            uploader: c.uploader.clone(),
            is_trusted: c.is_trusted,
            is_digital: c.is_digital,
            score: c.score,
            score_explanation: c.score_explanation.clone(),
            download_url: c.download_url.clone(),
            magnet_url: c.magnet_url.clone(),
            info_hash: c.info_hash.clone(),
            seeders: c.seeders,
            leechers: c.leechers,
            published_at: c.published_at,
        };

        let qual = super::quality::evaluate_candidate_quality_v2(&persisted, false, None, false, None);
        c.edition = Some(qual.edition);
        c.format = Some(qual.format);
        c.resolution = qual.resolution_label;
        c.publisher = c.uploader.clone();
        c.ranking_breakdown = qual.ranking_breakdown;
    }

    let candidate_count = deduped.len();
    let top_candidate = deduped.first().cloned();
    let status = if candidate_count > 0 {
        "found".to_string()
    } else {
        "no_candidates".to_string()
    };

    let result = VolumeDiscoveryResult {
        series_id: series_id.to_string(),
        volume_number,
        status: status.clone(),
        candidate_count,
        top_candidate: top_candidate.clone(),
        candidates: deduped.clone(),
        providers_checked: providers_checked.clone(),
        provider_errors: provider_errors.clone(),
        last_discovered_at: current_time,
    };

    // 3. Persist discovery results and log event if candidates found
    let res_c = result.clone();
    let s_id_save = series_id.to_string();
    let edition_c = reconciliation.edition.clone();
    let mb_id = reconciliation.mangabaka_id;

    db.call(move |conn| {
        let tx = conn.transaction()?;
        let conn = &tx;
        prune_refreshed_providers(conn, &s_id_save, volume_number, &res_c.provider_errors, false)?;

        // Insert fresh candidates
        for c in &res_c.candidates {
            let rb_json = c.ranking_breakdown.as_ref().and_then(|rb| serde_json::to_string(rb).ok());
            conn.execute(
                "INSERT INTO discovered_release_candidates (
                    series_id, volume_number, candidate_id, provider, provider_item_id,
                    title, raw_title, match_type, size_bytes, uploader, is_trusted,
                    is_digital, score, score_explanation, download_url, magnet_url,
                    info_hash, seeders, leechers, published_at, discovered_at,
                    confidence, confidence_reason, language, edition, format, resolution, publisher, ranking_breakdown_json
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29)
                ON CONFLICT(series_id, volume_number, candidate_id) DO UPDATE SET
                    score = excluded.score,
                    score_explanation = excluded.score_explanation,
                    seeders = excluded.seeders,
                    leechers = excluded.leechers,
                    discovered_at = excluded.discovered_at,
                    confidence = excluded.confidence,
                    confidence_reason = excluded.confidence_reason,
                    language = excluded.language,
                    edition = excluded.edition,
                    format = excluded.format,
                    resolution = excluded.resolution,
                    publisher = excluded.publisher,
                    ranking_breakdown_json = excluded.ranking_breakdown_json",
                params![
                    s_id_save,
                    volume_number,
                    c.candidate_id,
                    c.provider,
                    c.provider_item_id,
                    c.title,
                    c.raw_title,
                    c.match_type.as_str(),
                    c.size_bytes.map(|s| s as i64),
                    c.uploader,
                    if c.is_trusted { 1 } else { 0 },
                    if c.is_digital { 1 } else { 0 },
                    c.score,
                    c.score_explanation,
                    c.download_url,
                    c.magnet_url,
                    c.info_hash,
                    c.seeders.map(|s| s as i64),
                    c.leechers.map(|s| s as i64),
                    c.published_at,
                    current_time,
                    c.confidence.as_deref().unwrap_or("high"),
                    c.confidence_reason,
                    c.language.as_deref().unwrap_or("en"),
                    c.edition,
                    c.format,
                    c.resolution,
                    c.publisher,
                    rb_json,
                ],
            )?;
        }

        let providers_json = serde_json::to_string(&res_c.providers_checked).unwrap_or_else(|_| "[]".to_string());
        let errors_json = serde_json::to_string(&res_c.provider_errors).unwrap_or_else(|_| "{}".to_string());

        // Upsert volume discovery status
        conn.execute(
            "INSERT INTO volume_discovery_status (
                series_id, volume_number, last_discovered_at, status, candidate_count,
                top_candidate_id, top_candidate_title, top_candidate_provider,
                top_candidate_score, providers_checked, provider_errors
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
            ON CONFLICT(series_id, volume_number) DO UPDATE SET
                last_discovered_at = excluded.last_discovered_at,
                status = excluded.status,
                candidate_count = excluded.candidate_count,
                top_candidate_id = excluded.top_candidate_id,
                top_candidate_title = excluded.top_candidate_title,
                top_candidate_provider = excluded.top_candidate_provider,
                top_candidate_score = excluded.top_candidate_score,
                providers_checked = excluded.providers_checked,
                provider_errors = excluded.provider_errors",
            params![
                s_id_save,
                volume_number,
                current_time,
                res_c.status,
                res_c.candidate_count as i64,
                res_c.top_candidate.as_ref().map(|c| c.candidate_id.as_str()),
                res_c.top_candidate.as_ref().map(|c| c.title.as_str()),
                res_c.top_candidate.as_ref().map(|c| c.provider.as_str()),
                res_c.top_candidate.as_ref().map(|c| c.score),
                providers_json,
                errors_json,
            ],
        )?;

        // If candidates were discovered, record a deduplicated event in reconciliation_events
        if let Some(top) = &res_c.top_candidate {
            record_event_full(
                conn,
                &s_id_save,
                &series_title,
                mb_id,
                None,
                &edition_c,
                Some(volume_number),
                "RELEASE_AVAILABLE",
                Some(&top.candidate_id),
                res_c.candidate_count as i64,
                &format!(
                    "Found {} release candidate(s) for {} Vol. {} (Top: {} via {})",
                    res_c.candidate_count, series_title, volume_number, top.title, top.provider
                ),
            )?;
        }

        tx.commit()?;
        Ok(())
    })
    .await?;

    Ok(result)
}

/// Runs release discovery for all logical missing volumes in a reconciled series.
pub async fn discover_missing_for_series(
    db: &Db,
    http: Client,
    series_id: &str,
) -> Result<SeriesDiscoverySummary> {
    discover_inventory(db, http, series_id, false).await
}

pub async fn discover_inventory(db: &Db, http: Client, series_id: &str, include_owned: bool)
    -> Result<SeriesDiscoverySummary> {
    let s_id = series_id.to_string();
    let reconciliation = db
        .call(move |conn| get_reconciliation(conn, &s_id))
        .await?
        .ok_or_else(|| AppError::not_found(format!("Series reconciliation not found for {series_id}")))?;

    let mut missing_volumes = reconciliation.missing_volumes;
    let missing_volumes_count = missing_volumes.len();
    // Include owned units for explicit inventory searches without generating recommendations.
    if include_owned {
        for &n in &reconciliation.owned_volumes {
            if !missing_volumes.contains(&n) { missing_volumes.push(n); }
        }
    }


    if missing_volumes.is_empty() {
        return Ok(SeriesDiscoverySummary {
            series_id: series_id.to_string(),
            missing_volumes_count: 0,
            discovered_volumes_count: 0,
            results: Vec::new(),
        });
    }

    if reconciliation.status == ReconciliationStatus::ReviewRequired
        || reconciliation.status == ReconciliationStatus::CollectionUnavailable
    {
        return Ok(SeriesDiscoverySummary {
            series_id: series_id.to_string(),
            missing_volumes_count,
            discovered_volumes_count: 0,
            results: Vec::new(),
        });
    }

    let series_title = reconciliation.title.clone();
    let current_time = now();

    // 1. Fetch provider configuration once
    let (nyaa_enabled, nyaa_url, nyaa_cat, mado_enabled, mado_url, mado_user, mado_pass) = db
        .call(|conn| {
            let n_enabled = crate::db::state(conn, "acquisition.nyaa_enabled")?
                .map(|s| s.parse::<bool>().unwrap_or(true))
                .unwrap_or(true);
            let n_url = crate::db::state(conn, "acquisition.nyaa_url")?;
            let n_cat = crate::db::state(conn, "acquisition.nyaa_category")?;

            let m_enabled = crate::db::state(conn, "acquisition.madokami_enabled")?
                .map(|s| s.parse::<bool>().unwrap_or(true))
                .unwrap_or(true);
            let m_url = crate::db::state(conn, "acquisition.madokami_url")?;
            let m_user = crate::db::state(conn, "acquisition.madokami_username")?
                .or_else(|| std::env::var("MADOKAMI_USERNAME").ok());
            let m_pass = crate::db::state(conn, "acquisition.madokami_password")?
                .or_else(|| std::env::var("MADOKAMI_PASSWORD").ok());

            Ok((n_enabled, n_url, n_cat, m_enabled, m_url, m_user, m_pass))
        })
        .await?;

    let nyaa_provider = NyaaReleaseProvider::new(http.clone(), nyaa_url, nyaa_cat, nyaa_enabled);
    let madokami_provider = MadokamiReleaseProvider::new(
        http.clone(),
        mado_url,
        mado_user,
        mado_pass,
        mado_enabled,
    );

    let series_query = ReleaseQuery {
        series_title: series_title.clone(),
        target_volume: None,
        target_chapter: None,
        preferred_edition: Some(reconciliation.edition.clone()),
    };

    let mut raw_candidates = Vec::new();
    let mut providers_checked = Vec::new();
    let mut provider_errors = HashMap::new();

    // Query both providers concurrently ONCE for the whole series
    let (nyaa_res, mado_res) = tokio::join!(
        nyaa_provider.search_releases(&series_query),
        madokami_provider.search_releases(&series_query)
    );

    providers_checked.push("nyaa".to_string());
    match nyaa_res {
        Ok(res) => raw_candidates.extend(res),
        Err(e) => {
            provider_errors.insert("nyaa".to_string(), e.to_string());
        }
    }

    providers_checked.push("madokami".to_string());
    let madokami_health = madokami_provider.check_health().await;
    if let Some(msg) = madokami_health.message {
        if madokami_health.status != ProviderStatus::Available {
            provider_errors.insert("madokami".to_string(), msg);
        }
    }
    match mado_res {
        Ok(res) => raw_candidates.extend(res),
        Err(e) => {
            provider_errors.insert("madokami".to_string(), e.to_string());
        }
    }

    // Deduplicate series releases across providers
    let mut deduped_series: Vec<ReleaseCandidate> = Vec::new();
    let mut seen_keys = std::collections::HashSet::new();
    for c in raw_candidates {
        let key = c
            .info_hash
            .clone()
            .unwrap_or_else(|| c.candidate_id.clone());
        if seen_keys.insert(key) {
            deduped_series.push(c);
        }
    }

    let mut results = Vec::new();
    let mut discovered_volumes_count = 0;

    for &vol in &missing_volumes {
        // Pre-flight check D: Actively acquiring in downloads queue
        let s_id_c = series_id.to_string();
        let title_c = series_title.clone();
        let is_acquiring = db
            .call(move |conn| is_volume_actively_acquiring(conn, &s_id_c, &title_c, vol))
            .await?;
        if is_acquiring {
            results.push(VolumeDiscoveryResult {
                series_id: series_id.to_string(),
                volume_number: vol,
                status: "acquiring".to_string(),
                candidate_count: 0,
                top_candidate: None,
                candidates: Vec::new(),
                providers_checked: providers_checked.clone(),
                provider_errors: provider_errors.clone(),
                last_discovered_at: current_time,
            });
            continue;
        }

        // Classify deduped_series for this volume in-memory
        let mut candidates_for_vol = Vec::new();
        for raw_cand in &deduped_series {
            let (match_type, detected_v, is_digital) = if raw_cand.provider == "madokami" {
                let (kind, n, digital, _, _) =
                    super::madokami::classify_madokami_file(&raw_cand.raw_title, Some(vol));
                (kind, n, digital)
            } else {
                super::providers::classify_candidate_release(
                    &raw_cand.title, &raw_cand.raw_title, Some(vol), None,
                )
            };
            if match_type != CandidateMatchType::Rejected {
                let mut c = raw_cand.clone();
                c.match_type = match_type;
                c.is_digital = is_digital;
                c.target_volume = detected_v;
                candidates_for_vol.push(c);
            }
        }

        super::providers::score_and_rank_candidates(&mut candidates_for_vol, Some(vol));

        let candidate_count = candidates_for_vol.len();
        let top_candidate = candidates_for_vol.first().cloned();
        let status = if candidate_count > 0 {
            discovered_volumes_count += 1;
            "found".to_string()
        } else {
            "no_candidates".to_string()
        };

        let result = VolumeDiscoveryResult {
            series_id: series_id.to_string(),
            volume_number: vol,
            status,
            candidate_count,
            top_candidate: top_candidate.clone(),
            candidates: candidates_for_vol.clone(),
            providers_checked: providers_checked.clone(),
            provider_errors: provider_errors.clone(),
            last_discovered_at: current_time,
        };

        // Persist discovery result to DB
        let res_c = result.clone();
        let s_id_save = series_id.to_string();
        let edition_c = reconciliation.edition.clone();
        let mb_id = reconciliation.mangabaka_id;
        let s_title = series_title.clone();
        let owned = reconciliation.owned_volumes.contains(&vol);

        db.call(move |conn| {
            let tx = conn.transaction()?;
            let conn = &tx;
            prune_refreshed_providers(conn, &s_id_save, vol, &res_c.provider_errors, true)?;

            for c in &res_c.candidates {
                conn.execute(
                    "INSERT INTO discovered_release_candidates (
                        series_id, volume_number, candidate_id, provider, provider_item_id,
                        title, raw_title, match_type, size_bytes, uploader, is_trusted,
                        is_digital, score, score_explanation, download_url, magnet_url,
                        info_hash, seeders, leechers, published_at, discovered_at
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21)
                    ON CONFLICT(series_id, volume_number, candidate_id) DO UPDATE SET
                        score = excluded.score,
                        score_explanation = excluded.score_explanation,
                        seeders = excluded.seeders,
                        leechers = excluded.leechers,
                        discovered_at = excluded.discovered_at",
                    params![
                        s_id_save,
                        vol,
                        c.candidate_id,
                        c.provider,
                        c.provider_item_id,
                        c.title,
                        c.raw_title,
                        c.match_type.as_str(),
                        c.size_bytes.map(|s| s as i64),
                        c.uploader,
                        if c.is_trusted { 1 } else { 0 },
                        if c.is_digital { 1 } else { 0 },
                        c.score,
                        c.score_explanation,
                        c.download_url,
                        c.magnet_url,
                        c.info_hash,
                        c.seeders,
                        c.leechers,
                        c.published_at,
                        res_c.last_discovered_at,
                    ],
                )?;
            }

            conn.execute(
                "INSERT INTO volume_discovery_status (
                    series_id, volume_number, last_discovered_at, status,
                    candidate_count, top_candidate_id, top_candidate_title,
                    top_candidate_provider, top_candidate_score,
                    providers_checked, provider_errors
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                ON CONFLICT(series_id, volume_number) DO UPDATE SET
                    last_discovered_at = excluded.last_discovered_at,
                    status = excluded.status,
                    candidate_count = excluded.candidate_count,
                    top_candidate_id = excluded.top_candidate_id,
                    top_candidate_title = excluded.top_candidate_title,
                    top_candidate_provider = excluded.top_candidate_provider,
                    top_candidate_score = excluded.top_candidate_score,
                    providers_checked = excluded.providers_checked,
                    provider_errors = excluded.provider_errors",
                params![
                    s_id_save,
                    vol,
                    res_c.last_discovered_at,
                    res_c.status,
                    res_c.candidate_count as i64,
                    res_c.top_candidate.as_ref().map(|c| c.candidate_id.as_str()),
                    res_c.top_candidate.as_ref().map(|c| c.title.as_str()),
                    res_c.top_candidate.as_ref().map(|c| c.provider.as_str()),
                    res_c.top_candidate.as_ref().map(|c| c.score),
                    serde_json::to_string(&res_c.providers_checked).unwrap_or_default(),
                    serde_json::to_string(&res_c.provider_errors).ok(),
                ],
            )?;

            if let Some(top) = res_c.top_candidate.as_ref().filter(|_| !owned) {
                record_event_full(
                    conn,
                    &s_id_save,
                    &s_title,
                    mb_id,
                    None,
                    &edition_c,
                    Some(vol),
                    "RELEASE_AVAILABLE",
                    Some(&top.candidate_id),
                    res_c.candidate_count as i64,
                    &format!(
                        "Found {} release candidate(s) for {} Vol. {} (Top: {} via {})",
                        res_c.candidate_count, s_title, vol, top.title, top.provider
                    ),
                )?;
            }

            tx.commit()?;
            Ok(())
        })
        .await?;

        results.push(result);
    }

    Ok(SeriesDiscoverySummary {
        series_id: series_id.to_string(),
        missing_volumes_count,
        discovered_volumes_count,
        results,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acquisition::providers::{
        classify_candidate_release, score_and_rank_candidates, score_candidate, CandidateMatchType,
    };
    use crate::sync::reconciliation::{save_reconciliation, ReconciliationStatus, ReconciliationSummary};

    #[test]
    fn provider_failure_preserves_only_unrefreshed_references() {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE discovered_release_candidates (
            series_id TEXT, volume_number REAL, provider TEXT, candidate_id TEXT);
            INSERT INTO discovered_release_candidates VALUES
            ('manga:1',17,'madokami','encoded%21'),
            ('manga:1',17,'nyaa','other'),
            ('manga:1',17,'keiyoushi','extension'),
            ('manga:1',18,'nyaa','next');",
        )
        .unwrap();
        let errors = HashMap::from([("madokami".to_owned(), "offline".to_owned())]);
        prune_refreshed_providers(&c, "manga:1", 17.0, &errors, true).unwrap();
        let ids = || {
            c.prepare(
                "SELECT candidate_id FROM discovered_release_candidates ORDER BY candidate_id",
            )
            .unwrap()
            .query_map([], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap()
        };
        assert_eq!(ids(), ["encoded%21", "extension", "next"]);
        prune_refreshed_providers(&c, "manga:1", 17.0, &HashMap::new(), false).unwrap();
        assert_eq!(ids(), ["next"]);
    }

    fn setup_test_db() -> Db {
        Db::open(std::path::Path::new(":memory:")).unwrap()
    }

    #[test]
    fn test_classification_exact_volume() {
        let raw = "[danke-Empire] Chainsaw Man - Vol. 10 [Digital]";
        let (match_type, vol, is_digital) =
            classify_candidate_release("Chainsaw Man - Vol. 10", raw, Some(10.0), None);
        assert_eq!(match_type, CandidateMatchType::ExactVolume);
        assert_eq!(vol, Some(10.0));
        assert!(is_digital);
    }

    #[test]
    fn test_classification_volume_range() {
        let raw = "[LuScHiOUs] Chainsaw Man v08-v12 [Digital]";
        let (match_type, _, is_digital) =
            classify_candidate_release("Chainsaw Man v08-v12", raw, Some(10.0), None);
        assert_eq!(match_type, CandidateMatchType::VolumeRangeContainingTarget);
        assert!(is_digital);
    }

    #[test]
    fn test_classification_series_pack() {
        let raw = "[Group] Akane-banashi v01-v20 [Complete]";
        let (match_type, _, _) =
            classify_candidate_release("Akane-banashi v01-v20", raw, Some(5.0), None);
        assert_eq!(match_type, CandidateMatchType::SeriesPack);
    }

    #[test]
    fn test_classification_rejects_anime() {
        let raw = "[Erai-raws] Chainsaw Man - 10 [1080p][HEVC][AAC].mkv";
        let (match_type, _, _) =
            classify_candidate_release("Chainsaw Man - 10", raw, Some(10.0), None);
        assert_eq!(match_type, CandidateMatchType::Rejected);
    }

    #[test]
    fn test_classification_rejects_single_chapter() {
        let raw = "[TCB] Chainsaw Man - Chapter 10 [Digital]";
        let (match_type, _, _) =
            classify_candidate_release("Chainsaw Man - Chapter 10", raw, Some(10.0), None);
        assert_eq!(match_type, CandidateMatchType::Rejected);
    }

    #[test]
    fn test_classification_rejects_mismatched_volume() {
        let raw = "[danke-Empire] Chainsaw Man - Vol. 09 [Digital]";
        let (match_type, _, _) =
            classify_candidate_release("Chainsaw Man - Vol. 09", raw, Some(10.0), None);
        assert_eq!(match_type, CandidateMatchType::Rejected);
    }

    #[test]
    fn test_classification_possible_fuzzy_match() {
        let raw = "Chainsaw Man Volume 10";
        let (match_type, vol, _) =
            classify_candidate_release("Chainsaw Man Volume 10", raw, Some(10.0), None);
        // classify_release parses Volume 10 as exact volume or possible match
        assert!(
            match_type == CandidateMatchType::ExactVolume || match_type == CandidateMatchType::PossibleMatch
        );
        assert_eq!(vol, Some(10.0));
    }

    #[test]
    fn test_scoring_ranking_order_and_explanations() {
        let mut candidate_exact = ReleaseCandidate {
            candidate_id: "c1".to_string(),
            provider: "nyaa".to_string(),
            provider_item_id: "1".to_string(),
            title: "Manga Vol. 10".to_string(),
            raw_title: "[danke-Empire] Manga Vol. 10 [Digital]".to_string(),
            match_type: CandidateMatchType::ExactVolume,
            target_volume: Some(10.0),
            target_chapter: None,
            size_bytes: Some(100_000_000),
            uploader: Some("danke-Empire".to_string()),
            is_trusted: true,
            is_digital: true,
            score: 0.0,
            score_explanation: String::new(),
            download_url: None,
            magnet_url: None,
            info_hash: Some("hash1".to_string()),
            seeders: Some(25),
            leechers: Some(2),
            published_at: Some(1000),
            ..Default::default()
        };

        let mut candidate_range = ReleaseCandidate {
            candidate_id: "c2".to_string(),
            provider: "nyaa".to_string(),
            provider_item_id: "2".to_string(),
            title: "Manga v08-v12".to_string(),
            raw_title: "Manga v08-v12".to_string(),
            match_type: CandidateMatchType::VolumeRangeContainingTarget,
            target_volume: Some(10.0),
            target_chapter: None,
            size_bytes: Some(500_000_000),
            uploader: None,
            is_trusted: false,
            is_digital: false,
            score: 0.0,
            score_explanation: String::new(),
            download_url: None,
            magnet_url: None,
            info_hash: Some("hash2".to_string()),
            seeders: Some(3),
            leechers: Some(1),
            published_at: Some(900),
            ..Default::default()
        };

        score_candidate(&mut candidate_exact, Some(10.0));
        score_candidate(&mut candidate_range, Some(10.0));

        // Exact: 60 (base) + 15 (digital) + 10 (trusted) + 5 (quality group) + 10 (>=20 seeds) = 100
        assert_eq!(candidate_exact.score, 100.0);
        assert!(candidate_exact.score_explanation.contains("Exact single volume match (+60)"));
        assert!(candidate_exact.score_explanation.contains("Digital edition (+15)"));
        assert!(candidate_exact.score_explanation.contains("Trusted uploader (+10)"));
        assert!(candidate_exact.score_explanation.contains("Recognized quality group (+5)"));

        // Range: 35 (base) + 2 (1-4 seeds) = 37
        assert_eq!(candidate_range.score, 37.0);

        let mut list = vec![candidate_range.clone(), candidate_exact.clone()];
        score_and_rank_candidates(&mut list, Some(10.0));
        assert_eq!(list[0].candidate_id, "c1");
        assert_eq!(list[1].candidate_id, "c2");
    }

    #[test]
    fn test_scoring_quality_group_and_seeders_penalties() {
        let mut dead_candidate = ReleaseCandidate {
            candidate_id: "dead".to_string(),
            provider: "nyaa".to_string(),
            provider_item_id: "dead".to_string(),
            title: "Manga Vol. 10".to_string(),
            raw_title: "Manga Vol. 10".to_string(),
            match_type: CandidateMatchType::ExactVolume,
            target_volume: Some(10.0),
            target_chapter: None,
            size_bytes: Some(100_000_000),
            uploader: None,
            is_trusted: false,
            is_digital: false,
            score: 0.0,
            score_explanation: String::new(),
            download_url: None,
            magnet_url: None,
            info_hash: Some("deadhash".to_string()),
            seeders: Some(0),
            leechers: Some(0),
            published_at: Some(500),
            ..Default::default()
        };

        score_candidate(&mut dead_candidate, Some(10.0));
        // Base 60 - 15 (dead torrent) = 45
        assert_eq!(dead_candidate.score, 45.0);
        assert!(dead_candidate.score_explanation.contains("Dead torrent: 0 seeders (-15)"));
    }

    #[tokio::test]
    async fn test_preflight_owned_volume_skips_discovery() {
        let db = setup_test_db();
        let current_time = now();

        let rec = ReconciliationSummary {
            series_id: "komga:k10".to_string(),
            manga_id: None,
            komga_series_id: Some("k10".to_string()),
            mangabaka_id: Some(100),
            collection_id: Some("c100".to_string()),
            title: "Blood on the Tracks".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::MissingVolume,
            is_ongoing: true,
            total_official_volumes: Some(17),
            owned_volumes_count: 16,
            missing_volumes_count: 1,
            owned_volumes: vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0, 13.0, 14.0, 15.0, 16.0],
            missing_volumes: vec![17.0],
            future_volumes: vec![],
            last_reconciled_at: current_time,
            last_error: None,
            review_reason: None,
            display_status: "16 / 17 owned".to_string(),
        };

        db.call(move |conn| save_reconciliation(conn, &rec)).await.unwrap();

        let http = Client::new();
        // Volume 5 is owned: must skip discovery and return "owned"
        let res = discover_for_volume(&db, http, "komga:k10", 5.0).await.unwrap();
        assert_eq!(res.status, "owned");
        assert_eq!(res.candidate_count, 0);
        assert!(res.candidates.is_empty());
        assert!(res.providers_checked.is_empty());
    }

    #[tokio::test]
    async fn test_preflight_future_unreleased_volume_skips_discovery() {
        let db = setup_test_db();
        let current_time = now();

        let rec = ReconciliationSummary {
            series_id: "komga:k20".to_string(),
            manga_id: None,
            komga_series_id: Some("k20".to_string()),
            mangabaka_id: Some(200),
            collection_id: Some("c200".to_string()),
            title: "Future Manga".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::UpToDate,
            is_ongoing: true,
            total_official_volumes: Some(5),
            owned_volumes_count: 4,
            missing_volumes_count: 0,
            owned_volumes: vec![1.0, 2.0, 3.0, 4.0],
            missing_volumes: vec![],
            future_volumes: vec![5.0],
            last_reconciled_at: current_time,
            last_error: None,
            review_reason: None,
            display_status: "4 owned, 1 unreleased".to_string(),
        };

        db.call(move |conn| save_reconciliation(conn, &rec)).await.unwrap();

        let http = Client::new();
        // Volume 5 is in future_volumes: must skip discovery and return "unreleased"
        let res = discover_for_volume(&db, http, "komga:k20", 5.0).await.unwrap();
        assert_eq!(res.status, "unreleased");
        assert_eq!(res.candidate_count, 0);
        assert!(res.candidates.is_empty());
        assert!(res.providers_checked.is_empty());
    }

    #[tokio::test]
    async fn test_preflight_review_required_skips_discovery() {
        let db = setup_test_db();
        let current_time = now();

        let rec = ReconciliationSummary {
            series_id: "komga:k30".to_string(),
            manga_id: None,
            komga_series_id: Some("k30".to_string()),
            mangabaka_id: Some(300),
            collection_id: None,
            title: "Ambiguous Manga".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::ReviewRequired,
            is_ongoing: true,
            total_official_volumes: None,
            owned_volumes_count: 0,
            missing_volumes_count: 0,
            owned_volumes: vec![],
            missing_volumes: vec![],
            future_volumes: vec![],
            last_reconciled_at: current_time,
            last_error: None,
            review_reason: Some("Multiple candidate series matched on MangaBaka".to_string()),
            display_status: "Review required".to_string(),
        };

        db.call(move |conn| save_reconciliation(conn, &rec)).await.unwrap();

        let http = Client::new();
        let res = discover_for_volume(&db, http, "komga:k30", 1.0).await.unwrap();
        assert_eq!(res.status, "review_required");
        assert_eq!(res.candidate_count, 0);
        assert!(res.candidates.is_empty());
        assert!(res.providers_checked.is_empty());
    }

    #[tokio::test]
    async fn test_madokami_unavailable_does_not_break_discovery() {
        let db = setup_test_db();
        let current_time = now();

        // Disable Nyaa in settings so only Madokami is checked
        db.call(|conn| {
            crate::db::set_state(conn, "acquisition.nyaa_enabled", "false")
        }).await.unwrap();

        let rec = ReconciliationSummary {
            series_id: "komga:k40".to_string(),
            manga_id: None,
            komga_series_id: Some("k40".to_string()),
            mangabaka_id: Some(400),
            collection_id: Some("c400".to_string()),
            title: "Test Manga".to_string(),
            edition: "standard".to_string(),
            status: ReconciliationStatus::MissingVolume,
            is_ongoing: true,
            total_official_volumes: Some(2),
            owned_volumes_count: 1,
            missing_volumes_count: 1,
            owned_volumes: vec![1.0],
            missing_volumes: vec![2.0],
            future_volumes: vec![],
            last_reconciled_at: current_time,
            last_error: None,
            review_reason: None,
            display_status: "1 owned, 1 missing".to_string(),
        };

        db.call(move |conn| save_reconciliation(conn, &rec)).await.unwrap();

        let http = Client::new();
        let res = discover_for_volume(&db, http, "komga:k40", 2.0).await.unwrap();

        // Global discovery did not fail, Madokami status recorded in provider_errors
        assert_eq!(res.status, "no_candidates");
        assert_eq!(res.candidate_count, 0);
        assert!(res.provider_errors.contains_key("madokami"));
        assert!(
            res.provider_errors["madokami"].contains("not configured")
                || res.provider_errors["madokami"].contains("offline")
                || res.provider_errors["madokami"].contains("Madokami")
        );
    }
}
