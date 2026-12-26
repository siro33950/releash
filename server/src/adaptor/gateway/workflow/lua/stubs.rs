use crate::domain::workflow::{
    LuaEditorSupportService, LuarcState, WorkflowDirectory, WorkflowError,
};
use std::fs;
use std::path::Path;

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

pub(crate) struct LuaEditorSupport;
impl LuaEditorSupportService for LuaEditorSupport {
    fn generate(&self, directory: &WorkflowDirectory) -> Result<(), WorkflowError> {
        generate_editor_support(directory.path())
            .map_err(|e| WorkflowError::technical(e.to_string()))
    }
}

pub fn generate_editor_support(workflows_dir: &Path) -> std::io::Result<()> {
    let directory = WorkflowDirectory::new(workflows_dir.into());
    let dictionary = directory.type_dictionary_path();
    let types = dictionary.parent().expect("dictionary directory");
    fs::create_dir_all(types)?;
    if types.symlink_metadata()?.is_symlink() {
        return Err(std::io::Error::other(
            "dictionary directory is a symbolic link",
        ));
    }
    let content = RELEASH_STUB.replace("{options}", &super::options::declarations());
    if read_existing(&dictionary)?.as_deref() != Some(&content) {
        write_file(&dictionary, &content)?;
    }
    const CURRENT: &str = r#"{
  "runtime.version": "Lua 5.4",
  "workspace.library": [
    ".types"
  ]
}
"#;
    let luarc = directory.luarc_path();
    let previous = CURRENT.replace(".types", ".releash");
    let existing = read_existing(&luarc)?;
    if LuarcState::of(existing.as_deref(), &[CURRENT, &previous]).should_write()
        && existing.as_deref() != Some(CURRENT)
    {
        write_file(&luarc, CURRENT)?;
    }
    Ok(())
}

fn read_existing(path: &Path) -> std::io::Result<Option<String>> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
        Ok(metadata) if metadata.is_file() => fs::read_to_string(path).map(Some),
        Ok(_) => Err(std::io::Error::other(format!(
            "not a regular file: {}",
            path.display()
        ))),
    }
}

fn write_file(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    let mut tmp =
        tempfile::NamedTempFile::new_in(path.parent().expect("editor support directory"))?;
    tmp.write_all(content.as_bytes())?;
    tmp.persist(path)?;
    Ok(())
}
