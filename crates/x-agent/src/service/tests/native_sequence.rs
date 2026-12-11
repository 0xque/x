//! Service planning and execution against the real native-window controller.
//! The backend supplies deterministic state; no physical desktop is claimed.

use super::*;
use crate::wm::{self, Backend, Cap, Cmd, Controller, Place, WinInfo, WindowTarget, WmError};

struct World {
    windows: Vec<WinInfo>,
    focused: Option<String>,
    commands: Vec<Cmd>,
    workspace: i64,
    dispatched: Vec<String>,
}

#[derive(Clone)]
struct Native(Arc<Mutex<World>>);

impl Backend for Native {
    fn name(&self) -> &'static str {
        "compound-target-fixture"
    }

    fn caps(&self) -> Vec<Cap> {
        vec![
            Cap::List,
            Cap::Focus,
            Cap::MoveToWorkspace,
            Cap::SwitchWorkspace,
            Cap::Floating,
            Cap::Geometry,
            Cap::Close,
        ]
    }

    fn windows(&self) -> Result<Vec<WinInfo>, WmError> {
        Ok(self.0.lock().unwrap().windows.clone())
    }

    fn focused(&self) -> Result<Option<String>, WmError> {
        Ok(self.0.lock().unwrap().focused.clone())
    }

    fn workspace(&self) -> Result<i64, WmError> {
        Ok(self.0.lock().unwrap().workspace)
    }

    fn run(&self, command: &Cmd) -> Result<(), WmError> {
        let mut world = self.0.lock().unwrap();
        world.commands.push(command.clone());
        match command {
            Cmd::Workspace(n) => world.workspace = *n,
            Cmd::Focus(id) => world.focused = Some(id.clone()),
            Cmd::Floating { win, on, .. } => {
                world
                    .windows
                    .iter_mut()
                    .find(|w| w.id == win.id)
                    .unwrap()
                    .floating = Some(*on);
            }
            Cmd::Geometry {
                win, before, to, ..
            } => {
                world
                    .windows
                    .iter_mut()
                    .find(|window| window.id == win.id)
                    .unwrap()
                    .geometry = Some(wm::Geometry {
                    rect: *to,
                    ..*before
                });
            }
            Cmd::Close(id) => world.windows.retain(|window| &window.id != id),
            Cmd::Move { win, to } => {
                let window = world
                    .windows
                    .iter_mut()
                    .find(|window| &window.id == win)
                    .unwrap();
                window.place = to.clone();
                if let Place::N(workspace) = to {
                    window.workspace = *workspace;
                }
            }
            _ => unreachable!("fixture does not implement this mutation"),
        }
        Ok(())
    }
}

struct NativeLauncher {
    native: Native,
    controller: Mutex<Controller>,
}

impl Launcher for NativeLauncher {
    fn launch(&self, _: &Action) -> Result<String, String> {
        panic!("the service must use its prepared execution boundary")
    }

    fn prepare_window(&self, request: &wm::Request) -> Result<Option<WindowTarget>, String> {
        if matches!(
            request.op,
            wm::Op::List
                | wm::Op::Keys
                | wm::Op::Workspace
                | wm::Op::ReturnWorkspace
                | wm::Op::Undo
        ) {
            return Ok(None);
        }
        self.controller
            .lock()
            .unwrap()
            .prepare_window(request)
            .map(Some)
            .map_err(|error| error.to_string())
    }

    fn execute_prepared(
        &self,
        action: &Action,
        prepared: Option<&wm::CloseTarget>,
        stop: &Cancellation,
    ) -> Result<tools::ExecutionOutcome, String> {
        if let Action::Window { op, target, ws } = action {
            return self
                .controller
                .lock()
                .unwrap()
                .run_with_target_scoped(
                    &wm::Request {
                        op: op.clone(),
                        target: target.clone(),
                        ws: ws.clone(),
                    },
                    prepared,
                    stop,
                )
                .map(tools::ExecutionOutcome::from)
                .map_err(|error| error.to_string());
        }
        stop.check()?;
        self.native
            .0
            .lock()
            .unwrap()
            .dispatched
            .push(action.describe());
        Ok(tools::ExecutionOutcome::launched("fixture dispatch"))
    }
}

fn window(id: &str, pid: u32, class: &str) -> WinInfo {
    WinInfo {
        id: id.into(),
        pid,
        class: class.into(),
        title: format!("Reviewed {id}"),
        workspace: 1,
        place: Place::N(1),
        minimized: false,
        maximized: false,
        fullscreen: None,
        floating: Some(false),
        geometry: None,
        recent: u32::MAX,
    }
}

fn native_rig() -> (Service, Arc<NativeLauncher>) {
    let native = Native(Arc::new(Mutex::new(World {
        windows: vec![
            window("browser", 10, "firefox"),
            window("editor", 20, "code"),
        ],
        focused: Some("editor".into()),
        commands: vec![],
        workspace: 1,
        dispatched: vec![],
    })));
    let launcher = Arc::new(NativeLauncher {
        controller: Mutex::new(Controller::new(Box::new(native.clone()))),
        native,
    });
    (
        Service::new(Arc::new(FakeStt::default()), launcher.clone(), None),
        launcher,
    )
}

pub(super) fn native_service() -> Service {
    native_rig().0
}

fn untouched(launcher: &NativeLauncher) {
    let world = launcher.native.0.lock().unwrap();
    assert!(world.commands.is_empty());
    assert!(world.dispatched.is_empty());
}

#[test]
fn spoken_resize_requires_review_and_keeps_its_exact_target() {
    let (service, launcher) = native_rig();
    service.set_trust_actions(true);
    {
        let mut world = launcher.native.0.lock().unwrap();
        let window = &mut world.windows[1];
        window.floating = Some(true);
        window.fullscreen = Some(false);
        window.geometry = Some(wm::Geometry {
            workspace_id: 101,
            area: wm::Rect {
                x: 0,
                y: 0,
                width: 1024,
                height: 768,
            },
            rect: wm::Rect {
                x: 10,
                y: 20,
                width: 320,
                height: 240,
            },
        });
    }
    assert!(
        service
            .preview_ambient_command("resize this window to 600 by 480")
            .unwrap()
            .is_none()
    );
    assert!(
        service
            .plan_spoken("focus firefox then center firefox", Mode::Actions)
            .is_err()
    );
    let task = service
        .plan_spoken("resize this window to 600 by 480", Mode::Actions)
        .unwrap();
    assert_eq!(task.phase, Phase::AwaitingApproval);
    service.approve_if_automatic(task.id).unwrap();
    untouched(&launcher);

    launcher.native.0.lock().unwrap().focused = Some("browser".into());
    service.approve(task.id).unwrap();
    assert_eq!(
        wait_for(&service, |s| !s.phase.is_busy()).action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    let world = launcher.native.0.lock().unwrap();
    assert!(
        matches!(world.commands.as_slice(), [Cmd::Geometry { win, workspace: 1, .. }]
        if win.id == "editor" && win.pid == 20)
    );
    assert_eq!(world.windows[0].geometry, None);
    assert_eq!(
        world.windows[1].geometry.unwrap().rect,
        wm::Rect {
            x: 10,
            y: 20,
            width: 600,
            height: 480
        }
    );
}

#[test]
fn spoken_floating_stays_bound_and_requires_manual_review_with_trust_enabled() {
    let (service, launcher) = native_rig();
    service.set_trust_actions(true);
    assert!(
        service
            .preview_ambient_command("float this window")
            .unwrap()
            .is_none()
    );
    assert!(
        service
            .plan_spoken("focus firefox then float firefox", Mode::Actions)
            .is_err()
    );
    let task = service
        .plan_spoken("float this window", Mode::Actions)
        .unwrap();
    assert_eq!(task.phase, Phase::AwaitingApproval);
    service.approve_if_automatic(task.id).unwrap();
    assert_eq!(service.snapshot(0).phase, Phase::AwaitingApproval);
    untouched(&launcher);

    launcher.native.0.lock().unwrap().focused = Some("browser".into());
    service.approve(task.id).unwrap();
    let done = wait_for(&service, |state| !state.phase.is_busy());
    assert_eq!(done.action_outcome, Some(ActionCompletion::Confirmed));
    let state = launcher.native.0.lock().unwrap();
    assert_eq!(state.windows[0].floating, Some(false));
    assert_eq!(state.windows[1].floating, Some(true));
    assert!(
        matches!(state.commands.as_slice(), [Cmd::Floating { win, workspace: 1, on: true }]
        if win.id == "editor" && win.pid == 20 && win.class == "code")
    );
}

#[test]
fn spoken_workspace_return_uses_a_verified_standalone_switch() {
    let (service, launcher) = native_rig();
    let run = |text| {
        let task = service.plan_spoken(text, Mode::Actions).unwrap();
        assert_eq!(task.phase, Phase::AwaitingApproval);
        service.approve(task.id).unwrap();
        wait_for(&service, |state| !state.phase.is_busy())
    };

    assert!(
        service
            .preview_ambient_command("return to the last workspace")
            .unwrap()
            .is_none()
    );
    assert!(
        service
            .plan_spoken(
                "switch to workspace 2 then return to the last workspace",
                Mode::Actions
            )
            .is_err()
    );
    untouched(&launcher);

    assert_eq!(
        run("switch to workspace 3").action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    let return_task = service
        .plan_spoken("return to the last workspace", Mode::Actions)
        .unwrap();
    assert_eq!(return_task.phase, Phase::AwaitingApproval);
    assert_eq!(
        launcher.native.0.lock().unwrap().commands,
        [Cmd::Workspace(3)]
    );
    service.approve(return_task.id).unwrap();
    assert_eq!(
        wait_for(&service, |state| !state.phase.is_busy()).action_outcome,
        Some(ActionCompletion::Confirmed)
    );
    {
        let state = launcher.native.0.lock().unwrap();
        assert_eq!(state.workspace, 1);
        assert_eq!(state.commands, [Cmd::Workspace(3), Cmd::Workspace(1)]);
    }
    launcher.native.0.lock().unwrap().workspace = 2;
    assert_eq!(run("return to the last workspace").phase, Phase::Failed);
    assert_eq!(launcher.native.0.lock().unwrap().commands.len(), 2);
}

#[test]
fn compound_named_windows_are_bound_before_review_and_verified_in_order() {
    let (service, launcher) = native_rig();
    let task = service
        .plan(
            "focus firefox then move firefox to workspace 3",
            Mode::Actions,
        )
        .unwrap();
    assert_eq!(task.phase, Phase::AwaitingApproval);
    assert_eq!(task.steps.len(), 2);
    assert!(
        task.steps
            .iter()
            .all(|step| step.title.contains("Reviewed browser"))
    );
    {
        let state = service.lock();
        for request in &state.actions {
            let reference = request.close_target.as_ref().unwrap().identity().unwrap();
            assert_eq!(reference.id, "browser");
            assert_eq!(reference.pid, 10);
            assert_eq!(reference.class, "firefox");
            assert!(request.reference_expires.is_some());
        }
    }
    untouched(&launcher);
    service.approve(task.id).unwrap();
    let done = wait_for(&service, |state| !state.phase.is_busy());
    assert_eq!(done.phase, Phase::Completed);
    assert_eq!(done.action_outcome, Some(ActionCompletion::Confirmed));
    assert_eq!(
        launcher.native.0.lock().unwrap().commands,
        [
            Cmd::Focus("browser".into()),
            Cmd::Move {
                win: "browser".into(),
                to: Place::N(3),
            },
        ]
    );
}

#[test]
fn compound_close_keeps_manual_review_and_rejects_changed_focus() {
    let (service, launcher) = native_rig();
    service.set_trust_actions(true);
    let task = service
        .plan("close this window then open terminal", Mode::Actions)
        .unwrap();
    assert_eq!(service.snapshot(0).phase, Phase::AwaitingApproval);
    assert!(task.steps[0].title.contains("Reviewed editor"));
    untouched(&launcher);
    launcher.native.0.lock().unwrap().focused = Some("browser".into());
    service.approve(task.id).unwrap();
    let done = wait_for(&service, |state| !state.phase.is_busy());
    assert_eq!(done.phase, Phase::Failed);
    assert!(
        done.task
            .unwrap()
            .error
            .unwrap()
            .contains("approved window changed")
    );
    untouched(&launcher);
}

#[test]
fn compound_close_rejects_recycled_native_identity() {
    let (service, launcher) = native_rig();
    let task = service
        .plan("close firefox then open terminal", Mode::Actions)
        .unwrap();
    launcher.native.0.lock().unwrap().windows[0].pid = 99;
    service.approve(task.id).unwrap();
    let done = wait_for(&service, |state| !state.phase.is_busy());
    assert_eq!(done.phase, Phase::Failed);
    untouched(&launcher);
}

#[test]
fn compound_target_cannot_outlive_native_reference_expiry() {
    let (service, launcher) = native_rig();
    let task = service
        .plan("close firefox then open terminal", Mode::Actions)
        .unwrap();
    service.lock().actions[0]
        .close_target
        .as_mut()
        .unwrap()
        .bound_until(Instant::now());
    service.approve(task.id).unwrap();
    let done = wait_for(&service, |state| !state.phase.is_busy());
    assert_eq!(done.phase, Phase::Failed);
    assert!(done.task.unwrap().error.unwrap().contains("expired"));
    untouched(&launcher);
}

#[test]
fn compound_unobserved_launches_and_changed_context_fail_before_dispatch() {
    for text in [
        "open firefox then move firefox to workspace 3",
        "open firefox then close this window",
        "focus firefox then close this window",
        "focus firefox then focus the previous window",
    ] {
        let (service, launcher) = native_rig();
        service.set_trust_actions(true);
        assert!(service.plan(text, Mode::Actions).is_err(), "{text}");
        assert_eq!(service.snapshot(0).phase, Phase::Idle, "{text}");
        untouched(&launcher);
    }
}

#[test]
fn compound_missing_or_ambiguous_later_target_never_runs_its_valid_prefix() {
    for ambiguous in [false, true] {
        let (service, launcher) = native_rig();
        {
            let mut world = launcher.native.0.lock().unwrap();
            if ambiguous {
                world.windows.push(window("other-browser", 30, "firefox"));
            } else {
                world.windows.retain(|window| window.class != "firefox");
            }
        }
        service.set_trust_actions(true);
        let error = service
            .plan("volume to 30% then close firefox", Mode::Actions)
            .unwrap_err();
        assert!(
            error.contains("exact existing window") || error.contains("No open window"),
            "{error}"
        );
        let state = service.snapshot(0);
        assert_eq!(state.phase, Phase::Idle);
        assert!(state.task.is_none());
        assert!(state.window_question.is_none());
        untouched(&launcher);
    }
}

#[test]
fn compound_legacy_launcher_cannot_bypass_exact_target_binding() {
    let (service, _, launcher) = rig();
    service.set_trust_actions(true);
    assert!(
        service
            .plan("volume to 30% then close firefox", Mode::Actions)
            .unwrap_err()
            .contains("exact existing window")
    );
    assert_eq!(service.snapshot(0).phase, Phase::Idle);
    assert!(launcher.launched.lock().unwrap().is_empty());
}

#[test]
fn compound_model_plan_uses_the_same_exact_target_and_approval_boundary() {
    let (service, launcher) = native_rig();
    service.set_trust_actions(true);
    service.set_planner(Some(Arc::new(FakePlanner(Ok(tools::Reply::Steps(vec![
        Action::Window {
            op: wm::Op::Close,
            target: wm::Target {
                app: "firefox".into(),
                pick: None,
            },
            ws: None,
        },
        Action::App {
            target: "terminal".into(),
        },
    ]))))));
    let task = service
        .plan(
            "please dismiss my browser and bring up a shell",
            Mode::Actions,
        )
        .unwrap();
    assert_eq!(service.snapshot(0).phase, Phase::AwaitingApproval);
    assert!(task.steps[0].title.contains("Reviewed browser"));
    assert_eq!(
        task.steps[0].request.as_ref().unwrap().origin,
        Origin::Decider
    );
    untouched(&launcher);
    launcher.native.0.lock().unwrap().windows[0].class = "unexpected-app".into();
    service.approve(task.id).unwrap();
    assert_eq!(
        wait_for(&service, |state| !state.phase.is_busy()).phase,
        Phase::Failed
    );
    untouched(&launcher);
}
