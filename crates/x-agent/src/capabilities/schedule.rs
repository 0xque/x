use super::{
    ALL, Cancellation, Capability, Handler, Output, OutputKind, Parameter, ParameterKind,
    Requirement, Risk, Undo, Verification,
};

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
const REMINDER_NAME: &[Parameter] = &[Parameter {
    name: "name",
    kind: ParameterKind::Text,
    description: "Exact local reminder name",
}];
const REMINDER_SCHEDULE_PARAMETERS: &[Parameter] = &[
    REMINDER_NAME[0],
    Parameter {
        name: "when",
        kind: ParameterKind::OffsetDateTime,
        description: "Local date, 24-hour time and explicit numeric UTC offset",
    },
];

pub(super) const SCHEDULE_REMINDER: Capability = Capability {
    id: "reminder.schedule",
    title: "Schedule local reminder",
    description: "Keep a one-shot reminder at an explicitly dated and offset time.",
    example: "schedule a reminder named tea at 2027-01-20 18:30 +05:30",
    parameters: REMINDER_SCHEDULE_PARAMETERS,
    ..LOCAL_SCHEDULE_WRITE
};

pub(super) const RESCHEDULE_REMINDER: Capability = Capability {
    id: "reminder.reschedule",
    title: "Reschedule exact local reminder",
    description: "Review the old and new times, then move the same pending reminder.",
    example: "reschedule reminder tea to 2027-01-20 19:00 +05:30",
    parameters: REMINDER_SCHEDULE_PARAMETERS,
    ..LOCAL_SCHEDULE_WRITE
};

pub(super) const LIST_REMINDERS: Capability = Capability {
    id: "reminder.list",
    title: "List local reminders",
    description: "Show scheduled reminders and recent due history.",
    example: "list reminders",
    ..LOCAL_SCHEDULE_READ
};

pub(super) const REMINDER_INBOX: Capability = Capability {
    id: "reminder.inbox",
    title: "Read due reminders",
    description: "Read unseen due reminders from the owner-local inbox.",
    example: "list due reminders",
    ..LOCAL_SCHEDULE_READ
};

pub(super) const MARK_REMINDERS_SEEN: Capability = Capability {
    id: "reminder.mark_seen",
    title: "Mark due reminders seen",
    description: "Acknowledge the exact cohort of reviewed reminder receipts.",
    example: "mark due reminders seen",
    ..LOCAL_SCHEDULE_WRITE
};

pub(super) const CANCEL_REMINDER: Capability = Capability {
    id: "reminder.cancel",
    title: "Cancel scheduled reminder",
    description: "Cancel the exact reviewed future reminder.",
    example: "cancel reminder tea",
    parameters: REMINDER_NAME,
    ..LOCAL_SCHEDULE_WRITE
};

pub(super) const SNOOZE_REMINDER: Capability = Capability {
    id: "reminder.snooze",
    title: "Snooze due reminder",
    description: "Move exactly one unseen due reminder to a reviewed future instant.",
    example: "snooze reminder tea until 2027-01-20 19:30 +05:30",
    parameters: REMINDER_SCHEDULE_PARAMETERS,
    ..LOCAL_SCHEDULE_WRITE
};
