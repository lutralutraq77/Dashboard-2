//! What is known about a project, and what was said in its chat.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    options::{Skill, With},
    planning::{Asked, Step},
    settings::{CHAT, ENTRIES, TEXT},
};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    No,
    /// For this chat only.
    Once,
    /// For every chat of this project.
    Always,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Entry {
    /// A message to Claude. `by` is the agent that wrote it, if it was not the person.
    You {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        by: Option<String>,
        /// The names of the files that went with it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        research: bool,
    },
    Claude {
        text: String,
    },
    /// What Claude thought before it went on, in short.
    Thought {
        text: String,
    },
    Tool {
        tool: String,
        text: String,
        then: String,
        done: bool,
        failed: bool,
        #[serde(default)]
        out: String,
    },
    /// Claude asks for a site. Only a person answers.
    Ask {
        site: String,
        why: String,
        answer: Option<Choice>,
        /// The chat ended before there was an answer.
        #[serde(default)]
        over: bool,
    },
    /// Claude's plan, which waits for a yes. `words` are what the person said to it.
    Plan {
        text: String,
        answer: Option<bool>,
        #[serde(default)]
        words: String,
        #[serde(default)]
        over: bool,
    },
    /// Claude's questions. An empty list of answers: the person skipped them.
    Questions {
        questions: Vec<Asked>,
        answers: Option<Vec<String>>,
        #[serde(default)]
        over: bool,
    },
    Trouble {
        text: String,
    },
}

/// An earlier chat of a project. What was said in it is in a file of its own.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Past {
    /// Its number, which no other chat of the project ever gets.
    pub n: u64,
    pub title: String,
    pub used: u64,
}

/// What is kept of an earlier chat, so that it can be read and gone on with.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Kept {
    pub session: Option<String>,
    pub chat: Vec<Entry>,
    #[serde(default)]
    pub steps: Vec<Step>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Project {
    /// Short, readable, and different for every project.
    pub id: String,
    pub path: PathBuf,
    pub added: u64,
    /// When something was last said.
    pub used: u64,
    /// Claude's name for the last conversation, to go on with it.
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub chat: Vec<Entry>,
    /// The number of the first entry that is still kept.
    #[serde(default)]
    pub first: usize,
    /// The first words of the chat. They stay when its oldest entries go.
    #[serde(default)]
    pub title: String,
    /// The earlier chats, the oldest first.
    #[serde(default)]
    pub past: Vec<Past>,
    /// The number that the next earlier chat gets.
    #[serde(default)]
    pub next: u64,
    /// Claude's list of steps in this chat.
    #[serde(default)]
    pub steps: Vec<Step>,
    /// Claude shows a plan before it changes anything.
    #[serde(default)]
    pub plan: bool,
    /// Where commits are sent to and fetched from. Only a person says it.
    #[serde(default)]
    pub remote: String,
    /// git settings that changed during a chat, and that nobody has looked at.
    #[serde(default)]
    pub git: Vec<String>,
    #[serde(default)]
    pub with: With,
    /// What Claude knew how to do in the last chat.
    #[serde(default)]
    pub skills: Vec<Skill>,
}

/// Cuts a text, but not in the middle of a letter.
pub fn cut(text: &mut String, most: usize) {
    if text.len() > most {
        let end = (0..=most).rev().find(|n| text.is_char_boundary(*n));
        let end = end.unwrap_or_default();
        text.truncate(end);
        text.push('…');
    }
}

impl Project {
    pub fn name(&self) -> String {
        let name = self.path.file_name().unwrap_or_default();
        name.to_string_lossy().into_owned()
    }

    /// Adds an entry and says its number.
    pub fn add(&mut self, mut entry: Entry) -> usize {
        if let Entry::You { text, .. } | Entry::Claude { text } | Entry::Thought { text } =
            &mut entry
        {
            cut(text, TEXT);
        }
        if let Entry::You { text, .. } = &entry
            && self.title.is_empty()
        {
            self.title = crate::chat::line(text, 80);
        }
        self.chat.push(entry);
        if self.chat.len() > ENTRIES {
            self.chat.remove(0);
            self.first += 1;
        }
        self.first + self.chat.len() - 1
    }

    pub fn entry(&mut self, n: usize) -> Option<&mut Entry> {
        self.chat.get_mut(n.checked_sub(self.first)?)
    }

    /// The newest entries, as many as fit into one answer, and the number of the first of them.
    pub fn newest(&self) -> (usize, &[Entry]) {
        let (start, entries) = newest(&self.chat);
        (self.first + start, entries)
    }

    /// Empties the chat. The numbers of its entries are not used again.
    pub fn clear(&mut self) {
        self.first += self.chat.len();
        self.chat.clear();
        self.title.clear();
        self.steps.clear();
        self.session = None;
    }

    /// The name of the chat, also of one from before chats had names.
    pub fn title(&self) -> String {
        let first = || {
            self.chat.iter().find_map(|entry| match entry {
                Entry::You { text, .. } => Some(crate::chat::line(text, 80)),
                _ => None,
            })
        };
        match self.title.is_empty() {
            true => first().unwrap_or_default(),
            false => self.title.clone(),
        }
    }

    /// What waits for the person, for the list: its kind, and the site if it is one. Null for nothing.
    pub fn asks(&self) -> Value {
        let waits = self.chat.iter().find_map(|entry| match entry {
            Entry::Ask {
                site,
                answer: None,
                over: false,
                ..
            } => Some(json!({ "kind": "ask", "site": site })),
            Entry::Plan {
                answer: None,
                over: false,
                ..
            } => Some(json!({ "kind": "plan" })),
            Entry::Questions {
                answers: None,
                over: false,
                ..
            } => Some(json!({ "kind": "questions" })),
            _ => None,
        });
        waits.unwrap_or_default()
    }

    /// The last words of the chat, for the list.
    pub fn last_words(&self) -> String {
        let last = self.chat.iter().rev().find_map(|entry| match entry {
            Entry::You { text, .. } | Entry::Claude { text } | Entry::Trouble { text } => {
                Some(text.as_str()).filter(|text| !text.trim().is_empty())
            }
            _ => None,
        });
        crate::chat::line(last.unwrap_or_default(), 120)
    }
}

/// The newest entries that fit into one answer, and where they start.
pub fn newest(chat: &[Entry]) -> (usize, &[Entry]) {
    let mut size = 0;
    let fits = chat.iter().rev().take_while(|entry| {
        size += serde_json::to_string(entry).map_or(0, |text| text.len());
        size <= CHAT
    });
    let start = chat.len() - fits.count();
    (start, &chat[start..])
}

/// An id for a new project: its folder's name in plain letters, and a number if that is taken.
pub fn new_id(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let letters = name.chars().map(|c| match c.is_ascii_alphanumeric() {
        true => c.to_ascii_lowercase(),
        false => '-',
    });
    let letters: String = letters.take(40).collect();
    let parts: Vec<&str> = letters.split('-').filter(|part| !part.is_empty()).collect();
    let base = match parts.is_empty() {
        true => "project".to_string(),
        false => parts.join("-"),
    };
    let mut id = base.clone();
    let mut n = 2;
    while taken(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> Project {
        Project {
            id: "a".into(),
            path: "/home/alex/My Site".into(),
            added: 1,
            used: 1,
            session: None,
            chat: Vec::new(),
            first: 0,
            title: String::new(),
            past: Vec::new(),
            next: 0,
            steps: Vec::new(),
            plan: false,
            remote: String::new(),
            git: Vec::new(),
            with: With::default(),
            skills: Vec::new(),
        }
    }

    #[test]
    fn the_list_hears_what_waits_for_the_person() {
        let ask = |answer, over| Entry::Ask {
            site: "esm.sh".into(),
            why: String::new(),
            answer,
            over,
        };
        let mut project = project();
        // One that was answered, and one that nobody can answer any more
        project.chat = vec![claude("Hi"), ask(Some(Choice::No), false), ask(None, true)];
        assert_eq!(project.asks(), Value::Null);
        project.chat.push(Entry::Plan {
            text: "1. Look".into(),
            answer: None,
            words: String::new(),
            over: false,
        });
        assert_eq!(project.asks(), json!({ "kind": "plan" }));
        // The oldest comes first, as on the page
        project.chat.insert(0, ask(None, false));
        assert_eq!(project.asks(), json!({ "kind": "ask", "site": "esm.sh" }));
        project.chat = vec![Entry::Questions {
            questions: Vec::new(),
            answers: None,
            over: false,
        }];
        assert_eq!(project.asks(), json!({ "kind": "questions" }));
    }

    fn claude(text: &str) -> Entry {
        Entry::Claude { text: text.into() }
    }

    #[test]
    fn entries_keep_their_numbers_when_old_ones_go() {
        let mut project = project();
        for n in 0..ENTRIES + 5 {
            assert_eq!(project.add(claude(&n.to_string())), n);
        }
        assert_eq!((project.chat.len(), project.first), (ENTRIES, 5));
        assert_eq!(project.entry(5), Some(&mut claude("5")));
        assert_eq!(project.entry(4), None);
        assert_eq!(project.entry(ENTRIES + 5), None);
        let (from, all) = project.newest();
        assert_eq!((from, all.len()), (5, ENTRIES));
        assert_eq!(project.last_words(), (ENTRIES + 4).to_string());
        assert_eq!(project.name(), "My Site");
    }

    #[test]
    fn a_huge_chat_is_sent_from_its_newest_part() {
        let mut project = project();
        for _ in 0..60 {
            project.add(claude(&"é".repeat(TEXT)));
        }
        let Entry::Claude { text } = &project.chat[0] else {
            panic!()
        };
        assert_eq!(text.len(), TEXT + "…".len());
        let (from, all) = project.newest();
        assert_eq!(from + all.len(), 60);
        assert!((35..45).contains(&all.len()), "{}", all.len());
    }

    #[test]
    fn a_text_is_not_cut_inside_a_letter() {
        let mut text = "aéé".to_string();
        cut(&mut text, 2);
        assert_eq!(text, "a…");
        let mut text = "aé".to_string();
        cut(&mut text, 3);
        assert_eq!(text, "aé");
    }

    #[test]
    fn ids_are_readable_and_different() {
        assert_eq!(new_id("My  Site!", |_| false), "my-site");
        assert_eq!(new_id("日本", |_| false), "project");
        assert_eq!(new_id("a", |id| id == "a" || id == "a-2"), "a-3");
    }
}
