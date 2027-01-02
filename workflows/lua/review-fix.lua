local r = require('releash')
local c = require('checks')
local report = c.report

local decision = r.schema.object{
  name = 'decision', properties = { summary = r.schema.string{}, changes = r.schema.string{}, apply = r.schema.boolean() },
  required = { 'summary', 'changes', 'apply' }
}
local finish = r.command{ name = 'finish', run = 'true' }
local decide = r.session{
  name = 'decide', provider = 'claude', permission = 'read-only',
  prompts = { user = { 'facets/instructions/builtin-decide.md' } },
  input = { r.input('goal') }, artifact = decision
}
local fix = r.session{
  name = 'fix', provider = 'claude', permission = 'auto',
  prompts = { system = { 'facets/policies/coding.md' }, user = { 'facets/instructions/builtin-fix.md' } },
  input = { r.input('task'), r.input('findings') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = 'claude', permission = 'auto',
  prompts = { user = { 'facets/instructions/builtin-review-verify.md' } },
  input = { r.input('criteria') }, artifact = c.check
}
local main = r.sequence{ children = {
  r.child{ node = decide, approval = c.approval, lifetime = 'scoped', inputs = { goal = r.request },
    next = { check = decide.apply, pass = fix, fail = finish } },
  r.child{ node = fix, lifetime = 'scoped', inputs = { task = decide.changes, findings = verify.feedback },
    loop_guard = c.guard(), next = verify },
  r.child{ node = verify, inputs = { criteria = decide.changes },
    next = c.outcome(verify, fix) },
  c.acceptance(verify),
  r.child{ node = c.unresolved, approval = c.approval, next = r.exit },
  r.child{ node = finish, next = r.exit },
} }
return r.workflow{ description = 'レビューの指摘ごとに対応方針を決め、修正して再検証する。', main = main }