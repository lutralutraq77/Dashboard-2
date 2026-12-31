# A Claude that plans and asks. Everything else is done by the usual stand-in, beside this one.
here="$(dirname "$0")"
[ "$1" = "-p" ] || exec bash "$here/usual" "$@"
echo "$*" >"$here/words"
say() { printf '%s\n' "$1"; }
use() { say '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"'"$1"'","input":'"$2"'}]}}'; }
wants() { say '{"type":"control_request","request_id":"'"$1"'","request":{"subtype":"can_use_tool","tool_name":"'"$2"'","input":'"$3"'}}'; }
step() { say '{"type":"user","message":{"content":[]},"tool_use_result":{"task":{"id":"'"$1"'","subject":"'"$2"'"}}}'; }
end() { say '{"type":"result","subtype":"success","is_error":false}'; }
while read -r line; do
  printf '%s\n' "$line" >>"$here/told"
  case "$line" in
  *'"subtype":"interrupt"'*) end ;;
  *'"mode":"plan"'*) say '{"type":"system","subtype":"status","permissionMode":"plan"}' ;;
  *'"request_id":"end"'*control_response*) end ;;
  *write*) wants end Write '{"file_path":"a"}' ;;
  *read*) wants end WebFetch '{"url":"b"}' ;;
  *plan-it*) wants end ExitPlanMode '{"plan":"# First this"}' ;;
  *ask-me*) wants end AskUserQuestion '{"questions":[{"question":"Which  one?","header":"One","multiSelect":false,"options":[{"label":"Red","description":"warm"}]},{"question":"More?","multiSelect":true,"options":[]}]}' ;;
  *steps*) step 1 "Look"; step 2 "Build"; use TaskUpdate '{"taskId":"1","status":"in_progress"}'; end ;;
  esac
done
