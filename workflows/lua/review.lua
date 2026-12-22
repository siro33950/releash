local r = require('releash')
local f = require('facets')
local report = r.schema.object{
  name = 'report', properties = { summary = r.schema.string{} }, required = { 'summary' }
}

local target = r.schema.object{
  name = 'target', properties = { summary = r.schema.string{}, security = r.schema.boolean() },
  required = { 'summary', 'security' }
}
local gather = r.session{
  name = 'gather', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = f.instruction['builtin-gather'] },
  input = { r.input('goal') }, artifact = target
}
local function reviewers(name, include_security)
  local target = r.input('target')
  local function reviewer(role)
    local node = r.session{
      name = name .. '-' .. role, provider = r.provider.claude, permission = 'read-only',
      facets = { instruction = f.instruction['builtin-' .. role] },
      input = { r.input('goal'), r.input('target') }, artifact = report
    }
    return r.child{ node = node, inputs = { goal = r.request, target = target } }
  end
  local children = { reviewer('correctness'), reviewer('coverage') }
  if include_security then children[3] = reviewer('security') end
  return r.fanout{ name = name, input = { target }, children = children }
end
local reviews = reviewers('reviews', false)
local extended = reviewers('extended', true)
local merge = r.session{
  name = 'merge', provider = r.provider.claude, permission = 'read-only',
  facets = { instruction = f.instruction['builtin-merge'] },
  input = { r.input('goal'), r.input('target'), r.input('reports'), r.input('extended') }, artifact = report
}
local main = r.sequence{ children = {
  r.child{ node = gather, inputs = { goal = r.request },
    rules = { r.when{ on = gather.security, on_true = extended, next = reviews } } },
  r.child{ node = reviews, inputs = { target = gather }, rules = { r.next(merge) } },
  r.child{ node = extended, inputs = { target = gather } },
  r.child{ node = merge, inputs = { goal = r.request, target = gather, reports = reviews, extended = extended } },
} }
return r.workflow{ name = 'review', description = '正しさとテストの観点から並行してレビューし、指摘をまとめる。', main = main }
