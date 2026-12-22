local r = require('releash')
local approval = { require = r.completion.approval }
local report = r.schema.object{
  name = 'report', properties = { summary = r.schema.string{} }, required = { 'summary' }
}
local check = r.schema.object{
  name = 'check', properties = {
    summary = r.schema.string{},
    result = r.schema.string{ enum = { 'pass', 'fix', 'investigate', 'blocked' } },
  }, required = { 'summary', 'result' }
}

-- 成功した検証だけを成果物の承認に回す。未解決時は別の判断点で止める。
local summary = r.input('summary')
local accept = r.command{
  name = 'accept', input = { summary }, env = { SUMMARY = summary },
  command = [[printf '%s\n' "$SUMMARY"]], completion = approval
}
local unresolved = r.command{
  name = 'unresolved', completion = approval,
  command = [[echo '未解決: 直前の報告を確認してください。承認すると未解決のまま終了します。' >&2; exit 1]]
}
local function guard()
  return r.loop_guard{ max_iterations = 3, on_exhausted = unresolved }
end
local function outcome(verify, fix, investigate, success)
  return r.switch{ on = verify.result, cases = {
    pass = success or accept, fix = fix, investigate = investigate or unresolved, blocked = unresolved
  } }
end
local function acceptance(verified)
  return r.child{ node = accept, inputs = { summary = verified.summary }, rules = {} }
end
return { approval = approval, report = report, check = check, accept = accept,
  unresolved = unresolved, guard = guard, outcome = outcome, acceptance = acceptance }
