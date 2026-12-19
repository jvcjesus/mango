//! Native asynchronous client for Komga library management, discovery, and scan triggers.
//!
//! Provides read-only connection verification, library discovery, conservative series/book queries,
//! and library rescan orchestration so that freshly acquired and published manga are immediately indexed.

use crate::error::{AppError, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};

pub const DEFAULT_KOMGA_URL: &str = "http://127.0.0.1:25600";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KomgaLibrary {
    pub id: String,
    pub name: String,
    pub root: String,
    #[serde(default)]
    pub unavailable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KomgaSeries {
    pub id: String,
    pub name: String,
    pub library_id: String,
    #[serde(default)]
    pub books_count: i64,
}

// Inventory presentation is independent of the folder names used for identity matching.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InventorySeries {
    #[serde(flatten)]
    series: KomgaSeries,
    metadata: Option<SeriesFields>,
    books_metadata: Option<BookFields>,
    #[serde(default)]
    deleted: bool,
}

#[derive(Default, Deserialize)]
struct SeriesFields {
    title: Option<String>,
    summary: Option<String>,
    publisher: Option<String>,
    language: Option<String>,
    genres: Option<Vec<String>>,
    tags: Option<Vec<String>>,
}

#[derive(Default, Deserialize)]
struct BookFields {
    authors: Option<Vec<Creator>>,
    tags: Option<Vec<String>>,
    summary: Option<String>,
}

#[derive(Deserialize)]
struct Creator {
    name: String,
}

impl InventorySeries {
    fn display(self, library_id: &str) -> Option<serde_json::Value> {
        if self.deleted || self.series.library_id != library_id {
            return None;
        }
        let fields = self.metadata.unwrap_or_default();
        let books = self.books_metadata.unwrap_or_default();
        let genres = super::metadata::normalize_genres(&fields.genres.unwrap_or_default());
        let mut tags = fields.tags.unwrap_or_default();
        tags.extend(books.tags.unwrap_or_default());
        let tags = super::metadata::normalize_tags(&tags, &genres);
        let mut creators = Vec::new();
        for creator in books.authors.unwrap_or_default() {
            let name = creator.name.trim().to_owned();
            if !name.is_empty() && !creators.contains(&name) {
                creators.push(name);
            }
        }
        let title = fields
            .title
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.series.name);
        Some(serde_json::json!({
            "id": self.series.id, "title": title, "books": self.series.books_count,
            "metadata": {
                "summary": fields.summary, "publisher": fields.publisher,
                "language": fields.language, "genres": genres, "tags": tags,
                "creators": creators,
                "hasBookSummary": books.summary.is_some_and(|s| !s.trim().is_empty())
            }
        }))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KomgaBookMetadata {
    pub title: Option<String>,
    pub number: Option<String>,
    pub number_sort: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct KomgaBookMetadataUpdate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_lock: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number_lock: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number_sort: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number_sort_lock: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct KomgaReadProgress {
    pub page: i64,
    pub completed: bool,
    #[serde(default)]
    pub read_date: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct KomgaBookMedia {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub media_type: Option<String>,
    #[serde(default)]
    pub pages_count: Option<i64>,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct KomgaBook {
    pub id: String,
    pub series_id: String,
    #[serde(default)]
    pub library_id: Option<String>,
    pub name: String,
    pub number: f64,
    #[serde(default)]
    pub metadata: Option<KomgaBookMetadata>,
    #[serde(default)]
    pub media: Option<KomgaBookMedia>,
    #[serde(default)]
    pub read_progress: Option<KomgaReadProgress>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Clone)]
pub struct KomgaClient {
    http: Client,
    base_url: String,
    api_key: Option<String>,
}

impl KomgaClient {
    pub fn new(http: Client, base_url: Option<String>, api_key: Option<String>) -> Self {
        Self {
            http,
            base_url: base_url
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_KOMGA_URL.to_string()),
            api_key: api_key.filter(|t| !t.trim().is_empty()),
        }
    }

    fn request_builder(&self, method: reqwest::Method, endpoint: &str) -> reqwest::RequestBuilder {
        let url = if endpoint.starts_with("http://") || endpoint.starts_with("https://") {
            endpoint.to_string()
        } else {
            format!(
                "{}/{}",
                self.base_url.trim_end_matches('/'),
                endpoint.trim_start_matches('/')
            )
        };

        let mut req = self
            .http
            .request(method, url)
            .header("Accept", "application/json")
            .header("User-Agent", "Mango/1.0");

        if let Some(key) = &self.api_key {
            req = req.header("X-Auth-Token", key).header("X-API-Key", key);
        }

        req
    }

    /// Read-only connection verification.
    ///
    /// Never mutates Komga state or triggers scans. Validates connectivity and credentials
    /// against `/api/v1/libraries`, ensuring compatibility with API key authentication.
    pub async fn test_connection(&self) -> Result<String> {
        let resp = self
            .request_builder(reqwest::Method::GET, "/api/v1/libraries")
            .send()
            .await
            .map_err(|e| {
                AppError::new(
                    502,
                    "komga_offline",
                    format!("Cannot reach Komga at {}: {e}", self.base_url),
                )
            })?;

        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(AppError::new(
                401,
                "komga_unauthorized",
                "Komga authentication failed: invalid or missing API key",
            ));
        }
        if status == reqwest::StatusCode::FORBIDDEN {
            return Err(AppError::new(
                403,
                "komga_forbidden",
                "Komga authorization failed: API key does not have permission",
            ));
        }
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(AppError::new(
                404,
                "komga_not_found",
                format!(
                    "Komga endpoint /api/v1/libraries not found at {}",
                    self.base_url
                ),
            ));
        }

        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::new(
                status.as_u16(),
                "komga_error",
                format!("Komga returned HTTP {status}: {body}"),
            ));
        }

        let library_count = resp.json::<Vec<KomgaLibrary>>().await.map(|l| l.len()).ok();

        let msg = match library_count {
            Some(count) => format!(
                "Successfully connected to Komga ({} {} accessible)",
                count,
                if count == 1 { "library" } else { "libraries" }
            ),
            None => "Successfully connected to Komga".to_string(),
        };

        Ok(msg)
    }

    /// Discovers existing libraries in Komga without triggering scans.
    pub async fn list_libraries(&self) -> Result<Vec<KomgaLibrary>> {
        let resp = self
            .request_builder(reqwest::Method::GET, "/api/v1/libraries")
            .send()
            .await
            .map_err(|e| {
                AppError::new(
                    502,
                    "komga_offline",
                    format!("Cannot fetch Komga libraries: {e}"),
                )
            })?;

        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(AppError::new(
                401,
                "komga_unauthorized",
                "Komga authentication failed: invalid or missing API key",
            ));
        }
        if status == reqwest::StatusCode::FORBIDDEN {
            return Err(AppError::new(
                403,
                "komga_forbidden",
                "Komga authorization failed: API key does not have permission",
            ));
        }
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(AppError::new(
                404,
                "komga_not_found",
                format!(
                    "Komga endpoint /api/v1/libraries not found at {}",
                    self.base_url
                ),
            ));
        }

        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::new(
                status.as_u16(),
                "komga_error",
                format!("Komga returned HTTP {status}: {body}"),
            ));
        }

        let libs: Vec<KomgaLibrary> = resp
            .json()
            .await
            .map_err(|e| AppError::internal(e.to_string()))?;
        Ok(libs)
    }

    /// Searches for series matching a title query in Komga.
    pub async fn search_series(
        &self,
        title: &str,
        library_id: Option<&str>,
    ) -> Result<Vec<KomgaSeries>> {
        let mut req = self.request_builder(reqwest::Method::GET, "/api/v1/series");
        req = req.query(&[("search", title)]);
        if let Some(lib_id) = library_id.filter(|s| !s.trim().is_empty()) {
            req = req.query(&[("library_id", lib_id)]);
        }

        let resp = req.send().await.map_err(|e| {
            AppError::new(
                502,
                "komga_offline",
                format!("Cannot search Komga series: {e}"),
            )
        })?;

        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
            return Err(AppError::new(
                status.as_u16(),
                "komga_unauthorized",
                "Komga authentication failed",
            ));
        }

        if !status.is_success() {
            return Err(AppError::new(
                status.as_u16(),
                "komga_error",
                format!("Komga series search returned HTTP {status}"),
            ));
        }

        #[derive(Deserialize)]
        struct Page {
            #[serde(default)]
            content: Vec<KomgaSeries>,
        }

        let page: Page = resp
            .json()
            .await
            .map_err(|e| AppError::internal(e.to_string()))?;
        Ok(page.content)
    }

    pub async fn scoped_series(
        &self,
        id: &str,
        libraries: &[Option<String>],
    ) -> Result<KomgaSeries> {
        let absent = || AppError::not_found("Series unavailable in configured manga libraries.");
        if id.is_empty()
            || !id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Err(absent());
        }
        let row: InventorySeries = self
            .request_builder(reqwest::Method::GET, &format!("/api/v1/series/{id}"))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|_| absent())?
            .json()
            .await
            .map_err(|_| absent())?;
        if row.deleted
            || row.series.id != id
            || row.series.library_id.trim().is_empty()
            || !libraries
                .iter()
                .flatten()
                .any(|lib| *lib == row.series.library_id)
        {
            return Err(absent());
        }
        Ok(row.series)
    }

    pub async fn thumbnail(&self, series: &KomgaSeries) -> Result<(&'static str, Vec<u8>)> {
        let absent = || AppError::not_found("No Komga cover available.");
        let mut response = self
            .request_builder(
                reqwest::Method::GET,
                &format!("/api/v1/series/{}/thumbnail", series.id),
            )
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|_| absent())?;
        let mut data = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| absent())? {
            if data.len() + chunk.len() > 5 * 1024 * 1024 {
                return Err(absent());
            }
            data.extend_from_slice(&chunk);
        }
        let mime = if data.starts_with(&[255, 216, 255]) {
            "image/jpeg"
        } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
            "image/png"
        } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
            "image/webp"
        } else {
            return Err(absent());
        };
        Ok((mime, data))
    }

    /// Read display metadata for a configured library without fetching each book.
    pub async fn inventory(&self, library_id: &str) -> Result<Vec<serde_json::Value>> {
        let filters = [("library_id", library_id.to_owned())];
        let series: Vec<InventorySeries> = self.all_pages("/api/v1/series", &filters).await?;
        Ok(series
            .into_iter()
            .filter_map(|row| row.display(library_id))
            .collect())
    }

    pub async fn list_series(&self, library_id: Option<&str>) -> Result<Vec<KomgaSeries>> {
        let filters: Vec<(&str, String)> = library_id
            .map(|id| vec![("library_id", id.to_string())])
            .unwrap_or_default();
        self.all_pages("/api/v1/series", &filters).await
    }

    /// Fetch every page, so maintenance cannot silently report a truncated library.
    pub async fn get_books_in_series(&self, series_id: &str) -> Result<Vec<KomgaBook>> {
        self.all_pages(&format!("/api/v1/series/{series_id}/books"), &[])
            .await
    }

    async fn all_pages<T: serde::de::DeserializeOwned>(
        &self,
        endpoint: &str,
        filters: &[(&str, String)],
    ) -> Result<Vec<T>> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Page<T> {
            content: Vec<T>,
            total_pages: Option<usize>,
            last: Option<bool>,
        }
        let mut result = Vec::new();
        for page in 0..10000usize {
            let resp = self
                .request_builder(reqwest::Method::GET, endpoint)
                .query(filters)
                .query(&[("size", 500), ("page", page)])
                .send()
                .await
                .map_err(|_| {
                    AppError::new(502, "komga_offline", "Cannot fetch Komga library page")
                })?;
            if matches!(
                resp.status(),
                reqwest::StatusCode::UNAUTHORIZED | reqwest::StatusCode::FORBIDDEN
            ) {
                return Err(AppError::new(
                    resp.status().as_u16(),
                    "komga_unauthorized",
                    "Komga authentication failed",
                ));
            }
            if !resp.status().is_success() {
                return Err(AppError::new(
                    resp.status().as_u16(),
                    "komga_error",
                    "Komga page fetch failed",
                ));
            }
            let response: Page<T> = resp
                .json()
                .await
                .map_err(|_| AppError::bad_request("Invalid Komga page response"))?;
            let complete = response.last.unwrap_or_else(|| {
                response
                    .total_pages
                    .map_or(response.content.len() < 500, |n| page + 1 >= n)
            });
            result.extend(response.content);
            if complete {
                return Ok(result);
            }
        }
        Err(AppError::bad_request(
            "Komga pagination exceeded safety bound; analysis incomplete",
        ))
    }

    /// Triggers a library scan in Komga.
    ///
    /// If `library_id` is provided, scans that specific library; otherwise scans all libraries.
    pub async fn trigger_scan(&self, library_id: Option<&str>) -> Result<()> {
        let endpoint = match library_id.filter(|s| !s.trim().is_empty()) {
            Some(id) => format!("/api/v1/libraries/{id}/scan"),
            None => "/api/v1/libraries/scan".to_string(),
        };

        let resp = self
            .request_builder(reqwest::Method::POST, &endpoint)
            .send()
            .await
            .map_err(|e| {
                AppError::new(
                    502,
                    "komga_offline",
                    format!("Failed to trigger Komga scan: {e}"),
                )
            })?;

        if !resp.status().is_success() && resp.status() != reqwest::StatusCode::NO_CONTENT {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::new(
                status.as_u16(),
                "komga_error",
                format!("Komga scan trigger failed with HTTP {status}: {body}"),
            ));
        }

        tracing::info!("KOMGA: library scan triggered successfully ({endpoint})");
        Ok(())
    }

    /// Triggers metadata analysis and refresh for a specific book in Komga.
    pub async fn refresh_book_metadata(&self, book_id: &str) -> Result<()> {
        let endpoint = format!("/api/v1/books/{book_id}/analyze");
        let resp = self
            .request_builder(reqwest::Method::POST, &endpoint)
            .send()
            .await
            .map_err(|e| {
                AppError::new(
                    502,
                    "komga_offline",
                    format!("Failed to refresh Komga book metadata: {e}"),
                )
            })?;

        if !resp.status().is_success() && resp.status() != reqwest::StatusCode::NO_CONTENT {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::new(
                status.as_u16(),
                "komga_error",
                format!("Komga book analyze failed with HTTP {status}: {body}"),
            ));
        }

        tracing::info!("KOMGA: book metadata refresh triggered ({book_id})");
        Ok(())
    }

    /// Triggers metadata analysis and refresh for a specific series in Komga.
    pub async fn refresh_series_metadata(&self, series_id: &str) -> Result<()> {
        let endpoint = format!("/api/v1/series/{series_id}/analyze");
        let resp = self
            .request_builder(reqwest::Method::POST, &endpoint)
            .send()
            .await
            .map_err(|e| {
                AppError::new(
                    502,
                    "komga_offline",
                    format!("Failed to refresh Komga series metadata: {e}"),
                )
            })?;

        if !resp.status().is_success() && resp.status() != reqwest::StatusCode::NO_CONTENT {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::new(
                status.as_u16(),
                "komga_error",
                format!("Komga series analyze failed with HTTP {status}: {body}"),
            ));
        }

        tracing::info!("KOMGA: series metadata refresh triggered ({series_id})");
        Ok(())
    }

    /// Fetches a single book by ID from Komga.
    pub async fn get_book(&self, book_id: &str) -> Result<KomgaBook> {
        let endpoint = format!("/api/v1/books/{book_id}");
        let resp = self
            .request_builder(reqwest::Method::GET, &endpoint)
            .send()
            .await
            .map_err(|e| {
                AppError::new(
                    502,
                    "komga_offline",
                    format!("Failed to get Komga book: {e}"),
                )
            })?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::new(
                status.as_u16(),
                "komga_error",
                format!("Komga get book failed with HTTP {status}: {body}"),
            ));
        }

        let book: KomgaBook = resp
            .json()
            .await
            .map_err(|_| AppError::bad_request("Invalid Komga book response"))?;
        Ok(book)
    }

    /// Updates book metadata in Komga via PATCH /api/v1/books/{book_id}/metadata.
    pub async fn update_book_metadata(
        &self,
        book_id: &str,
        patch: &KomgaBookMetadataUpdate,
    ) -> Result<()> {
        let endpoint = format!("/api/v1/books/{book_id}/metadata");
        let resp = self
            .request_builder(reqwest::Method::PATCH, &endpoint)
            .json(patch)
            .send()
            .await
            .map_err(|e| {
                AppError::new(
                    502,
                    "komga_offline",
                    format!("Failed to update Komga book metadata: {e}"),
                )
            })?;

        if !resp.status().is_success() && resp.status() != reqwest::StatusCode::NO_CONTENT {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(AppError::new(
                status.as_u16(),
                "komga_error",
                format!("Komga update book metadata failed with HTTP {status}: {body}"),
            ));
        }

        tracing::info!("KOMGA: book metadata updated ({book_id})");
        Ok(())
    }

    /// Resolve a publication without choosing the first title/number match.
    /// A title is discovery only: mutation requires a mapped exact path or a known series ID.
    pub async fn resolve_published_book(
        &self,
        title: &str,
        library: &str,
        canonical: &std::path::Path,
        local_root: &std::path::Path,
        known_series: Option<&str>,
        is_volume: bool,
        number: f64,
    ) -> Result<Option<KomgaBook>> {
        if library.trim().is_empty() || !number.is_finite() || number < 0.0 {
            return Err(AppError::bad_request(
                "Missing library or ambiguous release number",
            ));
        }
        let canonical = std::fs::canonicalize(canonical)?;
        let root = std::fs::canonicalize(local_root)?;
        if !canonical.starts_with(&root) {
            return Err(AppError::bad_request(
                "Publication escapes configured library",
            ));
        }
        let libraries = self.list_libraries().await?;
        let lib = libraries
            .iter()
            .find(|l| l.id == library && !l.unavailable)
            .ok_or_else(|| AppError::bad_request("Expected Komga library is unavailable"))?;
        let candidates = if known_series.is_some() {
            self.list_series(Some(library)).await?
        } else {
            self.all_pages(
                "/api/v1/series",
                &[
                    ("search", title.to_string()),
                    ("library_id", library.to_string()),
                ],
            )
            .await?
        };
        let mut matched = Vec::new();
        for series in candidates {
            if series.library_id != library {
                continue;
            }
            if let Some(id) = known_series {
                if series.id != id {
                    continue;
                }
            } else if crate::pipeline::mangabaka::normalize_title(&series.name)
                != crate::pipeline::mangabaka::normalize_title(title)
            {
                continue;
            }
            let books = self.get_books_in_series(&series.id).await?;
            let context = crate::release::determine_series_context(books.iter().map(|b| {
                (
                    b.name.as_str(),
                    b.metadata.as_ref().and_then(|m| m.title.as_deref()),
                )
            }));
            for book in books {
                if book.media.as_ref().and_then(|m|m.status.as_deref()).is_some_and(|s| s != "READY") {
                    continue;
                }
                if book.library_id.as_deref().is_some_and(|id| id != library) {
                    return Err(AppError::bad_request("Conflicting Komga book library"));
                }
                if book.series_id != series.id {
                    return Err(AppError::bad_request("Conflicting Komga series identity"));
                }
                let meta = book.metadata.as_ref();

                // An exact Komga filesystem URL is stronger identity evidence
                // than Komga's positional book number. Komga may temporarily
                // number partially imported series as 1, 2, ... even when the
                // canonical filenames are v02, v04, etc.
                //
                // We still require a unique exact canonical path. Number-only
                // fallback remains strict.
                let path = book.url.as_deref().map(|url| {
                    super::normalization::book_path(
                        std::path::Path::new(&lib.root),
                        &root,
                        Some(url),
                    )
                });
                let exact_path = matches!(&path, Some(Ok(p)) if p == &canonical);

                let meta_num_is_positional = meta
                    .and_then(|m| m.number.as_deref())
                    .and_then(|v| v.parse::<f64>().ok())
                    .is_some_and(|v| (v - book.number).abs() < 0.001);

                let (unit, n) = crate::release::classify_komga_book(
                    &book.name,
                    meta.and_then(|m| m.title.as_deref()),
                    if exact_path && meta_num_is_positional {
                        None
                    } else {
                        meta.and_then(|m| m.number.as_deref())
                    },
                    if exact_path {
                        crate::release::parse_volume(&book.name)
                            .unwrap_or(book.number)
                    } else {
                        book.number
                    },
                    context,
                );
                if unit
                    != if is_volume {
                        crate::release::ReleaseUnit::Volume
                    } else {
                        crate::release::ReleaseUnit::Chapter
                    }
                {
                    continue;
                }
                if is_volume
                    && crate::release::parse_volume(&book.name).is_none()
                    && meta
                        .and_then(|m| m.title.as_deref())
                        .and_then(crate::release::parse_volume)
                        .is_none()
                    && meta
                        .and_then(|m| m.number.as_deref())
                        .and_then(|v| v.parse::<f64>().ok())
                        .is_none()
                {
                    continue;
                }
                let Some(n) = n else {
                    continue;
                };
                if (n - number).abs() >= 0.001 {
                    continue;
                }
                if let Some(meta_num) = meta
                    .and_then(|m| m.number.as_deref())
                    .and_then(|v| v.parse::<f64>().ok())
                {
                    let is_conflict = (meta_num - n).abs() >= 0.001;
                    let is_ignorable_positional = exact_path && (meta_num - book.number).abs() < 0.001;
                    if is_conflict && !is_ignorable_positional {
                        return Err(AppError::bad_request("Conflicting Komga release numbering"));
                    }
                }
                match path {
                    Some(Ok(p)) if p == canonical => matched.push(book),
                    Some(_) => continue, // A reported path is stronger than number evidence; never override a conflict.
                    None if known_series == Some(series.id.as_str()) => matched.push(book),
                    None => continue,
                }
            }
        }
        match matched.len() {
            0 => Ok(None),
            1 => Ok(matched.pop()),
            _ => Err(AppError::bad_request(
                "Ambiguous Komga books; metadata needs review",
            )),
        }
    }

    /// Verifies whether a specific canonical release (Volume N or Chapter N) of a series
    /// has been indexed and is visible in Komga.
    pub async fn verify_release_indexed(
        &self,
        series_title: &str,
        library_id: Option<&str>,
        is_volume: bool,
        release_number: f64,
    ) -> Result<bool> {
        let trimmed_title = series_title.trim();

        let series_candidates = match self.search_series(trimmed_title, library_id).await {
            Ok(s) => s,
            Err(e) => return Err(e),
        };

        let matched_series = match find_matching_komga_series(&series_candidates, trimmed_title, None) {
            Some((s, _)) => s,
            None => return Ok(false), // Series folder not yet indexed by Komga
        };

        let books = match self.get_books_in_series(&matched_series.id).await {
            Ok(b) => b,
            Err(e) => return Err(e),
        };

        let series_context = crate::release::determine_series_context(books.iter().map(|b| {
            (
                b.name.as_str(),
                b.metadata.as_ref().and_then(|m| m.title.as_deref()),
            )
        }));

        for b in &books {
            let meta_title = b.metadata.as_ref().and_then(|m| m.title.as_deref());
            let meta_num = b.metadata.as_ref().and_then(|m| m.number.as_deref());

            let (unit, num_opt) = crate::release::classify_komga_book(
                &b.name,
                meta_title,
                meta_num,
                b.number,
                series_context,
            );

            let matched = if is_volume {
                if unit == crate::release::ReleaseUnit::Volume {
                    let vol = num_opt
                        .or_else(|| {
                            b.metadata.as_ref().and_then(|m| {
                                m.number_sort.or_else(|| {
                                    m.number.as_deref().and_then(|n| n.parse::<f64>().ok())
                                })
                            })
                        })
                        .unwrap_or(b.number);
                    (vol - release_number).abs() < 0.001
                } else {
                    false
                }
            } else {
                if unit == crate::release::ReleaseUnit::Chapter {
                    let ch = num_opt
                        .or_else(|| {
                            b.metadata.as_ref().and_then(|m| {
                                m.number_sort.or_else(|| {
                                    m.number.as_deref().and_then(|n| n.parse::<f64>().ok())
                                })
                            })
                        })
                        .unwrap_or(b.number);
                    (ch - release_number).abs() < 0.001
                } else {
                    false
                }
            };

            if matched {
                return Ok(true);
            }
        }

        Ok(false)
    }
}

/// Helper to extract the base series title and optional edition from a Komga series title.
/// For example:
/// - "BLAME! (master Edition)" -> ("BLAME!", Some("master"))
/// - "Berserk (Deluxe Edition)" -> ("Berserk", Some("deluxe"))
/// - "Monster [The Perfect Edition]" -> ("Monster", Some("perfect"))
/// - "Attack on Titan (Colossal Edition)" -> ("Attack on Titan", Some("colossal"))
/// - "Chobits" -> ("Chobits", None)
pub fn extract_base_title_and_edition(name: &str) -> (String, Option<String>) {
    let trimmed = name.trim();
    // 1. Check parenthetical or bracketed suffix: ( ... ) or [ ... ]
    if let Some(open_idx) = trimmed.rfind('(').or_else(|| trimmed.rfind('[')) {
        if let Some(close_idx) = trimmed.rfind(')').or_else(|| trimmed.rfind(']')) {
            if close_idx > open_idx {
                let inside = trimmed[open_idx + 1..close_idx].trim();
                let base = trimmed[..open_idx].trim();
                if let Some(ed) = crate::acquisition::edition::edition_from_title(inside) {
                    return (base.to_string(), Some(ed));
                }
                let inside_lower = inside.to_ascii_lowercase();
                if inside_lower.contains("edition")
                    || inside_lower.contains("omnibus")
                    || inside_lower.contains("deluxe")
                    || inside_lower.contains("master")
                    || inside_lower.contains("colossal")
                {
                    let cleaned = crate::acquisition::edition::clean_edition(Some(inside));
                    return (
                        base.to_string(),
                        cleaned.or_else(|| crate::acquisition::edition::edition_from_title(&inside_lower)),
                    );
                }
            }
        }
    }

    // 2. Check title ending with edition keywords directly: e.g. "BLAME! Master Edition"
    if let Some(ed) = crate::acquisition::edition::edition_from_title(trimmed) {
        let lower = trimmed.to_ascii_lowercase();
        for marker in [
            "master edition",
            "deluxe edition",
            "collector edition",
            "collectors edition",
            "perfect edition",
            "colossal edition",
            "omnibus",
        ] {
            if let Some(idx) = lower.rfind(marker) {
                let base = trimmed[..idx]
                    .trim()
                    .trim_end_matches(['-', ':', ';', ',', '(', '['])
                    .trim();
                if !base.is_empty() {
                    return (base.to_string(), Some(ed.clone()));
                }
            }
        }
        return (trimmed.to_string(), Some(ed));
    }

    (trimmed.to_string(), None)
}

/// Robust series matching against Komga series candidates, handling exact titles,
/// edition suffixes (e.g. "BLAME! (master Edition)" -> "BLAME!"), and multi-edition resolution.
pub fn find_matching_komga_series<'a>(
    candidates: &'a [KomgaSeries],
    target_title: &str,
    target_edition: Option<&str>,
) -> Option<(&'a KomgaSeries, Option<String>)> {
    let wanted_norm = crate::pipeline::mangabaka::normalize_title(target_title);
    let requested_ed = target_edition
        .map(crate::acquisition::edition::normalize_edition)
        .filter(|e| !e.is_empty() && e != "standard");

    let mut exact_matches = Vec::new();
    let mut edition_matches = Vec::new();

    for s in candidates {
        let s_norm = crate::pipeline::mangabaka::normalize_title(&s.name);
        if s_norm == wanted_norm || s.name.eq_ignore_ascii_case(target_title) {
            let ed = crate::acquisition::edition::edition_from_title(&s.name);
            exact_matches.push((s, ed));
            continue;
        }

        let (base, ed_opt) = extract_base_title_and_edition(&s.name);
        let base_norm = crate::pipeline::mangabaka::normalize_title(&base);
        if base_norm == wanted_norm || base.eq_ignore_ascii_case(target_title) {
            edition_matches.push((s, ed_opt));
        }
    }

    // Disambiguation:
    // 1. If a specific edition was requested (e.g. "master" or "deluxe"):
    if let Some(ref req_ed) = requested_ed {
        let matching: Vec<_> = exact_matches
            .iter()
            .chain(edition_matches.iter())
            .filter(|(_, ed)| ed.as_deref() == Some(req_ed.as_str()))
            .collect();
        if matching.len() == 1 {
            return Some((matching[0].0, matching[0].1.clone()));
        }
        return None; // An explicit edition must match uniquely.
    }

    // 2. If standard or no edition requested:
    let standard_exact: Vec<_> = exact_matches
        .iter()
        .filter(|(_, ed)| ed.is_none() || ed.as_deref() == Some("standard"))
        .collect();

    if standard_exact.len() == 1 {
        return Some((standard_exact[0].0, standard_exact[0].1.clone()));
    }
    if standard_exact.len() > 1 {
        return None; // Ambiguous: multiple exact matches in Komga across libraries
    }

    if exact_matches.len() == 1 {
        return Some((exact_matches[0].0, exact_matches[0].1.clone()));
    }
    if exact_matches.len() > 1 {
        return None; // Ambiguous
    }

    // 3. If only edition-qualified matches exist (e.g. "BLAME! (master Edition)"):
    if edition_matches.len() == 1 {
        let (s, ed) = &edition_matches[0];
        return Some((*s, ed.clone()));
    }


    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inventory_keeps_book_and_series_metadata_separate() {
        let fixture = serde_json::json!({
            "id": "a", "libraryId": "en", "name": "Folder", "booksCount": 2,
            "metadata": {"title": "Display", "genres": ["action", "Action"]},
            "booksMetadata": {"summary": "Volume 1", "authors": [{"name":"Writer"},{"name":"Writer"}]}
        });
        let parse = || serde_json::from_value::<InventorySeries>(fixture.clone()).unwrap();
        assert!(parse().display("zh").is_none());
        let row = parse().display("en").unwrap();
        assert_eq!(row["title"], "Display");
        assert!(row["metadata"]["summary"].is_null());
        assert_eq!(row["metadata"]["hasBookSummary"], true);
        assert_eq!(row["metadata"]["genres"], serde_json::json!(["Action"]));
        assert_eq!(row["metadata"]["creators"], serde_json::json!(["Writer"]));
        let mut removed = parse();
        removed.deleted = true;
        assert!(removed.display("en").is_none());
    }

    #[tokio::test]
    async fn publication_requires_matching_path_even_when_number_and_series_match() {
        use axum::{routing::get, Json, Router};
        use serde_json::json;

        let root = std::env::temp_dir().join(format!("mango-path-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        for name in ["Title v03.cbz", "Other v03.cbz"] {
            std::fs::write(root.join(name), b"fixture").unwrap();
        }
        let app = Router::new()
            .route("/api/v1/libraries", get(|| async {
                Json(json!([{"id":"en","name":"English","root":"/books"}]))
            }))
            .route("/api/v1/series", get(|| async {
                Json(json!({"content":[{"id":"s","libraryId":"en","name":"Title"}],"last":true}))
            }))
            .route("/api/v1/series/s/books", get(|| async {
                Json(json!({"content":[{"id":"b","libraryId":"en","seriesId":"s",
                    "name":"Title v03.cbz","number":3,"url":"/books/Title v03.cbz"}],"last":true}))
            }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let client = KomgaClient::new(Client::new(), Some(format!("http://{addr}")), None);
        for (name, expected) in [("Other v03.cbz", false), ("Title v03.cbz", true)] {
            let book = client.resolve_published_book(
                "Title", "en", &root.join(name), &root, Some("s"), true, 3.0,
            ).await.unwrap();
            assert_eq!(book.is_some(), expected);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn maintenance_queries_follow_all_komga_pages() {
        use axum::{extract::Query, routing::get, Json, Router};
        use serde_json::json;
        let app=Router::new().route("/api/v1/series",get(|Query(q): Query<std::collections::HashMap<String,String>>|async move {
            let page=q.get("page").unwrap().parse::<usize>().unwrap();
            Json(json!({"content":[{"id":format!("s{page}"),"name":"Title","libraryId":"en","booksCount":1}],"totalPages":2,"last":page==1}))
        })).route("/api/v1/series/s0/books",get(|Query(q): Query<std::collections::HashMap<String,String>>|async move {
            let page=q.get("page").unwrap().parse::<usize>().unwrap();
            Json(json!({"content":[{"id":format!("b{page}"),"seriesId":"s0","name":"Book","number":1}],"totalPages":2,"last":page==1}))
        }));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let client = KomgaClient::new(Client::new(), Some(format!("http://{addr}")), None);
        assert_eq!(client.list_series(Some("en")).await.unwrap().len(), 2);
        assert_eq!(client.get_books_in_series("s0").await.unwrap().len(), 2);
    }

    #[test]
    fn komga_client_url_formatting() {
        let client = KomgaClient::new(
            Client::new(),
            Some("http://localhost:25600/".into()),
            Some("secret".into()),
        );
        let req = client
            .request_builder(reqwest::Method::GET, "/api/v1/libraries")
            .build()
            .unwrap();
        assert_eq!(
            req.url().as_str(),
            "http://localhost:25600/api/v1/libraries"
        );
        assert_eq!(req.headers().get("X-API-Key").unwrap(), "secret");
        assert_eq!(req.headers().get("X-Auth-Token").unwrap(), "secret");
    }

    #[tokio::test]
    async fn komga_client_mock_api_tests() {
        use axum::{
            Json, Router,
            http::{HeaderMap, StatusCode},
            response::IntoResponse,
            routing::{get, post},
        };
        use serde_json::json;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let scan_triggered = Arc::new(AtomicBool::new(false));
        let scan_flag = scan_triggered.clone();

        let app = Router::new()
            .route(
                "/api/v1/libraries",
                get(|headers: HeaderMap| async move {
                    match headers.get("X-API-Key").and_then(|v| v.to_str().ok()) {
                        Some("test-token") => (
                            StatusCode::OK,
                            Json(json!([
                                {
                                    "id": "lib-en",
                                    "name": "Manga English",
                                    "root": "/data/manga",
                                    "unavailable": false
                                },
                                {
                                    "id": "lib-zh",
                                    "name": "Manga Chinese",
                                    "root": "/data/manga-chinese",
                                    "unavailable": false
                                }
                            ])),
                        )
                            .into_response(),
                        Some("forbidden-token") => (
                            StatusCode::FORBIDDEN,
                            Json(json!({ "message": "Forbidden access" })),
                        )
                            .into_response(),
                        _ => (
                            StatusCode::UNAUTHORIZED,
                            Json(json!({ "message": "Authentication required" })),
                        )
                            .into_response(),
                    }
                }),
            )
            .route(
                "/api/v1/libraries/lib-en/scan",
                post({
                    let scan_flag = scan_flag.clone();
                    move || {
                        let scan_flag = scan_flag.clone();
                        async move {
                            scan_flag.store(true, Ordering::SeqCst);
                            StatusCode::NO_CONTENT
                        }
                    }
                }),
            )
            .route(
                "/api/v1/series",
                get(|| async {
                    Json(json!({
                        "content": [
                            {
                                "id": "series-100",
                                "name": "Blue Lock",
                                "libraryId": "lib-en",
                                "booksCount": 10
                            }
                        ]
                    }))
                }),
            )
            .route(
                "/api/v1/series/series-100/books",
                get(|| async {
                    Json(json!({
                        "content": [
                            {
                                "id": "book-1",
                                "seriesId": "series-100",
                                "name": "Blue Lock v01",
                                "number": 1.0,
                                "metadata": {
                                    "title": "Blue Lock v01",
                                    "number": "1",
                                    "numberSort": 1.0
                                }
                            }
                        ]
                    }))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let base_url = format!("http://127.0.0.1:{port}");

        // 1. Valid API key + 200 validation
        let valid_client = KomgaClient::new(
            Client::new(),
            Some(base_url.clone()),
            Some("test-token".into()),
        );
        let conn_res = valid_client.test_connection().await;
        assert!(conn_res.is_ok());
        assert_eq!(
            conn_res.unwrap(),
            "Successfully connected to Komga (2 libraries accessible)"
        );
        assert!(
            !scan_triggered.load(Ordering::SeqCst),
            "Validation must NEVER trigger scan"
        );

        // 2. Missing credentials + 401
        let no_auth_client = KomgaClient::new(Client::new(), Some(base_url.clone()), None);
        let err_no_auth = no_auth_client.test_connection().await.unwrap_err();
        assert_eq!(err_no_auth.status, 401);
        assert_eq!(err_no_auth.code, "komga_unauthorized");

        // 3. Invalid credentials + 401
        let invalid_client = KomgaClient::new(
            Client::new(),
            Some(base_url.clone()),
            Some("wrong-key".into()),
        );
        let err_invalid = invalid_client.test_connection().await.unwrap_err();
        assert_eq!(err_invalid.status, 401);
        assert_eq!(err_invalid.code, "komga_unauthorized");

        // 4. Forbidden + 403
        let forbidden_client = KomgaClient::new(
            Client::new(),
            Some(base_url.clone()),
            Some("forbidden-token".into()),
        );
        let err_forbidden = forbidden_client.test_connection().await.unwrap_err();
        assert_eq!(err_forbidden.status, 403);
        assert_eq!(err_forbidden.code, "komga_forbidden");

        // 5. Unsupported / 404 behavior (must not report as invalid credentials)
        let not_found_client = KomgaClient::new(
            Client::new(),
            Some(format!("{base_url}/invalid-subpath")),
            Some("test-token".into()),
        );
        let err_not_found = not_found_client.test_connection().await.unwrap_err();
        assert_eq!(err_not_found.status, 404);
        assert_eq!(err_not_found.code, "komga_not_found");
        assert_ne!(err_not_found.code, "komga_unauthorized");

        // 6. Network failure / offline port
        let dead_client = KomgaClient::new(
            Client::new(),
            Some("http://127.0.0.1:1".into()),
            Some("test-token".into()),
        );
        let err_dead = dead_client.test_connection().await.unwrap_err();
        assert_eq!(err_dead.status, 502);
        assert_eq!(err_dead.code, "komga_offline");

        // 7. Verify functional API behavior (libraries, series, books, scan)
        let libs = valid_client.list_libraries().await.unwrap();
        assert_eq!(libs.len(), 2);
        assert_eq!(libs[0].id, "lib-en");
        assert_eq!(libs[0].name, "Manga English");
        assert_eq!(libs[1].id, "lib-zh");
        assert_eq!(libs[1].name, "Manga Chinese");

        let series = valid_client
            .search_series("Blue Lock", Some("lib-en"))
            .await
            .unwrap();
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].id, "series-100");

        let books = valid_client
            .get_books_in_series("series-100")
            .await
            .unwrap();
        assert_eq!(books.len(), 1);
        assert_eq!(books[0].name, "Blue Lock v01");
        assert_eq!(books[0].number, 1.0);

        assert!(valid_client.trigger_scan(Some("lib-en")).await.is_ok());
        assert!(
            scan_triggered.load(Ordering::SeqCst),
            "Targeted scan must fire"
        );
    }

    #[tokio::test]
    async fn test_volume_ownership_verification_checks_exact_volume() {
        use axum::{Json, Router, routing::get};
        use serde_json::json;

        let app = Router::new()
            .route(
                "/api/v1/series",
                get(|| async {
                    Json(json!({
                        "content": [
                            {
                                "id": "series-blue-lock",
                                "name": "Blue Lock",
                                "libraryId": "lib-en",
                                "booksCount": 2
                            }
                        ]
                    }))
                }),
            )
            .route(
                "/api/v1/series/series-blue-lock/books",
                get(|| async {
                    Json(json!({
                        "content": [
                            {
                                "id": "book-v1",
                                "seriesId": "series-blue-lock",
                                "name": "Blue Lock v01",
                                "number": 1.0,
                                "metadata": {
                                    "title": "Blue Lock v01",
                                    "number": "1",
                                    "numberSort": 1.0
                                }
                            },
                            {
                                "id": "book-v2",
                                "seriesId": "series-blue-lock",
                                "name": "Blue Lock v02",
                                "number": 2.0,
                                "metadata": {
                                    "title": "Blue Lock v02",
                                    "number": "2",
                                    "numberSort": 2.0
                                }
                            }
                        ]
                    }))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let client = KomgaClient::new(
            Client::new(),
            Some(format!("http://127.0.0.1:{port}")),
            Some("key".into()),
        );

        // Exact volume 1 exists
        assert!(
            client
                .verify_release_indexed("Blue Lock", Some("lib-en"), true, 1.0)
                .await
                .unwrap()
        );
        // Exact volume 2 exists
        assert!(
            client
                .verify_release_indexed("Blue Lock", Some("lib-en"), true, 2.0)
                .await
                .unwrap()
        );
        // Volume 3 does NOT exist
        assert!(
            !client
                .verify_release_indexed("Blue Lock", Some("lib-en"), true, 3.0)
                .await
                .unwrap()
        );
        // Volume 1.5 does NOT exist
        assert!(
            !client
                .verify_release_indexed("Blue Lock", Some("lib-en"), true, 1.5)
                .await
                .unwrap()
        );
        // Chapter 1 does NOT match Volume 1 (unit mismatch)
        assert!(
            !client
                .verify_release_indexed("Blue Lock", Some("lib-en"), false, 1.0)
                .await
                .unwrap()
        );
        // Other series does NOT exist
        assert!(
            !client
                .verify_release_indexed("Chainsaw Man", Some("lib-en"), true, 1.0)
                .await
                .unwrap()
        );
    }

    #[tokio::test]
    async fn test_chapter_ownership_verification_checks_exact_chapter() {
        use axum::{Json, Router, routing::get};
        use serde_json::json;

        let app = Router::new()
            .route(
                "/api/v1/series",
                get(|| async {
                    Json(json!({
                        "content": [
                            {
                                "id": "series-dandadan",
                                "name": "Dandadan",
                                "libraryId": "lib-en",
                                "booksCount": 1
                            }
                        ]
                    }))
                }),
            )
            .route(
                "/api/v1/series/series-dandadan/books",
                get(|| async {
                    Json(json!({
                        "content": [
                            {
                                "id": "book-c10",
                                "seriesId": "series-dandadan",
                                "name": "Dandadan ch010",
                                "number": 10.0,
                                "metadata": {
                                    "title": "Dandadan ch010",
                                    "number": "10",
                                    "numberSort": 10.0
                                }
                            }
                        ]
                    }))
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        let client = KomgaClient::new(
            Client::new(),
            Some(format!("http://127.0.0.1:{port}")),
            Some("key".into()),
        );

        // Exact chapter 10 exists
        assert!(
            client
                .verify_release_indexed("Dandadan", Some("lib-en"), false, 10.0)
                .await
                .unwrap()
        );
        // Chapter 11 does NOT exist
        assert!(
            !client
                .verify_release_indexed("Dandadan", Some("lib-en"), false, 11.0)
                .await
                .unwrap()
        );
        // Chapter 9 does NOT exist
        assert!(
            !client
                .verify_release_indexed("Dandadan", Some("lib-en"), false, 9.0)
                .await
                .unwrap()
        );
        // Volume 10 does NOT match Chapter 10 (unit mismatch)
        assert!(
            !client
                .verify_release_indexed("Dandadan", Some("lib-en"), true, 10.0)
                .await
                .unwrap()
        );
    }

    #[test]
    fn test_find_matching_komga_series_with_edition_suffix() {
        let candidates = vec![
            KomgaSeries {
                id: "k-blame".into(),
                name: "BLAME! (master Edition)".into(),
                library_id: "lib-1".into(),
                books_count: 6,
            },
            KomgaSeries {
                id: "k-berserk-std".into(),
                name: "Berserk".into(),
                library_id: "lib-1".into(),
                books_count: 41,
            },
            KomgaSeries {
                id: "k-berserk-deluxe".into(),
                name: "Berserk (Deluxe Edition)".into(),
                library_id: "lib-1".into(),
                books_count: 14,
            },
            KomgaSeries {
                id: "k-gluttony".into(),
                name: "Berserk of Gluttony".into(),
                library_id: "lib-1".into(),
                books_count: 10,
            },
            KomgaSeries {
                id: "k-aot-jh".into(),
                name: "Attack on Titan: Junior High".into(),
                library_id: "lib-1".into(),
                books_count: 5,
            },
        ];

        // 1. BLAME! matches BLAME! (master Edition) and identifies "master" edition
        let blame_match = find_matching_komga_series(&candidates, "BLAME!", None);
        assert!(blame_match.is_some());
        let (series, ed) = blame_match.unwrap();
        assert_eq!(series.id, "k-blame");
        assert_eq!(ed.as_deref(), Some("master"));

        assert!(find_matching_komga_series(&candidates, "Berserk", Some("master")).is_none());

        // 2. Berserk standard matches standard
        let berserk_std = find_matching_komga_series(&candidates, "Berserk", None);
        assert!(berserk_std.is_some());
        assert_eq!(berserk_std.unwrap().0.id, "k-berserk-std");

        // 3. Berserk deluxe requested matches deluxe
        let berserk_deluxe = find_matching_komga_series(&candidates, "Berserk", Some("deluxe"));
        assert!(berserk_deluxe.is_some());
        assert_eq!(berserk_deluxe.unwrap().0.id, "k-berserk-deluxe");

        // 4. "Berserk of Gluttony" is NOT matched when searching for "Berserk"
        let gluttony_check = find_matching_komga_series(&candidates[3..], "Berserk", None);
        assert!(gluttony_check.is_none());

        // 5. Spinoff "Attack on Titan: Junior High" is NOT matched when searching for "Attack on Titan"
        let aot_check = find_matching_komga_series(&candidates, "Attack on Titan", None);
        assert!(aot_check.is_none());
    }
}
