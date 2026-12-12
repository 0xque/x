//! Local search over executable descriptors. Match rank is independent of
//! what happens to be installed and never grants an action permission.

use std::collections::BTreeSet;

use super::{Capability, all};

pub fn categories() -> Vec<&'static str> {
    all()
        .iter()
        .map(|entry| entry.category)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn normalize(text: &str) -> String {
    text.split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|term| !term.is_empty())
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn search(query: &str) -> Vec<&'static Capability> {
    search_in_category(query, None)
}

pub fn search_in_category(query: &str, category: Option<&str>) -> Vec<&'static Capability> {
    let query = query.trim();
    let normalized = normalize(query);
    let entries = all().iter().copied().filter(|entry| {
        category.is_none_or(|category| entry.category.eq_ignore_ascii_case(category))
    });
    if query.is_empty() {
        return entries.collect();
    }
    if normalized.is_empty() {
        return Vec::new();
    }

    let mut ranked: Vec<_> = entries
        .filter_map(|entry| rank(entry, query, &normalized).map(|rank| (rank, entry)))
        .collect();
    ranked.sort_unstable_by_key(|(rank, entry)| (*rank, entry.id));
    ranked.into_iter().map(|(_, entry)| entry).collect()
}

fn rank(entry: &Capability, query: &str, normalized: &str) -> Option<(u8, usize)> {
    if entry.id.eq_ignore_ascii_case(query) {
        return Some((0, 0));
    }
    let title = normalize(entry.title);
    let example = normalize(entry.example);
    if normalized == title || normalized == example {
        return Some((1, 0));
    }
    let id = normalize(entry.id);
    let category = normalize(entry.category);
    let description = normalize(entry.description);
    let fields = [&title, &id, &example, &category, &description];
    let mut score = 0;
    for term in normalized.split_whitespace() {
        let best = fields
            .iter()
            .enumerate()
            .filter_map(|(index, field)| {
                let words = field.split_whitespace();
                if words.clone().any(|word| word == term) {
                    Some(index * 3)
                } else if words.clone().any(|word| word.starts_with(term)) {
                    Some(index * 3 + 1)
                } else if field.contains(term) {
                    Some(index * 3 + 2)
                } else {
                    None
                }
            })
            .min()?;
        score += best;
    }
    Some((2, score))
}

impl super::Verification {
    pub fn evidence_label(self) -> &'static str {
        match self {
            Self::DispatchOnly => "Dispatch receipt",
            Self::NativeReadback => "Native state readback",
            Self::SystemReadback => "System state readback",
            Self::ClipboardReadback => "Clipboard readback",
            Self::OwnedFileWrite => "Readback of the written file",
            Self::Observation => "Observation",
            Self::DeliveryOnly => "Delivery receipt",
            Self::RemoteReadback => "Remote state readback",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_ids_titles_and_examples_lead_ranked_search() {
        for (query, id) in [
            ("window.resize", "window.resize"),
            ("CHECKSUM DOCUMENT", "files.checksum_document"),
            ("list elapsed timers", "timer.inbox"),
            (
                "snooze reminder tea until 2027-01-20 19:30 +05:30",
                "reminder.snooze",
            ),
        ] {
            assert_eq!(
                search(query).first().map(|entry| entry.id),
                Some(id),
                "{query}"
            );
        }
        assert!(
            search("document SHA 256")
                .iter()
                .any(|entry| entry.id == "files.verify_document")
        );
        assert!(search(".. /").is_empty());
    }

    #[test]
    fn categories_are_generated_and_filter_ranked_matches() {
        let categories = categories();
        assert!(categories.windows(2).all(|pair| pair[0] < pair[1]));
        for category in categories {
            let entries = search_in_category("", Some(category));
            assert!(!entries.is_empty());
            assert!(entries.iter().all(|entry| entry.category == category));
        }
        assert_eq!(search_in_category("browser tab", Some("BROWSER")).len(), 3);
        assert!(search_in_category("browser tab", Some("Files")).is_empty());
    }

    #[test]
    fn unavailable_descriptors_keep_the_reason_and_evidence_contract() {
        let item = super::super::by_id("files.compare_documents").unwrap();
        let detail = item.detail_with(&super::super::Availability {
            state: super::super::AvailabilityState::Unavailable,
            reason: "missing scoped file descriptor support in this fixture".into(),
        });
        assert!(detail.contains("Availability: Unavailable"));
        assert!(detail.contains("missing scoped file descriptor support"));
        assert!(detail.contains("Evidence: Observation"));
        assert!(!detail.contains("Confirmed"));
    }
}
