//! Extra tools in the box.

use super::*;

/// The stand-in for an ai-box that knows extra tools.
fn with_tools() -> Server {
    let server = Server::start();
    let more = r##""program tools") say '{"groups":[{"name":"go","about":"Go","packages":"golang"}],"chosen":["go"]}' ;;
"tools "*) echo "${*:2}" >>"$here/tools"; [ "$2" = nope ] && { echo "#8 1.5 E: Unable to locate package nope" >&2; fail "Building the box failed."; }; true ;;
"program state")"##;
    let text = include_str!("../stand-in.sh").replacen("\"program state\")", more, 1);
    script(&server.tools.join("ai-box"), &text);
    server
}

fn change(server: &Server, tools: Value) -> Value {
    server.good(json!({ "do": "tools", "tools": tools }));
    wait_for("the end", || server.all()["server"]["work"]["kind"] == "");
    server.all()["server"]["failed"].clone()
}

#[test]
fn a_person_picks_the_tools() {
    let server = with_tools();
    assert_eq!(
        server.good(json!({ "get": "tools" }))["chosen"],
        json!(["go"])
    );
    assert_eq!(server.agent("tools").unwrap()["groups"][0]["name"], "go");
    let set = |tools: Value| json!({ "do": "tools", "tools": tools });
    for bad in ["-y", "a b", "Go", "$(id)", ""] {
        assert!(
            server.bad(set(json!([bad]))).contains("can't be the name"),
            "{bad}"
        );
    }
    assert!(!server.has("tools"));
    assert_eq!(change(&server, json!(["go", "g++"])), Value::Null);
    assert_eq!(change(&server, json!([])), Value::Null);
    assert_eq!(server.read("tools"), "go g++\nnone\n");
    let failed = change(&server, json!(["nope"]));
    assert_eq!(failed["kind"], "tools");
    assert!(
        failed["text"]
            .as_str()
            .unwrap()
            .contains("Unable to locate package nope")
    );
}

#[test]
fn an_older_ai_box_has_no_tools() {
    let server = Server::start();
    // It prints its help, and `tools` would be a word it does not know
    let old = include_str!("../stand-in.sh").replacen(
        "\"program state\")",
        "\"program tools\") echo Help ;;\n\"program state\")",
        1,
    );
    script(&server.tools.join("ai-box"), &old);
    let refused = server
        .ask(json!({ "do": "tools", "tools": ["go"] }))
        .unwrap_err();
    assert_eq!(refused.code.as_deref(), Some("outdated"));
}
