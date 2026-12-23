local r = require('releash')
local c = require('checks')
local report = c.report

local implement = r.session{
  name = 'implement', provider = r.provider.claude, permission = 'auto',
  lifetime = 'singleton',
  facets = { policy = 'facets/policies/coding.md', instruction = 'facets/instructions/builtin-implement.md' },
  input = { r.input('task'), r.input('failures') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = 'facets/instructions/builtin-verify.md' },
  input = { r.input('goal') }, artifact = c.check
}
local main = r.sequence{ children = {
  r.child{ node = implement, inputs = { task = r.request, failures = verify.feedback },
    rules = { c.guard(), r.next(verify) } },
  r.child{ node = verify, inputs = { goal = r.request },
    rules = { c.outcome(verify, implement) } },
  c.acceptance(verify),
  r.child{ node = c.unresolved },
} }
return r.workflow{ description = '小規模な変更を実装して検証する。', main = main }