//! Non-executing Decider evaluation on a synthetic application catalog.

use serde_json::{Value, json};

use crate::service::spoken_graph;
use crate::tools::{self, Action};
use crate::wm::apps::{Entry, parse_entry};

use super::plans::{self, Proposals};

fn describe_plan(
    text: &str,
    actions: &[Action],
    rules: &dyn Fn(&str) -> Option<Vec<Action>>,
) -> Result<Value, String> {
    let graph = spoken_graph::compile_with(text, actions, rules)?;
    let bindings = graph.as_ref().map(|graph| {
        graph
            .nodes
            .iter()
            .map(|node| {
                json!({
                    "node": node.id,
                    "requires": node.requires,
                    "requires_verified": node.requires_verified,
                    "job": node.job,
                })
            })
            .collect::<Vec<_>>()
    });
    Ok(json!({
        "ids": actions.iter().map(|action| action.capability().id).collect::<Vec<_>>(),
        "args": actions,
        "bindings": bindings,
        "label": actions.iter().map(Action::describe).collect::<Vec<_>>().join(" then "),
    }))
}

/// Scores and drafts only; there is no Service, executor, runtime, filesystem
/// catalog, account context or real desktop in this entry point.
pub fn proposals(text: &str, app_entries: &[(String, String)]) -> Value {
    let apps: Vec<Entry> = app_entries
        .iter()
        .filter_map(|(id, name)| {
            parse_entry(
                id,
                &format!("[Desktop Entry]\nType=Application\nName={name}\nExec=/fixture/{id}"),
            )
        })
        .collect();
    let rules = |text: &str| tools::plan_rules_in(text, &apps);
    let offers = |text: &str| plans::candidates_in(text, &apps, "firefox");
    match plans::build_with(text, &rules, &offers) {
        Ok(Proposals::Rules(actions)) => {
            json!({"rules": describe_plan(text, &actions, &rules).ok(), "choices": []})
        }
        Ok(Proposals::Choices(choices)) => {
            let choices = choices
                .into_iter()
                .filter_map(|actions| describe_plan(text, &actions, &rules).ok())
                .collect::<Vec<_>>();
            json!({"rules": null, "choices": choices})
        }
        Err(_) => json!({"rules": null, "choices": []}),
    }
}
