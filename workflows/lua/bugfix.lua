local r = require('releash')
local c = require('checks')
local report = c.report

local reproduce = r.session{
  name = 'reproduce', provider = 'claude', permission = 'auto',
  prompts = { user = { 'prompts/instructions/builtin-reproduce.md' } },
  input = { r.input('goal'), r.input('observation') }, artifact = report
}
local diagnosis = r.schema.object{
  name = 'diagnosis', properties = { summary = r.schema.string{}, test = r.schema.string{}, cause = r.schema.string{} },
  required = { 'summary', 'test', 'cause' }
}
local regression = r.session{
  name = 'regression', provider = 'claude', permission = 'auto',
  prompts = { user = { 'prompts/instructions/builtin-regression.md' } },
  input = { r.input('goal'), r.input('evidence') }, artifact = diagnosis
}
local fix = r.session{
  name = 'fix', provider = 'claude', permission = 'auto',
  prompts = { system = { 'prompts/policies/coding.md' }, user = { 'prompts/instructions/builtin-bug-fix.md' } },
  input = { r.input('task'), r.input('failures') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = 'claude', permission = 'auto',
  prompts = { user = { 'prompts/instructions/builtin-bug-verify.md' } },
  input = { r.input('goal'), r.input('regression'), r.input('hypothesis') }, artifact = c.bug_check
}
-- 原因の再調査と同じ方針での再修正に、共通のやり直し回数を適用する。
local result = r.input('result')
local retry = r.command{
  name = 'retry', input = { result }, env = { RESULT = result },
  run = [[printf '{"result":"%s"}' "$RESULT"]],
  artifact = r.schema.object{ name = 'retry',
    properties = { result = r.schema.string{ enum = { 'fix', 'investigate' } } }, required = { 'result' }
  }
}
local main = r.sequence{ children = {
  r.child{ node = reproduce, lifetime = 'scoped', inputs = { goal = r.request, observation = verify.observation }, next = regression },
  r.child{ node = regression, approval = c.approval, lifetime = 'scoped', inputs = { goal = r.request, evidence = reproduce.summary }, next = fix },
  r.child{ node = fix, lifetime = 'scoped', inputs = { task = regression.summary, failures = verify.feedback }, next = verify },
  r.child{ node = verify, inputs = { goal = r.request, regression = regression.test, hypothesis = regression.cause },
    next = c.outcome(verify, retry, retry) },
  r.child{ node = retry, inputs = { result = verify.result }, loop_guard = { max_iterations = 2, on_exhausted = c.unresolved },
    next = { match = retry.result, cases = { investigate = reproduce, fix = fix }, default = c.unresolved } },
  c.acceptance(verify),
  r.child{ node = c.unresolved, approval = c.approval, next = r.exit },
} }
return r.workflow{ description = '不具合を再現し、回帰テストを追加してから修正と検証を行う。', main = main }