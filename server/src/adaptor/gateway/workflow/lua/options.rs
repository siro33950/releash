use super::*;
#[derive(Clone, Copy)]
enum Shape {
    String,
    Integer,
    Provider,
    Node,
    Schema,
    Worktree,
    Permission,
    Lifetime,
    Completion,
    Requirement,
    Facets,
    Facet(FacetKind),
    Children,
    Rules,
    Inputs,
    Strings,
    Properties,
    Cases,
    Environment,
    Sources,
    Items,
    Predicate,
    Source,
}
impl Shape {
    fn annotation(self) -> &'static str {
        match self {
            Self::String => "string",
            Self::Integer => "integer # 0..4294967295",
            Self::Provider => "ReleashProvider",
            Self::Node => "ReleashNode",
            Self::Schema => "ReleashSchema",
            Self::Worktree => "ReleashWorktree",
            Self::Permission => "ReleashPermission",
            Self::Lifetime => r#""transient"|"singleton""#,
            Self::Completion => "ReleashCompletion",
            Self::Requirement => "ReleashCompletionRequirement",
            Self::Facets => "ReleashSessionFacets",
            Self::Facet(FacetKind::Knowledge) => "ReleashFacet[]",
            Self::Facet(_) => "ReleashFacet",
            Self::Children => "ReleashChild[]",
            Self::Rules => "ReleashRule[]",
            Self::Inputs => "ReleashInputDeclaration[]",
            Self::Strings => "string[]",
            Self::Properties => "table<string, ReleashSchema>",
            Self::Cases => "table<string|integer|boolean, ReleashNode>",
            Self::Environment => "table<string, ReleashInput>",
            Self::Sources => "table<string, ReleashSource>",
            Self::Items => "ReleashArtifactField|ReleashLiteral[]",
            Self::Predicate => "ReleashArtifactField|ReleashPredicate",
            Self::Source => "ReleashArtifactField",
        }
    }
    fn accepts(self, value: &LuaData, sources: &[SourceDraft]) -> bool {
        let handle = |kind| expect_handle(value, kind).is_ok();
        match self {
            Self::String | Self::Lifetime | Self::Permission => matches!(value, LuaData::String(_)),
            Self::Integer => matches!(value, LuaData::Integer(_)),
            Self::Provider => handle(HANDLE_PROVIDER),
            Self::Node => handle(HANDLE_NODE),
            Self::Schema => handle(HANDLE_SCHEMA),
            Self::Worktree => matches!(expect_handle(value, HANDLE_WORKTREE), Ok(0 | 1)),
            Self::Requirement => expect_handle(value, HANDLE_COMPLETION) == Ok(0),
            Self::Facet(FacetKind::Knowledge) => matches!(value, LuaData::Table(_)),
            Self::Facet(_) => handle(HANDLE_FACET),
            Self::Source => artifact_field_index(value, sources).is_some(),
            Self::Items => {
                matches!(value, LuaData::Table(_)) || Self::Source.accepts(value, sources)
            }
            Self::Predicate => Self::Source.accepts(value, sources) || handle(HANDLE_PREDICATE),
            Self::Completion
            | Self::Facets
            | Self::Children
            | Self::Rules
            | Self::Inputs
            | Self::Strings
            | Self::Properties
            | Self::Cases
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
    pub(super) fn facet_kind(&self, field: &str) -> Option<FacetKind> {
        self.fields.iter().find_map(|&(key, _, shape)| match shape {
            Shape::Facet(kind) if key == field => Some(kind),
            _ => None,
        })
    }

    pub(super) fn check(
        &self,
        table: &LuaTableData,
        location: &LuaSourceLocation,
    ) -> Result<(), LuaHostError> {
        self.check_with_sources(table, location, &[])
    }

    pub(super) fn check_with_sources(
        &self,
        table: &LuaTableData,
        location: &LuaSourceLocation,
        sources: &[SourceDraft],
    ) -> Result<(), LuaHostError> {
        for key in table.entries.keys() {
            let LuaTableKey::String(name) = key else {
                return Err(host_error(
                    "WFS002",
                    "builder table keys must be strings",
                    location.clone(),
                ));
            };
            if !self.fields.iter().any(|(field, ..)| field == name) {
                return Err(host_error(
                    "WFS002",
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
                Some(value) if !shape.accepts(value, sources) => {
                    return Err(match shape {
                        Shape::Items => host_field_error(
                            "WFS002",
                            "fanout.items must be a literal array or a <node>.<field> Artifact reference",
                            location.clone(),
                            field,
                        ),
                        Shape::Predicate | Shape::Source if is_reference(value) =>
                            host_error("WFS002", RULE_FIELD_ERROR, location.clone()),
                        Shape::Predicate => host_field_error(
                            "WFS002",
                            PredicateShapeError::InvalidPredicate.to_string(),
                            location.clone(),
                            field,
                        ),
                        Shape::Permission | Shape::Lifetime => {
                            type_error(field, "string", location)
                        }
                        Shape::Requirement => host_field_error(
                            "WFS002",
                            super::super::completion_wire::CompletionShapeError::InvalidRequirement
                                .to_string(),
                            location.clone(),
                            "completion",
                        ),
                        Shape::Source => type_error(field, "Source", location),
                        Shape::Completion => host_field_error(
                            "WFS002",
                            super::super::completion_wire::CompletionShapeError::ExpectedMap
                                .to_string(),
                            location.clone(),
                            field,
                        ),
                        _ => type_error(field, shape.annotation(), location),
                    })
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
        ("command", false, Shape::String),
        ("env", true, Shape::Environment),
        ("artifact", true, Shape::Schema),
        ("input", true, Shape::Inputs),
        ("completion", true, Shape::Completion),
        ("worktree", true, Shape::Worktree),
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
        ("facets", true, Shape::Facets),
        ("artifact", true, Shape::Schema),
        ("input", true, Shape::Inputs),
        ("completion", true, Shape::Completion),
        ("worktree", true, Shape::Worktree),
    ],
};
pub(super) const SESSION_FACETS: Options = Options {
    name: "ReleashSessionFacets",
    fields: &[
        ("policy", true, Shape::Facet(FacetKind::Policy)),
        ("knowledge", true, Shape::Facet(FacetKind::Knowledge)),
        ("instruction", true, Shape::Facet(FacetKind::Instruction)),
    ],
};
pub(super) const FANOUT: Options = Options {
    name: "ReleashFanoutOptions",
    fields: &[
        ("name", true, Shape::String),
        ("children", false, Shape::Children),
        ("items", true, Shape::Items),
        ("input", true, Shape::Inputs),
        ("completion", true, Shape::Completion),
        ("worktree", true, Shape::Worktree),
    ],
};
pub(super) const SEQUENCE: Options = Options {
    name: "ReleashSequenceOptions",
    fields: &[
        ("name", true, Shape::String),
        ("entry", true, Shape::Node),
        ("children", false, Shape::Children),
        ("input", true, Shape::Inputs),
        ("completion", true, Shape::Completion),
        ("worktree", true, Shape::Worktree),
    ],
};
pub(super) const CHILD: Options = Options {
    name: "ReleashChildOptions",
    fields: &[
        ("node", false, Shape::Node),
        ("inputs", true, Shape::Sources),
        ("rules", true, Shape::Rules),
    ],
};
pub(super) const WHEN: Options = Options {
    name: "ReleashWhenOptions",
    fields: &[
        ("on", false, Shape::Predicate),
        ("on_true", false, Shape::Node),
        ("next", false, Shape::Node),
    ],
};
pub(super) const SWITCH: Options = Options {
    name: "ReleashSwitchOptions",
    fields: &[
        ("on", false, Shape::Source),
        ("cases", false, Shape::Cases),
        ("next", true, Shape::Node),
    ],
};
pub(super) const LOOP_GUARD: Options = Options {
    name: "ReleashLoopGuardOptions",
    fields: &[
        ("max_iterations", false, Shape::Integer),
        ("on_exhausted", false, Shape::Node),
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
        ("name", false, Shape::String),
        ("description", false, Shape::String),
        ("main", false, Shape::Node),
    ],
};
pub(super) const COMPLETION: Options = Options {
    name: "ReleashCompletion",
    fields: &[("require", false, Shape::Requirement)],
};
const BUILDERS: &[Options] = &[
    COMMAND,
    SESSION,
    SESSION_FACETS,
    FANOUT,
    SEQUENCE,
    CHILD,
    WHEN,
    SWITCH,
    LOOP_GUARD,
    OBJECT_SCHEMA,
    ARRAY_SCHEMA,
    STRING_SCHEMA,
    WORKFLOW,
    COMPLETION,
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
