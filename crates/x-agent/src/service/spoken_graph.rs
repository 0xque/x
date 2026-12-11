//! Compile dependent spoken desktop commands into the existing reviewed DAG.
//! This module never executes commands and never invents parameters: every clause
//! must first become an existing validated Action. The graph only adds typed
//! dependency edges and exact predecessor-window bindings.

use crate::tools::{self, Action};
use crate::wm::{Op, Target, Ws};
use crate::workflows::dag::{self, Graph, Job, Node};
use crate::workflows::model::{OnFailure, StepAction};

struct Clause {
    phrase: String,
    action: Action,
}

#[derive(Clone)]
struct Producer {
    app: String,
    node: String,
}

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn registered_phrase(action: &Action, fallback: &str, browser: Option<&str>) -> Option<String> {
    Some(match action {
        Action::Search {
            target,
            query,
            browser: selected,
        } => {
            let selected = if selected.is_empty() {
                browser.unwrap_or("")
            } else {
                selected
            };
            if selected.is_empty() {
                format!("search {target} for {}", quoted(query))
            } else {
                format!("open {selected} and search {target} for {}", quoted(query))
            }
        }
        Action::Url { target, browser } if browser.is_empty() => format!("open {target}"),
        Action::System { op } => match op {
            crate::sys::Op::SetVolume(level) => format!("volume to {level}%"),
            crate::sys::Op::SetMute(true) => "mute audio".into(),
            crate::sys::Op::SetMute(false) => "unmute audio".into(),
            crate::sys::Op::SetBrightness(level) => format!("brightness to {level}%"),
            crate::sys::Op::BatteryStatus => "battery status".into(),
            crate::sys::Op::Play => "play music".into(),
            crate::sys::Op::Pause => "pause music".into(),
            crate::sys::Op::Next => "next track".into(),
            crate::sys::Op::Previous => "previous track".into(),
        },
        Action::BrowserTab { op } => match op {
            crate::browser_tab::Op::New => "new tab".into(),
            crate::browser_tab::Op::Close => "close this tab".into(),
            crate::browser_tab::Op::Reopen => "reopen closed tab".into(),
        },
        Action::Url { .. } => return None,
        _ => fallback.to_owned(),
    })
}

fn browser_producer(producer: Option<&Producer>) -> Option<&str> {
    producer
        .filter(|producer| tools::BROWSERS.contains(&producer.app.as_str()))
        .map(|producer| producer.app.as_str())
}

fn target_producer<'a>(
    target: &Target,
    producers: &'a [Producer],
    last: Option<&'a Producer>,
) -> Option<&'a Producer> {
    if target.app.is_empty() {
        return last;
    }
    producers.iter().rev().find(|producer| {
        producer.app == target.app
            || (target.app == "browser" && tools::BROWSERS.contains(&producer.app.as_str()))
    })
}

fn clauses_from_utterance(
    input: &str,
    rules: &dyn Fn(&str) -> Option<Vec<Action>>,
) -> Option<Vec<Clause>> {
    let content = tools::strip_wake_word(input);
    let parts = tools::sequence::split_steps(&content)?;
    if parts.len() < 2 || parts.len() > tools::MAX_STEPS {
        return None;
    }
    parts
        .into_iter()
        .map(|part| {
            let command = tools::sequence::imperative(&part);
            let mut actions = rules(command)?;
            if actions.len() != 1 {
                return None;
            }
            Some(Clause {
                phrase: command.to_owned(),
                action: actions.remove(0),
            })
        })
        .collect()
}

fn clauses_from_actions(actions: &[Action]) -> Option<Vec<Clause>> {
    if actions.len() < 2 || actions.len() > tools::MAX_STEPS {
        return None;
    }
    Some(
        actions
            .iter()
            .cloned()
            .map(|action| Clause {
                phrase: action.describe(),
                action,
            })
            .collect(),
    )
}

fn recent_file_graph(action: &Action) -> Result<Option<Graph>, String> {
    let (find, open, name) = match action {
        Action::FindNamedDownload { name } => (
            StepAction::FindNamedDownload { name: name.clone() },
            false,
            "Find downloaded file by name",
        ),
        Action::FindRecentFile { extension, period }
        | Action::OpenRecentFile { extension, period } => {
            let open = matches!(action, Action::OpenRecentFile { .. });
            (
                StepAction::FindRecentFile {
                    extension: extension.clone(),
                    period: period.clone(),
                },
                open,
                if open {
                    "Open recent local PDF"
                } else {
                    "Find recent local PDF"
                },
            )
        }
        _ => return Ok(None),
    };
    action.clone().validate()?;
    let find_id = "find-file".to_string();
    let mut nodes = vec![Node {
        id: find_id.clone(),
        after: vec![],
        requires: vec![],
        requires_verified: vec![],
        required_change: None,
        required_commit: false,
        inputs: vec![],
        job: Job::Desktop { action: find },
        on_failure: OnFailure::Stop,
    }];
    if open {
        nodes.push(Node {
            id: "open-file".into(),
            after: vec![],
            requires: vec![],
            requires_verified: vec![find_id.clone()],
            required_change: None,
            required_commit: false,
            inputs: vec![],
            job: Job::Desktop {
                action: StepAction::OpenFoundFile { found_by: find_id },
            },
            on_failure: OnFailure::Stop,
        });
    }
    let graph = Graph {
        version: dag::PROOF_VERSION,
        id: format!("file-{}", uuid::Uuid::new_v4().simple()),
        name: name.into(),
        triggers: vec![],
        roadmap: None,
        nodes,
    };
    graph.validate()?;
    Ok(Some(graph))
}

pub(super) fn compile(input: &str, planned: &[Action]) -> Result<Option<Graph>, String> {
    compile_with(input, planned, &tools::plan_rules)
}

pub(crate) fn compile_with(
    input: &str,
    planned: &[Action],
    rules: &dyn Fn(&str) -> Option<Vec<Action>>,
) -> Result<Option<Graph>, String> {
    if let [action] = planned
        && let Some(graph) = recent_file_graph(action)?
    {
        return Ok(Some(graph));
    }
    let clauses = clauses_from_utterance(input, rules)
        .or_else(|| clauses_from_actions(planned))
        .unwrap_or_default();
    if clauses.len() < 2 {
        return Ok(None);
    }

    let mut nodes = Vec::with_capacity(clauses.len());
    let mut producers = Vec::<Producer>::new();
    let mut last_window = None::<Producer>;
    let mut has_dependency = false;

    for (index, clause) in clauses.into_iter().enumerate() {
        let id = format!("step-{}", index + 1);
        let previous = nodes.last().map(|node: &Node| node.id.clone());
        let mut requires = previous.into_iter().collect::<Vec<_>>();
        let mut requires_verified = Vec::new();

        let action = clause.action.validate()?;
        let step = match action {
            Action::App { target } => {
                let producer = Producer {
                    app: target.clone(),
                    node: id.clone(),
                };
                producers.push(producer.clone());
                last_window = Some(producer);
                StepAction::OpenApp {
                    app: target,
                    workspace: None,
                }
            }
            Action::Window {
                op: Op::Move,
                target,
                ws: Some(Ws::N(workspace)),
            } => {
                let producer = target_producer(&target, &producers, last_window.as_ref());
                let app = producer
                    .map(|producer| producer.app.clone())
                    .unwrap_or_else(|| target.app.clone());
                if app.is_empty() {
                    return Ok(None);
                }
                if let Some(producer) = producer {
                    has_dependency = true;
                    requires_verified.push(producer.node.clone());
                    if requires.as_slice() == [producer.node.as_str()] {
                        requires.clear();
                    }
                }
                StepAction::MoveWindow {
                    app,
                    workspace,
                    pick: target.pick,
                }
            }
            Action::Window {
                op: Op::Focus,
                target,
                ws: None,
            } => {
                let producer = target_producer(&target, &producers, last_window.as_ref());
                let app = producer
                    .map(|producer| producer.app.clone())
                    .unwrap_or_else(|| target.app.clone());
                if app.is_empty() {
                    return Ok(None);
                }
                if let Some(producer) = producer {
                    has_dependency = true;
                    requires_verified.push(producer.node.clone());
                    if requires.as_slice() == [producer.node.as_str()] {
                        requires.clear();
                    }
                }
                StepAction::FocusWindow {
                    app,
                    pick: target.pick,
                }
            }
            Action::Window {
                op: Op::Workspace,
                target,
                ws: Some(Ws::N(workspace)),
            } if target.app.is_empty() && target.pick.is_none() => {
                StepAction::SwitchWorkspace { workspace }
            }
            Action::Search {
                target,
                query,
                browser,
            } => {
                let selected = if browser.is_empty() {
                    browser_producer(last_window.as_ref())
                        .unwrap_or("")
                        .to_owned()
                } else {
                    browser
                };
                let action = Action::Search {
                    target,
                    query,
                    browser: selected,
                };
                let phrase = registered_phrase(
                    &action,
                    &clause.phrase,
                    browser_producer(last_window.as_ref()),
                )
                .ok_or(
                    "The dependent browser action cannot preserve its reviewed browser target",
                )?;
                let reparsed = tools::plan_rules(&phrase)
                    .ok_or("The dependent browser action no longer has a deterministic parser")?;
                if reparsed.as_slice() != [action.clone()] {
                    return Err(
                        "The dependent browser action changed while compiling its typed plan"
                            .into(),
                    );
                }
                StepAction::RunAction { phrase }
            }
            Action::Url { .. } | Action::System { .. } | Action::BrowserTab { .. } => {
                if !action.risk().is_low_risk()
                    && !matches!(action, Action::Url { .. } | Action::Search { .. })
                {
                    if has_dependency {
                        return Err("That dependent sequence contains an action that requires standalone approval".into());
                    }
                    return Ok(None);
                }
                let phrase = registered_phrase(
                    &action,
                    &clause.phrase,
                    browser_producer(last_window.as_ref()),
                )
                .ok_or(
                    "The dependent action cannot be represented by the reviewed workflow registry",
                )?;
                let reparsed = tools::plan_rules(&phrase)
                    .ok_or("The dependent action no longer has a deterministic parser")?;
                if reparsed.as_slice() != [action.clone()] {
                    return Err(
                        "The dependent action changed while compiling its typed plan".into(),
                    );
                }
                StepAction::RunAction { phrase }
            }
            Action::Window {
                op: Op::Move,
                ws: Some(Ws::Next | Ws::Prev),
                ..
            } if !producers.is_empty() => {
                return Err(
                    "Dependent window moves currently require a numbered workspace. Nothing was run."
                        .into(),
                );
            }
            _ if has_dependency => {
                return Err(
                    "That dependent sequence contains a step not yet supported by the spoken DAG compiler. Nothing was run."
                        .into(),
                );
            }
            // A launch by itself does not prove this is a dependency graph.
            // Preserve legacy compound semantics (for example launch + Type)
            // unless a later step actually consumes a producer output.
            _ => return Ok(None),
        };

        nodes.push(Node {
            id,
            after: vec![],
            requires,
            requires_verified,
            required_change: None,
            required_commit: false,
            inputs: vec![],
            job: Job::Desktop { action: step },
            on_failure: OnFailure::Stop,
        });
    }

    if !has_dependency {
        return Ok(None);
    }

    let graph = Graph {
        version: dag::PROOF_VERSION,
        id: format!("spoken-{}", uuid::Uuid::new_v4().simple()),
        name: "Spoken dependent plan".into(),
        triggers: vec![],
        roadmap: None,
        nodes,
    };
    graph.validate()?;
    Ok(Some(graph))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_then_move_binds_verified_predecessor() {
        let actions = tools::plan_rules("open firefox then move firefox to workspace 3").unwrap();
        let graph = compile("open firefox then move firefox to workspace 3", &actions)
            .unwrap()
            .unwrap();
        assert_eq!(graph.nodes.len(), 2);
        assert_eq!(graph.nodes[1].requires_verified, ["step-1"]);
        assert!(matches!(
            &graph.nodes[1].job,
            Job::Desktop {
                action: StepAction::MoveWindow { app, workspace: 3, .. }
            } if app == "firefox"
        ));
    }

    #[test]
    fn pronoun_and_spoken_workspace_number_resolve_to_launch_output() {
        let actions = vec![
            Action::App {
                target: "firefox".into(),
            },
            Action::Window {
                op: Op::Move,
                target: Target::default(),
                ws: Some(Ws::N(4)),
            },
        ];
        let graph = compile("open firefox and move it to workspace four", &actions)
            .unwrap()
            .unwrap();
        assert!(matches!(
            &graph.nodes[1].job,
            Job::Desktop {
                action: StepAction::MoveWindow { app, workspace: 4, .. }
            } if app == "firefox"
        ));
        assert_eq!(graph.nodes[1].requires_verified, ["step-1"]);
    }

    #[test]
    fn browser_search_keeps_browser_target_and_move_keeps_launch_identity() {
        let planned = tools::plan_rules(
            "open firefox and search youtube for rust animations and move firefox to workspace 5",
        )
        .unwrap();
        let graph = compile(
            "open firefox and search youtube for rust animations and move firefox to workspace 5",
            &planned,
        )
        .unwrap()
        .unwrap();
        assert_eq!(graph.nodes.len(), 3);
        assert!(matches!(
            &graph.nodes[1].job,
            Job::Desktop {
                action: StepAction::RunAction { phrase }
            } if phrase.starts_with("open firefox and search youtube for")
        ));
        assert_eq!(graph.nodes[2].requires, ["step-2"]);
        assert_eq!(graph.nodes[2].requires_verified, ["step-1"]);
    }

    #[test]
    fn recent_file_open_is_a_verified_file_dependency_not_a_precomputed_path() {
        let actions = tools::plan_rules("open the pdf i downloaded yesterday").unwrap();
        let graph = compile("open the pdf i downloaded yesterday", &actions)
            .unwrap()
            .unwrap();
        assert_eq!(graph.nodes.len(), 2);
        assert!(matches!(
            &graph.nodes[0].job,
            Job::Desktop {
                action: StepAction::FindRecentFile { extension, period }
            } if extension == "pdf" && period == "yesterday"
        ));
        assert_eq!(graph.nodes[1].requires_verified, ["find-file"]);
        assert!(matches!(
            &graph.nodes[1].job,
            Job::Desktop {
                action: StepAction::OpenFoundFile { found_by }
            } if found_by == "find-file"
        ));
    }

    #[test]
    fn independent_compounds_stay_on_existing_foreground_path() {
        let actions = tools::plan_rules("volume to 20% then open firefox").unwrap();
        assert!(
            compile("volume to 20% then open firefox", &actions)
                .unwrap()
                .is_none()
        );
    }
}
