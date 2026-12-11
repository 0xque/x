use super::*;

pub(super) const LOCAL_SCHEDULE_READ: Capability = Capability {
    id: "",
    category: "Productivity",
    title: "",
    description: "",
    example: "",
    parameters: &[],
    outputs: &[Output {
        name: "reminders",
        kind: OutputKind::SystemState,
        description: "Verified owner-local reminder state",
    }],
    risk: Risk::Safe,
    permissions: &[Requirement::LocalTimers],
    platforms: ALL,
    handler: Handler::NativeAction,
    verification: Verification::Observation,
    cancellation: Cancellation::Cooperative,
    timeout_secs: 5,
    undo: Undo::None,
    preconditions: "An active X service with configured owner-local scheduling storage.",
};
pub(super) const LOCAL_SCHEDULE_WRITE: Capability = Capability {
    risk: Risk::Consequential,
    verification: Verification::OwnedFileWrite,
    ..LOCAL_SCHEDULE_READ
};
pub(super) const REMINDER_NAME: &[Parameter] = &[Parameter {
    name: "name",
    kind: ParameterKind::Text,
    description: "Exact local reminder name",
}];
pub(super) const REMINDER_SCHEDULE_PARAMETERS: &[Parameter] = &[
    REMINDER_NAME[0],
    Parameter {
        name: "when",
        kind: ParameterKind::OffsetDateTime,
        description: "Local date, 24-hour time and explicit numeric UTC offset",
    },
];
