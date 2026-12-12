//! Bounded local plans offered to the choice-only Decider.

use crate::tools::{self, Action};

use super::MAX_CANDIDATES;

pub(super) enum Proposals {
    Rules(Vec<Action>),
    Choices(Vec<Vec<Action>>),
}

pub(super) fn build(text: &str) -> Result<Proposals, String> {
    build_with(text, &tools::plan_rules, &|clause| {
        candidates_in(clause, &crate::wm::apps::load(), &default_browser())
    })
}

/// Every rule and candidate source is injectable so planner tests need neither
/// a remote model nor an installed app catalog or a running desktop.
pub(super) fn build_with(
    text: &str,
    rules: &dyn Fn(&str) -> Option<Vec<Action>>,
    offers: &dyn Fn(&str) -> Vec<Action>,
) -> Result<Proposals, String> {
    if text.chars().count() > tools::MAX_TRANSCRIPT {
        return Err("The command exceeds the supported length. Nothing was run.".into());
    }
    let content = tools::strip_wake_word(text);
    if content.is_empty() {
        return Err("No supported X action could be extracted. Nothing was run.".into());
    }
    if tools::is_timer_request(&content) {
        return Err("Timers and reminders are handled only by the local Actions service".into());
    }
    if tools::is_document_request(&content) {
        return Err("Document checks require a directly reviewed local Actions command".into());
    }
    if tools::is_note_request(&content) {
        return Err("Local notes require a directly reviewed Actions command".into());
    }
    if let Some(actions) = rules(&content) {
        return validated(actions).map(Proposals::Rules);
    }
    if tools::is_named_download_request(&content) {
        return Err("Named download requests must use one exact local filename".into());
    }
    let parts = tools::sequence::decision_steps(&content)
        .ok_or("The command contains an incomplete quoted payload. Nothing was run.")?;
    if parts.len() == 1 {
        let command = tools::sequence::imperative(&content);
        let lower = command.to_ascii_lowercase();
        let literal = [
            "type ", "write ", "search ", "look up ", "lookup ", "google ",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix));
        // Polite wrappers must not turn a literal's app names into launches.
        // Keep these explicit payloads in their own typed action family, just
        // as in a compound clause. Other single Computer goals retain their
        // existing candidate path.
        let plans = if literal && let Some(actions) = rules(command) {
            vec![validated(actions)?]
        } else {
            offers(if literal { command } else { &content })
                .into_iter()
                .filter(|action| !literal || matches_imperative(command, action))
                .map(|action| vec![action])
                .collect()
        };
        return bounded(plans).map(Proposals::Choices);
    }
    // An existing Computer goal can contain joined UI instructions. Preserve
    // the *whole* goal only when its first fragment is not an independent
    // simple command and every continuation is an interactive instruction.
    // In particular, a valid launch followed by an unsupported action cannot
    // take this path or fall back to a partial App/URL candidate.
    let first = tools::sequence::imperative(&parts[0]);
    let first_offers = offers(&parts[0]);
    if rules(first).is_none()
        && first_offers
            .iter()
            .any(|action| matches!(action, Action::Computer { .. }))
        && computer_start(first)
        && !has_condition(first)
        && parts[1..].iter().all(|part| computer_continuation(part))
    {
        let plans = offers(&content)
            .into_iter()
            .filter(|action| matches!(action, Action::Computer { goal, .. } if goal == &content))
            .map(|action| vec![action])
            .collect();
        return bounded(plans).map(Proposals::Choices);
    }
    if parts.len() > tools::MAX_STEPS {
        return Err("The command exceeds the supported number of steps. Nothing was run.".into());
    }

    let mut choices = Vec::with_capacity(parts.len());
    for part in &parts {
        let command = tools::sequence::imperative(part);
        if !supported_clause(command) {
            return Err("A clause is not a supported independent command. Nothing was run.".into());
        }
        let plans = if let Some(actions) = rules(command) {
            vec![validated(actions)?]
        } else {
            offers(command)
                .into_iter()
                .filter(|action| matches_imperative(command, action))
                .map(|action| vec![action])
                .collect()
        };
        choices.push(bounded(plans)?);
    }
    compose(&choices).map(Proposals::Choices)
}

fn validated(actions: Vec<Action>) -> Result<Vec<Action>, String> {
    if actions.is_empty() {
        return Err("No complete supported plan could be extracted. Nothing was run.".into());
    }
    let actions = actions
        .into_iter()
        .map(Action::validate)
        .collect::<Result<Vec<_>, _>>()?;
    tools::validate_sequence(&actions)?;
    Ok(actions)
}

fn bounded(plans: Vec<Vec<Action>>) -> Result<Vec<Vec<Action>>, String> {
    if plans.is_empty() || plans.len() > MAX_CANDIDATES {
        return Err(
            "No bounded set of complete supported plans was found. Nothing was run.".into(),
        );
    }
    plans.into_iter().map(validated).collect()
}

pub(super) fn compose(choices: &[Vec<Vec<Action>>]) -> Result<Vec<Vec<Action>>, String> {
    let count = choices.iter().try_fold(1_usize, |count, clause| {
        count
            .checked_mul(clause.len())
            .filter(|n| (1..=MAX_CANDIDATES).contains(n))
    });
    if choices.is_empty() || count.is_none() {
        return Err("The command has too many or incomplete plan choices. Nothing was run.".into());
    }
    let mut plans = vec![Vec::new()];
    for clause in choices {
        let mut next = Vec::new();
        for prefix in &plans {
            for suffix in clause {
                let mut actions = prefix.clone();
                tools::append_steps(&mut actions, suffix.clone());
                next.push(validated(actions)?);
            }
        }
        plans = next;
    }
    Ok(plans)
}

fn matches_imperative(command: &str, action: &Action) -> bool {
    use crate::wm::Op;
    let lower = command.to_ascii_lowercase();
    let starts = |prefixes: &[&str]| prefixes.iter().any(|prefix| lower.starts_with(prefix));
    for (prefixes, expected) in [
        (&["fullscreen ", "enter fullscreen "][..], Op::Fullscreen),
        (&["exit fullscreen "][..], Op::ExitFullscreen),
        (&["float "][..], Op::Float),
        (&["tile "][..], Op::Tile),
        (
            &[
                "get rid of ",
                "shut down ",
                "close ",
                "quit ",
                "exit ",
                "shut ",
            ][..],
            Op::Close,
        ),
        (&["hide ", "tuck ", "minimize "][..], Op::Minimize),
        (&["maximize ", "maximise "][..], Op::Maximize),
        (&["unmaximize ", "unmaximise "][..], Op::Unmaximize),
        (&["put ", "move "][..], Op::Move),
    ] {
        if starts(prefixes)
            || matches!(expected, Op::Fullscreen | Op::ExitFullscreen)
                && prefixes.iter().any(|prefix| lower == prefix.trim_end())
        {
            return matches!(action, Action::Window { op, .. } if op == &expected);
        }
    }
    if starts(&[
        "focus ",
        "bring ",
        "show ",
        "switch to ",
        "go to ",
        "take me to ",
    ]) {
        return matches!(
            action,
            Action::Window {
                op: Op::Focus | Op::Workspace,
                ..
            }
        );
    }
    if starts(&["open ", "open up ", "launch ", "start "]) {
        return matches!(
            action,
            Action::App { .. } | Action::Url { .. } | Action::Opencode | Action::Computer { .. }
        );
    }
    if starts(&["search ", "look up ", "lookup ", "find ", "google "]) {
        return matches!(action, Action::Search { .. });
    }
    // Other accepted imperatives require their deterministic parser. Incidental
    // app names cannot turn an unrecognized volume/type/tab command into launch.
    false
}

fn supported_clause(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    let payload = [
        "type ", "write ", "search ", "look up ", "lookup ", "find ", "google ",
    ];
    if payload.iter().any(|prefix| lower.starts_with(prefix)) {
        return true;
    }
    !has_condition(text)
        && [
            "open ",
            "open up ",
            "launch ",
            "start ",
            "switch to ",
            "go to ",
            "focus ",
            "bring ",
            "show ",
            "take me to ",
            "get rid of ",
            "shut down ",
            "close ",
            "quit ",
            "exit ",
            "shut ",
            "hide ",
            "tuck ",
            "float ",
            "tile ",
            "minimize ",
            "maximize ",
            "unmaximize ",
            "unmaximise ",
            "maximise ",
            "fullscreen ",
            "enter fullscreen ",
            "exit fullscreen ",
            "put ",
            "move ",
            "list ",
            "mute ",
            "unmute ",
            "volume ",
            "brightness ",
            "turn ",
            "set ",
            "take a screenshot",
            "take screenshot",
            "screenshot",
            "capture ",
            "pause ",
            "resume ",
            "play ",
            "next track",
            "previous track",
        ]
        .iter()
        .any(|prefix| {
            lower.strip_prefix(prefix).is_some_and(|rest| {
                prefix.ends_with(' ') || rest.is_empty() || rest.starts_with(' ')
            })
        })
}

fn has_condition(text: &str) -> bool {
    // Payloads are handled separately. These words otherwise describe a
    // condition, negation, choice, or sensitive operation this compiler cannot
    // represent. It must not reduce them to an incidental app-name match.
    text.split_whitespace().any(|word| {
        matches!(
            word.trim_matches(|ch: char| !ch.is_alphanumeric() && ch != '\'')
                .to_ascii_lowercase()
                .as_str(),
            "if" | "unless"
                | "when"
                | "after"
                | "before"
                | "once"
                | "until"
                | "while"
                | "not"
                | "don't"
                | "don’t"
                | "never"
                | "instead"
                | "except"
                | "or"
                | "maybe"
                | "later"
                | "delete"
                | "remove"
                | "erase"
                | "send"
                | "run"
                | "execute"
                | "install"
                | "buy"
                | "purchase"
                | "pay"
                | "upload"
                | "download"
                | "format"
                | "kill"
        )
    })
}

fn computer_continuation(text: &str) -> bool {
    let command = tools::sequence::imperative(text);
    let lower = command.to_ascii_lowercase();
    !has_condition(command)
        && [
            "click ",
            "choose ",
            "select ",
            "play ",
            "scroll ",
            "check ",
            "read ",
            "find ",
            "fill ",
            "change ",
            "summarize ",
            "show me ",
        ]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

fn computer_start(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    computer_continuation(text)
        || ["open ", "launch ", "in ", "using ", "use "]
            .iter()
            .any(|prefix| lower.starts_with(prefix))
}

fn default_browser() -> String {
    match std::env::var("BROWSER").unwrap_or_default().as_str() {
        "chrome" | "google-chrome" => "chrome",
        "brave" => "brave",
        "chromium" => "chromium",
        _ => "firefox",
    }
    .into()
}

/// Boundary-checked case-insensitive match. A token within a filename,
/// sentence fragment or longer word is not treated as an app/site name.
fn mentions(s: &str, token: &str) -> bool {
    s.match_indices(token).any(|(at, _)| {
        let before = s[..at].chars().next_back();
        let after = s[at + token.len()..].chars().next();
        !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
    })
}

fn push(options: &mut Vec<Action>, action: Action) {
    if let Ok(action) = action.validate()
        && !options.contains(&action)
    {
        options.push(action);
    }
}

fn search_terms(text: &str, lower: &str) -> Option<String> {
    // Search terms come from actual spoken words; the model can never invent a query.
    // Only explicit markers or "google <phrase>" are accepted.
    for marker in [" about ", " for ", " regarding ", " on "] {
        if let Some(index) = tools::sequence::last_unquoted_match(lower, marker) {
            let terms = text[index + marker.len()..]
                .trim()
                .trim_end_matches(['.', '?', '!'])
                .trim();
            if !terms.is_empty() {
                return tools::sequence::literal(terms).map(String::from);
            }
        }
    }
    for marker in ["google ", "search ", "lookup ", "look up ", "find "] {
        if let Some(index) = tools::sequence::last_unquoted_match(lower, marker) {
            let terms = text[index + marker.len()..]
                .trim()
                .trim_end_matches(['.', '?', '!'])
                .trim();
            if !terms.is_empty() {
                return tools::sequence::literal(terms).map(String::from);
            }
        }
    }
    None
}

fn search_offer(text: &str, lower: &str) -> Option<Action> {
    let command = tools::sequence::imperative(text);
    let folded = command.to_ascii_lowercase();
    let sites = [
        "youtube",
        "github",
        "wikipedia",
        "reddit",
        "stackoverflow",
        "google",
    ];
    let (target, query) = if let Some(prefix) = ["google ", "lookup ", "look up ", "search "]
        .iter()
        .find(|prefix| folded.starts_with(**prefix))
    {
        // An explicit payload is already grounded. Never reinterpret a later
        // "for/about/on" inside it as a new query or a site name as the target.
        let mut rest = command[prefix.len()..].trim();
        let mut target = "google";
        if *prefix != "google " {
            let lower = rest.to_ascii_lowercase();
            if let Some(site) = sites.iter().find(|site| {
                lower
                    .strip_prefix(**site)
                    .is_some_and(|tail| tail.starts_with(' '))
            }) {
                target = site;
                rest = rest[site.len()..].trim_start();
            }
        }
        if rest.to_ascii_lowercase().starts_with("for ") {
            rest = rest[4..].trim_start();
        }
        (
            target,
            tools::sequence::literal(rest.trim_end_matches(['.', '?', '!']).trim())?.into(),
        )
    } else {
        let target = sites
            .iter()
            .find(|site| mentions(lower, site))
            .copied()
            .unwrap_or("google");
        (target, search_terms(text, lower)?)
    };
    Action::Search {
        target: target.into(),
        query,
        browser: String::new(),
    }
    .validate()
    .ok()
}

/// Turn loosely phrased desktop verbs into *typed* window operations.
/// This is a pure candidate builder: it does not run a command or trust
/// remote-generated target IDs. The controller resolves the window freshly.
pub(super) fn window_offers(text: &str, entries: &[crate::wm::apps::Entry]) -> Vec<Action> {
    use crate::wm::{Op, Target, Ws};
    let lower = text.trim().to_ascii_lowercase();
    let mut said = lower.trim_end_matches(['.', '?', '!', ',']).trim();
    for prefix in ["please ", "could you ", "can you ", "would you ", "hey x "] {
        if let Some(rest) = said.strip_prefix(prefix) {
            said = rest.trim();
            break;
        }
    }

    if let Some(op) = match said {
        "fullscreen" | "enter fullscreen" => Some(Op::Fullscreen),
        "exit fullscreen" => Some(Op::ExitFullscreen),
        _ => None,
    } {
        return vec![Action::Window {
            op,
            target: Target::default(),
            ws: None,
        }];
    }

    // Require an imperative at the *beginning* of the utterance. Merely
    // mentioning a destructive verb in prose must never offer a close.
    let patterns: &[(&str, Op)] = &[
        ("get rid of ", Op::Close),
        ("shut down ", Op::Close),
        ("close ", Op::Close),
        ("quit ", Op::Close),
        ("exit fullscreen ", Op::ExitFullscreen),
        ("exit ", Op::Close),
        ("shut ", Op::Close),
        ("float ", Op::Float),
        ("tile ", Op::Tile),
        ("hide ", Op::Minimize),
        ("tuck ", Op::Minimize),
        ("minimize ", Op::Minimize),
        ("maximise ", Op::Maximize),
        ("maximize ", Op::Maximize),
        ("unmaximize ", Op::Unmaximize),
        ("unmaximise ", Op::Unmaximize),
        ("fullscreen ", Op::Fullscreen),
        ("enter fullscreen ", Op::Fullscreen),
        ("bring ", Op::Focus),
        ("show ", Op::Focus),
        ("focus ", Op::Focus),
        ("switch to ", Op::Focus),
        ("put ", Op::Move),
        ("move ", Op::Move),
        ("send ", Op::Move),
    ];
    let Some((op, mut who)) = patterns
        .iter()
        .find_map(|(p, op)| said.strip_prefix(p).map(|rest| ((*op).clone(), rest)))
    else {
        return Vec::new();
    };

    let ws = if op == Op::Move {
        let Some((subject, destination)) = who
            .split_once(" to workspace ")
            .or_else(|| who.split_once(" on workspace "))
            .or_else(|| who.split_once(" to desktop "))
            .or_else(|| who.split_once(" on desktop "))
        else {
            return Vec::new();
        };
        let number = match destination.trim() {
            "one" => 1,
            "two" => 2,
            "three" => 3,
            "four" => 4,
            "five" => 5,
            "six" => 6,
            "seven" => 7,
            "eight" => 8,
            "nine" => 9,
            "ten" => 10,
            other => match other.parse::<u8>() {
                Ok(number) if (1..=10).contains(&number) => number,
                _ => return Vec::new(),
            },
        };
        who = subject;
        Some(Ws::N(number))
    } else {
        None
    };

    if op == Op::Focus {
        for suffix in [" to the front", " to front", " forward", " up"] {
            if let Some(rest) = who.strip_suffix(suffix) {
                who = rest;
                break;
            }
        }
    }
    if op == Op::Minimize
        && let Some(rest) = who.strip_suffix(" away")
    {
        who = rest;
    }

    let target = if matches!(
        who.trim(),
        "this" | "it" | "this window" | "this app" | "the current window" | "the app"
    ) {
        Target::default()
    } else {
        let name = crate::wm::apps::normalize(who);
        if name.is_empty() || name.len() > 64 {
            return Vec::new();
        }
        // An installed app (or a known built-in alias until P1-5 replaces it)
        // is grounding for a window target; arbitrary spoken titles are not.
        if !crate::wm::apps::known(&name, entries) && tools::resolve_app(&name).is_none() {
            return Vec::new();
        }
        Target {
            app: name,
            pick: None,
        }
    };
    let action = Action::Window { op, target, ws };
    action.validate().ok().into_iter().collect()
}

pub(super) fn candidates_in(
    text: &str,
    entries: &[crate::wm::apps::Entry],
    browser: &str,
) -> Vec<Action> {
    if text.is_empty() || text.chars().count() > tools::MAX_TRANSCRIPT {
        return Vec::new();
    }
    // ASCII folding preserves byte offsets used to slice the original query.
    // Unicode lowercasing can expand a character (for example, İ) and panic.
    let lower = text.to_ascii_lowercase();
    let mut options = Vec::new();
    let window = window_offers(text, entries);
    for action in &window {
        push(&mut options, action.clone());
    }

    // Open-ended multi-step desktop requests go through the *existing*
    // observe/act/verify loop. the model picks each current UI element there; it
    // does not invent a JSON script, shell command, or model-generated text.
    // A caller must separately grant this app's screen and remote context.
    let interactive = [
        "click",
        "choose",
        "select",
        "play",
        "scroll",
        "check",
        "read",
        "latest",
        "first result",
        "next result",
        "fill",
        "on the page",
        "settings",
        "theme",
        "change",
        "summarize",
        "show me",
        "find",
        "search",
    ]
    .iter()
    .any(|term| lower.contains(term));
    if interactive {
        let app = [
            ("vs code", "vscode"),
            ("vscode", "vscode"),
            ("visual studio code", "vscode"),
            ("file manager", "files"),
            ("files", "files"),
            ("firefox", "firefox"),
            ("chrome", "chrome"),
            ("chromium", "chromium"),
            ("brave", "brave"),
        ]
        .iter()
        .find(|(name, _)| mentions(&lower, name))
        .map(|(_, app)| *app);
        // An explicitly named website plus interactive steps means browser
        // use. When no browser is named, take the person's default browser
        // if it is one of X's supported browsers, or Firefox.
        let web_goal = [
            "github",
            "youtube",
            "wikipedia",
            "reddit",
            "website",
            "browser",
            "web page",
            "stackoverflow",
        ]
        .iter()
        .any(|name| mentions(&lower, name))
            || lower.contains("https://");
        let app = app.or_else(|| web_goal.then_some(browser));
        if let Some(app) = app {
            push(
                &mut options,
                Action::Computer {
                    app: app.into(),
                    goal: text.to_string(),
                },
            );
        }
    }

    // A window imperative must never compete with an unrelated launch or
    // legacy focus candidate. Otherwise the decision model could select
    // "open" when the person explicitly asked to "close".
    if window.is_empty() {
        for alias in [
            "visual studio code",
            "vs code",
            "vscode",
            "editor",
            "firefox",
            "chromium",
            "chrome",
            "brave",
            "terminal",
            "file manager",
            "files",
        ] {
            if mentions(&lower, alias)
                && let Some(app) = tools::resolve_app(alias)
            {
                push(&mut options, Action::App { target: app.into() });
                push(
                    &mut options,
                    Action::Window {
                        op: crate::wm::Op::Focus,
                        target: crate::wm::Target {
                            app: app.into(),
                            pick: None,
                        },
                        ws: None,
                    },
                );
            }
        }
    }

    for (name, url) in [
        ("youtube", "https://www.youtube.com"),
        ("github", "https://github.com"),
        ("wikipedia", "https://www.wikipedia.org"),
        ("reddit", "https://www.reddit.com"),
        ("stackoverflow", "https://stackoverflow.com"),
    ] {
        if mentions(&lower, name) {
            push(
                &mut options,
                Action::Url {
                    target: url.into(),
                    browser: String::new(),
                },
            );
        }
    }

    // Only an explicit workspace reference is eligible.
    if window.is_empty() && (mentions(&lower, "workspace") || mentions(&lower, "desktop")) {
        for (word, n) in [
            ("one", 1),
            ("two", 2),
            ("three", 3),
            ("four", 4),
            ("five", 5),
            ("six", 6),
            ("seven", 7),
            ("eight", 8),
            ("nine", 9),
            ("ten", 10),
        ] {
            if mentions(&lower, word) || mentions(&lower, &n.to_string()) {
                push(
                    &mut options,
                    Action::Window {
                        op: crate::wm::Op::Workspace,
                        target: crate::wm::Target::default(),
                        ws: Some(crate::wm::Ws::N(n)),
                    },
                );
            }
        }
    }

    if mentions(&lower, "opencode") {
        push(&mut options, Action::Opencode);
    }

    // A search candidate requires evidence of an actual search request.
    let search_intent = ["search", "look up", "lookup", "find", "google", "videos"]
        .iter()
        .any(|word| mentions(&lower, word));
    if search_intent && let Some(action) = search_offer(text, &lower) {
        push(&mut options, action);
    }

    // Exact HTTPS URLs are parsed only when supplied explicitly. X's existing
    // public-HTTPS validator excludes localhost, credentials, IPs and odd ports.
    for word in text.split_whitespace() {
        let url = word.trim_end_matches(['.', ',', '?', '!']);
        if url.starts_with("https://") {
            push(
                &mut options,
                Action::Url {
                    target: url.into(),
                    browser: String::new(),
                },
            );
        }
    }

    options
}
