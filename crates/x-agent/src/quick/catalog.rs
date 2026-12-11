//! Explicit Quick catalog queries stay local and produce read-only targets.

use super::{Hit, MAX_RESULTS, Target};
use crate::capabilities;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CatalogPage {
    pub hits: Vec<Hit>,
    pub index: usize,
    pub first: usize,
    pub total: usize,
    pub last: usize,
}

fn query_tail(query: &str) -> Option<&str> {
    let query = query.trim();
    let prefix = query.split_whitespace().next()?;
    ["command", "capability", "catalog"]
        .iter()
        .any(|alias| prefix.eq_ignore_ascii_case(alias))
        .then(|| query[prefix.len()..].trim())
}

pub fn is_catalog_query(query: &str) -> bool {
    query_tail(query).is_some()
}

pub fn catalog_page(query: &str, wanted_page: usize) -> Option<CatalogPage> {
    let tail = query_tail(query)?;
    if tail.is_empty() {
        let categories = capabilities::categories();
        return Some(page(categories, wanted_page, |category| Hit {
            title: category.into(),
            detail: format!(
                "{} registered commands",
                capabilities::search_in_category("", Some(category)).len()
            ),
            target: Target::CatalogCategory(category),
        }));
    }

    let prefix = tail.split_whitespace().next()?;
    let (category, search) = match prefix.split_once(':') {
        Some((tag, category)) if tag.eq_ignore_ascii_case("category") => {
            (Some(category), tail[prefix.len()..].trim())
        }
        _ => (None, tail),
    };
    Some(page(
        capabilities::search_in_category(search, category),
        wanted_page,
        |entry| {
            let availability = entry.availability();
            Hit {
                title: entry.title.into(),
                detail: format!("{} · {}", entry.id, availability.state.label()),
                target: Target::CatalogCommand(entry.id),
            }
        },
    ))
}

fn page<T>(items: Vec<T>, wanted: usize, describe: impl Fn(T) -> Hit) -> CatalogPage {
    let total = items.len();
    let last = total.saturating_sub(1) / MAX_RESULTS;
    let index = wanted.min(last);
    let first = index * MAX_RESULTS;
    let hits = items
        .into_iter()
        .skip(first)
        .take(MAX_RESULTS)
        .map(describe)
        .collect();
    CatalogPage {
        hits,
        index,
        first,
        total,
        last,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_and_command_is_reachable_across_bounded_pages() {
        let categories = capabilities::categories();
        let first = catalog_page("CaTaLoG", 0).unwrap();
        assert_eq!(first.total, categories.len());
        let mut collected = Vec::new();
        for index in 0..=first.last {
            let page = catalog_page("command", index).unwrap();
            assert!(page.hits.len() <= MAX_RESULTS);
            for hit in page.hits {
                assert_eq!(hit.target.phrase(), None);
                let Target::CatalogCategory(category) = hit.target else {
                    panic!("unexpected target: {:?}", hit.target);
                };
                collected.push(category);
                let query = format!("command category:{category}");
                let desc = capabilities::search_in_category("", Some(category));
                let mut shown = Vec::new();
                let last = catalog_page(&query, usize::MAX).unwrap().last;
                for index in 0..=last {
                    for entry in catalog_page(&query, index).unwrap().hits {
                        assert_eq!(entry.target.phrase(), None);
                        let Target::CatalogCommand(id) = entry.target else {
                            panic!("unexpected target: {:?}", entry.target);
                        };
                        shown.push(id);
                    }
                }
                assert_eq!(shown, desc.iter().map(|entry| entry.id).collect::<Vec<_>>());
            }
        }
        assert_eq!(collected, categories);
    }

    #[test]
    fn catalog_misses_never_fall_back_to_an_app_workflow_or_web_search() {
        for query in [
            "command unknown-action-xyz",
            "catalog category:unknown",
            "CAPABILITY category:Files bogus",
        ] {
            assert!(super::super::search(query, [("fixture".into(), query.into())]).is_empty());
        }
    }
}
