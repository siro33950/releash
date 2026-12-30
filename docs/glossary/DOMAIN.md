# Releash GLOSSARY

## 目的

Releash のドメイン横断ユビキタス言語を定義する。この文書は設計、実装、レビューで参照する canonical vocabulary である。

## 正規語

| 正規語 | 定義 | 所有者 / 所属 |
| --- | --- | --- |
| Daemon | サーバ自身を表す集約。identity、版、capability、serving status、受付可否、停止要求の受理を所有する | daemon |
| DaemonInfo | Daemon の公開像。発見ファイル、サーバ情報の応答、CLI と画面の表示はこの投影である | daemon / Daemon |
| serving status | サーバが要求を受けられるかを表す状態。Starting、Serving、Stopping、Stopped、Failed のいずれか | daemon / Daemon |
| StopRequest | サーバへの停止要求。Exit だけを持つ | daemon / Daemon |
| WorkflowDefinition | workflow の定義。NodeDefinition、Contract、配線、辺を持つ | workflow / Global |
| WorkflowExecution | WorkflowDefinition から開始された1本の実行木 | workflow / Worktree |
| NodeDefinition | Node の Interface、kind 固有設定、completion の定義 | workflow / WorkflowDefinition |
| NodeExecution | NodeDefinition または単独 Session の一回の実行インスタンス | workflow / execution tree |
| Session | provider CLI と継続対話する Node | workflow |
| Command | 非対話 command を一度実行する葉 Node | workflow |
| Fanout | children を並列に束ねる合成 Node | workflow |
| Sequence | children を時系列に束ね、辺を所有する合成 Node | workflow |
| completion | Node の完了に対する要求の集合。`require: approval` で承認を要求する。要求を省略すると本来の完了条件を使う | NodeDefinition / NodeExecution |
| 実行木（execution tree） | 実際に開始した NodeExecution が作る再帰木 | Worktree |
| 辺（edge） | Node completion 後の進行先。Sequence の children エントリが所有する | Sequence |
| 述語（Predicate） | 辺の判断に使う真偽値の論理式。原子は Artifact の required boolean field への参照で、`and` / `or` で合成する | workflow |
| Artifact | NodeExecution 間で生成・参照される確定した判断材料 | workflow |
| Contract | input / Artifact を検証する名前付き schema | WorkflowDefinition |
| Facet | Session の prompt 構成に使う再利用可能な補助部品 | workflow |
| Diagnostic | 定義の構文・参照・型・control-flow の検証結果 | workflow definition loader |
| Workspace | Releash の作業コンテキスト。Worktree を参照するが同一ではない | workspace_state |
| WorkspaceState | editor tabs、layout、選択など Workspace の UI state | workspace_state |
| Worktree | Repository の特定 checkout / working tree | repository |
| 隔離 worktree | `isolated` を指定した Node の attempt ごとに作る実行環境。`singleton` の Session が再び呼ばれて前の呼び出しの後を継ぐときは、新しい環境を作らず、前の呼び出しが使っていた環境を使う | workflow / repository boundary |
| Repository | Worktree の背後にある履歴、remote、branch のまとまり | repository |
| Code | Worktree 内のファイル内容 | code / external state |
| Diff | Worktree / Repository の状態から計算される差分 | code / derived view |
| CodeAnchor | Code 上の位置への参照 | code |
| AgentSession | Session Node が参照する provider CLI の継続 identity、lifecycle、および agent の活動状態 | agent_session |
| ProviderLifecycle | provider session identity、transcript reference、Stop 観測の境界 | provider_lifecycle |
| ProviderAvailability | provider executable と利用可否の境界 | provider_availability |
| Terminal | 人間または AgentSession が操作する interactive shell surface | terminal_surface |
| Thread | Workspace に属する会話・判断履歴。キーと値のメタ情報を持つ | comment |
| Comment | Thread 配下の一つの記録 | comment |
| UI / CLI / API | domain を操作・観測する surface | operation_surface |

Session は Node の正規語、AgentSession は provider CLI identity を扱う実装境界の正規語であり、同じ概念ではない。NodeExecution は AgentSession を参照できるが、conversation 本文を所有しない。

## 構造

### Global / App

```text
Global / App
  └─ WorkflowDefinition
       ├─ NodeDefinition
       └─ Contract
```

WorkflowDefinition は Global / App に属し、実行状態を持たない。NodeDefinition は WorkflowDefinition に属し、standalone では存在しない。

### Workspace と Worktree

```text
Workspace
  ├─ targets Worktree
  │    ├─ execution tree
  │    │    └─ NodeExecution
  │    │         ├─ Session ──references──► AgentSession
  │    │         ├─ Command
  │    │         ├─ Fanout
  │    │         │    └─ child NodeExecution[]
  │    │         └─ Sequence
  │    │              └─ child NodeExecution[]
  │    └─ execution tree
  │         └─ Session
  ├─ Terminal
  ├─ Thread
  │    └─ Comment
  └─ WorkspaceState
```

- Worktree 配下に、workflow と単独 Session を含む実行木が同じ再帰構造で属する。
- 単独 Session は Session Node 1個を root とする実行木である。
- 実行木には実際に開始した NodeExecution だけが載る。
- Artifact は NodeExecution と合成子 scope から参照されるが lifecycle state を持たない。
- Thread は CodeAnchor を参照できるが、WorkflowExecution / NodeExecution には属さない。
- Thread はメタ情報を持つ。メタ情報はキーと値の組の集まりで、値は文字列、真偽値、整数のどれかである。メタ情報を書く操作は Thread の作成と Comment の追記だけで、Thread はキーごとに最後に書いた値を保つ。

### Repository / Code

```text
Repository
  └─ Worktree
       ├─ Code
       │    └─ CodeAnchor
       └─ Diff
```

Repository、通常の Worktree、Code、Diff は外部 repository 側の実体または派生 view であり、Releash が内容を所有しない。固定した判断材料として保持する場合は Artifact にする。

### Operation Surface

```text
Operation Surface
  ├─ UI
  ├─ CLI
  └─ API
```

Operation Surface は domain state を所有しない。同じ backend usecase と read model を利用する。

## 状態所有

### 実行木

同じ worktree で複数の workflow を同時に実行できる。それぞれの実行木は自身の定義に従って進む。

実行木に対する操作はアーカイブと復元だけである。アーカイブすると実行木のプロセスは止まり、実行木と Node の状態は保たれる。サーバはアーカイブ中の実行木を進めない。未完了の実行木を復元すると、続きから進められる。

WorkflowExecution は木全体の `Running` / `Completed` を所有する。NodeExecution は `Running` / `WaitingApproval` / `Completed` と completion signal を所有する。新しい attempt が古い実行を置き換えると、古い実行は `Completed` になり、新しい実行の ID を保持する。古い実行の行は、Session が出す色を持たない。プロセスの在否は状態と別に読み取り、終わっていない Node のプロセスが居ない場合は介入待ちとして分類する。workflow aggregate だけが transition を決める。

## Session の会話とプロセス

同じ実行木で同じ定義の `singleton` の Session を呼び直すと、親の Sequence を実行し直した場合も、最初の会話と作業場所を引き継ぐ。隔離した worktree も作り直さない。`items` のある Fanout では item ごとに会話を分け、Fanout を実行し直すと新しい会話を始める。サーバは Node の完了時に、この Session のプロセスを止める。実行木の完了時には、利用者が Terminal を開いて起こしたプロセスを止めず、アーカイブ時に止める。次に呼ばれたときにプロセスが居なければ、同じ会話でプロセスを起こす。`transient` では呼び出しごとに会話を始め、Node の完了時にプロセスを止める。

呼び出しごとに行と Artifact が残る。会話の Terminal、Session が出す色、利用者が Session に付けた名前を持つのは、その会話を最後に使った呼び出しの行だけである。次の呼び出しが会話を引き継ぐと、持つ行はその呼び出しの行に替わる。引き継ぐまでは、前の呼び出しの行が持つ。それより前の行は Terminal を開かず、その呼び出しの Artifact を出す。会話を作り直すと、新しい会話は作り直した呼び出しの行が持ち、前の会話は前の行が持ち続ける。初回だけ facet の指示を送り、以後は今回の入力と提出手順を送る。実行木は、開始時に、定義が参照する facet の本文を記録する。facet の指示は、この本文から組み立てる。開始の後に facet のファイルが変わっても、サーバを再起動しても、実行木をアーカイブして復元しても、同じ本文を使う。サーバは受け付けを記録してから書き込む。再起動後は未受付の入力だけを届ける。提出した応答が終わると今回の Node が完了する。提出せずに応答を終えると介入待ちになる。ただし、応答を終えた後も AgentSession の活動状態が `Working` の間は、介入待ちにならない。

Resume 操作はない。サーバが不在のプロセスを起こすのは、アーカイブされていない Session の Terminal を開くとき、または workflow が再呼び出しの入力を渡すときだけである。
Terminal を開くときとは、client が Session のタブを表示して、その Session の配信の購読を始めるときである。
利用者が Node の行から Session を選んだとき、アプリの再起動でタブが戻ったとき、利用者がタブか worktree を切り替えたとき、タブの「開き直す」を押したとき、client がサーバにつなぎ直したときの、どれも含む。
client は、プロセスを起こすことをサーバに求めない。
再開には定義の model と権限を使う。単独の Session も含め、プロセスが消えると青は黄になり、緑と黄は変わらない。起動後も次の活動までその色を保つ。

provider の会話記録がなければ、singleton の再起動では新しい会話を始める。worktree を失うと再呼び出しは進まない。

利用者が Terminal を開いたときに provider の会話の記録か作業場所がなければ、サーバは実行中の実行木の未完了 Node に限り、新しい attempt で最初の指示を送る。
ただし、Session が親や実行木の worktree を使い、その worktree が失われている場合は、新しい attempt でも作業場所を確保できない。
この場合、サーバは新しい attempt を作らず、Session のタブが、Session を開けなかったことと、その理由を表示する。
利用者が worktree を戻して Terminal を開くと、サーバはその時点の会話の記録と worktree の有無で再開方法を決め直す。
会話の記録がない単独の Session は、サーバが取り除く。

未完了の Session Node でプロセスがなく、今回の呼び出しで用意した Session も引き継いだ Session もない場合、利用者は Retry で新しい attempt を始められる。
親や実行木の worktree を使う場合、サーバは Command と同じく、そのフォルダがなければ Retry を受け付けない。
Session が専用の隔離 worktree を持つ場合は、フォルダがなくても Retry できる。

サーバが Session を用意した後にプロセスの起動に失敗した Node は、Retry できない。
Node の詳細には、押せない状態で Retry が表示される。
利用者がその行から Terminal を開くと、サーバは前述の会話の記録か作業場所がない場合の規則に従って再開方法を決める。

### AgentSession

AgentSession は provider、provider session identity、opaque transcript reference、Terminal ownership、open / paused / archived lifecycle、および agent の活動状態を持つ。活動状態は `Working` / `AwaitingAnswer` / `AwaitingInstruction` の3値であり、lifecycle とは独立して AgentSession が所有する。NodeExecution / WorkflowExecution はこの活動状態を持たない。conversation 本文と provider UI は provider CLI / transcript が所有する。単独 Session の lifecycle も実行木から分離した別の作業モデルにはしない。

活動状態は、会話の進み具合から決まる。
会話の進み具合は、Session の会話そのもの（親）の応答の様子、サブエージェントの様子、provider が Terminal に知らせている状態からなる。
サブエージェントは、provider が親から起こして、親とは別に動かすエージェントである。
最初の指示を渡して起動した AgentSession の活動状態は、接続した時点から `Working` である。
指示を渡さずに開いた AgentSession の活動状態は、利用者が最初の入力を送るまで `AwaitingInstruction` である。
親が応答を正常に終えたときに、サブエージェント（Claude では、Claude の workflow を含む）が動作中なら、活動状態は `Working` のままである。
親かサブエージェントが、利用者の回答、許可、操作を待っている間、活動状態は `AwaitingAnswer` である。
会話の進み具合は agent_session が所有する。
会話の進み具合は保存しない。サーバが再起動すると無くなり、保存した活動状態は、最後に決めた値のまま残る。

サーバは、Terminal を開くときに、AgentSession を使える状態にする試みを始め、AgentSession ごとに、その試みの記録を持つ。
記録が持つのは、試みが終わっていないことと、できずに終わったことと、その理由である。
使える状態になった AgentSession は、記録を持たない。
この記録は agent_session が所有し、lifecycle と活動状態とは別に持つ。
Session のタブは、プロセスが居るかと、この記録から、Terminal を出すか、Terminal が出るまでの表示を出すか、Session を開けなかった理由を出すかを決める。
記録は保存しない。サーバが再起動すると、記録は無くなる。

### 隔離 worktree

`isolated` を宣言した NodeExecution は attempt ごとに、親 worktree の HEAD から branch と worktree を生成し、そこを実行コンテキストにする。
ただし、`singleton` の Session が再び呼ばれて前の呼び出しの後を継ぐときは、新しい worktree を作らず、前の呼び出しが使っていた隔離 worktree を使う。
前の会話の記録が無く、新しい会話で始めるときも、同じ worktree を使う。
`shared`（省略時を含む）は親から継承する。実行木の所属は root の Worktree のままであり、隔離 worktree は Workspace にならない。

branch は `releash/isolated/<node_execution_id>-a<attempt>`、path は `<repository root の親>/<repository 名>-worktrees/.releash-isolated/<node_execution_id>-a<attempt>` である。
後を継いだ呼び出しでも、branch と path には、その worktree を作った NodeExecution の ID と attempt が残る。
命名に埋め込まれた NodeExecution と attempt、および実行木の状態だけで識別する。Worktree 管理の一覧には、実行中も終了後も再起動後も現れない。branch/path は Node 詳細と Artifact から観測できる。Thread は読み側で所有実行木の Workspaceへ結び付ける。

隔離 worktree 内の Code / Diff と Git 履歴は外部状態である。engine は成果の統合も worktree・branch の削除も行わない。統合は人間または親 Sessionが判断して通常の Git 操作として行う。逐次 Nodeで `isolated` を使った成果は隔離 branchに残り、親 worktree で動く後続 Nodeには見えない。

Session 自身の隔離 worktree が失われた場合、実行中の実行木の未完了 Node で Terminal を開くと、サーバは新しい attempt の worktree と provider session を作り、最初の指示を送る。
親の隔離 worktree を使う Session では、サーバはその worktree を作り直さない。
実行木が完了していれば、失われた作業場所での会話は再開できない。
Command の Retry には実行 worktree のフォルダが必要である。

## 使用禁止語

| 使用禁止語 | 正規語 | 理由 |
| --- | --- | --- |
| gate | completion | Node の完了定義と辺を混同する旧語であり、定義・schema・Diagnostic では使用しない |
| WorkflowRun / Run | WorkflowExecution | 定義の一回の実行は WorkflowExecution |
| StepExecution / WorkflowStep | NodeExecution | 実行単位は NodeExecution |
| ParallelRun / ParallelStep | Fanout / NodeExecution | 並列合成子は Fanout |
| ChildNodeDefinition | NodeDefinition | child も通常の NodeDefinition |
| NodeType | Node kind | kind は Session / Command / Fanout / Sequence |
| RunStatus | WorkflowExecution.status | 木全体 status の属性として扱う |
| ChatSession | Session または AgentSession | Node と provider identity のどちらかを明示する |
| ReviewThread / ReviewComment | Thread / Comment | review 固有に分けない |
| PtySession | Terminal / TerminalSurface | product 語彙は Terminal |
| WorkflowEvent | durable workflow fact | domain entity ではなく記録された事実 |

## Diagnostic

Diagnostic は WorkflowDefinition の parse、shape、resolve、typecheck、control-flow の検証結果であり、実行木や NodeExecution の lifecycle state ではない。
