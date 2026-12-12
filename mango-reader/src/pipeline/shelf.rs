//! Read-only inventory. Never infer ownership from display numbering.
use super::komga::{KomgaBook, KomgaSeries};
use crate::error::{AppError, Result};
use crate::release::{classify_komga_book, determine_series_context, ReleaseUnit};
use serde_json::{json, Value};
use std::collections::HashMap;

pub(crate) fn classified_units(
    books: &[KomgaBook],
) -> impl Iterator<Item = (ReleaseUnit, Option<f64>)> + '_ {
    let context = determine_series_context(books.iter().map(|b| {
        (
            b.name.as_str(),
            b.metadata.as_ref().and_then(|m| m.title.as_deref()),
        )
    }));
    books.iter().map(move |b| {
        let meta = b.metadata.as_ref();
        classify_komga_book(
            &b.name,
            meta.and_then(|m| m.title.as_deref()),
            meta.and_then(|m| m.number.as_deref()),
            b.number,
            context,
        )
    })
}

pub fn books(series: KomgaSeries, books: Vec<KomgaBook>) -> Result<Value> {
    if books.iter().any(|b| {
        b.series_id != series.id || b.library_id.as_deref() != Some(series.library_id.as_str())
    }) {
        return Err(AppError::conflict(
            "Komga returned books from a different series or library.",
        ));
    }
    let mut counts = HashMap::new();
    let mut units = HashMap::new();
    for (b, (kind, number)) in books.iter().zip(classified_units(&books)) {
        if let Some(n) = number {
            *counts.entry((kind as u8, n.to_bits())).or_insert(0usize) += 1;
        }
        units.insert(b.id.clone(), (kind, number));
    }
    if units.len() != books.len() || books.len() as i64 != series.books_count {
        return Err(AppError::conflict(
            "Komga inventory changed. Refresh the library and try again.",
        ));
    }
    let library = series.library_id.clone();
    let report =
        super::naming_audit::generate_naming_audit_report(&library, None, vec![(series, books)]);
    let rows = report.items.into_iter().map(|item| {
        let (kind, number) = units[&item.book_id];
        let duplicate = kind != ReleaseUnit::Unknown && number.is_some_and(|n| counts[&(kind as u8, n.to_bits())] > 1);
        json!({
            "id": item.book_id, "title": item.existing_title,
            "kind": kind, "number": number, "duplicate": duplicate,
            "naming": item.conformity,
            "suggestion": (!duplicate && item.is_safe && !item.is_already_canonical
                && kind != ReleaseUnit::Unknown && item.is_volume == (kind == ReleaseUnit::Volume))
                .then_some(item.proposed_title),
        })
    }).collect::<Vec<_>>();
    Ok(json!(rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separate_units_and_reject_inconsistent_inventory() {
        let series = KomgaSeries {
            id: "a".into(),
            library_id: "en".into(),
            name: "Example".into(),
            books_count: 2,
        };
        let book = |id: &str, name: &str| {
            serde_json::from_value::<KomgaBook>(json!({
                "id": id, "name": name, "number": 1, "seriesId": "a", "libraryId": "en"
            }))
            .unwrap()
        };
        let a = book("1", "Example Vol. 1");
        let b = book("2", "Example Chapter 1");
        let rows = books(series.clone(), vec![a.clone(), b.clone()]).unwrap();
        assert_eq!(rows[0]["kind"], "volume");
        assert_eq!(rows[1]["kind"], "chapter");
        assert_eq!(rows[0]["duplicate"], false);
        let pair = books(series.clone(), vec![a.clone(), book("3", "Example Vol. 1")]).unwrap();
        assert_eq!(pair[0]["duplicate"], true);
        assert!(books(series.clone(), vec![a.clone(), a.clone()]).is_err());
        let mut foreign = b;
        foreign.library_id = Some("other".into());
        assert!(books(series, vec![a, foreign]).is_err());
    }
}
