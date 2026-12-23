use std::fmt;
use std::fs;
use std::path::Path;

/// 編集支援ファイルの生成で発生するエラー。
#[derive(Debug)]
pub enum StubGenerationError {
    Io(std::io::Error),
}

impl fmt::Display for StubGenerationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "I/Oエラー: {error}"),
        }
    }
}

impl std::error::Error for StubGenerationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
        }
    }
}

impl From<std::io::Error> for StubGenerationError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

const RELEASH_STUB: &str = r#"---@meta

---@class ReleashPredicate
---@class ReleashSource
---@class ReleashArtifactField: ReleashSource
---@field [string] ReleashArtifactField
---@class ReleashNode: ReleashSource
---@field [string] ReleashArtifactField
---@class ReleashSession: ReleashNode
---@class ReleashChild
---@class ReleashRule
---@class ReleashInput: ReleashSource
---@field [string] ReleashInput
---@class ReleashInputDeclaration: ReleashInput
---@class ReleashSchema
---@class ReleashObjectSchema: ReleashSchema
---@class ReleashProvider
---@class ReleashWorktree
---@class ReleashWorktreeModule
---@field shared ReleashWorktree
---@field isolated ReleashWorktree
---@class ReleashCompletionRequirement
---@class ReleashWorkflow

---@alias ReleashLiteral boolean | number | string | ReleashLiteral[] | table<string, ReleashLiteral> # numbers must be finite
---@alias ReleashPermission "manual" | "auto" | "bypass" | "read-only"

{options}---@class ReleashSchemaModule
---@field object fun(options: ReleashObjectSchemaOptions): ReleashObjectSchema
---@field array fun(options: ReleashArraySchemaOptions): ReleashSchema
---@field string fun(options: ReleashStringSchemaOptions): ReleashSchema
---@field boolean fun(): ReleashSchema
---@field integer fun(): ReleashSchema
---@field number fun(): ReleashSchema

---@class ReleashProviderModule
---@field claude ReleashProvider
---@field codex ReleashProvider

---@class ReleashCompletionModule
---@field approval ReleashCompletionRequirement

---@class ReleashModule
---@field command fun(options: ReleashCommandOptions): ReleashNode
---@field session fun(options: ReleashSessionOptions): ReleashSession
---@field fanout fun(options: ReleashFanoutOptions): ReleashNode
---@field sequence fun(options: ReleashSequenceOptions): ReleashNode
---@field child fun(options: ReleashChildOptions): ReleashChild
---@field next fun(node: ReleashNode): ReleashRule
---@field when fun(options: ReleashWhenOptions): ReleashRule
---@field all fun(elements: (ReleashArtifactField|ReleashPredicate)[]): ReleashPredicate
---@field any fun(elements: (ReleashArtifactField|ReleashPredicate)[]): ReleashPredicate
---@field switch fun(options: ReleashSwitchOptions): ReleashRule
---@field loop_guard fun(options: ReleashLoopGuardOptions): ReleashRule
---@field input fun(name: string, contract?: ReleashSchema): ReleashInputDeclaration
---@field request ReleashSource
---@field items ReleashSource
---@field completion ReleashCompletionModule
---@field worktree ReleashWorktreeModule
---@field provider ReleashProviderModule
---@field schema ReleashSchemaModule
---@field workflow fun(options: ReleashWorkflowOptions): ReleashWorkflow

---@type ReleashModule
local releash = {}
return releash
"#;

pub const LUARC: &str = r#"{
  "runtime.version": "Lua 5.4",
  "workspace.library": [
    ".releash"
  ]
}
"#;

pub fn generate_editor_support(workflows_dir: &Path) -> Result<(), StubGenerationError> {
    fs::create_dir_all(workflows_dir)?;
    let generated_dir = workflows_dir.join(".releash");
    fs::create_dir_all(&generated_dir)?;
    write_if_changed(
        &generated_dir.join("releash.lua"),
        &RELEASH_STUB.replace("{options}", &super::options::declarations()),
    )?;
    let luarc = workflows_dir.join(".luarc.json");
    if !luarc.exists() {
        fs::write(luarc, LUARC)?;
    }
    Ok(())
}

fn write_if_changed(path: &Path, content: &str) -> std::io::Result<()> {
    if fs::read_to_string(path).ok().as_deref() == Some(content) {
        return Ok(());
    }
    fs::write(path, content)
}
