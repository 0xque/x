//! Standalone local document grammar. Quoted names stay literal.

use crate::documents::{Command, Document, Folder, Root};

use super::{sequence, strip_wake_word};

const PREFIXES: &[&str] = &[
    "list documents",
    "checksum document",
    "verify document",
    "compare document",
];

pub(crate) fn is_request(text: &str) -> bool {
    is_prefixed_request(text, PREFIXES)
}

pub(super) fn is_prefixed_request(text: &str, prefixes: &[&str]) -> bool {
    let text = strip_wake_word(text);
    let starts = |clause: &str| {
        let lower = sequence::imperative(clause).to_ascii_lowercase();
        prefixes.iter().any(|prefix| {
            lower == *prefix
                || lower
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with(' ') || matches!(rest, "." | "!" | "?"))
        })
    };
    starts(&text)
        || sequence::decision_steps(&text).map_or_else(
            || {
                let lower = text.to_ascii_lowercase();
                prefixes.iter().any(|prefix| lower.contains(prefix))
            },
            |clauses| clauses.iter().any(|clause| starts(clause)),
        )
}

pub(super) fn parse(text: &str) -> Option<Command> {
    let text = sequence::imperative(text.trim().trim_end_matches(['.', '!', '?', ' ']));
    let command = if let Some(text) = strip(text, "list documents in ") {
        Command::List {
            folder: folder(text)?,
        }
    } else if let Some(text) = strip(text, "checksum document ") {
        Command::Checksum {
            file: document(text)?,
        }
    } else if let Some(text) = strip(text, "verify document ") {
        let (file, expected) = split(text, " against sha-256 ")?;
        Command::Verify {
            file: document(file)?,
            expected: expected.trim().into(),
        }
    } else if let Some(text) = strip(text, "compare document folders ") {
        let (left, right) = split(text, " with ")?;
        Command::CompareFolders {
            left: folder(left)?,
            right: folder(right)?,
        }
    } else {
        let text = strip(text, "compare document ")?;
        let (left, right) = split(text, " with ")?;
        Command::Compare {
            left: document(left)?,
            right: document(right)?,
        }
    };
    command.validate().ok()?;
    Some(command)
}

pub(super) fn strip<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

pub(super) fn split<'a>(text: &'a str, delimiter: &str) -> Option<(&'a str, &'a str)> {
    let at = sequence::last_unquoted_match(&text.to_ascii_lowercase(), delimiter)?;
    Some((&text[..at], &text[at + delimiter.len()..]))
}

pub(super) fn quoted(text: &str) -> Option<String> {
    let text = text.trim();
    if !text.starts_with(['"', '“']) {
        return None;
    }
    sequence::literal(text).map(str::to_owned)
}

fn folder(text: &str) -> Option<Folder> {
    let (root, child) = match split(text, " folder ") {
        Some((root, child)) => (root, Some(quoted(child)?)),
        None => (text, None),
    };
    let root = match root.trim().to_ascii_lowercase().as_str() {
        "downloads" => Root::Downloads,
        "documents" => Root::Documents,
        _ => return None,
    };
    Some(Folder { root, child })
}

fn document(text: &str) -> Option<Document> {
    let (name, scope) = split(text, " in ")?;
    Some(Document {
        name: quoted(name)?,
        folder: folder(scope)?,
    })
}
