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
  name = 'analyze', provider = 'claude', permission = 'read-only',
  prompts = { user = { 'facets/instructions/builtin-analyze.md' } },
  input = { r.input('goal') }, artifact = selection
}
local decision = r.schema.object{
  name = 'decision', properties = { run = r.schema.boolean() }, required = { 'run' }
}
local function choose(name)
  local selected = r.input('selected')
  return r.command{
    name = 'choose-' .. name, input = { selected }, env = { SELECTED = selected },
    run = [[printf '{"run":%s}' "$SELECTED"]], artifact = decision
  }
end
local finish = r.command{ name = 'finish', run = 'true' }
local choose_investigate = choose('investigate')
local investigate = r.session{
  name = 'investigate', provider = 'claude', permission = 'read-only',
  prompts = { user = { 'facets/instructions/builtin-investigate.md' } },
  input = { r.input('question') }, artifact = report
}
local choose_design = choose('design')
local design = r.session{
  name = 'design', provider = 'claude', permission = 'read-only',
  prompts = { user = { 'facets/instructions/builtin-design.md' } },
  input = { r.input('goal'), r.input('evidence') }, artifact = report
}
local choose_implement = choose('implement')
local choose_verify = choose('verify')
local choose_correctness = choose('correctness')
local verify_only = r.session{
  name = 'verify-only', provider = 'claude', permission = 'auto',
  prompts = { user = { 'facets/instructions/builtin-verify.md' } },
  input = { r.input('goal') }, artifact = report
}
local review_only = r.session{
  name = 'review-only', provider = 'claude', permission = 'read-only',
  prompts = { user = { 'facets/instructions/builtin-correctness.md' } },
  input = { r.input('goal') }, artifact = report
}
local work = r.schema.object{
  name = 'work', properties = { summary = r.schema.string{}, criteria = r.schema.string{} },
  required = { 'summary', 'criteria' }
}
local plan = r.session{
  name = 'plan', provider = 'claude', permission = 'read-only',
  prompts = { user = { 'facets/instructions/builtin-plan.md' } },
  input = { r.input('goal'), r.input('evidence'), r.input('design') }, artifact = work
}
local implement = r.session{
  name = 'implement', provider = 'claude', permission = 'auto',
  prompts = { system = { 'facets/policies/coding.md' }, user = { 'facets/instructions/builtin-implement.md' } },
  input = { r.input('task'), r.input('failures'), r.input('findings') }, artifact = report
}
local verify = r.session{
  name = 'verify', provider = 'claude', permission = 'auto',
  prompts = { user = { 'facets/instructions/builtin-verify.md' } },
  input = { r.input('goal'), r.input('criteria') }, artifact = c.check
}
local correctness = r.session{
  name = 'correctness', provider = 'claude', permission = 'read-only',
  prompts = { user = { 'facets/instructions/builtin-correctness.md' } },
  input = { r.input('goal'), r.input('plan') }, artifact = c.check
}
local main = r.sequence{ children = {
  r.child{ node = analyze, lifetime = 'scoped', inputs = { goal = r.request }, next = choose_investigate },
  r.child{ node = choose_investigate, inputs = { selected = analyze.investigate },
    next = { check = choose_investigate.run, pass = investigate, fail = choose_design } },
  r.child{ node = investigate, inputs = { question = analyze.question }, next = choose_design },
  r.child{ node = choose_design, inputs = { selected = analyze.design },
    next = { check = choose_design.run, pass = design, fail = choose_implement } },
  r.child{ node = design, lifetime = 'scoped', inputs = { goal = analyze.summary, evidence = investigate.summary }, next = choose_implement },
  r.child{ node = choose_implement, inputs = { selected = analyze.implement },
    next = { check = choose_implement.run, pass = plan, fail = choose_verify } },
  r.child{ node = plan, approval = c.approval, lifetime = 'scoped', inputs = { goal = analyze.summary, evidence = investigate.summary, design = design.summary }, next = implement },
  r.child{ node = implement, lifetime = 'scoped', inputs = { task = plan.summary, failures = verify.feedback, findings = correctness.feedback },
    loop_guard = c.guard(), next = verify },
  r.child{ node = verify, inputs = { goal = analyze.summary, criteria = plan.criteria },
    next = c.outcome(verify, implement, nil, correctness) },
  r.child{ node = correctness, inputs = { goal = analyze.summary, plan = plan.summary },
    next = c.outcome(correctness, implement) },
  c.acceptance(correctness),
  r.child{ node = c.unresolved, approval = c.approval, next = r.exit },
  -- 実装を選ばなかった依頼では、指摘があってもコードを変更しない。
  r.child{ node = choose_verify, inputs = { selected = analyze.verify },
    next = { check = choose_verify.run, pass = verify_only, fail = choose_correctness } },
  r.child{ node = verify_only, inputs = { goal = analyze.summary }, next = choose_correctness },
  r.child{ node = choose_correctness, inputs = { selected = analyze.correctness },
    next = { check = choose_correctness.run, pass = review_only, fail = finish } },
  r.child{ node = review_only, inputs = { goal = analyze.summary }, next = finish },
  r.child{ node = finish, next = r.exit },
} }
return r.workflow{ description = '依頼を分析し、必要な工程を選んで実行する。', main = main }