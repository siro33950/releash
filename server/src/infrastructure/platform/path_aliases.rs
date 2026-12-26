//! PathAliases — 起動環境（dev / 本番）から一意に決まる CLI alias の解決単位。
//!
//! alias 名・実行 binary・データディレクトリの三者を組として保持する。
//! 子プロセス起動経路（PTY / oneshot / agent bridge）が同じソースから値を引く。
//!
//! [01] CLI alias と実行対象の一意な対応:
//! 本番ビルド (release) → alias 名 `releash` / data dir `releash`
//! dev ビルド (debug)   → alias 名 `releash-dev` / data dir `releash.dev`

use std::path::{Path, PathBuf};

pub use crate::infrastructure::platform::data_dir::BuildProfile;

/// `BuildProfile` から CLI alias 名を決定する。
pub fn alias_name_for_profile(profile: BuildProfile) -> &'static str {
    match profile {
        BuildProfile::Production => "releash",
        BuildProfile::Development => "releash-dev",
    }
}

/// 単一の path alias 解決単位。
#[derive(Debug, Clone)]
pub struct PathAlias {
    /// agent / facet に提示する alias 名（例: `releash`, `releash-dev`）。
    pub name: String,
    /// alias が実行する binary 実体への絶対パス。
    pub exe_path: PathBuf,
    /// alias が内包するデータディレクトリ。
    /// 子プロセスに `RELEASH_DATA_DIR` として伝搬する既定値。
    pub data_dir: PathBuf,
}

/// 起動環境から確定する path alias 集合。
///
/// 当面 `releash` キーのみを公開する（spec scope: `path_alias.releash` のみ）。
#[derive(Debug, Clone)]
pub struct PathAliases {
    releash: PathAlias,
}

impl PathAliases {
    /// 起動環境から `PathAliases` を構築する。
    ///
    /// daemon が解決した data_dir を使い、子プロセスの接続先を一致させる。
    pub fn from_runtime(data_dir: PathBuf) -> Result<Self, std::io::Error> {
        let profile = BuildProfile::current();
        let exe_path = std::env::current_exe().map_err(|e| {
            std::io::Error::new(
                e.kind(),
                format!("failed to resolve current executable path: {e}"),
            )
        })?;
        let exe_path = exe_path.with_file_name("releash");
        let name = alias_name_for_profile(profile);
        Ok(Self {
            releash: PathAlias {
                name: name.to_string(),
                exe_path,
                data_dir,
            },
        })
    }

    /// `releash` alias の解決結果を返す。
    #[cfg(feature = "test-support")]
    pub fn releash(&self) -> &PathAlias {
        &self.releash
    }

    /// 構成ごとの alias と、どの構成からも呼べる `releash` の wrapper を書き直す。
    pub fn ensure_wrappers(&self) -> Result<PathBuf, std::io::Error> {
        let directory = ensure_alias_wrapper(&self.releash)?;
        if self.releash.name != "releash" {
            ensure_alias_wrapper(&PathAlias {
                name: "releash".into(),
                ..self.releash.clone()
            })?;
        }
        Ok(directory)
    }
}

/// `<data_dir>/bin/<alias_name>` に CLI 実行 binary を指す wrapper を用意し、bin dir を返す。
///
/// wrapper はシェルスクリプトで、呼び出し側が `RELEASH_DATA_DIR` を明示指定していない
/// 場合のみ alias 内包の data_dir を設定する（spec 解決順序: 明示指定 > alias 内包値）。
pub fn ensure_alias_wrapper(releash: &PathAlias) -> Result<PathBuf, std::io::Error> {
    let bin_dir = releash.data_dir.join("bin");
    std::fs::create_dir_all(&bin_dir).map_err(|e| {
        std::io::Error::new(
            e.kind(),
            format!("failed to create alias bin dir {}: {e}", bin_dir.display()),
        )
    })?;
    let wrapper_path = bin_dir.join(&releash.name);
    let exe_str = releash.exe_path.to_str().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "exe_path is not valid UTF-8",
        )
    })?;
    let data_dir_str = releash.data_dir.to_str().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "data_dir is not valid UTF-8",
        )
    })?;
    let script = build_wrapper_script(exe_str, data_dir_str);
    // 既存の wrapper と内容が同じ場合は書き換えを省く（mtime ノイズを避ける）。
    if wrapper_path.exists() {
        if let Ok(existing) = std::fs::read_to_string(&wrapper_path) {
            if existing == script {
                return Ok(bin_dir);
            }
        }
    }
    write_wrapper_script(&wrapper_path, &script)?;
    Ok(bin_dir)
}

fn build_wrapper_script(exe_path: &str, data_dir: &str) -> String {
    // 呼び出し側の明示指定を奪わない: `RELEASH_DATA_DIR` 未設定時のみ alias 内包値を使う。
    format!(
        "#!/bin/sh\nif [ -z \"$RELEASH_DATA_DIR\" ]; then\n  export RELEASH_DATA_DIR={}\nfi\nexec {} \"$@\"\n",
        shell_quote(data_dir),
        shell_quote(exe_path)
    )
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[cfg(unix)]
fn write_wrapper_script(path: &Path, script: &str) -> Result<(), std::io::Error> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, script).map_err(|e| {
        std::io::Error::new(
            e.kind(),
            format!("failed to write wrapper {}: {e}", path.display()),
        )
    })?;
    let mut perms = std::fs::metadata(path)
        .map_err(|e| {
            std::io::Error::new(
                e.kind(),
                format!("failed to stat wrapper {}: {e}", path.display()),
            )
        })?
        .permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms).map_err(|e| {
        std::io::Error::new(
            e.kind(),
            format!("failed to chmod wrapper {}: {e}", path.display()),
        )
    })?;
    Ok(())
}

#[cfg(not(unix))]
fn write_wrapper_script(path: &Path, script: &str) -> Result<(), std::io::Error> {
    std::fs::write(path, script).map_err(|e| {
        std::io::Error::new(
            e.kind(),
            format!("failed to write wrapper {}: {e}", path.display()),
        )
    })
}

#[cfg(test)]
#[path = "path_aliases_test.rs"]
mod path_aliases_tests;
