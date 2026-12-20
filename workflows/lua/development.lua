local r = require('releash')
local f = require('facets')
local report = r.schema.object{
  name = 'report', properties = { summary = r.schema.string{} }, required = { 'summary' }
}

local plan = r.schema.object{
  name = 'plan',
  properties = { summary = r.schema.string{},
    investigate = r.schema.boolean(),
    design = r.schema.boolean(),
    implement = r.schema.boolean(),
    verify = r.schema.boolean(),
    correctness = r.schema.boolean(),
  },
  required = { 'summary', 'investigate', 'design', 'implement', 'verify', 'correctness' }
}
local analyze = r.session{
  name = 'analyze', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-analyze'] },
  input = { r.input('goal') }, artifact = plan
}
local decision = r.schema.object{
  name = 'decision', properties = { run = r.schema.boolean() }, required = { 'run' }
}
local function choose(name)
  local selected = r.input('selected')
  return r.command{
    name = 'choose-' .. name, input = { selected }, env = { SELECTED = selected },
    command = [[printf '{"run":%s}' "$SELECTED"]], artifact = decision
  }
end
local finish = r.command{ name = 'finish', command = 'true' }
local choose_investigate = choose('investigate')
local investigate = r.session{
  name = 'investigate', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-investigate'] },
  input = { r.input('goal'), r.input('plan') }, artifact = report
}
local choose_design = choose('design')
local design = r.session{
  name = 'design', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-design'] },
  input = { r.input('goal'), r.input('plan'), r.input('investigate') }, artifact = report
}
local choose_implement = choose('implement')
local implement = r.session{
  name = 'implement', provider = r.provider.claude, permission = 'auto',
  facets = { policy = f.policy.coding, instruction = f.instruction['builtin-implement'] },
  input = { r.input('goal'), r.input('plan'), r.input('investigate'), r.input('design') }, artifact = report
}
local choose_verify = choose('verify')
local verify = r.session{
  name = 'verify', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-verify'] },
  input = { r.input('goal'), r.input('plan'), r.input('investigate'), r.input('design'), r.input('implement') }, artifact = report
}
local choose_correctness = choose('correctness')
local correctness = r.session{
  name = 'correctness', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = f.instruction['builtin-correctness'] },
  input = { r.input('goal'), r.input('plan'), r.input('investigate'), r.input('design'), r.input('implement'), r.input('verify') }, artifact = report
}
local main = r.sequence{ children = {
  r.child{ node = analyze, inputs = { goal = r.request } },
  r.child{ node = choose_investigate, inputs = { selected = analyze.investigate },
    rules = { r.when{ on = choose_investigate.run, on_true = investigate, next = choose_design } } },
  r.child{ node = investigate, inputs = { goal = r.request, plan = analyze } },
  r.child{ node = choose_design, inputs = { selected = analyze.design },
    rules = { r.when{ on = choose_design.run, on_true = design, next = choose_implement } } },
  r.child{ node = design, inputs = { goal = r.request, plan = analyze, investigate = investigate } },
  r.child{ node = choose_implement, inputs = { selected = analyze.implement },
    rules = { r.when{ on = choose_implement.run, on_true = implement, next = choose_verify } } },
  r.child{ node = implement, inputs = { goal = r.request, plan = analyze, investigate = investigate, design = design } },
  r.child{ node = choose_verify, inputs = { selected = analyze.verify },
    rules = { r.when{ on = choose_verify.run, on_true = verify, next = choose_correctness } } },
  r.child{ node = verify, inputs = { goal = r.request, plan = analyze, investigate = investigate, design = design, implement = implement } },
  r.child{ node = choose_correctness, inputs = { selected = analyze.correctness },
    rules = { r.when{ on = choose_correctness.run, on_true = correctness, next = finish } } },
  r.child{ node = correctness, inputs = { goal = r.request, plan = analyze, investigate = investigate, design = design, implement = implement, verify = verify } },
  r.child{ node = finish },
} }
return r.workflow{ name = 'development', description = '依頼を分析し、必要な工程を選んで実行する。', main = main }
