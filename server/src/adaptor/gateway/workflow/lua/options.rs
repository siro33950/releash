use super::*;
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
            Self::Lifetime => r#""transient"|"singleton""#,
            Self::Prompts => "ReleashSessionPrompts",
            Self::Children => "ReleashChild[]",
            Self::Inputs => "ReleashInputDeclaration[]",
            Self::Strings => "string[]",
            Self::Properties => "table<string, ReleashSchema>",
            Self::Environment => "table<string, ReleashInput>",
            Self::Sources => "table<string, ReleashSource>",
        }
    }
    fn expected(self) -> String {
        match self {
            Self::Provider => super::super::schema::PROVIDERS.join(" or "),
            _ => self.annotation().into(),
        }
    }
    fn accepts(self, value: &LuaData) -> bool {
        let handle = |kind| expect_handle(value, kind).is_ok();
        match self {
            Self::String | Self::Lifetime | Self::Permission => matches!(value, LuaData::String(_)),
            Self::Provider => {
                matches!(value, LuaData::String(name) if super::super::schema::provider_kind(name).is_some())
            }
            Self::Boolean => matches!(value, LuaData::Boolean(_)),
            Self::Next => {
                handle(HANDLE_NODE) || handle("exit") || matches!(value, LuaData::Table(_))
            }
            Self::Guard => matches!(value, LuaData::Table(_)),
            Self::Each => handle(HANDLE_SOURCE) || handle(HANDLE_INPUT) || handle(HANDLE_NODE),
            Self::Node => handle(HANDLE_NODE),
            Self::Schema => handle(HANDLE_SCHEMA),
            Self::Prompts
            | Self::Children
            | Self::Inputs
            | Self::Strings
            | Self::Properties
            | Self::Environment
            | Self::Sources => matches!(value, LuaData::Table(_)),
        }
    }
}
pub(super) struct Options {
    name: &'static str,
    fields: &'static [(&'static str, bool, Shape)],
}
impl Options {
    pub(super) fn check(
        &self,
        table: &LuaTableData,
        location: &LuaSourceLocation,
    ) -> Result<(), LuaHostError> {
        for key in table.entries.keys() {
            let LuaTableKey::String(name) = key else {
                return Err(host_error(
                    DiagnosticKind::Definition(DefinitionErrorKind::UnknownField).code(),
                    "builder table keys must be strings",
                    location.clone(),
                ));
            };
            if !self.fields.iter().any(|(field, ..)| field == name) {
                return Err(host_error(
                    DiagnosticKind::Definition(DefinitionErrorKind::UnknownField).code(),
                    format!("unknown field '{name}'"),
                    location.clone(),
                ));
            }
        }
        for &(field, optional, shape) in self.fields {
            match table.get_string(field) {
                None | Some(LuaData::Nil) if !optional => {
                    return Err(missing_field(field, location))
                }
                None | Some(LuaData::Nil) => (),
                Some(value) if !shape.accepts(value) => {
                    return Err(type_error(field, &shape.expected(), location))
                }
                _ => (),
            }
        }
        Ok(())
    }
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
        ("lifetime", true, Shape::Lifetime),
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
