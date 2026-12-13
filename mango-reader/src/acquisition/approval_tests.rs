//! Comprehensive unit and integration regression tests for M6.4 manual candidate approval.

use std::fs;
use rusqlite::params;

use crate::acquisition::approval::ApproveCandidateRequest;
use crate::acquisition::service::*;
use crate::db::Db;

fn setup_test_service(prefix: &str) -> (AcquisitionService, Db, std::path::PathBuf) {
    let temp_dir = std::env::temp_dir().join(format!(
        "mango_test_approval_{}_{}",
        prefix,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&temp_dir).unwrap();
    let db_path = temp_dir.join("test.db");
    let db = Db::open(&db_path).unwrap();

    // Enable TorBox in state and configure library_dir in settings
    db.now(|conn| {
        conn.execute(
            "INSERT OR REPLACE INTO state (key, value) VALUES ('acquisition.torbox_enabled', 'true')",
            [],
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO state (key, value) VALUES ('acquisition.torbox_token', 'test_token')",
            [],
        )?;
        crate::settings::set(conn, "pipeline.library_dir", &serde_json::json!(temp_dir.to_str().unwrap()))?;
        Ok(())
    })
    .unwrap();

    let svc = AcquisitionService::new(db.clone(), reqwest::Client::new(), None, None);
    (svc, db, temp_dir)
}

#[tokio::test]
async fn test_manual_approval_exact_nyaa_candidate_queues_successfully() {
    let (svc, db, temp_dir) = setup_test_service("exact_success");

    db.call(|conn| {
        conn.execute(
            "INSERT INTO manga (id, source_id, url, title, in_library) VALUES (1, 1, '/c1', 'Frieren', 1)",
            [],
        )?;
        conn.execute(
            "INSERT INTO series_reconciliations (series_id, manga_id, mangabaka_id, title, status, total_official_volumes, last_reconciled_at, updated_at)
             VALUES ('title:frieren', 1, 1001, 'Frieren', 'active', 12, 100, 100)",
            [],
        )?;
        conn.execute(
            "INSERT INTO discovered_release_candidates (
                series_id, volume_number, candidate_id, provider, provider_item_id,
                title, raw_title, match_type, size_bytes, uploader, is_trusted,
                is_digital, score, score_explanation, download_url, magnet_url,
                info_hash, seeders, leechers, published_at, discovered_at
            ) VALUES (
                'title:frieren', 10.0, 'nyaa:1001', 'nyaa', '1001',
                'Frieren v10 (Digital)', '[Group] Frieren - Volume 10 (Digital) [CBZ]', 'exact_volume', 150000000,
                'TrustedGroup', 1, 1, 95.0, 'Exact single volume match (+60); Digital edition (+15); Trusted uploader (+10)',
                NULL, 'magnet:?xt=urn:btih:abcdef1234567890abcdef1234567890abcdef12',
                'abcdef1234567890abcdef1234567890abcdef12', 25, 2, 1700000000, 1700000000
            )",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    db.call(|conn| crate::acquisition::auto_acquire::set_auto_acquire_dry_run(conn, false)).await.unwrap();
    let review = svc
        .request_manual_acquisition_review(1, 10.0, "nyaa:1001", None)
        .await
        .unwrap();
    assert!(review.is_eligible);
    assert!(review.authorization_token.is_some());

    let res = svc
        .approve_candidate(
            1,
            10.0,
            "nyaa:1001",
            ApproveCandidateRequest {
                dry_run: Some(false),
                authorization_token: review.authorization_token,
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(res.status, "queued");
    assert!(!res.already_owned);
    assert!(!res.already_acquiring);
    assert!(res.execution_id.is_some());

    // Verify downloads queue has exactly one row
    let (dl_count, raw_title, backend_type): (i64, String, String) = db
        .call(|conn| {
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM downloads", [], |r| r.get(0))?;
            let (raw, backend): (String, String) = conn.query_row(
                "SELECT raw_title, backend_type FROM downloads LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            Ok((count, raw, backend))
        })
        .await
        .unwrap();

    assert_eq!(dl_count, 1);
    assert_eq!(backend_type, "torbox");
    assert!(raw_title.contains("Volume 10"));

    // Verify candidate approval provenance record exists
    let approval_count: i64 = db
        .call(|conn| {
            Ok(conn.query_row(
                "SELECT COUNT(*) FROM candidate_approvals WHERE candidate_id = 'nyaa:1001' AND volume_number = 10.0",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(approval_count, 1);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn test_manual_approval_dry_run_preview_inhibits_execution() {
    let (svc, db, temp_dir) = setup_test_service("dry_run_preview");

    db.call(|conn| {
        conn.execute(
            "INSERT INTO manga (id, source_id, url, title, in_library) VALUES (1, 1, '/c1', 'Frieren', 1)",
            [],
        )?;
        conn.execute(
            "INSERT INTO series_reconciliations (series_id, manga_id, mangabaka_id, title, status, total_official_volumes, last_reconciled_at, updated_at)
             VALUES ('title:frieren', 1, 1001, 'Frieren', 'active', 12, 100, 100)",
            [],
        )?;
        conn.execute(
            "INSERT INTO discovered_release_candidates (
                series_id, volume_number, candidate_id, provider, provider_item_id,
                title, raw_title, match_type, size_bytes, uploader, is_trusted,
                is_digital, score, score_explanation, download_url, magnet_url,
                info_hash, seeders, leechers, published_at, discovered_at
            ) VALUES (
                'title:frieren', 10.0, 'nyaa:1001', 'nyaa', '1001',
                'Frieren v10 (Digital)', '[Group] Frieren - Volume 10 (Digital) [CBZ]', 'exact_volume', 150000000,
                'TrustedGroup', 1, 1, 95.0, 'Exact single volume match (+60); Digital edition (+15); Trusted uploader (+10)',
                NULL, 'magnet:?xt=urn:btih:abcdef1234567890abcdef1234567890abcdef12',
                'abcdef1234567890abcdef1234567890abcdef12', 25, 2, 1700000000, 1700000000
            )",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    let res = svc
        .approve_candidate(
            1,
            10.0,
            "nyaa:1001",
            ApproveCandidateRequest {
                confirm_range: None,
                confirm_pack: None,
                confirm_review: None,
                dry_run: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(res.status, "dry_run_preview");
    assert!(!res.already_owned);
    assert!(!res.already_acquiring);
    assert!(res.execution_id.is_none());

    // The quick-approval path must keep both the review and watcher actionable in simulation.
    db.call(|conn| {
        conn.execute_batch(
            "UPDATE series_reconciliations SET komga_series_id='k1', status='missing_volume',
                 missing_volumes_count=1, missing_volumes_json='[10]' WHERE manga_id=1;
             INSERT INTO acquisition_review_queue
                 (id,manga_id,series_id,series_title,volume_number,recommended_candidate_id,
                  provider,title,raw_title,quality_score,created_at,updated_at,is_safe_to_approve)
             VALUES (1,1,'title:frieren','Frieren',10,'nyaa:1001','nyaa','v10','v10',95,100,100,1);
             INSERT INTO release_availability_watchers
                 (series_id,canonical_series_id,series_title,volume_number,market,edition,
                  state,next_check_at,created_at,updated_at)
             VALUES ('title:frieren','title:frieren','Frieren',10,'en','standard','REVIEW_REQUIRED',100,100,100);"
        )?;
        Ok(())
    }).await.unwrap();
    use crate::acquisition::monitoring::approve_review_queue_item;
    let preview = approve_review_queue_item(&db, &svc, 1, Some(1)).await.unwrap();
    assert_eq!(preview.status, "dry_run_preview");
    db.call(|conn| {
        let state: (String, String) = conn.query_row(
            "SELECT q.status, w.state FROM acquisition_review_queue q
             JOIN release_availability_watchers w USING(series_id) WHERE q.id=1",
            [], |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        assert_eq!(state, ("pending".into(), "REVIEW_REQUIRED".into()));
        conn.execute("UPDATE acquisition_review_queue SET status='skipped'", [])?;
        Ok(())
    }).await.unwrap();
    assert!(approve_review_queue_item(&db, &svc, 1, Some(1)).await.is_err());

    // Verify downloads queue has 0 rows (execution inhibited)
    let dl_count: i64 = db
        .call(|conn| {
            let count: i64 = conn.query_row("SELECT COUNT(*) FROM downloads", [], |r| r.get(0))?;
            Ok(count)
        })
        .await
        .unwrap();

    assert_eq!(dl_count, 0);

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn test_discovery_and_notifications_alone_cannot_enqueue() {
    let (_svc, db, temp_dir) = setup_test_service("inert_discovery");

    db.call(|conn| {
        conn.execute(
            "INSERT INTO manga (id, source_id, url, title, in_library) VALUES (1, 1, '/c1', 'Berserk', 1)",
            [],
        )?;
        conn.execute(
            "INSERT INTO discovered_release_candidates (
                series_id, volume_number, candidate_id, provider, provider_item_id,
                title, raw_title, match_type, size_bytes, uploader, is_trusted,
                is_digital, score, score_explanation, download_url, magnet_url,
                info_hash, seeders, leechers, published_at, discovered_at
            ) VALUES (
                'title:berserk', 12.0, 'nyaa:2002', 'nyaa', '2002',
                'Berserk v12', 'Berserk v12', 'exact_volume', 200000000,
                'Uploader', 0, 0, 80.0, 'Exact match', NULL, 'magnet:?xt=urn:btih:1111', '1111', 10, 0, 100, 100
            )",
            [],
        )?;
        // Enqueue notification outbox entry
        conn.execute(
            "INSERT INTO reconciliation_events (id, series_id, series_title, volume_number, event_type, message, created_at)
             VALUES (1, 'title:berserk', 'Berserk', 12.0, 'RELEASE_AVAILABLE', 'Release available', 100)",
            [],
        )?;
        crate::notification::outbox::enqueue_from_event(
            conn,
            1,
            "title:berserk",
            "Berserk",
            Some(12.0),
            "RELEASE_AVAILABLE",
            "Release available",
        )?;
        Ok(())
    })
    .await
    .unwrap();

    // Verify 0 download queue items exist
    let dl_count: i64 = db
        .call(|conn| Ok(conn.query_row("SELECT COUNT(*) FROM downloads", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert_eq!(dl_count, 0, "Discovery and notifications must NEVER enqueue download jobs");

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn test_owned_volume_approval_returns_already_owned() {
    let (svc, db, temp_dir) = setup_test_service("already_owned");

    db.call(|conn| {
        conn.execute(
            "INSERT INTO manga (id, source_id, url, title, in_library) VALUES (1, 1, '/c1', 'Claymore', 1)",
            [],
        )?;
        conn.execute(
            "INSERT INTO discovered_release_candidates (
                series_id, volume_number, candidate_id, provider, provider_item_id,
                title, raw_title, match_type, size_bytes, uploader, is_trusted,
                is_digital, score, score_explanation, download_url, magnet_url,
                info_hash, seeders, leechers, published_at, discovered_at
            ) VALUES (
                'title:claymore', 5.0, 'nyaa:5005', 'nyaa', '5005',
                'Claymore v05', 'Claymore v05', 'exact_volume', 100000000,
                'Up', 1, 1, 90.0, 'Match', NULL, 'magnet:?xt=urn:btih:5555', '5555', 10, 0, 100, 100
            )",
            [],
        )?;
        // Existing acquisition history record establishing physical ownership
        conn.execute(
            "INSERT INTO acquisition_history (manga_id, series, release_name, outcome, canonical_path, requested_unit, completed_at)
             VALUES (1, 'Claymore', 'Claymore - v05', 'completed', '/srv/media/manga/Claymore/Claymore - v05.cbz', 'v5', 100)",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    let res = svc
        .approve_candidate(1, 5.0, "nyaa:5005", ApproveCandidateRequest::default())
        .await
        .unwrap();

    assert_eq!(res.status, "already_owned");
    assert!(res.already_owned);
    assert!(!res.already_acquiring);

    let dl_count: i64 = db
        .call(|conn| Ok(conn.query_row("SELECT COUNT(*) FROM downloads", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert_eq!(dl_count, 0, "Already owned volume must create ZERO download jobs");

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn test_active_acquisition_returns_already_acquiring_and_deduplicates() {
    let (svc, db, temp_dir) = setup_test_service("already_acquiring");

    db.call(|conn| {
        conn.execute(
            "INSERT INTO manga (id, source_id, url, title, in_library) VALUES (1, 1, '/c1', 'Vinland', 1)",
            [],
        )?;
        conn.execute(
            "INSERT INTO discovered_release_candidates (
                series_id, volume_number, candidate_id, provider, provider_item_id,
                title, raw_title, match_type, size_bytes, uploader, is_trusted,
                is_digital, score, score_explanation, download_url, magnet_url,
                info_hash, seeders, leechers, published_at, discovered_at
            ) VALUES (
                'title:vinland', 8.0, 'nyaa:8008', 'nyaa', '8008',
                'Vinland v08', 'Vinland v08', 'exact_volume', 100000000,
                'Up', 1, 1, 90.0, 'Match', NULL, 'magnet:?xt=urn:btih:8888', '8888', 10, 0, 100, 100
            )",
            [],
        )?;
        // Active download item
        conn.execute(
            "INSERT INTO chapters (id, manga_id, url, name, chapter_number, source_order, fetched_at)
             VALUES (80, 1, 'nyaa:8008:8', 'Volume 8', 8.0, 1, 100)",
            [],
        )?;
        conn.execute(
            "INSERT INTO downloads (chapter_id, state, position, attempts, added_at, source_type, backend_type, torrent_hash)
             VALUES (80, 'downloading', 1, 1, 100, 'nyaa', 'torbox', '8888')",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    let res = svc
        .approve_candidate(1, 8.0, "nyaa:8008", ApproveCandidateRequest::default())
        .await
        .unwrap();

    assert_eq!(res.status, "already_acquiring");
    assert!(res.already_acquiring);
    assert!(!res.already_owned);

    // Verify downloads count remains exactly 1
    let dl_count: i64 = db
        .call(|conn| Ok(conn.query_row("SELECT COUNT(*) FROM downloads", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert_eq!(dl_count, 1, "Duplicate approval must NOT create another download job");

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn test_candidate_belonging_to_another_volume_or_series_rejected() {
    let (svc, db, temp_dir) = setup_test_service("mismatched_target");

    db.call(|conn| {
        conn.execute(
            "INSERT INTO manga (id, source_id, url, title, in_library) VALUES (1, 1, '/c1', 'Monster', 1)",
            [],
        )?;
        conn.execute(
            "INSERT INTO discovered_release_candidates (
                series_id, volume_number, candidate_id, provider, provider_item_id,
                title, raw_title, match_type, size_bytes, uploader, is_trusted,
                is_digital, score, score_explanation, download_url, magnet_url,
                info_hash, seeders, leechers, published_at, discovered_at
            ) VALUES (
                'title:monster', 2.0, 'nyaa:vol2', 'nyaa', 'vol2',
                'Monster v02', 'Monster v02', 'exact_volume', 100000000,
                'Up', 1, 1, 90.0, 'Match', NULL, 'magnet:?xt=urn:btih:2222', '2222', 10, 0, 100, 100
            )",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    // Trying to approve Volume 3 using candidate for Volume 2
    let err = svc
        .approve_candidate(1, 3.0, "nyaa:vol2", ApproveCandidateRequest::default())
        .await
        .unwrap_err();

    assert!(err.message.contains("not found or stale"));

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn test_rejected_and_possible_match_safety() {
    let (svc, db, temp_dir) = setup_test_service("match_safety");

    db.call(|conn| {
        conn.execute(
            "INSERT INTO manga (id, source_id, url, title, in_library) VALUES (1, 1, '/c1', 'Dorohedoro', 1)",
            [],
        )?;
        conn.execute(
            "INSERT INTO discovered_release_candidates (
                series_id, volume_number, candidate_id, provider, provider_item_id,
                title, raw_title, match_type, size_bytes, uploader, is_trusted,
                is_digital, score, score_explanation, download_url, magnet_url,
                info_hash, seeders, leechers, published_at, discovered_at
            ) VALUES
            ('title:dorohedoro', 4.0, 'nyaa:rej', 'nyaa', 'rej', 'Dorohedoro Anime S1', 'Dorohedoro S01', 'rejected', 1000, 'Up', 0, 0, 0.0, 'Rejected', NULL, 'magnet:?xt=urn:btih:r', 'r', 1, 0, 100, 100),
            ('title:dorohedoro', 4.0, 'nyaa:poss', 'nyaa', 'poss', 'Dorohedoro raw scan 4', 'Dorohedoro raw scan 4', 'possible_match', 1000, 'Up', 0, 0, 40.0, 'Possible', NULL, 'magnet:?xt=urn:btih:p', 'p', 1, 0, 100, 100)",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    // 1. Rejected candidate always fails
    let err_rej = svc
        .approve_candidate(1, 4.0, "nyaa:rej", ApproveCandidateRequest::default())
        .await
        .unwrap_err();
    assert!(err_rej.message.contains("Rejected candidates cannot be acquired"));

    // 2. Possible match fails without explicit confirmation
    let err_poss = svc
        .approve_candidate(1, 4.0, "nyaa:poss", ApproveCandidateRequest::default())
        .await
        .unwrap_err();
    assert!(err_poss.message.contains("Possible match cannot be acquired without explicit confirmation"));

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn test_range_and_pack_confirmation_and_owned_protection() {
    let (svc, db, temp_dir) = setup_test_service("range_pack");

    db.call(|conn| {
        conn.execute(
            "INSERT INTO manga (id, source_id, url, title, in_library) VALUES (1, 1, '/c1', 'Bleach', 1)",
            [],
        )?;
        conn.execute(
            "INSERT INTO discovered_release_candidates (
                series_id, volume_number, candidate_id, provider, provider_item_id,
                title, raw_title, match_type, size_bytes, uploader, is_trusted,
                is_digital, score, score_explanation, download_url, magnet_url,
                info_hash, seeders, leechers, published_at, discovered_at
            ) VALUES
            ('title:bleach', 10.0, 'nyaa:pack', 'nyaa', 'pack', 'Bleach v01-10', '[Digital] Bleach v01-v10 [CBZ]', 'series_pack', 1000000000, 'Up', 1, 1, 85.0, 'Series pack', NULL, 'magnet:?xt=urn:btih:pk', 'pk', 20, 0, 100, 100)",
            [],
        )?;
        // Suppose volumes 1 through 9 are already owned in acquisition_history!
        for v in 1..=9 {
            conn.execute(
                "INSERT INTO acquisition_history (manga_id, series, release_name, outcome, canonical_path, requested_unit, completed_at)
                 VALUES (1, 'Bleach', ?1, 'completed', ?2, ?3, 100)",
                params![format!("Bleach - v{v}"), format!("/srv/media/manga/Bleach/Bleach - v{v}.cbz"), format!("v{v}")],
            )?;
        }
        Ok(())
    })
    .await
    .unwrap();

    // 1. Pack without confirm_pack fails
    let err = svc
        .approve_candidate(1, 10.0, "nyaa:pack", ApproveCandidateRequest::default())
        .await
        .unwrap_err();
    assert!(err.message.contains("Series pack requires explicit confirmation"));

    // 2. With confirm_pack: true, valid authorization token, and dry_run: false, approval succeeds
    db.call(|conn| crate::acquisition::auto_acquire::set_auto_acquire_dry_run(conn, false)).await.unwrap();
    let review = svc
        .request_manual_acquisition_review(1, 10.0, "nyaa:pack", None)
        .await
        .unwrap();
    let res = svc
        .approve_candidate(
            1,
            10.0,
            "nyaa:pack",
            ApproveCandidateRequest {
                confirm_pack: Some(true),
                dry_run: Some(false),
                authorization_token: review.authorization_token,
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(res.status, "queued");

    // 3. CRITICAL: Ensure only Volume 10 is queued; volumes 1-9 must NOT be queued or republished!
    let queued_vols: Vec<f64> = db
        .call(|conn| {
            let mut stmt = conn.prepare("SELECT c.chapter_number FROM downloads d JOIN chapters c ON c.id = d.chapter_id WHERE c.manga_id = 1")?;
            let rows = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<Vec<f64>>>()?;
            Ok(rows)
        })
        .await
        .unwrap();

    assert_eq!(queued_vols, vec![10.0], "Only missing Volume 10 should be acquired from pack");

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn test_unreleased_volume_rejected() {
    let (svc, db, temp_dir) = setup_test_service("unreleased");

    db.call(|conn| {
        conn.execute(
            "INSERT INTO manga (id, source_id, url, title, in_library) VALUES (1, 1, '/c1', 'Chainsaw Man', 1)",
            [],
        )?;
        conn.execute(
            "INSERT INTO series_reconciliations (series_id, manga_id, title, status, total_official_volumes, future_volumes_json, last_reconciled_at, updated_at)
             VALUES ('title:chainsaw man', 1, 'Chainsaw Man', 'active', 18, '[25.0]', 100, 100)",
            [],
        )?;
        conn.execute(
            "INSERT INTO discovered_release_candidates (
                series_id, volume_number, candidate_id, provider, provider_item_id,
                title, raw_title, match_type, size_bytes, uploader, is_trusted,
                is_digital, score, score_explanation, download_url, magnet_url,
                info_hash, seeders, leechers, published_at, discovered_at
            ) VALUES (
                'title:chainsaw man', 25.0, 'nyaa:vol25', 'nyaa', 'vol25',
                'Chainsaw Man v25', 'Chainsaw Man v25', 'exact_volume', 100000000,
                'Up', 1, 1, 90.0, 'Match', NULL, 'magnet:?xt=urn:btih:2525', '2525', 10, 0, 100, 100
            )",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    let err = svc
        .approve_candidate(1, 25.0, "nyaa:vol25", ApproveCandidateRequest::default())
        .await
        .unwrap_err();

    assert!(err.message.contains("unreleased") || err.message.contains("exceeds maximum"));

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn test_madokami_unavailable_safely_rejected() {
    let (svc, db, temp_dir) = setup_test_service("madokami");

    db.call(|conn| {
        conn.execute(
            "INSERT INTO manga (id, source_id, url, title, in_library) VALUES (1, 1, '/c1', 'Nausicaa', 1)",
            [],
        )?;
        conn.execute(
            "INSERT INTO discovered_release_candidates (
                series_id, volume_number, candidate_id, provider, provider_item_id,
                title, raw_title, match_type, size_bytes, uploader, is_trusted,
                is_digital, score, score_explanation, download_url, magnet_url,
                info_hash, seeders, leechers, published_at, discovered_at
            ) VALUES (
                'title:nausicaa', 1.0, 'mado:1', 'madokami', '1',
                'Nausicaa v1', 'Nausicaa v1', 'exact_volume', 50000000,
                'Uploader', 0, 0, 75.0, 'Madokami', NULL, NULL, NULL, NULL, NULL, 100, 100
            )",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    let err = svc
        .approve_candidate(1, 1.0, "mado:1", ApproveCandidateRequest::default())
        .await
        .unwrap_err();

    assert!(err.message.contains("Madokami") || err.message.contains("unavailable"));

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn test_physical_acquisition_complete_decoupled_from_komf() {
    let (_svc, db, temp_dir) = setup_test_service("decoupled_acq");

    db.call(|conn| {
        conn.execute(
            "INSERT INTO manga (id, source_id, url, title, in_library) VALUES (1, 1, '/c1', 'Solanin', 1)",
            [],
        )?;
        conn.execute(
            "INSERT INTO chapters (id, manga_id, url, name, chapter_number, source_order, fetched_at)
             VALUES (99, 1, 'nyaa:99', 'Volume 1', 1.0, 1, 100)",
            [],
        )?;
        conn.execute(
            "INSERT INTO downloads (chapter_id, state, position, attempts, added_at, source_type, backend_type, published_path)
             VALUES (99, 'verifying', 1, 0, 100, 'nyaa', 'torbox', '/srv/media/manga/Solanin/Solanin - v01.cbz')",
            [],
        )?;
        Ok(())
    })
    .await
    .unwrap();

    // 1. Physical publication boundary crossed -> emit ACQUISITION_COMPLETE
    db.call(|conn| {
        record_acquisition_complete(conn, 99)?;
        Ok(())
    })
    .await
    .unwrap();

    // Verify ACQUISITION_COMPLETE event recorded in reconciliation_events
    let event_type: String = db
        .call(|conn| {
            Ok(conn.query_row(
                "SELECT event_type FROM reconciliation_events WHERE series_id = 'manga:1' AND event_type = 'ACQUISITION_COMPLETE'",
                [],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(event_type, "ACQUISITION_COMPLETE");

    // 2. KOMF metadata subsequently fails -> emit ACTION_REQUIRED without invalidating physical ACQUISITION_COMPLETE
    db.call(|conn| {
        record_metadata_action_required(conn, 99, "KOMF HTTP 504 Gateway Timeout")?;
        Ok(())
    })
    .await
    .unwrap();

    // Verify both events exist: physical ACQUISITION_COMPLETE is intact, and ACTION_REQUIRED alerted
    let (has_complete, has_action_req): (bool, bool) = db
        .call(|conn| {
            let c: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM reconciliation_events WHERE event_type = 'ACQUISITION_COMPLETE')",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            let a: bool = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM reconciliation_events WHERE event_type = 'ACTION_REQUIRED')",
                    [],
                    |r| r.get(0),
                )
                .unwrap();
            Ok((c, a))
        })
        .await
        .unwrap();

    assert!(has_complete, "ACQUISITION_COMPLETE must remain durable when metadata fails");
    assert!(has_action_req, "ACTION_REQUIRED should alert user about metadata failure");

    // 3. Completing publication removes downloads queue item and does NOT duplicate outbox entries
    db.call(|conn| {
        complete_queued_publication(conn, 99)?;
        Ok(())
    })
    .await
    .unwrap();

    let dl_exists: bool = db
        .call(|conn| {
            Ok(conn.query_row("SELECT EXISTS(SELECT 1 FROM downloads WHERE chapter_id = 99)", [], |r| r.get(0))?)
        })
        .await
        .unwrap();
    assert!(!dl_exists, "Downloads queue item removed on publication complete");

    let _ = fs::remove_dir_all(&temp_dir);
}

fn seed_manga_and_candidate(db: &Db, manga_id: i64, volume: f64, candidate_id: &str) {
    db.now(move |conn| {
        conn.execute(
            "INSERT OR IGNORE INTO manga (id, source_id, url, title, in_library) VALUES (?1, 1, '/manga/test', 'Frieren', 1)",
            [manga_id],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO series_reconciliations (series_id, manga_id, mangabaka_id, title, status, total_official_volumes, edition, last_reconciled_at, updated_at)
             VALUES ('title:frieren', ?1, 1001, 'Frieren', 'active', 12, 'Standard', 100, 100)",
            [manga_id],
        )?;
        conn.execute(
            "INSERT OR REPLACE INTO discovered_release_candidates (
                series_id, volume_number, candidate_id, provider, provider_item_id,
                title, raw_title, match_type, size_bytes, uploader, is_trusted,
                is_digital, score, score_explanation, download_url, magnet_url,
                info_hash, seeders, leechers, published_at, discovered_at
            ) VALUES (
                'title:frieren', ?1, ?2, 'nyaa', 'item_1',
                'Frieren v10 (Digital)', '[Group] Frieren - Volume 10 (Digital) [CBZ]', 'exact_volume', 150000000,
                'TrustedGroup', 1, 1, 95.0, 'Exact single volume match',
                NULL, 'magnet:?xt=urn:btih:abcdef1234567890abcdef1234567890abcdef12',
                'abcdef1234567890abcdef1234567890abcdef12', 25, 2, 1700000000, 1700000000
            )",
            params![volume, candidate_id],
        )?;
        Ok(())
    }).unwrap();
}

#[tokio::test]
async fn test_m8_11_operating_mode_fail_closed_and_switching() {
    let (_svc, db, temp_dir) = setup_test_service("m8_11_op_mode");

    db.call(|conn| {
        // Default mode is simulation
        assert!(crate::acquisition::auto_acquire::is_simulation_mode(conn));
        assert_eq!(crate::acquisition::auto_acquire::get_operating_mode(conn), "simulation");

        // Setting garbage fails closed to simulation
        crate::acquisition::auto_acquire::set_operating_mode(conn, "invalid_mode")?;
        assert!(crate::acquisition::auto_acquire::is_simulation_mode(conn));
        assert_eq!(crate::acquisition::auto_acquire::get_operating_mode(conn), "simulation");

        // Explicit "normal" mode enables Normal mode
        crate::acquisition::auto_acquire::set_operating_mode(conn, "normal")?;
        assert!(!crate::acquisition::auto_acquire::is_simulation_mode(conn));
        assert_eq!(crate::acquisition::auto_acquire::get_operating_mode(conn), "normal");

        // Switching back to simulation mode
        crate::acquisition::auto_acquire::set_operating_mode(conn, "simulation")?;
        assert!(crate::acquisition::auto_acquire::is_simulation_mode(conn));
        assert_eq!(crate::acquisition::auto_acquire::get_operating_mode(conn), "simulation");

        Ok(())
    })
    .await
    .unwrap();

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn test_m8_11_one_click_invisible_authorization_for_authenticated_user() {
    let (svc, db, temp_dir) = setup_test_service("m8_11_one_click");
    seed_manga_and_candidate(&db, 10, 10.0, "nyaa:item_exact_1");

    // Set normal mode
    db.call(|conn| {
        crate::acquisition::auto_acquire::set_operating_mode(conn, "normal")?;
        crate::acquisition::auto_acquire::set_auto_acquire_dry_run(conn, false)?;
        Ok(())
    })
    .await
    .unwrap();

    // Authenticated user (user_id = Some(42)) triggers one-click download without authorization_token
    let res = svc
        .approve_candidate(
            10,
            10.0,
            "nyaa:item_exact_1",
            ApproveCandidateRequest {
                dry_run: Some(false),
                authorization_token: None, // NO token supplied!
                user_id: Some(42),          // Authenticated user
                ..Default::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(res.status, "queued");
    assert!(res.execution_id.is_some());
    assert!(!res.chapter_ids.is_empty());

    // Verify auto-token was securely created and consumed in DB
    db.call(|conn| {
        let (token_count, status, user_id): (i64, String, Option<i64>) = conn.query_row(
            "SELECT COUNT(*), status, user_id FROM acquisition_execution_authorizations WHERE manga_id = 10 AND volume_number = 10.0",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        assert_eq!(token_count, 1);
        assert_eq!(status, "consumed");
        assert_eq!(user_id, Some(42));
        Ok(())
    })
    .await
    .unwrap();

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn test_m8_11_auto_publish_manual_setting_toggle() {
    let (svc, db, temp_dir) = setup_test_service("m8_11_auto_pub");
    seed_manga_and_candidate(&db, 11, 10.0, "nyaa:item_exact_1");

    // 1. By default, auto_publish_manual is false
    db.call(|conn| {
        assert!(!crate::acquisition::auto_acquire::is_auto_publish_manual_enabled(conn));
        Ok(())
    })
    .await
    .unwrap();

    let review1 = svc.request_manual_acquisition_review(11, 10.0, "nyaa:item_exact_1", Some(1)).await.unwrap();
    assert!(review1.publication_requires_separate_approval, "Requires separate approval when auto-publish is off");

    // 2. Enable auto-publish for manual acquisitions
    db.call(|conn| {
        crate::acquisition::auto_acquire::set_auto_publish_manual_enabled(conn, true)?;
        assert!(crate::acquisition::auto_acquire::is_auto_publish_manual_enabled(conn));
        Ok(())
    })
    .await
    .unwrap();

    let review2 = svc.request_manual_acquisition_review(11, 10.0, "nyaa:item_exact_1", Some(1)).await.unwrap();
    assert!(!review2.publication_requires_separate_approval, "Publication proceeds automatically when auto-publish is on");

    let _ = fs::remove_dir_all(&temp_dir);
}

#[tokio::test]
async fn encoded_candidate_and_staged_volume_follow_explicit_alias_only() {
    let (svc, db, dir) = setup_test_service("alias");
    let key = "madokami:/F/Frieren%21%20v10.cbz";
    seed_manga_and_candidate(&db, 10, 10.0, key);
    db.now(|c| {
        c.execute("DELETE FROM series_reconciliations", [])?;
        c.execute(
            "UPDATE discovered_release_candidates SET series_id='manga:10', provider='madokami'",
            [],
        )?;
        c.execute(
            "INSERT INTO manga (id,source_id,url,title) VALUES (20,2,'/other','Frieren')",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    svc.request_manual_acquisition_review(10, 10.0, key, None)
        .await
        .unwrap();
    assert!(svc
        .request_manual_acquisition_review(20, 10.0, key, None)
        .await
        .is_err());
    assert!(svc
        .request_manual_acquisition_review(10, 11.0, key, None)
        .await
        .is_err());
    assert!(svc
        .request_manual_acquisition_review(10, 10.0, "madokami:/F/Frieren! v10.cbz", None)
        .await
        .is_err());
    db.now(|c| {
        c.execute("INSERT INTO series_reconciliations (series_id,manga_id,title,status,edition,last_reconciled_at,updated_at)
            VALUES ('manga:10',20,'Frieren','active','standard',100,100)", [])?;
        c.execute("INSERT INTO chapters(id,manga_id,url,name,chapter_number,source_order,fetched_at)
            VALUES (33,20,'/release','Chapter 10',10,0,1)", [])?;
        c.execute("INSERT INTO downloads(chapter_id,state,position,attempts,added_at) VALUES (33,'staged',0,0,1)", [])?;
        assert!(!super::approval::active_volume(c, 10, 10.0)?);
        c.execute("UPDATE chapters SET name='Volume 10' WHERE id=33", [])?;
        assert!(super::approval::active_volume(c, 10, 10.0)?);
        Ok(())
    }).unwrap();
    svc.request_manual_acquisition_review(20, 10.0, key, None)
        .await
        .unwrap();
    db.now(|c| {
        c.execute(
            "UPDATE discovered_release_candidates SET raw_title='Frieren Deluxe Edition v10'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    assert!(svc
        .request_manual_acquisition_review(20, 10.0, key, None)
        .await
        .is_err());
    let _ = fs::remove_dir_all(dir);
}
