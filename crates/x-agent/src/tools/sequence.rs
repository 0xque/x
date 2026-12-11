//! Local command boundaries. Quoted content remains literal data, including words
//! that otherwise begin a desktop action. No quote or escape is shell syntax.

#[derive(Default)]
struct Quotes {
    end: Option<char>,
    escaped: bool,
}

fn closing(ch: char) -> Option<char> {
    match ch {
        '"' | '\'' => Some(ch),
        '“' => Some('”'),
        '‘' => Some('’'),
        _ => None,
    }
}

impl Quotes {
    fn observe(&mut self, ch: char, previous: Option<char>, next: Option<char>) {
        let apostrophe = matches!(ch, '\'' | '’')
            && previous.is_some_and(char::is_alphanumeric)
            && next.is_some_and(char::is_alphanumeric);
        if self.escaped {
            self.escaped = false;
        } else if self.end.is_some() && ch == '\\' {
            self.escaped = true;
        } else if self.end == Some(ch) && !apostrophe {
            self.end = None;
        } else if self.end.is_none() && !apostrophe {
            self.end = closing(ch);
        }
    }
}

/// Normalize command spacing without changing spaces inside a quoted payload.
pub(super) fn normalize(text: &str) -> String {
    let mut quotes = Quotes::default();
    let mut result = String::new();
    let mut space = false;
    let mut previous = None;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_whitespace() && quotes.end.is_none() {
            space = !result.is_empty();
        } else {
            if space {
                result.push(' ');
                space = false;
            }
            result.push(ch);
        }
        quotes.observe(ch, previous, chars.peek().copied());
        previous = Some(ch);
    }
    result
}

/// Remove exactly one complete enclosing quote pair; never trim the payload.
/// Text after the closing quote belongs to a later command, not this literal.
pub(crate) fn literal(text: &str) -> Option<&str> {
    let text = text.trim();
    let first = text.chars().next()?;
    if closing(first).is_none() {
        return Some(text);
    }
    let mut quotes = Quotes::default();
    let mut previous = None;
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        quotes.observe(ch, previous, chars.peek().map(|(_, ch)| *ch));
        if at > 0 && quotes.end.is_none() {
            return (at + ch.len_utf8() == text.len()).then_some(&text[first.len_utf8()..at]);
        }
        previous = Some(ch);
    }
    None
}

pub(crate) fn split_steps(text: &str) -> Option<Vec<String>> {
    split_with(text, |_, after| {
        [
            "open ",
            "launch ",
            "start ",
            "search ",
            "look up ",
            "type ",
            "write ",
            "switch to ",
            "return to the last workspace",
            "return to last workspace",
            "go back to the last workspace",
            "focus ",
            "move ",
            "maximize ",
            "float ",
            "center ",
            "centre ",
            "resize ",
            "tile ",
            "fullscreen ",
            "enter fullscreen ",
            "exit fullscreen ",
            "minimize ",
            "close ",
            "list ",
            "mute ",
            "unmute ",
            "volume ",
            "brightness ",
            "turn ",
            "take a screenshot",
            "take screenshot",
            "screenshot",
        ]
        .iter()
        .any(|verb| after.starts_with(verb))
    })
}

/// The choice planner must see unsupported later clauses too: a missing verb
/// from an allowlist must never turn a partial command into a complete plan.
/// Leading unquoted search/type payloads remain literal data. A closed quoted
/// payload has an explicit boundary and can be followed by another command.
pub(crate) fn decision_steps(text: &str) -> Option<Vec<String>> {
    split_with(text, |before, _| !unquoted_payload(before))
}

/// Only these wrappers are removed, at the beginning, for clause recognition.
/// The original text is retained in the request and in every literal payload.
pub(crate) fn imperative(text: &str) -> &str {
    let mut command = text.trim();
    for _ in 0..3 {
        let lower = command.to_ascii_lowercase();
        let Some(prefix) = [
            "please ",
            "could you ",
            "can you ",
            "would you ",
            "will you ",
        ]
        .iter()
        .find(|prefix| lower.starts_with(**prefix)) else {
            break;
        };
        command = command[prefix.len()..].trim_start();
    }
    command
}

/// Query markers inside a quoted payload are data, not new field boundaries.
pub(crate) fn last_unquoted_match(text: &str, marker: &str) -> Option<usize> {
    let mut quotes = Quotes::default();
    let mut previous = None;
    let mut found = None;
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        quotes.observe(ch, previous, chars.peek().map(|(_, ch)| *ch));
        if quotes.end.is_none() && text[at..].starts_with(marker) {
            found = Some(at);
        }
        previous = Some(ch);
    }
    found
}

fn unquoted_payload(text: &str) -> bool {
    let command = imperative(text);
    let lower = command.to_ascii_lowercase();
    let Some(prefix) = [
        "type ", "write ", "search ", "look up ", "lookup ", "find ", "google ",
    ]
    .iter()
    .find(|prefix| lower.starts_with(**prefix)) else {
        return false;
    };
    let mut payload = command[prefix.len()..].trim_start();
    if !matches!(*prefix, "type " | "write ") {
        let lower = payload.to_ascii_lowercase();
        if *prefix != "google "
            && let Some(site) = [
                "google ",
                "youtube ",
                "github ",
                "wikipedia ",
                "reddit ",
                "stackoverflow ",
            ]
            .iter()
            .find(|site| lower.starts_with(**site))
        {
            payload = payload[site.len()..].trim_start();
        }
        if payload.to_ascii_lowercase().starts_with("for ") {
            payload = payload[4..].trim_start();
        }
    }
    // Only an enclosing quote gives a payload an explicit end. A quote in
    // the middle of otherwise unquoted text does not change its meaning.
    payload
        .chars()
        .next()
        .is_none_or(|ch| closing(ch).is_none())
}

fn split_with(text: &str, split: impl Fn(&str, &str) -> bool) -> Option<Vec<String>> {
    let lower = text.to_ascii_lowercase();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut at = 0;
    let mut quotes = Quotes::default();
    let mut previous = None;
    while at < text.len() {
        let ch = text[at..].chars().next()?;
        quotes.observe(ch, previous, text[at + ch.len_utf8()..].chars().next());
        if quotes.end.is_none()
            && let Some(joiner) = [
                " and then ",
                " then ",
                " and ",
                " and then",
                " then",
                " and",
            ]
            .iter()
            .find(|joiner| {
                lower[at..].strip_prefix(**joiner).is_some_and(|after| {
                    (joiner.ends_with(' ') || after.is_empty()) && split(&text[start..at], after)
                })
            })
        {
            parts.push(text[start..at].trim().to_string());
            start = at + joiner.len();
            at = start;
            previous = Some(' ');
            continue;
        }
        at += ch.len_utf8();
        previous = Some(ch);
    }
    if quotes.end.is_some() {
        return None;
    }
    parts.push(text[start..].trim().to_string());
    Some(parts)
}
