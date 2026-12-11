use super::{
    Cancellation, Capability, Handler, LIN, Output, OutputKind, Parameter, ParameterKind,
    Requirement, Risk, Undo, Verification,
};

const LOCAL_REVIEW: Capability = Capability {
    id: "",
    category: "Files",
    title: "",
    description: "",
    example: "",
    parameters: &[],
    outputs: &[Output {
        name: "document_observation",
        kind: OutputKind::SystemState,
        description: "Owner-local metadata or byte verification result",
    }],
    risk: Risk::Consequential,
    permissions: &[Requirement::LocalDocuments],
    platforms: LIN,
    handler: Handler::NativeAction,
    verification: Verification::Observation,
    cancellation: Cancellation::Cooperative,
    timeout_secs: 10,
    undo: Undo::None,
    preconditions: "Explicit local approval and Linux scoped file descriptors in Downloads or Documents.",
};

const DOCUMENT: Parameter = Parameter {
    name: "file",
    kind: ParameterKind::Text,
    description: "Exact quoted document name with an explicit folder scope",
};

pub(super) const LIST: Capability = Capability {
    id: "files.list_documents",
    title: "List scoped documents",
    description: "List the names and sizes of eligible documents in one exact folder.",
    example: r#"list documents in Downloads folder "Receipts""#,
    parameters: &[Parameter {
        name: "folder",
        kind: ParameterKind::Text,
        description: "Downloads or Documents, with an optional exact child folder",
    }],
    ..LOCAL_REVIEW
};

pub(super) const CHECKSUM: Capability = Capability {
    id: "files.checksum_document",
    title: "Calculate a document's SHA-256",
    description: "Calculate a checksum from one bounded, exact reviewed local document.",
    example: r#"checksum document "report.pdf" in Downloads"#,
    parameters: &[DOCUMENT],
    ..LOCAL_REVIEW
};

pub(super) const VERIFY: Capability = Capability {
    id: "files.verify_document",
    title: "Verify a document's SHA-256",
    description: "Compare one bounded local document to an explicitly supplied SHA-256.",
    example: r#"verify document "report.pdf" in Downloads against SHA-256 e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"#,
    parameters: &[
        DOCUMENT,
        Parameter {
            name: "expected",
            kind: ParameterKind::Text,
            description: "Expected SHA-256 as 64 hexadecimal characters",
        },
    ],
    ..LOCAL_REVIEW
};

pub(super) const COMPARE: Capability = Capability {
    id: "files.compare_documents",
    title: "Compare two local documents",
    description: "Report whether two approved local documents match byte for byte.",
    example: r#"compare document "report.pdf" in Downloads with "copy.pdf" in Documents"#,
    parameters: &[
        DOCUMENT,
        Parameter {
            name: "other",
            kind: ParameterKind::Text,
            description: "Second exact quoted document name with an explicit folder scope",
        },
    ],
    ..LOCAL_REVIEW
};

pub(super) const COMPARE_FOLDERS: Capability = Capability {
    id: "files.compare_document_folders",
    title: "Compare document folder inventories",
    description: "Report missing names and different byte sizes across two approved folders.",
    example: r#"compare document folders Downloads folder "Intake" with Documents folder "Review""#,
    parameters: &[
        Parameter {
            name: "folder",
            kind: ParameterKind::Text,
            description: "First exact Downloads or Documents scope",
        },
        Parameter {
            name: "other_folder",
            kind: ParameterKind::Text,
            description: "Second exact Downloads or Documents scope",
        },
    ],
    ..LOCAL_REVIEW
};
