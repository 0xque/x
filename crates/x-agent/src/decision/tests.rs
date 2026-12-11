use super::plans::window_offers;
use super::*;

fn candidates(text: &str) -> Vec<Action> {
    plans::candidates_in(text, &[], "firefox")
}

fn choices(text: &str) -> Vec<Vec<Action>> {
    candidates(text)
        .into_iter()
        .map(|action| vec![action])
        .collect()
}

fn answer(choice: &str, confidence: f64, intent: f64) -> Value {
    let mut probabilities = serde_json::Map::new();
    probabilities.insert(choice.into(), json!(confidence));
    if choice != "dictation" {
        probabilities.insert("dictation".into(), json!(1.0 - confidence));
    }
    json!({
        "answers": {
            "route": {
                "choice": choice,
                "probabilities": probabilities,
            },
            "is_command": {"noul": intent},
        }
    })
}

#[test]
fn decider_transport_parses_rate_limit_without_leaking_body() {
    let wire = "HTTP/2 429\r\nContent-Type: application/json\r\nRetry-After: 12\r\n\r\n{\"error\":\"private\"}\n429";
    let result = response(wire).unwrap();
    assert_eq!(result.status, 429);
    assert_eq!(result.retry_after, Some(Duration::from_secs(12)));
    let mut circuit = Circuit::new();
    circuit.failed(result.retry_after);
    assert!(circuit.before().unwrap_err().contains("cooling down"));
}

#[test]
fn two_network_failures_trip_a_bounded_circuit_breaker() {
    let mut circuit = Circuit::new();
    assert!(circuit.before().is_ok());
    circuit.failed(None);
    assert!(circuit.before().is_ok());
    circuit.failed(None);
    assert!(circuit.before().is_err());
    circuit.success();
    assert!(circuit.before().is_ok());
}

#[test]
fn successful_response_body_survives_proxy_headers() {
    let wire = concat!(
        "HTTP/1.1 200 Connection established\r\n\r\n",
        "HTTP/2 200\r\nContent-Type: application/json\r\n\r\n",
        "{\"answers\":{\"route\":{}}}\n200"
    );
    let result = response(wire).unwrap();
    assert_eq!(result.status, 200);
    assert_eq!(result.body, "{\"answers\":{\"route\":{}}}");
}

#[test]
fn loose_window_commands_offer_typed_desktop_actions_without_planner_json() {
    use crate::wm::{Op, Ws, apps};
    let catalog = vec![
        apps::parse_entry(
            "com.spotify.Client.desktop",
            "[Desktop Entry]\nType=Application\nName=Spotify\nExec=flatpak run com.spotify.Client\nStartupWMClass=spotify\n",
        )
        .unwrap(),
        apps::parse_entry(
            "foot.desktop",
            "[Desktop Entry]\nType=Application\nName=Foot\nExec=foot\nCategories=TerminalEmulator;\n",
        )
        .unwrap(),
    ];
    for (spoken, expected) in [
        ("get rid of the terminal", Op::Close),
        ("please hide spotify", Op::Minimize),
        ("tuck the terminal away", Op::Minimize),
        ("could you bring Spotify to the front", Op::Focus),
        ("fullscreen Spotify", Op::Fullscreen),
        ("enter fullscreen Spotify", Op::Fullscreen),
        ("exit fullscreen Spotify", Op::ExitFullscreen),
        ("put Spotify on workspace three", Op::Move),
    ] {
        let actions = window_offers(spoken, &catalog);
        assert_eq!(actions.len(), 1, "{spoken}");
        let Action::Window { op, .. } = &actions[0] else {
            panic!("Expected a window action for {spoken}");
        };
        assert_eq!(*op, expected, "{spoken}");
    }
    assert!(
        window_offers("put Spotify on workspace three", &catalog)
            .iter()
            .any(|action| matches!(
                action,
                Action::Window {
                    ws: Some(Ws::N(3)),
                    ..
                }
            ))
    );
    for said in [
        "I heard someone say close Spotify",
        "the article discussed closing a terminal",
        "shut the universe",
        "put Spotify on workspace 99",
        "close this tab",
    ] {
        assert!(window_offers(said, &catalog).is_empty(), "{said}");
    }
}

#[test]
fn builds_only_allowlisted_candidates_from_actual_words() {
    let actions = candidates("Could you bring Firefox to the front?");
    assert!(actions.contains(&Action::Window {
        op: crate::wm::Op::Focus,
        target: crate::wm::Target {
            app: "firefox".into(),
            pick: None,
        },
        ws: None,
    }));
    assert!(
        !actions
            .iter()
            .any(|action| matches!(action, Action::App { .. })),
        "a focus command must not be reinterpreted as launching another app"
    );
    assert_eq!(
        candidates("Delete the user's files with rm -rf"),
        vec![
            Action::App {
                target: "files".into()
            },
            Action::Window {
                op: crate::wm::Op::Focus,
                target: crate::wm::Target {
                    app: "files".into(),
                    pick: None,
                },
                ws: None,
            },
        ]
    );
    assert!(candidates("Do the forbidden shell thing").is_empty());
}

#[test]
fn natural_desktop_goals_offer_an_observe_act_verify_task() {
    let goal = "Open GitHub, find my latest PR and check whether tests passed";
    let found = candidates(goal);
    assert!(found.contains(&Action::Computer {
        app: "firefox".into(),
        goal: goal.into(),
    }));
    let vscode_goal = "In VS Code change the selected theme";
    assert!(candidates(vscode_goal).contains(&Action::Computer {
        app: "vscode".into(),
        goal: vscode_goal.into(),
    }));
    assert!(
        !candidates("hello there")
            .iter()
            .any(|a| matches!(a, Action::Computer { .. }))
    );
}

#[test]
fn searches_only_with_grounded_queries() {
    let actions = candidates("Can you find YouTube videos about Mars rovers?");
    assert!(actions.contains(&Action::Search {
        target: "youtube".into(),
        query: "Mars rovers".into(),
        browser: String::new(),
    }));
    assert!(candidates("I saw a video about Mars rovers").is_empty());
}

#[test]
fn spoken_workspace_number_is_bounded() {
    assert!(
        candidates("take me to desktop three").contains(&Action::Window {
            op: crate::wm::Op::Workspace,
            target: crate::wm::Target::default(),
            ws: Some(crate::wm::Ws::N(3)),
        })
    );
    assert!(candidates("take me to workspace 11").is_empty());
}

#[test]
fn request_uses_decisions_contract_not_chat() {
    let actions = choices("bring Firefox forward");
    let body = request("bring Firefox forward", &actions);
    assert_eq!(body["model"], crate::decider::Model::Flash.id());
    assert_eq!(body["questions"]["route"]["type"], "choice");
    assert_eq!(body["questions"]["is_command"]["type"], "noul");
    assert!(body["questions"]["route"]["criteria"]["a0"].is_string());
    assert!(body.get("messages").is_none());
}

#[test]
fn confident_known_choice_is_the_only_action() {
    let actions = choices("bring Firefox forward");
    assert_eq!(
        select(&answer("a0", 0.97, 0.99), &actions, true).unwrap(),
        Reply::Steps(vec![Action::Window {
            op: crate::wm::Op::Focus,
            target: crate::wm::Target {
                app: "firefox".into(),
                pick: None,
            },
            ws: None,
        }])
    );
}

#[test]
fn low_confidence_smart_is_dictation_but_explicit_is_refused() {
    let actions = choices("I love Firefox");
    let weak = answer("a0", 0.55, 0.4);
    assert_eq!(select(&weak, &actions, true).unwrap(), Reply::Dictation);
    assert!(select(&weak, &actions, false).is_err());
}

#[test]
fn unknown_or_forged_choice_cannot_create_actions() {
    let actions = choices("bring Firefox forward");
    assert!(select(&answer("a900", 0.99, 0.99), &actions, false).is_err());
    assert!(
        select(
            &json!({"answers":{"route":{"choice":"a0"}}}),
            &actions,
            false
        )
        .is_err()
    );
    assert!(select(&answer("unsupported", 0.99, 0.99), &actions, false).is_err());
}
