local r = require('releash')
local c = require('checks')
local report = c.report

local decision = r.schema.object{
  name = 'decision', properties = { summary = r.schema.string{}, changes = r.schema.string{}, apply = r.schema.boolean() },
  required = { 'summary', 'changes', 'apply' }
}
local finish = r.command{ name = 'finish', command = 'true' }
local decide = r.session{
  name = 'decide', provider = r.provider.claude, permission = 'read-only',
  lifetime = 'singleton',
  facets = { instruction = 'facets/instructions/builtin-decide.md' },
  completion = c.approval,
  input = { r.input('goal') }, artifact = decision
}
local fix = r.session{
  name = 'fix', provider = r.provider.claude, permission = 'auto',
  lifetime = 'singleton',
  facets = { policy = 'facets/policies/coding.md', instruction = 'facets/instructions/builtin-fix.md' },
  input = { r.input('task'), r.input('findings') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = 'facets/instructions/builtin-review-verify.md' },
  input = { r.input('criteria') }, artifact = c.check
}
local main = r.sequence{ children = {
  r.child{ node = decide, inputs = { goal = r.request },
    rules = { r.when{ on = decide.apply, on_true = fix, next = finish } } },
  r.child{ node = fix, inputs = { task = decide.changes, findings = verify.feedback },
    rules = { c.guard(), r.next(verify) } },
  r.child{ node = verify, inputs = { criteria = decide.changes },
    rules = { c.outcome(verify, fix) } },
  c.acceptance(verify),
  r.child{ node = c.unresolved, rules = {} },
  r.child{ node = finish },
} }
return r.workflow{ description = 'レビューの指摘ごとに対応方針を決め、修正して再検証する。', main = main }