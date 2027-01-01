#[derive(Clone, Copy)]
enum Shape {
    String,
    Provider,
    Boolean,
    Next,
    Guard,
    Each,
    Node,
    Schema,
    Permission,
    Lifetime,
    Prompts,
    Children,
    Inputs,
    Strings,
    Properties,
    Environment,
    Sources,
}
impl Shape {
    fn annotation(self) -> &'static str {
        match self {
            Self::String | Self::Provider => "string",
            Self::Boolean => "boolean",
            Self::Next => "ReleashNode|ReleashExit|ReleashCheck|ReleashMatch",
            Self::Guard => "ReleashLoopGuard",
            Self::Each => "ReleashInput",
            Self::Node => "ReleashNode",
            Self::Schema => "ReleashSchema",
            Self::Permission => "ReleashPermission",
            Self::Lifetime => r#""transient"|"scoped"|"singleton""#,
            Self::Prompts => "ReleashSessionPrompts",
            Self::Children => "ReleashChild[]",
            Self::Inputs => "ReleashInputDeclaration[]",
            Self::Strings => "string[]",
            Self::Properties => "table<string, ReleashSchema>",
            Self::Environment => "table<string, ReleashInput>",
            Self::Sources => "table<string, ReleashSource>",
        }
    }
}
pub(super) struct Options {
    name: &'static str,
    fields: &'static [(&'static str, bool, Shape)],
}
pub(super) const COMMAND: Options = Options {
    name: "ReleashCommandOptions",
    fields: &[
        ("name", true, Shape::String),
        ("run", false, Shape::String),
        ("env", true, Shape::Environment),
        ("artifact", true, Shape::Schema),
        ("input", true, Shape::Inputs),
        ("approval", true, Shape::Boolean),
        ("isolated", true, Shape::Boolean),
    ],
};
pub(super) const SESSION: Options = Options {
    name: "ReleashSessionOptions",
    fields: &[
        ("name", true, Shape::String),
        ("provider", false, Shape::Provider),
        ("model", true, Shape::String),
        ("permission", true, Shape::Permission),
        ("prompts", true, Shape::Prompts),
        ("artifact", true, Shape::Schema),
        ("input", true, Shape::Inputs),
        ("approval", true, Shape::Boolean),
        ("isolated", true, Shape::Boolean),
    ],
};
pub(super) const SESSION_PROMPTS: Options = Options {
    name: "ReleashSessionPrompts",
    fields: &[
        ("system", true, Shape::Strings),
        ("user", true, Shape::Strings),
    ],
};
pub(super) const FANOUT: Options = Options {
    name: "ReleashFanoutOptions",
    fields: &[
        ("name", true, Shape::String),
        ("children", false, Shape::Children),
        ("input", true, Shape::Inputs),
        ("approval", true, Shape::Boolean),
        ("isolated", true, Shape::Boolean),
    ],
};
pub(super) const SEQUENCE: Options = Options {
    name: "ReleashSequenceOptions",
    fields: &[
        ("name", true, Shape::String),
        ("children", false, Shape::Children),
        ("input", true, Shape::Inputs),
        ("approval", true, Shape::Boolean),
        ("isolated", true, Shape::Boolean),
    ],
};
pub(super) const CHILD: Options = Options {
    name: "ReleashChildOptions",
    fields: &[
        ("node", false, Shape::Node),
        ("inputs", true, Shape::Sources),
        ("each", true, Shape::Each),
        ("next", true, Shape::Next),
        ("lifetime", true, Shape::Lifetime),
        ("loop_guard", true, Shape::Guard),
    ],
};
pub(super) const OBJECT_SCHEMA: Options = Options {
    name: "ReleashObjectSchemaOptions",
    fields: &[
        ("name", true, Shape::String),
        ("properties", false, Shape::Properties),
        ("required", true, Shape::Strings),
    ],
};
pub(super) const ARRAY_SCHEMA: Options = Options {
    name: "ReleashArraySchemaOptions",
    fields: &[
        ("name", true, Shape::String),
        ("items", false, Shape::Schema),
    ],
};
pub(super) const STRING_SCHEMA: Options = Options {
    name: "ReleashStringSchemaOptions",
    fields: &[("enum", true, Shape::Strings)],
};
pub(super) const WORKFLOW: Options = Options {
    name: "ReleashWorkflowOptions",
    fields: &[
        ("description", false, Shape::String),
        ("main", false, Shape::Node),
    ],
};
const BUILDERS: &[Options] = &[
    COMMAND,
    SESSION,
    SESSION_PROMPTS,
    FANOUT,
    SEQUENCE,
    CHILD,
    OBJECT_SCHEMA,
    ARRAY_SCHEMA,
    STRING_SCHEMA,
    WORKFLOW,
];
pub(super) fn declarations() -> String {
    use std::fmt::Write;
    let mut output = String::new();
    for options in BUILDERS {
        writeln!(output, "---@class {}", options.name).unwrap();
        for &(name, optional, shape) in options.fields {
            writeln!(
                output,
                "---@field {name}{} {}",
                if optional { "?" } else { "" },
                shape.annotation()
            )
            .unwrap();
        }
        output.push('\n');
    }
    output
}

#[cfg(test)]
#[path = "options_test.rs"]
mod options_tests;
