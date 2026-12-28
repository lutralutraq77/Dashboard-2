//! The dashboards that come with the program. A new person gets a copy of each as a file of their
//! own. A copy that nobody changed follows the program when it is updated; every other one stays.

use std::collections::BTreeMap;

use super::files::version;

/// File name and content, in the order of the tabs. To add one, put its file in `pages/`.
pub const PAGES: [(&str, &str); 7] = [
    ("overview", OVERVIEW),
    ("live", include_str!("pages/live.yaml")),
    ("containers", include_str!("pages/containers.yaml")),
    ("storage", include_str!("pages/storage.yaml")),
    ("services", include_str!("pages/services.yaml")),
    ("monitoring", include_str!("pages/monitoring.yaml")),
    ("admin", include_str!("pages/admin.yaml")),
];
pub const OVERVIEW: &str = include_str!("pages/overview.yaml");

/// The same pages for whoever linked another server: one side for each. They take the place of the
/// usual ones by themselves, and go again with the link, as long as nobody changed them.
const LINKED: [(&str, &str); 2] = [
    ("overview", include_str!("pages/linked/overview.yaml")),
    ("admin", include_str!("pages/linked/admin.yaml")),
];

/// The text of each page. `linked` is whether there is another server, or nothing if that is not
/// known: then a person keeps the one that they were given.
fn pages(given: &Given, linked: Option<bool>) -> [(&'static str, &'static str); PAGES.len()] {
    PAGES.map(|(id, usual)| {
        let Some((_, both)) = LINKED.iter().find(|(other, _)| *other == id) else {
            return (id, usual);
        };
        let linked = linked.unwrap_or_else(|| given.get(id) == Some(&version(both)));
        (id, if linked { both } else { usual })
    })
}

/// The overview as it came with earlier programs, which did not write down what they gave.
const EARLIER: [&str; 2] = ["7e5a1f2438fc4135f3246988", "d6e38fdeecc3b4554c9f3d9a"];

/// Which version of each page a person was given, by file name.
pub type Given = BTreeMap<String, String>;

/// What a person should get now, as names and texts. `now` gives the version of a file they
/// have, or nothing if it is not there. `new` is for someone who never had dashboards.
pub fn due_for(
    linked: Option<bool>,
    given: &Given,
    new: bool,
    now: impl Fn(&str) -> Option<String>,
) -> Vec<(&'static str, &'static str)> {
    let untouched = |id: &str| {
        now(id).is_some_and(|now| match given.get(id) {
            Some(old) => *old == now,
            // The last one counts too: it may be all that a first start with a full disk left.
            None => {
                id == "overview" && (EARLIER.contains(&now.as_str()) || now == version(OVERVIEW))
            }
        })
    };
    // Someone who made the overview their own keeps what they have, and can add pages by hand.
    let more = new || !given.is_empty() || untouched("overview");
    pages(given, linked)
        .into_iter()
        .filter(|(id, text)| {
            if given.get(*id) == Some(&version(text)) {
                return false;
            }
            let never = !given.contains_key(*id) && now(id).is_none();
            untouched(id) || (more && never)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboards::files::Kind;

    fn due(
        given: &Given,
        new: bool,
        now: impl Fn(&str) -> Option<String>,
    ) -> Vec<(&'static str, &'static str)> {
        due_for(None, given, new, now)
    }

    fn names(list: Vec<(&'static str, &'static str)>) -> Vec<&'static str> {
        list.into_iter().map(|(id, _)| id).collect()
    }

    #[test]
    fn every_page_is_a_dashboard_without_a_ups() {
        for (id, text) in PAGES {
            let page = Kind::Dashboards.check(text).unwrap();
            assert_eq!(page["name"].as_str().unwrap().to_lowercase(), id);
            // Whoever has one can add its tile
            assert!(!text.contains("ups"), "{id}");
        }
    }

    #[test]
    fn a_page_is_given_once_and_a_changed_one_stays() {
        let all: Vec<_> = PAGES.iter().map(|(id, _)| *id).collect();
        let none = |_: &str| None;
        assert_eq!(names(due(&Given::new(), true, none)), all);
        // Everything was given, and what is missing now was deleted
        let given: Given = PAGES.map(|(id, text)| (id.into(), version(text))).into();
        assert!(due(&given, false, none).is_empty());
        // An update replaces only what nobody touched, and does not bring back the deleted one
        let old: Given = all
            .iter()
            .map(|id| (id.to_string(), "old".into()))
            .collect();
        let now = |id: &str| match id {
            "live" => None,
            "admin" => Some("mine".into()),
            _ => Some("old".to_string()),
        };
        assert_eq!(
            names(due(&old, false, now)),
            [
                "overview",
                "containers",
                "storage",
                "services",
                "monitoring"
            ]
        );
        // A page that is new in the program comes along
        let mut one_less = given.clone();
        one_less.remove("storage");
        assert_eq!(names(due(&one_less, false, none)), ["storage"]);
        let theirs = |id: &str| (id == "storage").then(|| "their own".into());
        assert!(due(&one_less, false, theirs).is_empty());
    }

    #[test]
    fn people_from_before_the_pages_get_them_if_their_overview_is_untouched() {
        for version in EARLIER {
            let now = |id: &str| (id == "overview").then(|| version.to_string());
            assert_eq!(due(&Given::new(), false, now).len(), PAGES.len());
        }
        let changed = |id: &str| (id == "overview").then(|| "mine".to_string());
        assert!(due(&Given::new(), false, changed).is_empty());
        assert!(due(&Given::new(), false, |_| None).is_empty());
    }

    #[test]
    fn the_pages_for_two_servers_come_and_go_with_the_link() {
        let given: Given = PAGES.map(|(id, text)| (id.into(), version(text))).into();
        let has = |given: Given| move |id: &str| given.get(id).cloned();
        assert!(due_for(Some(false), &given, false, has(given.clone())).is_empty());
        let new = due_for(Some(true), &given, false, has(given.clone()));
        assert_eq!(new, LINKED);
        let mut both = given.clone();
        both.extend(new.iter().map(|(id, text)| (id.to_string(), version(text))));
        for known in [Some(true), None] {
            assert!(due_for(known, &both, false, has(both.clone())).is_empty());
        }
        let back = due_for(Some(false), &both, false, has(both.clone()));
        assert_eq!(names(back), ["overview", "admin"]);
        // One that somebody changed stays, whatever is linked
        let mut mine = given.clone();
        mine.insert("overview".into(), "mine".into());
        let new = due_for(Some(true), &given, false, has(mine));
        assert_eq!(names(new), ["admin"]);
    }

    #[test]
    fn the_pages_for_two_servers_have_a_side_for_each() {
        for (id, text) in LINKED {
            let page = Kind::Dashboards.check(text).unwrap();
            assert_eq!(page["name"].as_str().unwrap().to_lowercase(), id);
            let sides = page["layout"]["columns"].as_array().unwrap();
            assert_eq!(sides.len(), 2);
            let count =
                |side: &serde_json::Value, word: &str| side.to_string().matches(word).count();
            assert_eq!(count(&sides[0], "\"server\""), 0, "{id}");
            let tiles = count(&sides[1], "\"type\"");
            assert_eq!(count(&sides[1], "\"server\":\"linked\""), tiles, "{id}");
        }
    }
}
