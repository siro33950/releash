local r = require('releash')
local f = require('facets')
local c = require('checks')
local report = c.report

local selection = r.schema.object{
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
  name = 'analyze', lifetime = 'singleton', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = f.instruction['builtin-analyze'] },
  input = { r.input('goal') }, artifact = selection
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
  name = 'investigate', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = f.instruction['builtin-investigate'] },
  input = { r.input('goal'), r.input('plan') }, artifact = report
}
local choose_design = choose('design')
local design = r.session{
  name = 'design', lifetime = 'singleton', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = f.instruction['builtin-design'] },
  input = { r.input('goal'), r.input('plan'), r.input('investigate') }, artifact = report
}
local choose_implement = choose('implement')
local choose_verify = choose('verify')
local choose_correctness = choose('correctness')
local verify_only = r.session{
  name = 'verify-only', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-verify'] },
  input = { r.input('goal'), r.input('plan'), r.input('investigate'), r.input('design') }, artifact = c.check
}
local review_only = r.session{
  name = 'review-only', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = f.instruction['builtin-correctness'] },
  input = { r.input('goal'), r.input('plan'), r.input('investigate'), r.input('design'), r.input('verify') }, artifact = report
}
local plan = r.session{
  name = 'plan', provider = r.provider.claude, permission = 'read-only',
  lifetime = 'singleton',
  facets = { instruction = f.instruction['builtin-plan'] },
  completion = c.approval,
  input = { r.input('goal'), r.input('analyze'), r.input('investigate'), r.input('design') }, artifact = report
}
local implement = r.session{
  name = 'implement', provider = r.provider.claude, permission = 'auto',
  lifetime = 'singleton',
  facets = { policy = f.policy.coding, instruction = f.instruction['builtin-implement'] },
  input = { r.input('goal'), r.input('plan'), r.input('investigate'), r.input('design'), r.input('verify'), r.input('correctness') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = f.instruction['builtin-verify'] },
  input = { r.input('goal'), r.input('plan'), r.input('investigate'), r.input('design'), r.input('implement') }, artifact = c.check
}
local correctness = r.session{
  name = 'correctness', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = f.instruction['builtin-correctness'] },
  input = { r.input('goal'), r.input('plan'), r.input('investigate'), r.input('design'), r.input('implement'), r.input('verify') }, artifact = c.check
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
    rules = { r.when{ on = choose_implement.run, on_true = plan, next = choose_verify } } },
  r.child{ node = plan, inputs = { goal = r.request, analyze = analyze, investigate = investigate, design = design } },
  r.child{ node = implement, inputs = { goal = r.request, plan = plan, investigate = investigate, design = design, verify = verify, correctness = correctness },
    rules = { c.guard(), r.next(verify) } },
  r.child{ node = verify, inputs = { goal = r.request, plan = plan, investigate = investigate, design = design, implement = implement },
    rules = { c.outcome(verify, implement, nil, correctness) } },
  r.child{ node = correctness, inputs = { goal = r.request, plan = plan, investigate = investigate, design = design, implement = implement, verify = verify },
    rules = { c.outcome(correctness, implement) } },
  c.acceptance(correctness),
  r.child{ node = c.unresolved, rules = {} },
  -- 実装を選ばなかった依頼では、指摘があってもコードを変更しない。
  r.child{ node = choose_verify, inputs = { selected = analyze.verify },
    rules = { r.when{ on = choose_verify.run, on_true = verify_only, next = choose_correctness } } },
  r.child{ node = verify_only, inputs = { goal = r.request, plan = analyze, investigate = investigate, design = design } },
  r.child{ node = choose_correctness, inputs = { selected = analyze.correctness },
    rules = { r.when{ on = choose_correctness.run, on_true = review_only, next = finish } } },
  r.child{ node = review_only, inputs = { goal = r.request, plan = analyze, investigate = investigate, design = design, verify = verify_only } },
  r.child{ node = finish },
} }
return r.workflow{ name = 'development', description = '依頼を分析し、必要な工程を選んで実行する。', main = main }
