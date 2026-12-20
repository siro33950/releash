local r = require('releash')
local f = require('facets')
local report = r.schema.object{
  name = 'report', properties = { summary = r.schema.string{} }, required = { 'summary' }
}

local implement = r.session{
  name = 'implement', provider = r.provider.claude, permission = 'auto',
  facets = { policy = f.policy.coding, instruction = f.instruction['builtin-implement'] },
  input = { r.input('goal') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-verify'] },
  input = { r.input('goal'), r.input('implement') }, artifact = report
}
local main = r.sequence{ children = {
  r.child{ node = implement, inputs = { goal = r.request } },
  r.child{ node = verify, inputs = { goal = r.request, implement = implement } },
} }
return r.workflow{ name = 'simple', description = '小規模な変更を実装して検証する。', main = main }
