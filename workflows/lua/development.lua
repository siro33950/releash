local r = require('releash')
local c = require('checks')
local report = c.report

local selection = r.schema.object{
  name = 'plan',
  properties = { summary = r.schema.string{}, question = r.schema.string{},
    investigate = r.schema.boolean(),
    design = r.schema.boolean(),
    implement = r.schema.boolean(),
    verify = r.schema.boolean(),
    correctness = r.schema.boolean(),
  },
  required = { 'summary', 'question', 'investigate', 'design', 'implement', 'verify', 'correctness' }
}
local analyze = r.session{
  name = 'analyze', lifetime = 'singleton', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = 'facets/instructions/builtin-analyze.md' },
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
  facets = { instruction = 'facets/instructions/builtin-investigate.md' },
  input = { r.input('question') }, artifact = report
}
local choose_design = choose('design')
local design = r.session{
  name = 'design', lifetime = 'singleton', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = 'facets/instructions/builtin-design.md' },
  input = { r.input('goal'), r.input('evidence') }, artifact = report
}
local choose_implement = choose('implement')
local choose_verify = choose('verify')
local choose_correctness = choose('correctness')
local verify_only = r.session{
  name = 'verify-only', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = 'facets/instructions/builtin-verify.md' },
  input = { r.input('goal') }, artifact = report
}
local review_only = r.session{
  name = 'review-only', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = 'facets/instructions/builtin-correctness.md' },
  input = { r.input('goal') }, artifact = report
}
local work = r.schema.object{
  name = 'work', properties = { summary = r.schema.string{}, criteria = r.schema.string{} },
  required = { 'summary', 'criteria' }
}
local plan = r.session{
  name = 'plan', provider = r.provider.claude, permission = 'read-only',
  lifetime = 'singleton',
  facets = { instruction = 'facets/instructions/builtin-plan.md' },
  completion = c.approval,
  input = { r.input('goal'), r.input('evidence'), r.input('design') }, artifact = work
}
local implement = r.session{
  name = 'implement', provider = r.provider.claude, permission = 'auto',
  lifetime = 'singleton',
  facets = { policy = 'facets/policies/coding.md', instruction = 'facets/instructions/builtin-implement.md' },
  input = { r.input('task'), r.input('failures'), r.input('findings') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = r.provider.claude, permission = 'auto',
  facets = { instruction = 'facets/instructions/builtin-verify.md' },
  input = { r.input('goal'), r.input('criteria') }, artifact = c.check
}
local correctness = r.session{
  name = 'correctness', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = 'facets/instructions/builtin-correctness.md' },
  input = { r.input('goal'), r.input('plan') }, artifact = c.check
}
local main = r.sequence{ children = {
  r.child{ node = analyze, inputs = { goal = r.request } },
  r.child{ node = choose_investigate, inputs = { selected = analyze.investigate },
    rules = { r.when{ on = choose_investigate.run, on_true = investigate, next = choose_design } } },
  r.child{ node = investigate, inputs = { question = analyze.question } },
  r.child{ node = choose_design, inputs = { selected = analyze.design },
    rules = { r.when{ on = choose_design.run, on_true = design, next = choose_implement } } },
  r.child{ node = design, inputs = { goal = analyze.summary, evidence = investigate.summary } },
  r.child{ node = choose_implement, inputs = { selected = analyze.implement },
    rules = { r.when{ on = choose_implement.run, on_true = plan, next = choose_verify } } },
  r.child{ node = plan, inputs = { goal = analyze.summary, evidence = investigate.summary, design = design.summary } },
  r.child{ node = implement, inputs = { task = plan.summary, failures = verify.feedback, findings = correctness.feedback },
    rules = { c.guard(), r.next(verify) } },
  r.child{ node = verify, inputs = { goal = analyze.summary, criteria = plan.criteria },
    rules = { c.outcome(verify, implement, nil, correctness) } },
  r.child{ node = correctness, inputs = { goal = analyze.summary, plan = plan.summary },
    rules = { c.outcome(correctness, implement) } },
  c.acceptance(correctness),
  r.child{ node = c.unresolved, rules = {} },
  -- 実装を選ばなかった依頼では、指摘があってもコードを変更しない。
  r.child{ node = choose_verify, inputs = { selected = analyze.verify },
    rules = { r.when{ on = choose_verify.run, on_true = verify_only, next = choose_correctness } } },
  r.child{ node = verify_only, inputs = { goal = analyze.summary } },
  r.child{ node = choose_correctness, inputs = { selected = analyze.correctness },
    rules = { r.when{ on = choose_correctness.run, on_true = review_only, next = finish } } },
  r.child{ node = review_only, inputs = { goal = analyze.summary } },
  r.child{ node = finish },
} }
return r.workflow{ description = '依頼を分析し、必要な工程を選んで実行する。', main = main }