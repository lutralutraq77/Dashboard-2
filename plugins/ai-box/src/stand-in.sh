# Takes the place of ai-box in tests, and of Claude in its box. It keeps its things beside itself.
here="$(dirname "$0")"
json() { local list; list="$(sed 's/.*/"&"/' "$here/$1" 2>/dev/null | paste -sd,)"; echo "[$list]"; }
say() { printf '%s\n' "$1"; }
fail() { echo "ai-box: $1" >&2; exit 1; }
words() { say '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"text_delta","text":"'"$1"'"}}}'; }
block_end() { say '{"type":"stream_event","event":{"type":"content_block_stop"}}'; }
result() { say '{"type":"result","subtype":"'"$1"'","is_error":false,"errors":["it broke"]}'; }

echo "$PWD: ${*:0:60}" | cut -c1-200 >>"$here/calls"
case "$1 $2" in
"program state")
  [ -e "$here/problem" ] && { cat "$here/problem"; exit; }
  yes() { [ -e "$here/$1" ] && echo true || echo false; }
  say '{"program":2,"signed_in":'"$(yes token)"',"engine":"podman","built":'"$(yes built)"',"claude":"2.1.0",'"$([ -e "$here/space" ] && echo '"projects":"'"$here"'/space","space":{"total":53687091200,"free":32000000000,"memory":8589934592},')"'"problems":[]}' ;;
"program move" | "program new")
  to="$here/space/${3:-${PWD##*/}}"
  [ -e "$to" ] && { [ "$2" = new ] && fail "There is a project with this name already."; to="$to-2"; }
  [ -e "$here/slow" ] && until [ -e "$here/go" ]; do sleep 0.02; done
  if [ "$2" = new ]; then mkdir "$to"; else cp -r . "$to"; fi
  say '{"path":"'"$to"'"}' ;;
"program look")
  [ -e "$here/space" ] && [[ "$PWD" != "$here/space/"* ]] && { say '{"problem":{"kind":"outside","text":"Copy it there first."}}'; exit; }
  [ -e refused ] && { say '{"problem":{"kind":"letters","text":"x"}}'; exit; }
  password=null; [ -e password ] && password='"There is a password in .git/config."'
  say '{"problem":null,"files":3,"used":220000000,"free":32000000000,"hidden":[".env"],"password":'"$password"',"always":["api.anthropic.com"],"sites":'"$(json sites)"',"running":'"$([ -e "$here/open" ] && echo true || echo false)"',"log":[["blocked","evil.example:443","not on the list"]],"git_changed":'"$(json git)"'}' ;;
"program sites")
  list="$(cat)"; [[ "$list" == *refuse.example* ]] && fail "Not a site's name: refuse.example"
  printf '%s' "$list" >"$here/sites"; [ -z "$list" ] || echo >>"$here/sites" ;;
"program once") echo "$3" >>"$here/once" ;;
"program seen") rm -f "$here/git" ;;
"program build" | "update ")
  echo "#5 [2/8] RUN apt-get update" >&2; echo "STEP 6/12: RUN npm install -g x"
  until [ -e "$here/go" ]; do sleep 0.02; done
  [ -e "$here/no-internet" ] && { seq -f "line %g" 20 >&2; echo "could not resolve deb.debian.org" >&2; fail "Building the box failed."; }
  touch "$here/built" ;;
"program login")
  say '{"link":"https://evil.example/oauth"}'; say '{"link":"https://claude.ai/oauth/authorize?a=b"}'
  read -r code || exit 1
  [ "$code" = "good#code" ] || fail "Claude didn't take that code."
  touch "$here/token"; say '{"done":true}' ;;
"forget --yes") touch "$here/forgotten" ;;
"uninstall --yes") rm -f "$here/built" "$here/token" ;;
"shell ") exec bash ;;
"-p "*)
  trap 'echo stopped >>"$here/calls"; kill $!; exit 143' TERM
  while read -r line; do
    printf '%s\n' "$line" >>"$here/told"
    case "$line" in
    *'"subtype":"initialize"'*) [ -e "$here/offers" ] && cat "$here/offers" ;;
    *'"subtype":"set_model"'*)
      answer='"subtype":"success"'; [ -e "$here/no-model" ] && answer='"subtype":"error","error":"Not in your plan"'
      say '{"type":"control_response","response":{"request_id":"model",'"$answer"'}}' ;;
    *'"subtype":"stop_task"'*) say '{"type":"system","subtype":"background_tasks_changed","tasks":[]}' ;;
    *'"subtype":"interrupt"'*) result error_during_execution ;;
    *control_response*) words "It is open: $(grep -o 'The user [^"]*' <<<"$line")"; block_end; result success ;;
    *'"type":"user"'*)
      say '{"type":"system","subtype":"init","session_id":"11111111-2222-3333-4444-555555555555"}'
      case "$line" in
      *site:*) site="$(sed 's/.*site:\([^" ]*\).*/\1/' <<<"$line")"
        say '{"type":"control_request","request_id":"q1","request":{"subtype":"mcp_message","message":{"id":7,"method":"tools/call","params":{"name":"ask_for_site","arguments":{"site":"'"$site"'","why":"to download it"}}}}}' ;;
      *deep-research*)
        say '{"type":"system","subtype":"background_tasks_changed","tasks":[{"task_id":"b1","task_type":"local_bash"},{"task_id":"w1","task_type":"local_workflow"}]}'
        words "On it"; block_end; result success ;;
      *think*)
        for n in "" "Hm" "m"; do say '{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"'$n'"}}}'; done
        block_end; words "Done"; block_end; result success ;;
      *slow*) words "Wait" ;;
      *secret*) exit 96 ;;
      *crash*) fail "The network guard is off." ;;
      *stay*) trap '' INT; sleep 60 & wait $! ;;
      *bye*) exit 0 ;;
      *both*)
        for n in 1 2; do say '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t'$n'","name":"Bash","input":{"command":"ls '$n'"}}]}}'; done
        say '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"first"}]}}'; result success ;;
      *twice*) words "One"; block_end; result success
        say '{"type":"system","subtype":"init","session_id":"11111111-2222-3333-4444-555555555555"}'; words "Two" ;;
      *wrong*) result error ;;
      *) words "Hel"; words "lo"; block_end
        say '{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls"}}]}}'
        say '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","content":"a file"}]}}'
        result success ;;
      esac ;;
    esac
  done ;;
*) echo "Usage"; fail "Unknown command: $1" ;;
esac
