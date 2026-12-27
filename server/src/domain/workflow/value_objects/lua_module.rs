/// Lua の `require` に書く、層のディレクトリにある Lua ファイルの名前。`lib.shared` が例である。
///
/// `require` に書いた名前のうち、書き方に合うものだけがこの型になる。
/// Releash が提供する部品の名前（`releash` など）は、層のディレクトリから探さないので、この型にしない。
///
/// 名前は、層のディレクトリからのパスを表す。要素が 2 つ以上の名前は、層のサブフォルダにある部品を指す。
/// 要素が 1 つの名前（`checks`）は、層の直下の `checks.lua` を指す。層の直下の `.lua` は定義であり、
/// `require` で読まれても、目録に定義として載る。`require` は、定義か部品かを区別せずに、名前が指すファイルを読む。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LuaModuleName(String);

impl LuaModuleName {
    /// `require` に書いた名前 `name` を、Lua ファイルの名前にする。
    ///
    /// `.` で区切った要素のどれもが、空でなく、ASCII の英数字、`_`、`-` だけでできている名前を受け付ける。
    /// ほかの名前は受け付けない。要素が空になる名前（`.types.releash` のように `.` で始まる名前、
    /// `.` が続く名前、`.` で終わる名前）も受け付けない。このため、名前が `.` で始まるフォルダの中のファイルと、
    /// 層のディレクトリの外のファイルは、`require` で読めない。
    pub fn new(name: &str) -> Result<Self, InvalidLuaModuleName> {
        if name.split('.').any(|part| {
            part.is_empty()
                || !part
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
        }) {
            return Err(InvalidLuaModuleName { name: name.into() });
        }
        Ok(Self(name.into()))
    }

    /// `require` に書いたとおりの名前を返す。
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// 層のディレクトリからの、名前が指すファイルの相対パスを返す。
    ///
    /// 名前の要素を `/` でつなぎ、`.lua` を付けたものである。`lib.shared` は `lib/shared.lua`、
    /// `checks` は `checks.lua` になる。
    pub fn relative_path(&self) -> String {
        format!("{}.lua", self.as_str().replace('.', "/"))
    }
}

/// `LuaModuleName` の書き方に合わない、`require` の名前。
///
/// `WFS011` の Error の Diagnostic になる。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidLuaModuleName {
    /// `require` に書かれていた名前。
    pub name: String,
}

/// Diagnostic の message にする文を書く。`invalid require module name '<名前>'` である。
impl std::fmt::Display for InvalidLuaModuleName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid require module name '{}'", self.name)
    }
}

#[cfg(test)]
#[path = "lua_module_test.rs"]
mod lua_module_tests;
