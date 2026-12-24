use crate::domain::search_term::SearchTerm;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrAuthor {
    pub login: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Milestone {
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueLabel {
    pub name: String,
    pub color: String,
}

/// Issue の状態。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueState {
    Open,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueInfo {
    pub number: u64,
    pub title: String,
    pub state: IssueState,
    pub url: String,
    pub author: PrAuthor,
    pub created_at: String,
    pub updated_at: String,
    pub labels: Vec<IssueLabel>,
    pub assignees: Vec<PrAuthor>,
    pub body: String,
    pub milestone: Option<Milestone>,
}

/// 利用者が指定した、Issue の一覧の絞り込み。
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct IssueFilter {
    /// すべてが付いている Issue を選ぶ Label の名前。
    pub labels: Vec<String>,
    /// 属する Issue を選ぶ Milestone の名前。
    pub milestone: Option<String>,
    /// 検索欄の入力。Issue の番号か、タイトルに探す語である。どちらであるかは [`IssueFilter::lookup`] が決める。
    pub search: Option<SearchTerm>,
}

impl IssueFilter {
    /// 絞り込みに合う Issue の探し方を決める。
    ///
    /// 検索語が、`#` に ASCII の数字を 1 文字以上続けたものか、ASCII の数字だけのときは、
    /// その番号の Issue を取る（[`IssueLookup::Number`]）。
    /// 数字の並びが `u64` に収まらないときは、その番号の Issue は無いので、何も取らない（[`IssueLookup::Nothing`]）。
    /// それ以外のときは、Label、Milestone、検索語を条件にして一覧を取る（[`IssueLookup::List`]）。
    /// 検索語は、タイトルに探す語になる。
    pub fn lookup(&self) -> IssueLookup {
        if let Some(term) = &self.search {
            let text = term.as_str();
            let digits = text.strip_prefix('#').unwrap_or(text);
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                return digits
                    .parse()
                    .map_or(IssueLookup::Nothing, IssueLookup::Number);
            }
        }
        IssueLookup::List(IssueCriteria {
            cursor: None,
            labels: self.labels.clone(),
            milestone: self.milestone.clone(),
            title: self.search.clone(),
        })
    }

    /// 番号で取った Issue から、一覧を作る。
    ///
    /// Issue が open で、絞り込みの Label がすべて付いており、絞り込みの Milestone があればそれに属するときは、
    /// その 1 件だけの一覧にする。そうでないときと、Issue が無いときは、空の一覧にする。
    /// どちらの一覧にも続きは無い。検索語は見ない。
    pub fn numbered_page(&self, issue: Option<IssueInfo>) -> IssuePage {
        let issue = issue.filter(|issue| {
            issue.state == IssueState::Open
                && self
                    .labels
                    .iter()
                    .all(|wanted| issue.labels.iter().any(|label| &label.name == wanted))
                && self.milestone.as_ref().is_none_or(|wanted| {
                    issue
                        .milestone
                        .as_ref()
                        .is_some_and(|milestone| &milestone.title == wanted)
                })
        });
        IssuePage {
            next_cursor: None,
            issues: issue.into_iter().collect(),
            has_more: false,
        }
    }
}

/// 絞り込みに合う Issue の探し方。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueLookup {
    /// 条件を GitHub に渡して、合う Issue の一覧を取る。
    List(IssueCriteria),
    /// その番号の Issue を取る。
    Number(u64),
    /// 何も取らない。合う Issue は無い。
    Nothing,
}

/// GitHub に渡す、Issue の一覧の条件。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IssueCriteria {
    pub cursor: Option<String>,
    /// すべてが付いている Issue を選ぶ Label の名前。
    pub labels: Vec<String>,
    /// 属する Issue を選ぶ Milestone の名前。
    pub milestone: Option<String>,
    /// GitHub の検索でタイトルに探す語。
    pub title: Option<SearchTerm>,
}

/// Issue の一覧の、指定位置から求めた件数までの部分と、その先に Issue がまだあるか。
/// どの Issue をどの順に並べた一覧であるかは、この値を作る側が決める。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IssuePage {
    pub next_cursor: Option<String>,
    pub issues: Vec<IssueInfo>,
    /// 求めた件数の先に、一覧の Issue がまだあるか。
    pub has_more: bool,
}

/// Issue の絞り込みの選択肢。Label の名前と Milestone の名前を、それぞれ名前の順に持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueOptions {
    labels: Vec<String>,
    milestones: Vec<String>,
}

impl IssueOptions {
    /// Label の名前と Milestone の名前から、選択肢を作る。それぞれを名前の順に並べる。
    pub fn new(labels: Vec<String>, milestones: Vec<String>) -> Self {
        let mut labels = labels;
        let mut milestones = milestones;
        labels.sort();
        milestones.sort();
        Self { labels, milestones }
    }

    /// Label の名前。名前の順に並ぶ。
    pub fn labels(&self) -> &[String] {
        &self.labels
    }

    /// Milestone の名前。名前の順に並ぶ。
    pub fn milestones(&self) -> &[String] {
        &self.milestones
    }
}

#[cfg(test)]
#[path = "issue_test.rs"]
mod issue_tests;
