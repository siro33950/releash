local r = require('releash')
local report = r.schema.object{
  name = 'report', properties = { summary = r.schema.string{} }, required = { 'summary' }
}

local target = r.schema.object{
  name = 'target', properties = { summary = r.schema.string{}, security = r.schema.boolean() },
  required = { 'summary', 'security' }
}
local gather = r.session{
  name = 'gather', provider = 'claude', permission = 'read-only',
  prompts = { user = { 'facets/instructions/builtin-gather.md' } },
  input = { r.input('goal') }, artifact = target
}
local function reviewers(name, include_security)
  local target = r.input('target')
  local function reviewer(role)
    local node = r.session{
      name = name .. '-' .. role, provider = 'claude', permission = 'read-only',
      prompts = { user = { 'facets/instructions/builtin-' .. role .. '.md' } },
      input = { r.input('target') }, artifact = report
    }
    return r.child{ node = node, inputs = { target = target } }
  end
  local children = { reviewer('correctness'), reviewer('coverage') }
  if include_security then children[3] = reviewer('security') end
  return r.fanout{ name = name, input = { target }, children = children }
end
local reviews = reviewers('reviews', false)
local extended = reviewers('extended', true)
local merge = r.session{
  name = 'merge', provider = 'claude', permission = 'read-only',
  prompts = { user = { 'facets/instructions/builtin-merge.md' } },
  input = { r.input('target'), r.input('reports'), r.input('extended') }, artifact = report
}
local main = r.sequence{ children = {
  r.child{ node = gather, inputs = { goal = r.request },
    next = { check = gather.security, pass = extended, fail = reviews } },
  r.child{ node = reviews, inputs = { target = gather.summary }, next = merge },
  r.child{ node = extended, inputs = { target = gather.summary }, next = merge },
  r.child{ node = merge, inputs = { target = gather.summary, reports = reviews, extended = extended }, next = r.exit },
} }
return r.workflow{ description = '正しさとテストの観点から並行してレビューし、指摘をまとめる。', main = main }