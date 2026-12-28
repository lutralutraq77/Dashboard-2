//! Two servers that know each other: what they may be called, and what one may ask of the other.

/// Longest name of a linked server.
pub const MAX_SERVER_NAME: usize = 30;

/// In a dashboard this means the first linked server, whatever it is called.
pub const ANY_LINKED: &str = "linked";
/// And this means the server that the dashboard belongs to.
pub const THIS: &str = "this";

/// Words that YAML does not read as text.
const YAML_WORDS: [&str; 9] = ["null", "true", "false", "yes", "no", "on", "off", "y", "n"];

/// Whether `name` can be the name of a linked server: small letters, digits and dashes, with a
/// letter first. So it is text in every YAML file without quotes.
pub fn is_server_name(name: &str) -> bool {
    let letter = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    name.len() <= MAX_SERVER_NAME
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.ends_with(letter)
        && name.chars().all(|c| letter(c) || c == '-')
        && ![ANY_LINKED, THIS].contains(&name)
        && !YAML_WORDS.contains(&name)
}

/// What a page may ask of a linked server, after `/api/`. All of it only looks.
const MAY_ASK: [&str; 6] = [
    "metrics",
    "days",
    "states",
    "happened",
    "log",
    "updates/notes",
];

/// Whether a request of a page may be passed on to a linked server.
pub fn may_pass_on(path: &str) -> bool {
    MAY_ASK.contains(&path)
}

/// Whether `viewer` may read the action log of a linked server, whose key belongs to `person`
/// there. The names are what both servers have in common.
pub fn may_see_linked_log(viewer: &str, person: &str) -> bool {
    super::may_see_log_of(viewer, person)
}

/// Whether `viewer` may use the agents and workflows of a linked server that belong to `person`
/// there. Not even root here gets those of someone else.
pub fn may_use_linked_agents(viewer: &str, person: &str) -> bool {
    viewer == person
}

/// Whether something that changes a plugin is written to the action log. `move-part` is one piece
/// of a large thing that is sent in many; the requests around it are written down.
pub fn is_logged(action: &str) -> bool {
    action != "move-part"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_servers() {
        for good in ["nas", "a", "n7", "media-box-2", &"a".repeat(30)] {
            assert!(is_server_name(good), "{good}");
        }
        for bad in [
            "",
            "-nas",
            "7",
            "1e5",
            "no",
            "null",
            "nas-",
            "Nas",
            "my nas",
            "nas/../x",
            "nas.example",
            "linked",
            "this",
            &"a".repeat(31),
        ] {
            assert!(!is_server_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn only_what_looks_is_passed_on() {
        for good in ["metrics", "states", "updates/notes"] {
            assert!(may_pass_on(good), "{good}");
        }
        for bad in [
            "",
            "actions",
            "login",
            "commands",
            "sessions",
            "metrics/",
            "../metrics",
            "terminal",
            "dashboards",
            "shares/files",
        ] {
            assert!(!may_pass_on(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_log_of_a_linked_server_is_for_the_same_person() {
        assert!(may_see_linked_log("alex", "alex"));
        assert!(may_see_linked_log("root", "alex"));
        assert!(!may_see_linked_log("sam", "alex"));
        assert!(may_use_linked_agents("alex", "alex"));
        assert!(!may_use_linked_agents("root", "alex"));
        assert!(!may_use_linked_agents("alex", "root"));
    }

    #[test]
    fn only_the_pieces_of_a_move_stay_out_of_the_log() {
        assert!(!is_logged("move-part"));
        for action in ["move-pack", "move-in", "move-done", "move", "start", ""] {
            assert!(is_logged(action), "{action}");
        }
    }
}
