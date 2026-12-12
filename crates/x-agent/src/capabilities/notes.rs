use super::{
    ALL, Cancellation, Capability, Handler, Output, OutputKind, Parameter, ParameterKind,
    Requirement, Risk, Undo, Verification,
};

const READ: Capability = Capability {
    id: "",
    category: "Productivity",
    title: "",
    description: "",
    example: "",
    parameters: &[],
    outputs: &[Output {
        name: "note",
        kind: OutputKind::SystemState,
        description: "Owner-local notebook state",
    }],
    risk: Risk::Safe,
    permissions: &[Requirement::LocalNotes],
    platforms: ALL,
    handler: Handler::NativeAction,
    verification: Verification::Observation,
    cancellation: Cancellation::Cooperative,
    timeout_secs: 5,
    undo: Undo::None,
    preconditions: "Explicit Actions approval and configured private notebook storage.",
};

const WRITE: Capability = Capability {
    risk: Risk::Consequential,
    verification: Verification::OwnedFileWrite,
    ..READ
};

const TITLE: Parameter = Parameter {
    name: "title",
    kind: ParameterKind::Text,
    description: "Exact quoted local note title",
};

const NOTE_INPUTS: &[Parameter] = &[
    TITLE,
    Parameter {
        name: "markdown",
        kind: ParameterKind::Text,
        description: "Explicit quoted Markdown up to 1024 bytes",
    },
];

pub(super) const CREATE_NOTE: Capability = Capability {
    id: "notes.create",
    title: "Create a local Markdown note",
    description: "Add a titled note to the owner-local notebook.",
    example: r#"create note named "Tea" with text "Buy a mug""#,
    parameters: NOTE_INPUTS,
    ..WRITE
};

pub(super) const APPEND_NOTE: Capability = Capability {
    id: "notes.append",
    title: "Append to a reviewed local note",
    description: "Add Markdown to the exact reviewed note revision.",
    example: r#"append to note named "Tea" with text "Check the cupboard first""#,
    parameters: NOTE_INPUTS,
    ..WRITE
};

pub(super) const RENAME_NOTE: Capability = Capability {
    id: "notes.rename",
    title: "Rename a reviewed local note",
    description: "Change the title of the exact reviewed note revision.",
    example: r#"rename note named "Tea" to "Tea checklist""#,
    parameters: &[
        TITLE,
        Parameter {
            name: "new_title",
            kind: ParameterKind::Text,
            description: "New quoted title that is available in the notebook",
        },
    ],
    ..WRITE
};

pub(super) const READ_NOTE: Capability = Capability {
    id: "notes.read",
    title: "Read an exact local note",
    description: "Show Markdown from one exact reviewed revision.",
    example: r#"read note named "Tea""#,
    parameters: &[TITLE],
    ..READ
};

pub(super) const LIST_NOTES: Capability = Capability {
    id: "notes.list",
    title: "List local note titles",
    description: "Show saved titles and revisions from the local notebook.",
    example: "list local notes",
    ..READ
};
