local r = require('releash')
local c = require('checks')
local report = c.report

local implement = r.session{
  name = 'implement', provider = 'claude', permission = 'auto',
  prompts = { system = { 'prompts/policies/coding.md' }, user = { 'prompts/instructions/builtin-implement.md' } },
  input = { r.input('task'), r.input('failures') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = 'claude', permission = 'auto',
  prompts = { user = { 'prompts/instructions/builtin-verify.md' } },
  input = { r.input('goal') }, artifact = c.check
}
local main = r.sequence{ children = {
  r.child{ node = implement, lifetime = 'scoped', inputs = { task = r.request, failures = verify.feedback },
    loop_guard = c.guard(), next = verify },
  r.child{ node = verify, inputs = { goal = r.request },
    next = c.outcome(verify, implement) },
  c.acceptance(verify),
  r.child{ node = c.unresolved, approval = c.approval, next = r.exit },
} }
return r.workflow{ description = '小規模な変更を実装して検証する。', main = main }