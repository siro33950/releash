local r = require('releash')
local approval = true
local report = r.schema.object{
  name = 'report', properties = { summary = r.schema.string{} }, required = { 'summary' }
}
local function check_schema(name, with_observation)
  local properties = {
    summary = r.schema.string{}, feedback = r.schema.string{},
    result = r.schema.string{ enum = { 'pass', 'fix', 'investigate', 'blocked' } },
  }
  local required = { 'summary', 'feedback', 'result' }
  if with_observation then
    properties.observation = r.schema.string{}
    required[#required + 1] = 'observation'
  end
  return r.schema.object{ name = name, properties = properties, required = required }
end

-- 成功した検証だけを成果物の承認に回す。未解決時は別の判断点で止める。
local summary = r.input('summary')
local accept = r.command{
  name = 'accept', input = { summary }, env = { SUMMARY = summary },
  run = [[printf '%s\n' "$SUMMARY"]], approval = approval
}
local unresolved = r.command{
  name = 'unresolved', approval = approval,
  run = [[echo '未解決: 直前の報告を確認してください。承認すると未解決のまま終了します。' >&2; exit 1]]
}
local function guard()
  return { max_iterations = 3, on_exhausted = unresolved }
end
local function outcome(verify, fix, investigate, success)
  return { match = verify.result, cases = {
    pass = success or accept, fix = fix, investigate = investigate or unresolved, blocked = unresolved
  }, default = unresolved }
end
local function acceptance(verified)
  return r.child{ node = accept, inputs = { summary = verified.summary }, next = r.exit }
end
return { approval = approval, report = report, accept = accept,
  check = check_schema('check', false), bug_check = check_schema('bug_check', true),
  unresolved = unresolved, guard = guard, outcome = outcome, acceptance = acceptance }