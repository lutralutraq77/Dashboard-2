//! The names of sites, and which of them belong together.

use std::collections::BTreeSet;

use plugin_kit::Refusal;
use serde_json::{Value, json};

/// On a list: every site.
pub const EVERY: &str = "*";

pub const GROUPS: [(&str, &str, &[&str]); 4] = [
    ("npm", "npm", &["registry.npmjs.org"]),
    ("python", "Python", &["pypi.org", "files.pythonhosted.org"]),
    (
        "rust",
        "Rust",
        &["crates.io", "index.crates.io", "static.crates.io"],
    ),
    (
        "github",
        "GitHub",
        &[
            "github.com",
            "api.github.com",
            "codeload.github.com",
            "raw.githubusercontent.com",
        ],
    ),
];

/// A site's name as ai-box takes it. People paste whole addresses, so the name is taken out of one.
pub fn name(given: &str) -> Result<String, Refusal> {
    let refuse = |error: &str, hint: &str| Err(Refusal::new(error).field("site").hint(hint));
    let text = given.trim().to_lowercase();
    let text = text
        .split_once("://")
        .map_or(text.as_str(), |(_, rest)| rest);
    let text = text.split(['/', '?', '#']).next().unwrap_or_default();
    let text = text.strip_suffix(":443").unwrap_or(text);
    let name = text.strip_suffix('.').unwrap_or(text);
    let parts: Vec<&str> = name.strip_prefix("*.").unwrap_or(name).split('.').collect();
    let last = parts.last().copied().unwrap_or_default();
    if name.contains([':', '[']) || last.bytes().all(|b| b.is_ascii_digit()) && !last.is_empty() {
        return refuse(
            "Addresses made of numbers stay closed.",
            "They could be a device in your home. Give a name, such as example.com.",
        );
    }
    let good = |part: &&str| {
        let letters = part
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
        letters
            && (1..=63).contains(&part.len())
            && !part.starts_with('-')
            && !part.ends_with(['-', '_'])
    };
    if parts.len() < 2 || name.len() > 253 || !parts.iter().all(good) {
        return refuse(
            "That is not a site's name.",
            "Give only the name, such as example.com.",
        );
    }
    Ok(name.to_string())
}

/// A project's list, in the parts that the page shows.
pub fn sorted(list: &BTreeSet<String>) -> Value {
    let grouped = |site: &String| {
        GROUPS
            .iter()
            .any(|(_, _, sites)| sites.contains(&site.as_str()))
    };
    let whole = |sites: &[&str]| sites.iter().all(|site| list.contains(*site));
    // A group of which only a part is open is shown site by site
    let part = |site: &String| {
        GROUPS
            .iter()
            .any(|(_, _, sites)| sites.contains(&site.as_str()) && !whole(sites))
    };
    let groups: Vec<_> = GROUPS
        .iter()
        .map(|(id, name, sites)| json!({ "id": id, "name": name, "sites": sites, "on": whole(sites) }))
        .collect();
    let others: Vec<_> = list
        .iter()
        .filter(|site| *site != EVERY && (!grouped(site) || part(site)))
        .collect();
    json!({ "groups": groups, "others": others, "every": list.contains(EVERY) })
}

/// The list after a change. What is opened or closed is a site's name, the id of a group, or `*`.
pub fn changed(
    list: &BTreeSet<String>,
    open: &[String],
    close: &[String],
) -> Result<BTreeSet<String>, Refusal> {
    let meant = |word: &String| -> Result<Vec<String>, Refusal> {
        if word == EVERY {
            return Ok(vec![word.clone()]);
        }
        match GROUPS.iter().find(|(id, _, _)| id == word) {
            Some((_, _, sites)) => Ok(sites.iter().map(|site| site.to_string()).collect()),
            None => Ok(vec![name(word)?]),
        }
    };
    let mut new = list.clone();
    for word in close {
        // What is on the list can always be closed, also a name that this program would not take
        if new.remove(word) {
            continue;
        }
        for site in meant(word)? {
            new.remove(&site);
        }
    }
    for word in open {
        new.extend(meant(word)?);
    }
    Ok(new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(sites: &[&str]) -> BTreeSet<String> {
        sites.iter().map(|site| site.to_string()).collect()
    }

    #[test]
    fn a_name_is_taken_out_of_what_people_paste() {
        for (given, good) in [
            ("example.com", "example.com"),
            (" HTTPS://Docs.Example.com/a?b#c ", "docs.example.com"),
            ("example.com:443", "example.com"),
            ("example.com.", "example.com"),
            ("*.example.com", "*.example.com"),
            ("my_app.example.com", "my_app.example.com"),
            ("xn--bcher-kva.example", "xn--bcher-kva.example"),
        ] {
            assert_eq!(name(given).unwrap(), good, "{given}");
        }
    }

    #[test]
    fn numbers_and_nonsense_are_refused() {
        for given in [
            "192.168.1.1",
            "http://10.0.0.1/x",
            "[::1]",
            "::1",
            "example.com:22",
            "1",
        ] {
            let error = name(given).unwrap_err().error;
            assert_eq!(error, "Addresses made of numbers stay closed.", "{given}");
        }
        let long = "a".repeat(64) + ".com";
        for given in [
            "",
            "*",
            "localhost",
            "*.com",
            "a b.com",
            "-a.com",
            "a-.com",
            "a_.com",
            "a..com",
            "a\n.com",
            &long,
        ] {
            let error = name(given).unwrap_err().error;
            assert_eq!(error, "That is not a site's name.", "{given:?}");
        }
    }

    #[test]
    fn whatever_is_on_the_list_can_be_closed() {
        let odd = set(&["odd..name", "a.example"]);
        let left = changed(&odd, &[], &["odd..name".into()]).unwrap();
        assert_eq!(left, set(&["a.example"]));
        assert!(changed(&odd, &["odd..name".into()], &[]).is_err());
    }

    #[test]
    fn groups_are_opened_and_closed_as_one() {
        let new = changed(
            &set(&["a.example"]),
            &["python".into()],
            &["a.example".into()],
        )
        .unwrap();
        assert_eq!(new, set(&["pypi.org", "files.pythonhosted.org"]));
        let shown = sorted(&new);
        let on: Vec<_> = shown["groups"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|g| g["on"] == true)
            .collect();
        assert_eq!(on.len(), 1);
        assert_eq!(on[0]["name"], "Python");
        assert_eq!(
            (&shown["others"], &shown["every"]),
            (&json!([]), &json!(false))
        );
        let shown = sorted(
            &changed(
                &new,
                &["*".into(), "B.example".into()],
                &["pypi.org".into()],
            )
            .unwrap(),
        );
        assert_eq!(
            shown["others"],
            json!(["b.example", "files.pythonhosted.org"])
        );
        assert_eq!(shown["every"], true);
        assert!(changed(&new, &["10.0.0.1".into()], &[]).is_err());
    }
}
