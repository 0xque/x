//! Deterministic, bounded speech parsing over an installed application catalog.

use crate::wm::apps;

use super::{
    Action, BROWSERS, MAX_STEPS, MAX_TRANSCRIPT, SEARCH, SITES, lookup, normalize_app,
    screenshot_request, sequence, strip_wake_word, wants_opencode_terminal,
};

const DOWNLOAD_PREFIX: &str = "find downloaded file named";
mod documents;
pub(crate) use documents::is_request as is_document_request;
mod notes;
pub(crate) use notes::is_request as is_note_request;

pub(crate) fn is_named_download_request(utterance: &str) -> bool {
    let content = strip_wake_word(utterance);
    let starts_request = |text: &str| {
        let lower = sequence::imperative(text).to_ascii_lowercase();
        lower == DOWNLOAD_PREFIX
            || lower
                .strip_prefix(DOWNLOAD_PREFIX)
                .is_some_and(|rest| rest.starts_with(' '))
    };
    starts_request(&content)
        || sequence::decision_steps(&content).map_or_else(
            || content.to_ascii_lowercase().contains(DOWNLOAD_PREFIX),
            |clauses| clauses.iter().any(|clause| starts_request(clause)),
        )
}

const TIMER_START: &[&str] = &[
    "start a timer named",
    "start timer named",
    "set a timer named",
    "set timer named",
];
const TIMER_CANCEL: &[&str] = &["cancel timer", "cancel the timer"];
const TIMER_LIST: &[&str] = &["list timers", "show timers"];
const TIMER_INBOX: &[&str] = &[
    "list elapsed timers",
    "show elapsed timers",
    "show timer inbox",
];
const TIMER_SEEN: &[&str] = &["mark elapsed timers seen"];
const REMINDER_SCHEDULE: &[&str] = &["schedule a reminder named", "schedule reminder named"];
const REMINDER_RESCHEDULE: &[&str] = &["reschedule reminder", "reschedule the reminder"];
const REMINDER_SNOOZE: &[&str] = &["snooze reminder", "snooze the reminder"];
const REMINDER_CANCEL: &[&str] = &["cancel reminder", "cancel the reminder"];
const REMINDER_LIST: &[&str] = &["list reminders", "show reminders"];
const REMINDER_INBOX: &[&str] = &[
    "list due reminders",
    "show due reminders",
    "show reminder inbox",
];
const REMINDER_SEEN: &[&str] = &["mark due reminders seen"];

pub(crate) fn is_timer_request(utterance: &str) -> bool {
    let content = strip_wake_word(utterance);
    let prefixes = || {
        [
            "start a timer",
            "start timer",
            "set a timer",
            "set timer",
            "schedule a reminder",
            "schedule reminder",
            "set a reminder",
            "set reminder",
            "remind me",
        ]
        .into_iter()
        .chain(TIMER_CANCEL.iter().copied())
        .chain(TIMER_LIST.iter().copied())
        .chain(TIMER_INBOX.iter().copied())
        .chain(TIMER_SEEN.iter().copied())
        .chain(REMINDER_CANCEL.iter().copied())
        .chain(REMINDER_RESCHEDULE.iter().copied())
        .chain(REMINDER_SNOOZE.iter().copied())
        .chain(REMINDER_LIST.iter().copied())
        .chain(REMINDER_INBOX.iter().copied())
        .chain(REMINDER_SEEN.iter().copied())
    };
    let matches = |text: &str| {
        let lower = sequence::imperative(text).to_ascii_lowercase();
        prefixes().any(|prefix| {
            lower == prefix
                || lower
                    .strip_prefix(prefix)
                    .is_some_and(|rest| rest.starts_with(' ') || matches!(rest, "." | "!" | "?"))
        })
    };
    matches(&content)
        || sequence::decision_steps(&content).map_or_else(
            || {
                let lower = content.to_ascii_lowercase();
                prefixes().any(|prefix| lower.contains(prefix))
            },
            |clauses| clauses.iter().any(|clause| matches(clause)),
        )
}

fn timer_request(text: &str) -> Option<Action> {
    use crate::timers::Command;
    let text = sequence::imperative(text);
    let name = |input: &str| {
        let input = input.trim();
        let input = input
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .unwrap_or(input);
        input.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let reads = [
        (TIMER_LIST, Command::List),
        (TIMER_INBOX, Command::Inbox),
        (TIMER_SEEN, Command::MarkSeen),
        (REMINDER_LIST, Command::ListReminders),
        (REMINDER_INBOX, Command::ReminderInbox),
        (REMINDER_SEEN, Command::MarkRemindersSeen),
    ];
    let command = if let Some((_, command)) = reads.into_iter().find(|(phrases, _)| {
        phrases
            .iter()
            .any(|phrase| text.eq_ignore_ascii_case(phrase))
    }) {
        command
    } else if let Some(who) = strip_prefix_ci(text, TIMER_CANCEL) {
        Command::Cancel { name: name(who) }
    } else if let Some(who) = strip_prefix_ci(text, REMINDER_CANCEL) {
        Command::CancelReminder { name: name(who) }
    } else if let Some(rest) = strip_prefix_ci(text, REMINDER_SCHEDULE) {
        let (label, when) = split_reminder_time(rest, " at ")?;
        Command::Schedule {
            name: name(label),
            when,
        }
    } else if let Some(rest) = strip_prefix_ci(text, REMINDER_RESCHEDULE) {
        let (label, when) = split_reminder_time(rest, " to ")?;
        Command::Reschedule {
            name: name(label),
            when,
        }
    } else if let Some(rest) = strip_prefix_ci(text, REMINDER_SNOOZE) {
        let (label, until) = split_reminder_time(rest, " until ")?;
        Command::Snooze {
            name: name(label),
            until,
        }
    } else {
        let rest = strip_prefix_ci(text, TIMER_START)?;
        let lower = rest.to_ascii_lowercase();
        let split = lower.rfind(" for ")?;
        let mut duration = lower[split + 5..].split_whitespace();
        let number: u32 = duration.next()?.parse().ok()?;
        let factor = match duration.next()? {
            "second" | "seconds" => 1,
            "minute" | "minutes" => 60,
            "hour" | "hours" => 3600,
            _ => return None,
        };
        if duration.next().is_some() {
            return None;
        }
        Command::Start {
            name: name(&rest[..split]),
            seconds: number.checked_mul(factor)?,
        }
    };
    Action::Timer { command }.validate().ok()
}

fn split_reminder_time<'a>(value: &'a str, marker: &str) -> Option<(&'a str, String)> {
    let split = sequence::last_unquoted_match(&value.to_ascii_lowercase(), marker)?;
    Some((
        &value[..split],
        value[split + marker.len()..]
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    ))
}

fn strip_prefix_ci<'a>(s: &'a str, prefixes: &[&str]) -> Option<&'a str> {
    let lower = s.to_ascii_lowercase();
    prefixes.iter().find_map(|p| {
        let rest = lower.strip_prefix(p)?;
        rest.starts_with(' ')
            .then(|| s[s.len() - rest.len()..].trim_start())
    })
}

fn recent_file_request(text: &str) -> Option<Action> {
    let lower = text.trim().to_ascii_lowercase();
    let action = match lower.as_str() {
        "find the pdf i downloaded yesterday"
        | "find the pdf downloaded yesterday"
        | "find my pdf from yesterday" => Action::FindRecentFile {
            extension: "pdf".into(),
            period: "yesterday".into(),
        },
        "open the pdf i downloaded yesterday"
        | "open the pdf downloaded yesterday"
        | "find the pdf i downloaded yesterday and open it"
        | "find the pdf downloaded yesterday and open it"
        | "find my pdf from yesterday and open it" => Action::OpenRecentFile {
            extension: "pdf".into(),
            period: "yesterday".into(),
        },
        _ => return None,
    };
    Some(action)
}

fn parse_one(text: &str, entries: &[apps::Entry]) -> Option<Vec<Action>> {
    let text = text.trim().trim_end_matches(['?', '.', '!', ' ']);
    if let Some(name) = strip_prefix_ci(sequence::imperative(text), &[DOWNLOAD_PREFIX]) {
        let name = name.strip_prefix('"')?.strip_suffix('"')?.to_owned();
        return Action::FindNamedDownload { name }
            .validate()
            .ok()
            .map(|action| vec![action]);
    }
    if let Some(action) = recent_file_request(text) {
        return Some(vec![action]);
    }
    if let Some(req) = crate::wm::parse::parse_with(text, entries) {
        return Some(vec![Action::Window {
            op: req.op,
            target: req.target,
            ws: req.ws,
        }]);
    }
    if let Some(shot) = screenshot_request(text) {
        return Some(vec![shot]);
    }
    if let Some(op) = crate::browser_tab::parse(text) {
        return Some(vec![Action::BrowserTab { op }]);
    }
    if let Some(op) = crate::sys::parse(text) {
        return Some(vec![Action::System { op }]);
    }
    let mut browser = String::new();
    let mut search_text = text.to_string();
    if let Some(rest) = strip_prefix_ci(text, &["open up", "open", "launch", "start"]) {
        // "open Firefox and search YouTube for ..." is ONE browser launch with the destination.
        let lower = rest.to_ascii_lowercase();
        for joiner in [" and ", " then "] {
            if let Some(i) = lower.find(joiner) {
                let tail = &rest[i + joiner.len()..];
                if let Some(app) = normalize_app(&rest[..i]).filter(|a| BROWSERS.contains(a))
                    && strip_prefix_ci(tail, &["search", "look up", "find"]).is_some()
                {
                    browser = app.to_string();
                    search_text = tail.to_string();
                }
            }
        }
    }
    if let Some(rest) = strip_prefix_ci(&search_text, &["search", "look up", "find"]) {
        let lower = rest.to_ascii_lowercase();
        let (site, rest) = SEARCH
            .iter()
            .map(|(s, _)| *s)
            .find_map(|s| {
                lower
                    .strip_prefix(s)
                    .filter(|r| r.starts_with(' '))
                    .map(|r| (s, rest[rest.len() - r.len()..].trim_start()))
            })
            .unwrap_or(("google", rest));
        let query = sequence::literal(strip_prefix_ci(rest, &["for"]).unwrap_or(rest))?.to_string();
        let action = Action::Search {
            target: site.into(),
            query,
            browser,
        };
        return action.validate().ok().map(|a| vec![a]);
    }
    if wants_opencode_terminal(text) {
        return Some(vec![Action::Opencode]);
    }
    if let Some(goal) = strip_prefix_ci(
        text,
        &[
            "start a temporary session to",
            "start a temp session to",
            "spin up a temporary session to",
            "spin up a session to",
            "start a session to",
        ],
    ) {
        return Action::Session {
            goal: goal.trim().to_string(),
        }
        .validate()
        .ok()
        .map(|a| vec![a]);
    }
    if let Some(rest) = strip_prefix_ci(text, &["switch to", "go to", "focus"]) {
        let rest = rest.trim();
        if let Some(number) =
            strip_prefix_ci(rest, &["workspace"]).and_then(|n| n.trim().parse::<u8>().ok())
        {
            return Action::Window {
                op: crate::wm::Op::Workspace,
                target: crate::wm::Target::default(),
                ws: Some(crate::wm::Ws::N(number)),
            }
            .validate()
            .ok()
            .map(|a| vec![a]);
        }
        return normalize_app(rest).map(|app| {
            vec![Action::Window {
                op: crate::wm::Op::Focus,
                target: crate::wm::Target {
                    app: app.into(),
                    pick: None,
                },
                ws: None,
            }]
        });
    }
    if let Some(rest) = strip_prefix_ci(text, &["type", "write"]) {
        let typed = sequence::literal(rest)?;
        return Action::Type {
            text: typed.to_string(),
        }
        .validate()
        .ok()
        .map(|a| vec![a]);
    }
    let rest = strip_prefix_ci(text, &["open up", "open", "launch", "start"])?;
    if let Some(app) = normalize_app(rest) {
        return Some(vec![Action::App { target: app.into() }]);
    }
    // Unknown-to-the-hardcoded-list app names can still be genuine installed
    // apps. Only exact, unique desktop-entry catalog matches are accepted.
    let name = rest.trim().to_ascii_lowercase();
    if let Some(app) = apps::installed_in(&name, entries) {
        return Some(vec![Action::App { target: app.id }]);
    }
    if let Some(url) = lookup(SITES, &name) {
        return Some(vec![Action::Url {
            target: (*url).into(),
            browser: String::new(),
        }]);
    }
    let url = if rest.starts_with("https://") {
        rest.to_string()
    } else {
        format!("https://{rest}")
    };
    if rest.contains('.') && !rest.contains(char::is_whitespace) {
        return Action::Url {
            target: url,
            browser: String::new(),
        }
        .validate()
        .ok()
        .map(|a| vec![a]);
    }
    None
}

/// Deterministic rule planner. `None` means "not understood": nothing runs.
pub fn plan_rules(utterance: &str) -> Option<Vec<Action>> {
    plan_rules_in(utterance, &apps::load())
}

pub(crate) fn plan_rules_in(utterance: &str, entries: &[apps::Entry]) -> Option<Vec<Action>> {
    let content = strip_wake_word(utterance);
    if content.is_empty() || content.chars().count() > MAX_TRANSCRIPT {
        return None;
    }
    if is_document_request(&content) {
        if sequence::decision_steps(&content)?.len() != 1 {
            return None;
        }
        return documents::parse(&content).map(|command| vec![Action::Documents { command }]);
    }
    if is_note_request(&content) {
        if sequence::decision_steps(&content)?.len() != 1 {
            return None;
        }
        return notes::parse(&content).map(|command| vec![Action::Notes { command }]);
    }
    if is_timer_request(&content) {
        if sequence::decision_steps(&content)?.len() != 1 {
            return None;
        }
        return timer_request(content.trim().trim_end_matches(['?', '.', '!', ' ']))
            .map(|action| vec![action]);
    }
    if let Some(one) = parse_one(&content, entries) {
        return Some(one);
    }
    let parts = sequence::split_steps(&content)?;
    if parts.len() <= 1 || parts.len() > MAX_STEPS {
        return None;
    }
    let mut actions = Vec::new();
    for part in &parts {
        append_steps(&mut actions, parse_one(part, entries)?);
    }
    Some(actions)
}

/// Preserve the browser destination when its launch is immediately followed by
/// a search without an explicit browser. The search itself launches that browser;
/// this does not resolve or bind a particular browser window.
pub(crate) fn append_steps(actions: &mut Vec<Action>, mut next: Vec<Action>) {
    if let Some(Action::App { target }) = actions.last()
        && BROWSERS.contains(&target.as_str())
        && let [Action::Search { browser, .. }] = next.as_mut_slice()
        && browser.is_empty()
    {
        *browser = target.clone();
        actions.pop();
    }
    actions.extend(next);
}
