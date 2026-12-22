local r = require('releash')
local f = require('facets')
local c = require('checks')
local report = c.report

local reproduce = r.session{
  name = 'reproduce', provider = r.provider.claude, permission = 'auto',
  lifetime = 'singleton',
  facets = { instruction = f.instruction['builtin-reproduce'] },
  input = { r.input('goal'), r.input('observation') }, artifact = report
}
local diagnosis = r.schema.object{
  name = 'diagnosis', properties = { summary = r.schema.string{}, test = r.schema.string{}, cause = r.schema.string{} },
  required = { 'summary', 'test', 'cause' }
}
local regression = r.session{
  name = 'regression', provider = r.provider.claude, permission = 'auto',
  lifetime = 'singleton',
  facets = { instruction = f.instruction['builtin-regression'] },
  completion = c.approval,
  input = { r.input('goal'), r.input('evidence') }, artifact = diagnosis
}
local fix = r.session{
  name = 'fix', provider = r.provider.claude, permission = 'auto',
  lifetime = 'singleton',
  facets = { policy = f.policy.coding, instruction = f.instruction['builtin-bug-fix'] },
  input = { r.input('task'), r.input('failures') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-bug-verify'] },
  input = { r.input('goal'), r.input('regression'), r.input('hypothesis') }, artifact = c.bug_check
}
-- 原因の再調査と同じ方針での再修正に、共通のやり直し回数を適用する。
local result = r.input('result')
local retry = r.command{
  name = 'retry', input = { result }, env = { RESULT = result },
  command = [[printf '{"result":"%s"}' "$RESULT"]],
  artifact = r.schema.object{ name = 'retry',
    properties = { result = r.schema.string{ enum = { 'fix', 'investigate' } } }, required = { 'result' }
  }
}
local main = r.sequence{ children = {
  r.child{ node = reproduce, inputs = { goal = r.request, observation = verify.observation } },
  r.child{ node = regression, inputs = { goal = r.request, evidence = reproduce.summary } },
  r.child{ node = fix, inputs = { task = regression.summary, failures = verify.feedback } },
  r.child{ node = verify, inputs = { goal = r.request, regression = regression.test, hypothesis = regression.cause },
    rules = { c.outcome(verify, retry, retry) } },
  r.child{ node = retry, inputs = { result = verify.result }, rules = {
    r.loop_guard{ max_iterations = 2, on_exhausted = c.unresolved },
    r.switch{ on = retry.result, cases = { investigate = reproduce, fix = fix }, next = c.unresolved },
  } },
  c.acceptance(verify),
  r.child{ node = c.unresolved },
} }
return r.workflow{ name = 'bugfix', description = '不具合を再現し、回帰テストを追加してから修正と検証を行う。', main = main }