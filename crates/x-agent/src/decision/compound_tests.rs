use std::cell::RefCell;

use super::*;

fn app(target: &str) -> Action {
    Action::App {
        target: target.into(),
    }
}

fn answer(choice: &str, confidence: f64, intent: f64) -> Value {
    let mut probabilities = serde_json::Map::new();
    probabilities.insert(choice.into(), json!(confidence));
    if choice != "dictation" {
        probabilities.insert("dictation".into(), json!(1.0 - confidence));
    }
    json!({"answers": {
        "route": {"choice": choice, "probabilities": probabilities},
        "is_command": {"noul": intent},
    }})
}

fn offers(text: &str) -> Vec<Action> {
    plans::candidates_in(text, &[], "firefox")
}

fn no_rules(_: &str) -> Option<Vec<Action>> {
    None
}

// A small explicit fixture stands in for the separately tested deterministic
// parser. These tests never inspect the user's app catalog, credentials or WM.
fn rules(text: &str) -> Option<Vec<Action>> {
    let actions = match text {
        "open firefox" => vec![app("firefox")],
        "open terminal" => vec![app("terminal")],
        "open github" => vec![Action::Url {
            target: "https://github.com".into(),
            browser: String::new(),
        }],
        "mute audio" => vec![Action::System {
            op: crate::sys::Op::SetMute(true),
        }],
        "open firefox then mute audio" => vec![
            app("firefox"),
            Action::System {
                op: crate::sys::Op::SetMute(true),
            },
        ],
        r#"type "hello and open chrome""# | "type ‘hello and open chrome’" => {
            vec![Action::Type {
                text: "hello and open chrome".into(),
            }]
        }
        "type hello and open Firefox" | "write hello and open Firefox" => vec![Action::Type {
            text: "hello and open Firefox".into(),
        }],
        r#"search google for "rock and roll then open chrome""# => vec![Action::Search {
            target: "google".into(),
            query: "rock and roll then open chrome".into(),
            browser: String::new(),
        }],
        _ => return None,
    };
    Some(actions)
}

fn route(
    text: &str,
    smart: bool,
    send: &dyn Fn(&Value) -> Result<Value, String>,
) -> Result<Reply, String> {
    route_with(
        send,
        crate::decider::Model::Flash.id(),
        text,
        smart,
        &|text| plans::build_with(text, &rules, &offers),
    )
}

#[test]
fn compound_choice_selects_a_complete_ordered_plan() {
    let text = "please bring Firefox forward then please open the terminal";
    let sent = RefCell::new(None);
    let reply = route(text, false, &|body| {
        sent.replace(Some(body.clone()));
        Ok(answer("a0", 0.97, 0.99))
    })
    .unwrap();
    assert_eq!(
        reply,
        Reply::Steps(vec![
            Action::Window {
                op: crate::wm::Op::Focus,
                target: crate::wm::Target {
                    app: "firefox".into(),
                    pick: None
                },
                ws: None,
            },
            app("terminal"),
        ])
    );
    let body = sent.take().unwrap();
    assert_eq!(body["state"]["utterance"], text);
    let description = body["questions"]["route"]["criteria"]["a0"]
        .as_str()
        .unwrap();
    assert!(description.contains("COMPLETE ordered plan"));
    assert!(description.contains("1.") && description.contains("2."));
    assert!(description.contains("firefox") && description.contains("terminal"));
}

#[test]
fn polite_compound_search_inherits_only_an_adjacent_unset_browser() {
    let text = "please open Chrome then search YouTube for cats";
    let plans::Proposals::Choices(choices) = plans::build_with(text, &no_rules, &offers).unwrap()
    else {
        panic!("expected complete candidate plans");
    };
    let search = |browser: &str| Action::Search {
        target: "youtube".into(),
        query: "cats".into(),
        browser: browser.into(),
    };
    let expected = vec![search("chrome")];
    assert_eq!(
        select(&answer("a0", 0.99, 0.99), &choices, false).unwrap(),
        Reply::Steps(expected.clone())
    );
    assert_eq!(choices, vec![expected]);
    let body = request(text, &choices);
    assert!(
        body["questions"]["route"]["criteria"]["a0"]
            .as_str()
            .unwrap()
            .contains(&search("chrome").describe())
    );

    // An explicit destination wins. An intervening step or a non-browser
    // launch is not a browser handoff and must remain in the selected plan.
    for (prefix, browser) in [
        (vec![app("chrome")], "brave"),
        (
            vec![
                app("chrome"),
                Action::System {
                    op: crate::sys::Op::SetMute(true),
                },
            ],
            "",
        ),
        (vec![app("terminal")], ""),
    ] {
        let mut expected = prefix.clone();
        expected.push(search(browser));
        let choices = plans::compose(&[vec![prefix], vec![vec![search(browser)]]]).unwrap();
        assert_eq!(
            select(&answer("a0", 0.99, 0.99), &choices, false).unwrap(),
            Reply::Steps(expected.clone())
        );
        assert_eq!(choices, vec![expected]);
    }
}

#[test]
fn flash_and_full_keep_the_same_choice_only_contract() {
    let bodies = RefCell::new(Vec::new());
    for model in [crate::decider::Model::Flash, crate::decider::Model::Full] {
        route_with(
            &|body| {
                assert_eq!(body["model"], model.id());
                assert_eq!(body["questions"]["route"]["type"], "choice");
                assert_eq!(body["questions"]["is_command"]["type"], "noul");
                assert!(body.get("messages").is_none());
                assert!(body.get("tools").is_none());
                let mut saved = body.clone();
                saved.as_object_mut().unwrap().remove("model");
                bodies.borrow_mut().push(saved);
                Ok(answer("a0", 0.99, 0.99))
            },
            model.id(),
            "please open Firefox then please open terminal",
            false,
            &|text| plans::build_with(text, &no_rules, &offers),
        )
        .unwrap();
    }
    assert_eq!(bodies.borrow()[0], bodies.borrow()[1]);
}

#[test]
fn deterministic_whole_plans_bypass_send_and_are_validated() {
    let never = |_: &Value| -> Result<Value, String> { panic!("deterministic plan reached send") };
    assert_eq!(
        route("open firefox then mute audio", false, &never).unwrap(),
        Reply::Steps(vec![
            app("firefox"),
            Action::System {
                op: crate::sys::Op::SetMute(true)
            },
        ])
    );
    for invalid in [
        Vec::new(),
        vec![app("firefox"); tools::MAX_STEPS + 1],
        vec![Action::System {
            op: crate::sys::Op::SetVolume(101),
        }],
        vec![
            Action::Session {
                goal: "review the code".into(),
            },
            app("firefox"),
        ],
    ] {
        assert!(
            route_with(&never, "fixture", "anything", false, &|text| {
                plans::build_with(text, &|_| Some(invalid.clone()), &offers)
            })
            .is_err()
        );
    }
}

#[test]
fn unsupported_later_clauses_never_reach_send_or_become_partial_launches() {
    let never = |_: &Value| -> Result<Value, String> { panic!("incomplete plan reached send") };
    for text in [
        "please open Firefox then delete all files",
        "please open Firefox and delete all files",
        "please open Firefox and then do the forbidden shell thing",
        "please open Firefox then I love terminal windows",
        "I love Firefox then please open terminal",
        "please open Firefox then if it is ready open terminal",
        "please open Firefox then do not open terminal",
        "please open Firefox then open terminal if I ask later",
        "please open Firefox then send a message with terminal",
        "please open Firefox then run terminal",
        "please open Firefox then sneeze at the files",
        "please open Firefox then click the first result",
        "please open Firefox then close a Chrome tab",
        "please open Firefox then close Firefox, Chrome",
        "please open Firefox then close Firefox and Chrome",
        "please open Firefox then hide a Chrome tab",
        "please open Firefox then mute Chrome",
        "please open Firefox then ",
    ] {
        assert!(route(text, false, &never).is_err(), "{text}");
        assert_eq!(
            route(text, true, &never).unwrap(),
            Reply::Dictation,
            "{text}"
        );
    }
}

#[test]
fn quoted_payloads_keep_delimiters_and_supported_later_steps() {
    for text in [
        r#"please open terminal then type "hello and open chrome" then mute audio"#,
        "please open terminal then type ‘hello and open chrome’ then mute audio",
    ] {
        assert_eq!(
            route(text, false, &|_| Ok(answer("a0", 0.99, 0.99))).unwrap(),
            Reply::Steps(vec![
                app("terminal"),
                Action::Type {
                    text: "hello and open chrome".into()
                },
                Action::System {
                    op: crate::sys::Op::SetMute(true)
                },
            ]),
            "{text}"
        );
    }
    let text = r#"please search google for "rock and roll then open chrome" then open terminal"#;
    assert_eq!(
        route(text, false, &|_| Ok(answer("a0", 0.99, 0.99))).unwrap(),
        Reply::Steps(vec![
            Action::Search {
                target: "google".into(),
                query: "rock and roll then open chrome".into(),
                browser: String::new()
            },
            app("terminal"),
        ])
    );
}

#[test]
fn unquoted_search_and_type_payloads_are_never_split_into_commands() {
    for text in [
        "Can you search for rock and roll",
        "Could you please search for salt and open Firefox",
        "please type hello and open Firefox",
        "please type rock 'n' roll then open Firefox",
        "can you search for don't panic and roll",
    ] {
        assert_eq!(
            tools::sequence::decision_steps(text).unwrap(),
            vec![text.to_string()]
        );
    }
    let text = "Can you search for rock and roll";
    assert_eq!(
        route(text, false, &|_| Ok(answer("a0", 0.99, 0.99))).unwrap(),
        Reply::Steps(vec![Action::Search {
            target: "google".into(),
            query: "rock and roll".into(),
            browser: String::new(),
        }])
    );
}

#[test]
fn polite_single_literals_never_offer_incidental_app_actions() {
    for (text, action) in [
        (
            "please type hello and open Firefox",
            Action::Type {
                text: "hello and open Firefox".into(),
            },
        ),
        (
            "Can you please write hello and open Firefox",
            Action::Type {
                text: "hello and open Firefox".into(),
            },
        ),
        (
            "Could you please search for salt and open Firefox",
            Action::Search {
                target: "google".into(),
                query: "salt and open Firefox".into(),
                browser: String::new(),
            },
        ),
        (
            r#"google youtube "cats" then open terminal"#,
            Action::Search {
                target: "google".into(),
                query: r#"youtube "cats" then open terminal"#.into(),
                browser: String::new(),
            },
        ),
        (
            r#"please google youtube "cats" then open terminal"#,
            Action::Search {
                target: "google".into(),
                query: r#"youtube "cats" then open terminal"#.into(),
                browser: String::new(),
            },
        ),
    ] {
        let plans::Proposals::Choices(choices) = plans::build_with(text, &rules, &offers).unwrap()
        else {
            panic!("expected validated literal choices: {text}")
        };
        assert_eq!(choices, vec![vec![action.clone()]], "{text}");
        assert_eq!(
            select(&answer("a0", 0.99, 0.99), &choices, false).unwrap(),
            Reply::Steps(vec![action]),
            "{text}"
        );
    }
    for text in [
        r#"please type "Firefox" trailing words"#,
        r#"please search for "Firefox" trailing words"#,
    ] {
        assert!(
            route(text, false, &|_| panic!(
                "malformed single literal reached send"
            ))
            .is_err()
        );
    }
    assert!(
        plans::build_with("please type hello and open Firefox", &no_rules, &offers).is_err(),
        "an unavailable type parser must not fall back to an app found in its payload"
    );
}

#[test]
fn malformed_quotes_and_unrecognized_payload_mixtures_are_refused_atomically() {
    let never = |_: &Value| -> Result<Value, String> { panic!("malformed literal reached send") };
    for text in [
        r#"please open terminal then type "hello and open Firefox"#,
        r#"please open terminal then type "Firefox" trailing words then open terminal"#,
        r#"please search for "Firefox" trailing words then open terminal"#,
        r#"please open terminal then type "hello and open chrome" then delete all files"#,
    ] {
        assert!(route(text, false, &never).is_err(), "{text}");
    }
}

#[test]
fn unicode_query_offsets_and_quoted_markers_preserve_original_text() {
    for (text, expected) in [
        ("İ Can you search for 😀 中文", "😀 中文"),
        ("Can you search for café İ ǅ ß?", "café İ ǅ ß"),
        (
            r#"Can you search for "all about Mars and roll""#,
            "all about Mars and roll",
        ),
        (
            "Can you search for ‘rock for free and roll’",
            "rock for free and roll",
        ),
    ] {
        assert!(
            offers(text).contains(&Action::Search {
                target: "google".into(),
                query: expected.into(),
                browser: String::new(),
            }),
            "{text}"
        );
    }
}

#[test]
fn explicit_lookup_payloads_keep_every_word_and_the_literal_site_mentions() {
    for (clause, expected) in [
        ("google Rust for beginners", "Rust for beginners"),
        (
            r#"google "Rust for beginners and beyond""#,
            "Rust for beginners and beyond",
        ),
        (
            "lookup İ Rust for 中文 beginners",
            "İ Rust for 中文 beginners",
        ),
        (
            "look up Rust about traits on GitHub",
            "Rust about traits on GitHub",
        ),
        (
            "search for GitHub actions for beginners",
            "GitHub actions for beginners",
        ),
    ] {
        let text = format!("please open terminal then {clause}");
        assert_eq!(
            route(&text, false, &|_| Ok(answer("a0", 0.99, 0.99))).unwrap(),
            Reply::Steps(vec![
                app("terminal"),
                Action::Search {
                    target: "google".into(),
                    query: expected.into(),
                    browser: String::new(),
                }
            ]),
            "{text}"
        );
    }
}

#[test]
fn whole_computer_goal_is_retained_without_a_partial_url_fallback() {
    let goal = "Open GitHub, find my latest PR and check whether tests passed";
    let proposals = plans::build_with(goal, &rules, &offers).unwrap();
    let plans::Proposals::Choices(choices) = proposals else {
        panic!("expected a choice")
    };
    assert_eq!(
        choices,
        vec![vec![Action::Computer {
            app: "firefox".into(),
            goal: goal.into()
        }]]
    );
    assert_eq!(
        select(&answer("a0", 0.99, 0.99), &choices, false).unwrap(),
        Reply::Steps(choices[0].clone())
    );
    for text in [
        "open github then check whether tests passed",
        "Open GitHub, find my latest PR then delete all files",
        "Open GitHub, find my latest PR then if tests passed open Firefox",
    ] {
        assert!(plans::build_with(text, &rules, &offers).is_err(), "{text}");
    }
}

#[test]
fn too_many_clauses_actions_or_options_never_drop_a_prefix() {
    let never = |_: &Value| -> Result<Value, String> { panic!("unbounded plan reached send") };
    let too_many = std::iter::repeat_n("please open Firefox", tools::MAX_STEPS + 1)
        .collect::<Vec<_>>()
        .join(" then ");
    assert!(route(&too_many, false, &never).is_err());
    assert!(route(&"x".repeat(tools::MAX_TRANSCRIPT + 1), false, &never).is_err());

    let over_options = (0..=MAX_CANDIDATES)
        .map(|i| Action::Url {
            target: format!("https://example.org/{i}"),
            browser: String::new(),
        })
        .collect::<Vec<_>>();
    assert!(
        plans::build_with("please open a website", &no_rules, &|_| over_options
            .clone())
        .is_err()
    );
    assert!(
        plans::compose(&[
            vec![vec![app("firefox")]; 4],
            vec![vec![app("terminal")]; 4]
        ])
        .is_err()
    );
    assert!(
        plans::compose(&[
            vec![vec![app("firefox"); 3]],
            vec![vec![app("terminal"); 3]]
        ])
        .is_err()
    );
    assert!(plans::compose(&[vec![vec![app("firefox")]], Vec::new()]).is_err());
    let allowed = plans::compose(&[
        vec![vec![app("firefox")]; 3],
        vec![vec![app("terminal")]; 4],
    ])
    .unwrap();
    assert_eq!(allowed.len(), MAX_CANDIDATES);
    assert!(
        allowed
            .iter()
            .all(|plan| plan == &vec![app("firefox"), app("terminal")])
    );
}

#[test]
fn uncertain_dictation_or_unsupported_choices_return_no_partial_plan() {
    let plans = vec![vec![app("firefox"), app("terminal")]];
    for response in [
        answer("a0", 0.84, 0.99),
        answer("a0", 0.99, 0.89),
        answer("dictation", 0.99, 0.99),
    ] {
        assert_eq!(select(&response, &plans, true).unwrap(), Reply::Dictation);
        assert!(select(&response, &plans, false).is_err());
    }
    let mut tied = answer("a0", 0.9, 0.99);
    tied["answers"]["route"]["probabilities"]["unsupported"] = json!(0.8);
    assert_eq!(select(&tied, &plans, true).unwrap(), Reply::Dictation);
    assert!(select(&answer("unsupported", 0.99, 0.99), &plans, true).is_err());
}

#[test]
fn all_choice_labels_and_probability_entries_must_be_valid() {
    let plans = vec![vec![app("firefox"), app("terminal")]];
    for label in ["a00", "a+0", "a01", "a1", "a900", "a0 ", "action0", ""] {
        assert!(
            select(&answer(label, 0.1, 0.1), &plans, true).is_err(),
            "{label}"
        );
    }
    for value in [
        json!(null),
        json!("0.01"),
        json!("NaN"),
        json!(true),
        json!(-0.1),
        json!(1.1),
    ] {
        let mut response = answer("a0", 0.99, 0.99);
        response["answers"]["route"]["probabilities"]["unsupported"] = value;
        assert!(select(&response, &plans, true).is_err());
    }
    let mut unknown = answer("a0", 0.99, 0.99);
    unknown["answers"]["route"]["probabilities"]["a00"] = json!(0.0);
    assert!(select(&unknown, &plans, false).is_err());
}

#[test]
fn selected_whole_plan_is_revalidated() {
    for plan in [
        Vec::new(),
        vec![app("firefox"); tools::MAX_STEPS + 1],
        vec![
            Action::System {
                op: crate::sys::Op::SetVolume(101),
            },
            app("firefox"),
        ],
        vec![
            Action::Computer {
                app: "firefox".into(),
                goal: "read the page".into(),
            },
            Action::Type {
                text: "unbound text".into(),
            },
        ],
    ] {
        assert!(select(&answer("a0", 0.99, 0.99), &[plan], false).is_err());
    }
}
