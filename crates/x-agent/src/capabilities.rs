//! Authoritative typed capability metadata for X's executable Action registry.
//!
//! The registry is tied exhaustively to `Action`: adding an Action requires a
//! descriptor before it compiles. Execution still occurs only through the existing
//! typed handlers; catalog metadata never grants authority or bypasses policy.

mod discovery;
mod documents;
mod notes;
mod schedule;

pub use discovery::{categories, search, search_in_category};
use schedule::{LOCAL_SCHEDULE_READ, LOCAL_SCHEDULE_WRITE};

use serde::Serialize;

use crate::browser_tab::Op as Tab;
use crate::sys::{Capability as SystemCapability, Op as Sys};
use crate::tools::{Action, Requirement, Risk};
use crate::wm::{Cap, Op, SupportState};

const ALL: &[&str] = &["linux", "macos", "windows"];
const LIN_WIN: &[&str] = &["linux", "windows"];
const LIN_MAC: &[&str] = &["linux", "macos"];
const LIN: &[&str] = &["linux"];

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ParameterKind {
    InstalledApp,
    PublicHttpsUrl,
    LoopbackHttpUrl,
    OptionalBrowser,
    SearchSite,
    Text,
    CaptureMode,
    Percent,
    Boolean,
    WindowTarget,
    Workspace,
    ScopedDirectory,
    FileExtension,
    TimePeriod,
    OffsetDateTime,
    ProjectRef,
    TaskRef,
    RunRef,
    GitHubRepository,
    PullRequestNumber,
    GitHubAccount,
    GitBranch,
    GitCommit,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Parameter {
    pub name: &'static str,
    pub kind: ParameterKind,
    pub description: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OutputKind {
    LaunchReceipt,
    NativeWindow,
    SystemState,
    ClipboardReceipt,
    OwnedPath,
    LocalFile,
    Observation,
    WorkResult,
    LoopbackEndpoint,
    PullRequest,
    CiStatus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct Output {
    pub name: &'static str,
    pub kind: OutputKind,
    pub description: &'static str,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Handler {
    NativeAction,
    WorkService,
    ContextService,
    WorkflowService,
    ComputerService,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verification {
    DispatchOnly,
    NativeReadback,
    SystemReadback,
    ClipboardReadback,
    OwnedFileWrite,
    Observation,
    DeliveryOnly,
    RemoteReadback,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Undo {
    None,
    Conditional,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Cancellation {
    BeforeDispatch,
    Cooperative,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AvailabilityState {
    Available,
    NeedsRuntime,
    NeedsPermission,
    Unavailable,
}

impl AvailabilityState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Available => "Backend detected",
            Self::NeedsRuntime => "Runtime check needed",
            Self::NeedsPermission => "Permission check needed",
            Self::Unavailable => "Unavailable",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Availability {
    pub state: AvailabilityState,
    pub reason: String,
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Capability {
    pub id: &'static str,
    pub category: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub example: &'static str,
    pub parameters: &'static [Parameter],
    pub outputs: &'static [Output],
    pub risk: Risk,
    pub permissions: &'static [Requirement],
    pub platforms: &'static [&'static str],
    pub handler: Handler,
    pub verification: Verification,
    pub cancellation: Cancellation,
    pub timeout_secs: u64,
    pub undo: Undo,
    pub preconditions: &'static str,
}

fn stricter(left: AvailabilityState, right: AvailabilityState) -> AvailabilityState {
    use AvailabilityState::{Available, NeedsPermission, NeedsRuntime, Unavailable};
    match (left, right) {
        (Unavailable, _) | (_, Unavailable) => Unavailable,
        (NeedsPermission, _) | (_, NeedsPermission) => NeedsPermission,
        (NeedsRuntime, _) | (_, NeedsRuntime) => NeedsRuntime,
        (Available, Available) => Available,
    }
}

fn system_availability(
    available: &[SystemCapability],
    capability: SystemCapability,
    label: &str,
) -> Availability {
    let supported = available.contains(&capability);
    Availability {
        state: if supported {
            AvailabilityState::Available
        } else {
            AvailabilityState::Unavailable
        },
        reason: if supported {
            format!("{label} backend detected")
        } else {
            format!("{label} backend not detected")
        },
    }
}

impl Capability {
    pub fn availability(&self) -> Availability {
        if !self.platforms.contains(&std::env::consts::OS) {
            return Availability {
                state: AvailabilityState::Unavailable,
                reason: format!("not implemented for {}", std::env::consts::OS),
            };
        }

        let needs_windows = self
            .permissions
            .iter()
            .any(|requirement| matches!(requirement, Requirement::Window(_)));
        let window_report = needs_windows.then(crate::wm::report);
        let system_caps = crate::sys::capabilities(&crate::sys::Local);
        let mut state = AvailabilityState::Available;
        let mut reasons = Vec::new();

        for requirement in self.permissions {
            let current = match requirement {
                Requirement::Window(capability) => {
                    let support = window_report
                        .as_ref()
                        .and_then(|report| {
                            report
                                .capabilities
                                .iter()
                                .find(|entry| entry.capability == *capability)
                        })
                        .map(|entry| entry.state);
                    match support {
                        Some(SupportState::Supported) => Availability {
                            state: AvailabilityState::Available,
                            reason: format!("{capability:?} desktop operation detected"),
                        },
                        Some(SupportState::NeedsPermission) => Availability {
                            state: AvailabilityState::NeedsPermission,
                            reason: format!("{capability:?} needs desktop permission"),
                        },
                        Some(SupportState::Partial) => Availability {
                            state: AvailabilityState::NeedsRuntime,
                            reason: format!(
                                "{capability:?} is only partially available on this desktop"
                            ),
                        },
                        _ => Availability {
                            state: AvailabilityState::Unavailable,
                            reason: format!(
                                "{capability:?} is not supported by the selected desktop backend"
                            ),
                        },
                    }
                }
                Requirement::Launch => Availability {
                    state: AvailabilityState::NeedsRuntime,
                    reason: "the exact launch target is resolved at planning".into(),
                },
                Requirement::KeyboardInput => {
                    #[cfg(target_os = "linux")]
                    let available = crate::tools::which("wtype").is_some();
                    #[cfg(windows)]
                    let available = true;
                    #[cfg(not(any(target_os = "linux", windows)))]
                    let available = false;
                    Availability {
                        state: if available {
                            AvailabilityState::Available
                        } else {
                            AvailabilityState::Unavailable
                        },
                        reason: if available {
                            "bounded keyboard-input backend detected".into()
                        } else {
                            "bounded keyboard-input backend is unavailable".into()
                        },
                    }
                }
                Requirement::KeyboardShortcuts => Availability {
                    state: AvailabilityState::NeedsRuntime,
                    reason: "the compositor shortcut source is checked when queried".into(),
                },
                Requirement::ClipboardWrite => {
                    #[cfg(target_os = "linux")]
                    let available = crate::tools::which("wl-copy").is_some()
                        && crate::tools::which("wl-paste").is_some();
                    #[cfg(any(windows, target_os = "macos"))]
                    let available = true;
                    Availability {
                        state: if available {
                            AvailabilityState::Available
                        } else {
                            AvailabilityState::Unavailable
                        },
                        reason: if available {
                            "clipboard write/readback backend detected".into()
                        } else {
                            "clipboard write/readback backend is unavailable".into()
                        },
                    }
                }
                Requirement::ScreenCapture => {
                    #[cfg(target_os = "linux")]
                    let helper = crate::tools::which("grim").is_some();
                    #[cfg(not(target_os = "linux"))]
                    let helper = true;
                    Availability {
                        state: if helper {
                            AvailabilityState::NeedsPermission
                        } else {
                            AvailabilityState::Unavailable
                        },
                        reason: if helper {
                            "capture mode and OS screen permission are checked at execution".into()
                        } else {
                            "screen capture helper is unavailable".into()
                        },
                    }
                }
                Requirement::Accessibility => Availability {
                    state: AvailabilityState::NeedsPermission,
                    reason: "target-specific accessibility and app grants are checked at execution"
                        .into(),
                },
                Requirement::SystemAudio => {
                    system_availability(&system_caps, SystemCapability::Audio, "audio")
                }
                Requirement::SystemBrightness => {
                    system_availability(&system_caps, SystemCapability::Brightness, "brightness")
                }
                Requirement::SystemMedia => {
                    system_availability(&system_caps, SystemCapability::Media, "media")
                }
                Requirement::SystemBattery => {
                    let available = crate::sys::battery_status_available();
                    Availability {
                        state: if available {
                            AvailabilityState::Available
                        } else {
                            AvailabilityState::Unavailable
                        },
                        reason: if available {
                            "readable Linux system battery detected".into()
                        } else {
                            "Linux did not report a readable system battery".into()
                        },
                    }
                }
                Requirement::LocalNotes => Availability {
                    state: AvailabilityState::NeedsRuntime,
                    reason: "owner-local note storage is checked at review".into(),
                },
                Requirement::LocalDocuments => Availability {
                    state: AvailabilityState::NeedsRuntime,
                    reason:
                        "the exact local folder and kernel descriptor support are checked at review"
                            .into(),
                },
                Requirement::ScopedFiles => {
                    let available = dirs::home_dir().is_some_and(|home| {
                        std::fs::symlink_metadata(home.join("Downloads")).is_ok_and(|metadata| {
                            metadata.is_dir() && !metadata.file_type().is_symlink()
                        })
                    });
                    Availability {
                        state: if available {
                            AvailabilityState::Available
                        } else {
                            AvailabilityState::Unavailable
                        },
                        reason: if available {
                            "ordinary local Downloads folder detected".into()
                        } else {
                            "ordinary local Downloads folder is unavailable".into()
                        },
                    }
                }
                Requirement::LocalTimers => Availability {
                    state: AvailabilityState::NeedsRuntime,
                    reason: "an active X service with owner-local timer storage is required".into(),
                },
                Requirement::ProjectProcess => {
                    #[cfg(target_os = "linux")]
                    let state = AvailabilityState::NeedsRuntime;
                    #[cfg(not(target_os = "linux"))]
                    let state = AvailabilityState::Unavailable;
                    Availability {
                        state,
                        reason: if cfg!(target_os = "linux") {
                            "owner-configured task, exact executable and Linux TCP peer ownership are checked".into()
                        } else {
                            "verified project-task socket ownership is unavailable on this platform"
                                .into()
                        },
                    }
                }
                Requirement::GitHubRead => Availability {
                    state: if crate::tools::which("gh").is_some() {
                        AvailabilityState::NeedsRuntime
                    } else {
                        AvailabilityState::Unavailable
                    },
                    reason: if crate::tools::which("gh").is_some() {
                        "installed GitHub CLI, exact account, PR and head commit are checked at inspection".into()
                    } else {
                        "GitHub CLI is unavailable".into()
                    },
                },
                Requirement::GitHubWrite => Availability {
                    state: if crate::tools::which("gh").is_some() {
                        AvailabilityState::NeedsRuntime
                    } else {
                        AvailabilityState::Unavailable
                    },
                    reason: if crate::tools::which("gh").is_some() {
                        "installed GitHub CLI, exact account and matching project remote are rechecked at publication".into()
                    } else {
                        "GitHub CLI is unavailable".into()
                    },
                },
                Requirement::CodingSession => Availability {
                    state: AvailabilityState::NeedsRuntime,
                    reason:
                        "configured coding adapter and reviewed workspace are checked at planning"
                            .into(),
                },
            };
            state = stricter(state, current.state);
            reasons.push(current.reason);
        }

        Availability {
            state,
            reason: reasons.join("; "),
        }
    }

    pub(crate) fn requires_direct_local_review(&self) -> bool {
        self.permissions.iter().any(|permission| {
            matches!(
                permission,
                Requirement::LocalTimers | Requirement::LocalDocuments | Requirement::LocalNotes
            )
        })
    }

    pub fn approval(&self) -> &'static str {
        if self.requires_direct_local_review() {
            "explicit approval for a direct local Actions command"
        } else if self.risk.is_low_risk() && self.handler == Handler::NativeAction {
            "review by default; autonomous only when the local policy explicitly permits it"
        } else {
            "explicit review or an already reviewed scoped workflow is required"
        }
    }

    pub fn detail(&self) -> String {
        let availability = self.availability();
        self.detail_with(&availability)
    }

    pub fn detail_with(&self, availability: &Availability) -> String {
        format!(
            "{} · {}\n{}\nExample: {}\nInputs: {}\nOutputs: {}\nPlatforms: {}\nAvailability: {} — {}\nRisk: {:?} — {}\nPermissions: {:?}\nHandler: {:?} · Evidence: {} · cancellation: {:?} · timeout: {}s · undo: {:?}\nPreconditions: {}",
            self.id,
            self.title,
            self.description,
            if self.example.is_empty() {
                "context/workflow only or provider-selected"
            } else {
                self.example
            },
            self.parameters
                .iter()
                .map(|parameter| format!(
                    "{} ({:?}: {})",
                    parameter.name, parameter.kind, parameter.description
                ))
                .collect::<Vec<_>>()
                .join("; "),
            self.outputs
                .iter()
                .map(|output| format!(
                    "{} ({:?}: {})",
                    output.name, output.kind, output.description
                ))
                .collect::<Vec<_>>()
                .join("; "),
            self.platforms.join(", "),
            availability.state.label(),
            availability.reason,
            self.risk,
            self.approval(),
            self.permissions,
            self.handler,
            self.verification.evidence_label(),
            self.cancellation,
            self.timeout_secs,
            self.undo,
            self.preconditions,
        )
    }
}

macro_rules! registry {
    ($( $name:ident : $pattern:pat => $entry:expr; )*) => {
        $(static $name: Capability = $entry;)*
        pub static ALL_CAPABILITIES: &[&Capability] = &[$(&$name),*];

        impl Action {
            pub fn capability(&self) -> &'static Capability {
                match self {
                    $($pattern => &$name,)*
                }
            }
        }
    };
}

registry! {
    APP: Action::App { .. } => Capability {
        id: "app.open",
        category: "Applications",
        title: "Open application",
        description: "Launch an exact approved or installed application.",
        example: "open Firefox",
        parameters: &[Parameter { name: "target", kind: ParameterKind::InstalledApp, description: "Exact installed id or approved alias" }],
        outputs: &[Output { name: "launch", kind: OutputKind::LaunchReceipt, description: "Detached application launch receipt" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Launch],
        platforms: ALL,
        handler: Handler::NativeAction,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 15,
        undo: Undo::None,
        preconditions: "Exact app lookup; target must be present in the installed application catalog.",
    };
    URL: Action::Url { .. } => Capability {
        id: "browser.open_url",
        category: "Browser",
        title: "Open website",
        description: "Open an explicitly supplied public HTTPS URL.",
        example: "open https://example.org",
        parameters: &[Parameter { name: "target", kind: ParameterKind::PublicHttpsUrl, description: "Public HTTPS URL without embedded credentials" }, Parameter { name: "browser", kind: ParameterKind::OptionalBrowser, description: "Approved browser or system default" }],
        outputs: &[Output { name: "launch", kind: OutputKind::LaunchReceipt, description: "Detached browser launch receipt" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::Launch],
        platforms: ALL,
        handler: Handler::NativeAction,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 15,
        undo: Undo::None,
        preconditions: "Public HTTPS only; the page itself is untrusted data.",
    };
    SEARCH: Action::Search { .. } => Capability {
        id: "browser.search",
        category: "Browser",
        title: "Search website",
        description: "Send an explicit query to an approved search provider.",
        example: "search YouTube for cats",
        parameters: &[Parameter { name: "target", kind: ParameterKind::SearchSite, description: "Approved search provider" }, Parameter { name: "query", kind: ParameterKind::Text, description: "1-300 characters without controls" }, Parameter { name: "browser", kind: ParameterKind::OptionalBrowser, description: "Approved browser or system default" }],
        outputs: &[Output { name: "launch", kind: OutputKind::LaunchReceipt, description: "Detached browser launch receipt" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::Launch],
        platforms: ALL,
        handler: Handler::NativeAction,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 15,
        undo: Undo::None,
        preconditions: "Search sends the explicit query to the selected provider.",
    };
    SCREENSHOT: Action::Screenshot { .. } => Capability {
        id: "desktop.screenshot",
        category: "Desktop",
        title: "Save screenshot",
        description: "Save an explicitly requested local screenshot.",
        example: "take a screenshot",
        parameters: &[Parameter { name: "mode", kind: ParameterKind::CaptureMode, description: "screen, window or region" }],
        outputs: &[Output { name: "path", kind: OutputKind::OwnedPath, description: "New owner-selected or Pictures image path" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::ScreenCapture],
        platforms: ALL,
        handler: Handler::NativeAction,
        verification: Verification::OwnedFileWrite,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 20,
        undo: Undo::None,
        preconditions: "Captures are local; unsupported capture modes are refused rather than broadened.",
    };
    TABNEW: Action::BrowserTab { op: Tab::New } => Capability {
        id: "browser.tab.new",
        category: "Browser",
        title: "New tab",
        description: "Send the fixed new-tab shortcut to the identified focused browser.",
        example: "new tab",
        parameters: &[],
        outputs: &[Output { name: "dispatch", kind: OutputKind::LaunchReceipt, description: "Key dispatch receipt" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List), Requirement::KeyboardInput],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 5,
        undo: Undo::None,
        preconditions: "Known focused browser required; key dispatch is not tab readback.",
    };
    TABCLOSE: Action::BrowserTab { op: Tab::Close } => Capability {
        id: "browser.tab.close",
        category: "Browser",
        title: "Close tab",
        description: "Send the fixed close-tab shortcut to the identified focused browser.",
        example: "close this tab",
        parameters: &[],
        outputs: &[Output { name: "dispatch", kind: OutputKind::LaunchReceipt, description: "Key dispatch receipt" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::Window(Cap::List), Requirement::KeyboardInput],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 5,
        undo: Undo::None,
        preconditions: "Known focused browser required; there is no exact tab identity.",
    };
    TABREOPEN: Action::BrowserTab { op: Tab::Reopen } => Capability {
        id: "browser.tab.reopen",
        category: "Browser",
        title: "Reopen closed tab",
        description: "Send the fixed restore-tab shortcut to the identified focused browser.",
        example: "reopen closed tab",
        parameters: &[],
        outputs: &[Output { name: "dispatch", kind: OutputKind::LaunchReceipt, description: "Key dispatch receipt" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List), Requirement::KeyboardInput],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 5,
        undo: Undo::None,
        preconditions: "Known focused browser required; there is no tab readback.",
    };
    VOLUME: Action::System { op: Sys::SetVolume(_) } => Capability {
        id: "system.volume",
        category: "System",
        title: "Set volume",
        description: "Set default audio volume and verify readback.",
        example: "set volume to 20%",
        parameters: &[Parameter { name: "level", kind: ParameterKind::Percent, description: "0-100" }],
        outputs: &[Output { name: "state", kind: OutputKind::SystemState, description: "Verified default sink volume" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::SystemAudio],
        platforms: LIN_MAC,
        handler: Handler::NativeAction,
        verification: Verification::SystemReadback,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 4,
        undo: Undo::Conditional,
        preconditions: "A supported audio backend must answer both mutation and readback.",
    };
    MUTE: Action::System { op: Sys::SetMute(_) } => Capability {
        id: "system.mute",
        category: "System",
        title: "Mute or unmute",
        description: "Set mute state and verify readback.",
        example: "mute audio",
        parameters: &[Parameter { name: "muted", kind: ParameterKind::Boolean, description: "true or false" }],
        outputs: &[Output { name: "state", kind: OutputKind::SystemState, description: "Verified mute state" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::SystemAudio],
        platforms: LIN_MAC,
        handler: Handler::NativeAction,
        verification: Verification::SystemReadback,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 4,
        undo: Undo::Conditional,
        preconditions: "A supported audio backend must answer both mutation and readback.",
    };
    BRIGHTNESS: Action::System { op: Sys::SetBrightness(_) } => Capability {
        id: "system.brightness",
        category: "System",
        title: "Set brightness",
        description: "Set supported display brightness and verify readback.",
        example: "set brightness to 40%",
        parameters: &[Parameter { name: "level", kind: ParameterKind::Percent, description: "0-100" }],
        outputs: &[Output { name: "state", kind: OutputKind::SystemState, description: "Verified brightness" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::SystemBrightness],
        platforms: LIN,
        handler: Handler::NativeAction,
        verification: Verification::SystemReadback,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 4,
        undo: Undo::Conditional,
        preconditions: "brightnessctl and device permission are required on Linux.",
    };
    BATTERY: Action::System { op: Sys::BatteryStatus } => Capability {
        id: "system.battery_status",
        category: "System",
        title: "Read battery status",
        description: "Read the percentage and charge state of each present system battery.",
        example: "battery status",
        parameters: &[],
        outputs: &[Output { name: "batteries", kind: OutputKind::SystemState, description: "Kernel-reported battery percentages and charge states" }],
        risk: Risk::Safe,
        permissions: &[Requirement::SystemBattery],
        platforms: LIN,
        handler: Handler::NativeAction,
        verification: Verification::SystemReadback,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 4,
        undo: Undo::None,
        preconditions: "An ordinary Linux power_supply sysfs class with readable battery capacity is required.",
    };
    PLAY: Action::System { op: Sys::Play } => Capability {
        id: "media.play",
        category: "Media",
        title: "Play media",
        description: "Resume playback through supported media controls.",
        example: "play music",
        parameters: &[],
        outputs: &[Output { name: "state", kind: OutputKind::SystemState, description: "Verified playback state where supported" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::SystemMedia],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::SystemReadback,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 4,
        undo: Undo::None,
        preconditions: "playerctl and a responsive player are required on Linux.",
    };
    PAUSE: Action::System { op: Sys::Pause } => Capability {
        id: "media.pause",
        category: "Media",
        title: "Pause media",
        description: "Pause playback through supported media controls.",
        example: "pause music",
        parameters: &[],
        outputs: &[Output { name: "state", kind: OutputKind::SystemState, description: "Verified playback state where supported" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::SystemMedia],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::SystemReadback,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 4,
        undo: Undo::None,
        preconditions: "playerctl and a responsive player are required on Linux.",
    };
    NEXT: Action::System { op: Sys::Next } => Capability {
        id: "media.next",
        category: "Media",
        title: "Next track",
        description: "Request the next track.",
        example: "next track",
        parameters: &[],
        outputs: &[Output { name: "dispatch", kind: OutputKind::LaunchReceipt, description: "Media control dispatch receipt" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::SystemMedia],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 4,
        undo: Undo::None,
        preconditions: "Track transition is not promoted to verified success without readback.",
    };
    PREVIOUS: Action::System { op: Sys::Previous } => Capability {
        id: "media.previous",
        category: "Media",
        title: "Previous track",
        description: "Request the previous track.",
        example: "previous track",
        parameters: &[],
        outputs: &[Output { name: "dispatch", kind: OutputKind::LaunchReceipt, description: "Media control dispatch receipt" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::SystemMedia],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 4,
        undo: Undo::None,
        preconditions: "Track transition is not promoted to verified success without readback.",
    };
    TYPE: Action::Type { .. } => Capability {
        id: "input.type",
        category: "Input",
        title: "Type literal text",
        description: "Insert literal text without pressing Enter.",
        example: "type hello",
        parameters: &[Parameter { name: "text", kind: ParameterKind::Text, description: "1-300 characters without controls or newlines" }],
        outputs: &[Output { name: "dispatch", kind: OutputKind::LaunchReceipt, description: "Typing dispatch receipt; field contents are not read back" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::KeyboardInput],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::None,
        preconditions: "Focused input only; this action does not bind a reviewed field identity.",
    };
    FOCUS: Action::Window { op: Op::Focus, .. } => Capability {
        id: "window.focus",
        category: "Desktop",
        title: "Focus window",
        description: "Resolve and focus a native window.",
        example: "focus Firefox",
        parameters: &[Parameter { name: "target", kind: ParameterKind::WindowTarget, description: "App or current window; optional ordinal" }],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified exact native window identity" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::Focus)],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::Conditional,
        preconditions: "Window backend and exact target required.",
    };
    BACK: Action::Window { op: Op::Back, .. } => Capability {
        id: "window.back",
        category: "Desktop",
        title: "Previous window",
        description: "Focus the previous known window.",
        example: "previous window",
        parameters: &[],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified previous native window identity" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::Focus)],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::Conditional,
        preconditions: "Previous window must still have its observed identity.",
    };
    MOVE: Action::Window { op: Op::Move, .. } => Capability {
        id: "window.move",
        category: "Desktop",
        title: "Move window to workspace",
        description: "Move an identified window to an allowed workspace.",
        example: "move Firefox to workspace 3",
        parameters: &[Parameter { name: "target", kind: ParameterKind::WindowTarget, description: "App or current window; optional ordinal" }, Parameter { name: "workspace", kind: ParameterKind::Workspace, description: "1-10 or supported relative destination" }],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified final workspace on exact native identity" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::MoveToWorkspace)],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::Conditional,
        preconditions: "Exact identity and a supported workspace destination are required.",
    };
    WORKSPACE: Action::Window { op: Op::Workspace, .. } => Capability {
        id: "workspace.switch",
        category: "Desktop",
        title: "Switch workspace",
        description: "Switch to a supported workspace.",
        example: "switch to workspace 3",
        parameters: &[Parameter { name: "workspace", kind: ParameterKind::Workspace, description: "1-10 or supported relative destination" }],
        outputs: &[Output { name: "workspace", kind: OutputKind::SystemState, description: "Verified active workspace" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::SwitchWorkspace)],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::Conditional,
        preconditions: "Window backend and supported destination required.",
    };
    RETURN_WORKSPACE: Action::Window { op: Op::ReturnWorkspace, .. } => Capability {
        id: "workspace.return",
        category: "Desktop",
        title: "Return to the last workspace",
        description: "Return to the numbered workspace before X's last verified switch.",
        example: "return to the last workspace",
        parameters: &[],
        outputs: &[Output { name: "workspace", kind: OutputKind::SystemState, description: "Verified active workspace" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::SwitchWorkspace)],
        platforms: LIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::Conditional,
        preconditions: "Requires a recent verified X switch between numbered workspaces and the same active destination.",
    };
    MAXIMIZE: Action::Window { op: Op::Maximize, .. } => Capability {
        id: "window.maximize",
        category: "Desktop",
        title: "Maximize window",
        description: "Maximize the identified window.",
        example: "maximize this window",
        parameters: &[Parameter { name: "target", kind: ParameterKind::WindowTarget, description: "App or current window; optional ordinal" }],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified maximized state" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::Maximize)],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::Conditional,
        preconditions: "Window backend and exact target required.",
    };
    UNMAXIMIZE: Action::Window { op: Op::Unmaximize, .. } => Capability {
        id: "window.unmaximize",
        category: "Desktop",
        title: "Unmaximize window",
        description: "Restore an identified visible maximized window to its normal state.",
        example: "unmaximize this window",
        parameters: &[Parameter { name: "target", kind: ParameterKind::WindowTarget, description: "App or current window; optional ordinal" }],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified unmaximized state of the exact visible window" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::Maximize)],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::Conditional,
        preconditions: "Window backend, exact stable identity and visible window required. Undo rechecks that the post-state is unchanged.",
    };
    FULLSCREEN: Action::Window { op: Op::Fullscreen, .. } => Capability {
        id: "window.fullscreen",
        category: "Desktop",
        title: "Enter fullscreen",
        description: "Enter fullscreen for the identified window.",
        example: "fullscreen this window",
        parameters: &[Parameter { name: "target", kind: ParameterKind::WindowTarget, description: "App or current window; optional ordinal" }],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified ordinary fullscreen state on the original workspace" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::Fullscreen)],
        platforms: LIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::Conditional,
        preconditions: "Supported backend, exact window and known fullscreen state on a numbered workspace required.",
    };
    EXIT_FULLSCREEN: Action::Window { op: Op::ExitFullscreen, .. } => Capability {
        id: "window.exit_fullscreen",
        category: "Desktop",
        title: "Exit fullscreen",
        description: "Exit fullscreen for the identified window.",
        example: "exit fullscreen this window",
        parameters: &[Parameter { name: "target", kind: ParameterKind::WindowTarget, description: "App or current window; optional ordinal" }],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified ordinary fullscreen state on the original workspace" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::Fullscreen)],
        platforms: LIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::Conditional,
        preconditions: "Supported backend, exact window and known fullscreen state on a numbered workspace required.",
    };
    FLOAT: Action::Window { op: Op::Float, .. } => Capability {
        id: "window.float",
        category: "Desktop",
        title: "Float window",
        description: "Float the exact reviewed window on its current workspace.",
        example: "float this window",
        parameters: &[Parameter { name: "target", kind: ParameterKind::WindowTarget, description: "App or current window; optional ordinal" }],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified window mode and original workspace" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::Floating)],
        platforms: LIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::None,
        preconditions: "A Sway session, exact stable window and ordinary tiled or floating state are required.",
    };
    TILE: Action::Window { op: Op::Tile, .. } => Capability {
        id: "window.tile",
        category: "Desktop",
        title: "Tile window",
        description: "Tile the exact reviewed window on its current workspace.",
        example: "tile this window",
        parameters: &[Parameter { name: "target", kind: ParameterKind::WindowTarget, description: "App or current window; optional ordinal" }],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified window mode and original workspace" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::Floating)],
        platforms: LIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::None,
        preconditions: "A Sway session, exact stable window and ordinary tiled or floating state are required.",
    };
    CENTER_WINDOW: Action::Window { op: Op::Center, .. } => Capability {
        id: "window.center",
        category: "Desktop",
        title: "Center window",
        description: "Center window within the current Sway workspace.",
        example: "center this window",
        parameters: &[Parameter { name: "target", kind: ParameterKind::WindowTarget, description: "App or current window; optional ordinal" },],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified identity and logical-pixel position and size" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::Geometry)],
        platforms: LIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::Conditional,
        preconditions: "Exact ordinary floating window wholly within its numbered Sway workspace; explicit standalone approval.",
    };
    RESIZE_WINDOW: Action::Window { op: Op::Resize { .. }, .. } => Capability {
        id: "window.resize",
        category: "Desktop",
        title: "Resize window",
        description: "Resize window within the current Sway workspace.",
        example: "resize this window to 800 by 600",
        parameters: &[Parameter { name: "target", kind: ParameterKind::WindowTarget, description: "App or current window; optional ordinal" }, Parameter { name: "width", kind: ParameterKind::Text, description: "Width in logical pixels, 160–8192" }, Parameter { name: "height", kind: ParameterKind::Text, description: "Height in logical pixels, 120–8192" },],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified identity and logical-pixel position and size" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::Geometry)],
        platforms: LIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::Conditional,
        preconditions: "Exact ordinary floating window wholly within its numbered Sway workspace; explicit standalone approval.",
    };
    MINIMIZE: Action::Window { op: Op::Minimize, .. } => Capability {
        id: "window.minimize",
        category: "Desktop",
        title: "Minimize window",
        description: "Minimize the identified window.",
        example: "minimize this window",
        parameters: &[Parameter { name: "target", kind: ParameterKind::WindowTarget, description: "App or current window; optional ordinal" }],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified minimized state" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::Minimize)],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::Conditional,
        preconditions: "Window backend and exact target required.",
    };
    CLOSE: Action::Window { op: Op::Close, .. } => Capability {
        id: "window.close",
        category: "Desktop",
        title: "Close window",
        description: "Close an exactly reviewed native window.",
        example: "close this window",
        parameters: &[Parameter { name: "target", kind: ParameterKind::WindowTarget, description: "App or current window; optional ordinal" }],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified disappearance of exact reviewed identity" }],
        risk: Risk::Destructive,
        permissions: &[Requirement::Window(Cap::List), Requirement::Window(Cap::Close)],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::None,
        preconditions: "Explicit approval and an exact identity recheck are required before dispatch.",
    };
    LIST: Action::Window { op: Op::List, .. } => Capability {
        id: "window.list",
        category: "Desktop",
        title: "List windows",
        description: "Read current native window information.",
        example: "list windows",
        parameters: &[],
        outputs: &[Output { name: "windows", kind: OutputKind::Observation, description: "Current bounded native window snapshot" }],
        risk: Risk::Safe,
        permissions: &[Requirement::Window(Cap::List)],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::Observation,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 5,
        undo: Undo::None,
        preconditions: "Window enumeration must be available.",
    };
    KEYS: Action::Window { op: Op::Keys, .. } => Capability {
        id: "desktop.shortcuts",
        category: "Desktop",
        title: "Find keyboard shortcuts",
        description: "Read supported local keyboard shortcut information.",
        example: "show my keyboard shortcuts",
        parameters: &[Parameter { name: "question", kind: ParameterKind::Text, description: "Shortcut query or empty" }],
        outputs: &[Output { name: "shortcuts", kind: OutputKind::Observation, description: "Local shortcut information" }],
        risk: Risk::Safe,
        permissions: &[Requirement::Window(Cap::List), Requirement::KeyboardShortcuts],
        platforms: LIN,
        handler: Handler::NativeAction,
        verification: Verification::Observation,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 5,
        undo: Undo::None,
        preconditions: "Supported local compositor configuration is required.",
    };
    UNDO: Action::Window { op: Op::Undo, .. } => Capability {
        id: "window.undo",
        category: "Desktop",
        title: "Undo window operation",
        description: "Reverse a recent verified native window change.",
        example: "undo that",
        parameters: &[],
        outputs: &[Output { name: "window", kind: OutputKind::NativeWindow, description: "Verified reversed native state" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Window(Cap::List)],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::NativeReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 15,
        undo: Undo::None,
        preconditions: "Undo history must be fresh and the current state must still match the recorded post-state.",
    };
    OPENCODE: Action::Opencode => Capability {
        id: "developer.open_opencode",
        category: "Developer",
        title: "Open OpenCode",
        description: "Launch OpenCode in a new temporary folder.",
        example: "open opencode session",
        parameters: &[],
        outputs: &[Output { name: "launch", kind: OutputKind::LaunchReceipt, description: "Detached OpenCode terminal launch receipt" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::Launch, Requirement::CodingSession],
        platforms: LIN_WIN,
        handler: Handler::NativeAction,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 15,
        undo: Undo::None,
        preconditions: "Installed OpenCode and a supported terminal are required.",
    };
    SESSION: Action::Session { .. } => Capability {
        id: "developer.session",
        category: "Developer",
        title: "Temporary coding session",
        description: "Send an explicit goal to the reviewed Work path.",
        example: "start a temporary session to inspect tests",
        parameters: &[Parameter { name: "goal", kind: ParameterKind::Text, description: "1-1000 characters" }],
        outputs: &[Output { name: "work", kind: OutputKind::WorkResult, description: "Bounded coding-provider result" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::CodingSession],
        platforms: ALL,
        handler: Handler::WorkService,
        verification: Verification::DeliveryOnly,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 1800,
        undo: Undo::None,
        preconditions: "A configured coding adapter and Work approval are required.",
    };
    COPY: Action::Copy { .. } => Capability {
        id: "clipboard.copy",
        category: "Input",
        title: "Copy selected text",
        description: "Copy explicitly supplied local text and read it back.",
        example: "",
        parameters: &[Parameter { name: "text", kind: ParameterKind::Text, description: "1-8000 characters without NUL" }],
        outputs: &[Output { name: "clipboard", kind: OutputKind::ClipboardReceipt, description: "Immediate clipboard readback receipt" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::ClipboardWrite],
        platforms: ALL,
        handler: Handler::ContextService,
        verification: Verification::ClipboardReadback,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 5,
        undo: Undo::None,
        preconditions: "This action is constructed only by trusted local context commands.",
    };
    TERMINAL: Action::Terminal { .. } => Capability {
        id: "workflow.terminal",
        category: "Developer",
        title: "Open project terminal",
        description: "Launch a supported terminal in a reviewed directory.",
        example: "",
        parameters: &[Parameter { name: "directory", kind: ParameterKind::ScopedDirectory, description: "Existing approved directory under home" }],
        outputs: &[Output { name: "launch", kind: OutputKind::LaunchReceipt, description: "Detached terminal launch receipt" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Launch],
        platforms: LIN_WIN,
        handler: Handler::WorkflowService,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 15,
        undo: Undo::None,
        preconditions: "Workflow path scope and a supported terminal are required.",
    };
    FOLDER: Action::Folder { .. } => Capability {
        id: "workflow.folder",
        category: "Files",
        title: "Open folder",
        description: "Launch the file manager for a reviewed directory.",
        example: "",
        parameters: &[Parameter { name: "directory", kind: ParameterKind::ScopedDirectory, description: "Existing approved directory under home" }],
        outputs: &[Output { name: "launch", kind: OutputKind::LaunchReceipt, description: "Detached file-manager launch receipt" }],
        risk: Risk::Reversible,
        permissions: &[Requirement::Launch],
        platforms: LIN_WIN,
        handler: Handler::WorkflowService,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 15,
        undo: Undo::None,
        preconditions: "Workflow path scope and a supported file manager are required.",
    };
    START_TIMER: Action::Timer { command: crate::timers::Command::Start { .. } } => Capability {
        id: "timer.start",
        category: "Productivity",
        title: "Start named timer",
        description: "Start named timer using owner-local X storage.",
        example: "start a timer named tea for 5 minutes",
        parameters: &[Parameter { name: "name", kind: ParameterKind::Text, description: "Local timer name" }, Parameter { name: "duration", kind: ParameterKind::TimePeriod, description: "1 second to 24 hours" }],
        outputs: &[Output { name: "timer", kind: OutputKind::SystemState, description: "Verified local timer state" }],
        ..LOCAL_SCHEDULE_WRITE
    };
    LIST_TIMERS: Action::Timer { command: crate::timers::Command::List } => Capability {
        id: "timer.list",
        category: "Productivity",
        title: "List local timers",
        description: "List local timers using owner-local X storage.",
        example: "list timers",
        parameters: &[],
        outputs: &[Output { name: "timer", kind: OutputKind::SystemState, description: "Verified local timer state" }],
        ..LOCAL_SCHEDULE_READ
    };
    TIMER_INBOX: Action::Timer { command: crate::timers::Command::Inbox } => Capability {
        id: "timer.inbox",
        category: "Productivity",
        title: "Read timer inbox",
        description: "Read unseen elapsed timers from local storage.",
        example: "list elapsed timers",
        parameters: &[],
        outputs: &[Output { name: "timer_inbox", kind: OutputKind::SystemState, description: "Owner-local timer inbox state" }],
        ..LOCAL_SCHEDULE_READ
    };
    MARK_TIMERS_SEEN: Action::Timer { command: crate::timers::Command::MarkSeen } => Capability {
        id: "timer.mark_seen",
        category: "Productivity",
        title: "Mark elapsed timers seen",
        description: "Acknowledge only the exact elapsed timer receipts shown in review.",
        example: "mark elapsed timers seen",
        parameters: &[],
        outputs: &[Output { name: "timer_inbox", kind: OutputKind::SystemState, description: "Owner-local timer inbox state" }],
        ..LOCAL_SCHEDULE_WRITE
    };
    CANCEL_TIMER: Action::Timer { command: crate::timers::Command::Cancel { .. } } => Capability {
        id: "timer.cancel",
        category: "Productivity",
        title: "Cancel named timer",
        description: "Cancel named timer using owner-local X storage.",
        example: "cancel timer tea",
        parameters: &[Parameter { name: "name", kind: ParameterKind::Text, description: "Exact running timer name" }],
        outputs: &[Output { name: "timer", kind: OutputKind::SystemState, description: "Verified local timer state" }],
        ..LOCAL_SCHEDULE_WRITE
    };
    SCHEDULE_REMINDER: Action::Timer { command: crate::timers::Command::Schedule { .. } } => schedule::SCHEDULE_REMINDER;
    RESCHEDULE_REMINDER: Action::Timer { command: crate::timers::Command::Reschedule { .. } } => schedule::RESCHEDULE_REMINDER;
    LIST_REMINDERS: Action::Timer { command: crate::timers::Command::ListReminders } => schedule::LIST_REMINDERS;
    REMINDER_INBOX: Action::Timer { command: crate::timers::Command::ReminderInbox } => schedule::REMINDER_INBOX;
    MARK_REMINDERS_SEEN: Action::Timer { command: crate::timers::Command::MarkRemindersSeen } => schedule::MARK_REMINDERS_SEEN;
    CANCEL_REMINDER: Action::Timer { command: crate::timers::Command::CancelReminder { .. } } => schedule::CANCEL_REMINDER;
    SNOOZE_REMINDER: Action::Timer { command: crate::timers::Command::Snooze { .. } } => schedule::SNOOZE_REMINDER;
    LIST_DOCUMENTS: Action::Documents { command: crate::documents::Command::List { .. } } => documents::LIST;
    CHECKSUM_DOCUMENT: Action::Documents { command: crate::documents::Command::Checksum { .. } } => documents::CHECKSUM;
    VERIFY_DOCUMENT: Action::Documents { command: crate::documents::Command::Verify { .. } } => documents::VERIFY;
    COMPARE_DOCUMENTS: Action::Documents { command: crate::documents::Command::Compare { .. } } => documents::COMPARE;
    COMPARE_DOCUMENT_FOLDERS: Action::Documents { command: crate::documents::Command::CompareFolders { .. } } => documents::COMPARE_FOLDERS;
    CREATE_NOTE: Action::Notes { command: crate::notes::Command::Create { .. } } => notes::CREATE_NOTE;
    APPEND_NOTE: Action::Notes { command: crate::notes::Command::Append { .. } } => notes::APPEND_NOTE;
    RENAME_NOTE: Action::Notes { command: crate::notes::Command::Rename { .. } } => notes::RENAME_NOTE;
    READ_NOTE: Action::Notes { command: crate::notes::Command::Read { .. } } => notes::READ_NOTE;
    LIST_NOTES: Action::Notes { command: crate::notes::Command::List } => notes::LIST_NOTES;
    FIND_NAMED_DOWNLOAD: Action::FindNamedDownload { .. } => Capability {
        id: "files.find_named_download",
        category: "Files",
        title: "Find a downloaded file by name",
        description: "Find exactly one ordinary file by its complete name in Downloads and report its local metadata.",
        example: "find downloaded file named \"report.pdf\"",
        parameters: &[Parameter { name: "name", kind: ParameterKind::Text, description: "One exact quoted filename without a directory" }],
        outputs: &[Output { name: "file", kind: OutputKind::LocalFile, description: "Verified scoped local file identity and metadata" }],
        risk: Risk::Safe,
        permissions: &[Requirement::ScopedFiles],
        platforms: ALL,
        handler: Handler::WorkflowService,
        verification: Verification::Observation,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 10,
        undo: Undo::None,
        preconditions: "Reviewed local graph, ordinary Downloads directory and exactly one matching nonexecutable file.",
    };
    FIND_RECENT_FILE: Action::FindRecentFile { .. } => Capability {
        id: "files.find_recent",
        category: "Files",
        title: "Find recent PDF",
        description: "Find exactly one ordinary PDF in Downloads by local modification date.",
        example: "find the pdf i downloaded yesterday",
        parameters: &[Parameter { name: "extension", kind: ParameterKind::FileExtension, description: "PDF only in the current bounded voice slice" }, Parameter { name: "period", kind: ParameterKind::TimePeriod, description: "yesterday in the machine's local timezone" }],
        outputs: &[Output { name: "file", kind: OutputKind::LocalFile, description: "Exact regular-file identity; contents are not read" }],
        risk: Risk::Safe,
        permissions: &[Requirement::ScopedFiles],
        platforms: ALL,
        handler: Handler::WorkflowService,
        verification: Verification::Observation,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 5,
        undo: Undo::None,
        preconditions: "Downloads must be an ordinary local folder; exactly one non-symlink, non-executable PDF must match.",
    };
    OPEN_RECENT_FILE: Action::OpenRecentFile { .. } => Capability {
        id: "files.open_recent",
        category: "Files",
        title: "Open recent PDF",
        description: "Find exactly one recent Downloads PDF, bind its exact file identity, and send only that verified file to the system opener.",
        example: "open the pdf i downloaded yesterday",
        parameters: &[Parameter { name: "extension", kind: ParameterKind::FileExtension, description: "PDF only in the current bounded voice slice" }, Parameter { name: "period", kind: ParameterKind::TimePeriod, description: "yesterday in the machine's local timezone" }],
        outputs: &[Output { name: "file", kind: OutputKind::LocalFile, description: "Exact verified file passed to the local system opener" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::ScopedFiles, Requirement::Launch],
        platforms: ALL,
        handler: Handler::WorkflowService,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 8,
        undo: Undo::None,
        preconditions: "The discovery predecessor must prove one unchanged ordinary file; executable files and ambiguous matches are refused.",
    };
    OPEN_LOOPBACK: Action::OpenLoopback { .. } => Capability {
        id: "browser.open_loopback",
        category: "Developer",
        title: "Open verified local endpoint",
        description: "Open one explicit HTTP loopback endpoint only after an X-owned configured project task proves readiness.",
        example: "",
        parameters: &[Parameter { name: "target", kind: ParameterKind::LoopbackHttpUrl, description: "Verified 127.0.0.1 or ::1 HTTP URL with an explicit port" }],
        outputs: &[Output { name: "launch", kind: OutputKind::LaunchReceipt, description: "Local browser opener dispatch; page rendering is not claimed" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::ProjectProcess, Requirement::Launch],
        platforms: LIN,
        handler: Handler::WorkflowService,
        verification: Verification::DispatchOnly,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 8,
        undo: Undo::None,
        preconditions: "A reviewed predecessor must still prove the accepted TCP peer belongs to the same X-owned process group at dispatch.",
    };
    PROJECT_TASK_START: Action::ProjectTaskStart { .. } => Capability {
        id: "developer.project_task.start",
        category: "Developer",
        title: "Start configured project task",
        description: "Start one owner-configured argv-only task in an exact registered project and verify its loopback readiness.",
        example: "",
        parameters: &[Parameter { name: "project", kind: ParameterKind::ProjectRef, description: "Existing registered project ID, name or exact alias" }, Parameter { name: "task", kind: ParameterKind::TaskRef, description: "Existing owner-configured task ID or exact name" }],
        outputs: &[Output { name: "readiness", kind: OutputKind::LoopbackEndpoint, description: "Verified configured HTTP loopback readiness endpoint owned by the running task" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::ProjectProcess],
        platforms: LIN,
        handler: Handler::WorkflowService,
        verification: Verification::SystemReadback,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 20,
        undo: Undo::None,
        preconditions: "Project and task metadata must be unchanged after review; argv has no shell; executable identity is rechecked; process stays X-owned.",
    };
    PROJECT_TASK_STOP: Action::ProjectTaskStop { .. } => Capability {
        id: "developer.project_task.stop",
        category: "Developer",
        title: "Stop owned project task",
        description: "Stop only the exact configured project process currently owned by X.",
        example: "",
        parameters: &[Parameter { name: "project", kind: ParameterKind::ProjectRef, description: "Existing registered project ID, name or exact alias" }, Parameter { name: "task", kind: ParameterKind::TaskRef, description: "Existing owner-configured task ID or exact name" }],
        outputs: &[Output { name: "process", kind: OutputKind::SystemState, description: "Owned process group is no longer running" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::ProjectProcess],
        platforms: LIN,
        handler: Handler::WorkflowService,
        verification: Verification::SystemReadback,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 5,
        undo: Undo::None,
        preconditions: "The process must already be owned by X under the exact registered project/task key.",
    };
    INSPECT_PULL_REQUEST_CI: Action::InspectPullRequestCi { .. } => Capability {
        id: "developer.github.inspect_ci",
        category: "Developer",
        title: "Inspect exact-head hosted CI",
        description: "Read bounded GitHub check metadata for one pull request only when its head still matches the exact reviewed commit.",
        example: "",
        parameters: &[
            Parameter { name: "repository", kind: ParameterKind::GitHubRepository, description: "Exact owner/repository" },
            Parameter { name: "number", kind: ParameterKind::PullRequestNumber, description: "Nonzero pull request number" },
            Parameter { name: "account", kind: ParameterKind::GitHubAccount, description: "Exact authenticated GitHub login" },
            Parameter { name: "head", kind: ParameterKind::GitCommit, description: "Exact 40-character GitHub pull request head commit expected during inspection" },
        ],
        outputs: &[Output { name: "ci", kind: OutputKind::CiStatus, description: "Compact exact-head passing/failing/pending/incomplete/no-checks summary; no logs or annotations" }],
        risk: Risk::Safe,
        permissions: &[Requirement::GitHubRead],
        platforms: ALL,
        handler: Handler::WorkflowService,
        verification: Verification::RemoteReadback,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 15,
        undo: Undo::None,
        preconditions: "GitHub CLI account must match; PR identity/head are rechecked before aggregation; truncated or unknown metadata is never promoted to passing.",
    };
    PUBLISH_PULL_REQUEST: Action::PublishPullRequest { .. } => Capability {
        id: "developer.github.publish_pr",
        category: "Developer",
        title: "Publish reviewed pull request",
        description: "Push one generated branch for an exact tested X-owned artifact and create one GitHub pull request after separate approval.",
        example: "",
        parameters: &[
            Parameter { name: "project", kind: ParameterKind::ProjectRef, description: "Exact registered project UUID" },
            Parameter { name: "run", kind: ParameterKind::RunRef, description: "Exact X coding run UUID" },
            Parameter { name: "task", kind: ParameterKind::TaskRef, description: "Exact tested artifact node ID" },
            Parameter { name: "repository", kind: ParameterKind::GitHubRepository, description: "Exact owner/repository matching one configured project remote" },
            Parameter { name: "account", kind: ParameterKind::GitHubAccount, description: "Exact authenticated GitHub login expected at execution" },
            Parameter { name: "base", kind: ParameterKind::GitBranch, description: "Explicit PR base branch" },
            Parameter { name: "branch", kind: ParameterKind::GitBranch, description: "X-generated publication branch; never caller refspec" },
            Parameter { name: "commit", kind: ParameterKind::GitCommit, description: "Exact tested immutable artifact commit" },
            Parameter { name: "title", kind: ParameterKind::Text, description: "Owner-reviewed PR title, 1-160 printable characters" },
        ],
        outputs: &[Output { name: "pull_request", kind: OutputKind::PullRequest, description: "PR URL/number re-read from GitHub and bound to the exact reviewed head/base/account" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::GitHubWrite],
        platforms: ALL,
        handler: Handler::WorkflowService,
        verification: Verification::RemoteReadback,
        cancellation: Cancellation::BeforeDispatch,
        timeout_secs: 120,
        undo: Undo::None,
        preconditions: "Exact clean recorded artifact and passing test evidence must still match; matching GitHub remote/account are rechecked; no force push or merge.",
    };
    COMPUTER: Action::Computer { .. } => Capability {
        id: "computer.operate",
        category: "Desktop",
        title: "Operate granted application",
        description: "Run the bounded observe/decide/act loop in one granted application.",
        example: "",
        parameters: &[Parameter { name: "app", kind: ParameterKind::InstalledApp, description: "Approved browser, editor or file manager" }, Parameter { name: "goal", kind: ParameterKind::Text, description: "1-1000 characters" }],
        outputs: &[Output { name: "observation", kind: OutputKind::Observation, description: "Verified bounded application result" }],
        risk: Risk::Consequential,
        permissions: &[Requirement::Launch, Requirement::Accessibility],
        platforms: LIN_WIN,
        handler: Handler::ComputerService,
        verification: Verification::Observation,
        cancellation: Cancellation::Cooperative,
        timeout_secs: 300,
        undo: Undo::None,
        preconditions: "App grant, accessibility, planner, and separate remote consent when required.",
    };
}

pub fn all() -> &'static [&'static Capability] {
    ALL_CAPABILITIES
}

pub fn by_id(id: &str) -> Option<&'static Capability> {
    ALL_CAPABILITIES
        .iter()
        .copied()
        .find(|entry| entry.id == id)
}

/// Stable, machine-readable catalog generated directly from the executable registry.
pub fn json(query: &str) -> serde_json::Value {
    serde_json::Value::Array(
        search(query)
            .into_iter()
            .map(|entry| {
                let mut value =
                    serde_json::to_value(entry).expect("static capability metadata serializes");
                value["availability"] =
                    serde_json::to_value(entry.availability()).expect("availability serializes");
                value["approval"] = serde_json::json!(entry.approval());
                value
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn ids_are_unique_and_examples_reach_the_same_executable_descriptor() {
        let mut ids = HashSet::new();
        for entry in ALL_CAPABILITIES {
            assert!(ids.insert(entry.id), "{}", entry.id);
            assert!(!entry.description.is_empty());
            assert!(!entry.outputs.is_empty());
            assert!(!entry.permissions.is_empty());
            assert!(entry.timeout_secs > 0);
            if !entry.example.is_empty() {
                let actions = crate::tools::plan_rules(entry.example)
                    .unwrap_or_else(|| panic!("unrecognized example: {}", entry.example));
                assert_eq!(actions.len(), 1, "{}", entry.id);
                assert_eq!(actions[0].capability().id, entry.id, "{}", entry.example);
                assert_eq!(actions[0].risk(), entry.risk);
                assert_eq!(actions[0].requirements(), entry.permissions);
            }
        }
    }

    #[test]
    fn catalog_is_read_only_and_conservative_about_runtime_support() {
        let entries = search("browser tab");
        assert_eq!(entries.len(), 3);
        assert!(
            entries
                .iter()
                .all(|entry| entry.verification == Verification::DispatchOnly)
        );
        assert!(search("unregistered action 123").is_empty());
        assert_eq!(json("").as_array().unwrap().len(), ALL_CAPABILITIES.len());
        assert!(by_id("window.move").is_some());
        assert!(by_id("shell.execute").is_none());
    }

    #[test]
    fn capability_details_preserve_direct_review_for_local_reads() {
        for id in [
            "timer.list",
            "timer.inbox",
            "reminder.inbox",
            "files.list_documents",
        ] {
            let entry = by_id(id).unwrap();
            let actions = crate::tools::plan_rules(entry.example).unwrap();
            assert!(actions[0].requires_direct_local_review());
            assert_eq!(
                entry.approval(),
                "explicit approval for a direct local Actions command"
            );
        }
    }

    #[test]
    fn every_action_variant_gets_policy_from_its_descriptor() {
        for action in [
            Action::App {
                target: "firefox".into(),
            },
            Action::System {
                op: Sys::SetVolume(20),
            },
            Action::Window {
                op: Op::Close,
                target: crate::wm::Target::default(),
                ws: None,
            },
            Action::BrowserTab { op: Tab::New },
        ] {
            assert_eq!(action.risk(), action.capability().risk);
            assert_eq!(action.requirements(), action.capability().permissions);
        }
    }
}
