local r = require('releash')
local f = require('facets')
local report = r.schema.object{
  name = 'report', properties = { summary = r.schema.string{} }, required = { 'summary' }
}

local decide = r.session{
  name = 'decide', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-decide'] },
  input = { r.input('goal') }, artifact = report
}
local fix = r.session{
  name = 'fix', provider = r.provider.claude, permission = 'auto',
  facets = { policy = f.policy.coding, instruction = f.instruction['builtin-fix'] },
  input = { r.input('goal'), r.input('decide') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-verify'] },
  input = { r.input('goal'), r.input('decide'), r.input('fix') }, artifact = report
}
local main = r.sequence{ children = {
  r.child{ node = decide, inputs = { goal = r.request } },
  r.child{ node = fix, inputs = { goal = r.request, decide = decide } },
  r.child{ node = verify, inputs = { goal = r.request, decide = decide, fix = fix } },
} }
return r.workflow{ name = 'review-fix', description = 'レビューの指摘ごとに対応方針を決め、修正して再検証する。', main = main }
