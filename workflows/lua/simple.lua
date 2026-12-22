local r = require('releash')
local f = require('facets')
local c = require('checks')
local report = c.report

local implement = r.session{
  name = 'implement', provider = r.provider.claude, permission = 'auto',
  lifetime = 'singleton',
  facets = { policy = f.policy.coding, instruction = f.instruction['builtin-implement'] },
  input = { r.input('goal'), r.input('verify') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-verify'] },
  input = { r.input('goal'), r.input('implement') }, artifact = c.check
}
local main = r.sequence{ children = {
  r.child{ node = implement, inputs = { goal = r.request, verify = verify },
    rules = { c.guard(), r.next(verify) } },
  r.child{ node = verify, inputs = { goal = r.request, implement = implement },
    rules = { c.outcome(verify, implement) } },
  c.acceptance(verify),
  r.child{ node = c.unresolved },
} }
return r.workflow{ name = 'simple', description = '小規模な変更を実装して検証する。', main = main }
