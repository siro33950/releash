local r = require('releash')
local f = require('facets')
local report = r.schema.object{
  name = 'report', properties = { summary = r.schema.string{} }, required = { 'summary' }
}

local correctness = r.session{
  name = 'correctness', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = f.instruction['builtin-correctness'] },
  input = { r.input('goal') }, artifact = report
}
local coverage = r.session{
  name = 'coverage', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = f.instruction['builtin-coverage'] },
  input = { r.input('goal') }, artifact = report
}
local reviews = r.fanout{ name = 'reviews', children = {
  r.child{ node = correctness, inputs = { goal = r.request } },
  r.child{ node = coverage, inputs = { goal = r.request } },
} }
local merge = r.session{
  name = 'merge', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = f.instruction['builtin-merge'] },
  input = { r.input('goal'), r.input('reports') }, artifact = report
}
local main = r.sequence{ children = {
  r.child{ node = reviews },
  r.child{ node = merge, inputs = { goal = r.request, reports = reviews } },
} }
return r.workflow{ name = 'review', description = '正しさとテストの観点から並行してレビューし、指摘をまとめる。', main = main }
