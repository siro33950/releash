local r = require('releash')
local f = require('facets')
local report = r.schema.object{
  name = 'report', properties = { summary = r.schema.string{} }, required = { 'summary' }
}

local reproduce = r.session{
  name = 'reproduce', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-reproduce'] },
  input = { r.input('goal') }, artifact = report
}
local regression = r.session{
  name = 'regression', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-regression'] },
  input = { r.input('goal'), r.input('reproduce') }, artifact = report
}
local fix = r.session{
  name = 'fix', provider = r.provider.claude, permission = 'auto',
  facets = { policy = f.policy.coding, instruction = f.instruction['builtin-fix'] },
  input = { r.input('goal'), r.input('reproduce'), r.input('regression') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-verify'] },
  input = { r.input('goal'), r.input('reproduce'), r.input('regression'), r.input('fix') }, artifact = report
}
local main = r.sequence{ children = {
  r.child{ node = reproduce, inputs = { goal = r.request } },
  r.child{ node = regression, inputs = { goal = r.request, reproduce = reproduce } },
  r.child{ node = fix, inputs = { goal = r.request, reproduce = reproduce, regression = regression } },
  r.child{ node = verify, inputs = { goal = r.request, reproduce = reproduce, regression = regression, fix = fix } },
} }
return r.workflow{ name = 'bugfix', description = '不具合を再現し、回帰テストを追加してから修正と検証を行う。', main = main }
