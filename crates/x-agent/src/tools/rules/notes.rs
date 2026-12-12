//! Explicit note commands keep titles and Markdown in local Actions.

use crate::notes::Command;

use super::documents::{is_prefixed_request, quoted, split, strip};
use super::sequence;

const PREFIXES: &[&str] = &[
    "list local notes",
    "list notes",
    "read note",
    "create note",
    "append to note",
    "rename note",
];

pub(crate) fn is_request(text: &str) -> bool {
    is_prefixed_request(text, PREFIXES)
}

pub(super) fn parse(text: &str) -> Option<Command> {
    let text = sequence::imperative(text.trim().trim_end_matches(['.', '!', '?', ' ']));
    let command = if ["list local notes", "list notes"]
        .iter()
        .any(|value| text.eq_ignore_ascii_case(value))
    {
        Command::List
    } else if let Some(text) = strip(text, "read note named ") {
        Command::Read {
            title: quoted(text)?,
        }
    } else if let Some(text) = strip(text, "create note named ") {
        let (title, markdown) = split(text, " with text ")?;
        Command::Create {
            title: quoted(title)?,
            markdown: quoted(markdown)?,
        }
    } else if let Some(text) = strip(text, "rename note named ") {
        let (title, new_title) = split(text, " to ")?;
        Command::Rename {
            title: quoted(title)?,
            new_title: quoted(new_title)?,
        }
    } else {
        let (title, markdown) = split(strip(text, "append to note named ")?, " with text ")?;
        Command::Append {
            title: quoted(title)?,
            markdown: quoted(markdown)?,
        }
    };
    command.validate().ok()?;
    Some(command)
}
