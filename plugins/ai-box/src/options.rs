//! What a person chooses in the bar under the chat: the model, how much effort it makes, whether
//! its thinking is shown, web search and memory. Also what Claude says there is to choose from.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    chat::line,
    settings::{EFFORTS, HIDDEN_SKILLS, MODELS, MOST_SKILLS},
};

/// How Claude works on the next messages of a project.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct With {
    /// Empty: the one that Claude Code picks itself.
    pub model: String,
    /// Empty: the usual one of the model.
    pub effort: String,
    /// Whether the chat shows what Claude thinks.
    pub thinking: bool,
    pub search: bool,
    pub memory: bool,
}

impl Default for With {
    fn default() -> Self {
        Self {
            model: String::new(),
            effort: String::new(),
            thinking: true,
            search: true,
            memory: true,
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Model {
    /// What it is called with, such as claude-opus-5-6.
    pub id: String,
    /// What people see, such as Opus 5.6.
    pub name: String,
    #[serde(default)]
    pub about: String,
    pub efforts: Vec<String>,
}

/// The models that the Claude Code in the box knows. It says so when a chat starts.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Models {
    pub list: Vec<Model>,
    /// The one that it picks itself. Empty until it said so.
    pub usual: String,
}

impl Default for Models {
    fn default() -> Self {
        let model = |(id, name): (&str, &str)| Model {
            id: id.into(),
            name: name.into(),
            about: String::new(),
            efforts: EFFORTS.map(String::from).into(),
        };
        Self {
            list: MODELS.map(model).into(),
            usual: String::new(),
        }
    }
}

/// Something that Claude knows how to do. A message that starts with /NAME uses it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Skill {
    pub name: String,
    pub about: String,
    /// It comes from the project, and not with Claude Code.
    pub own: bool,
}

/// It is given back to Claude Code, so it may only look like a name.
fn is_name(text: &str, others: &str) -> bool {
    let good = |c: char| c.is_ascii_alphanumeric() || others.contains(c);
    (1..=80).contains(&text.len()) && text.chars().all(good) && !text.starts_with('-')
}

/// What Claude Code can do, from its first answer. A part that is missing gives nothing.
pub fn offered(answer: &Value) -> (Option<Models>, Vec<Skill>) {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
    let mut models = Models {
        list: Vec::new(),
        usual: String::new(),
    };
    for one in answer["models"].as_array().into_iter().flatten().take(40) {
        let id = one["resolvedModel"].as_str().or(one["value"].as_str());
        let Some(id) = id.filter(|id| is_name(id, "-._[]")) else {
            continue;
        };
        if one["value"] == "default" {
            models.usual = id.into();
        }
        // Several names can stand for one model
        if models.list.iter().any(|model| model.id == id) {
            continue;
        }
        let about = text(&one["description"]);
        let (name, about) = about.split_once(" · ").unwrap_or((&about, ""));
        let name = if name.is_empty() { id } else { name };
        let levels = one["supportedEffortLevels"].as_array();
        let has = |level: &&&str| levels.is_some_and(|all| all.iter().any(|one| one == **level));
        models.list.push(Model {
            id: id.into(),
            name: line(name, 40),
            about: line(about, 80),
            efforts: EFFORTS.iter().filter(has).map(|e| e.to_string()).collect(),
        });
    }
    let commands = answer["commands"].as_array().into_iter().flatten();
    let skills = commands.filter_map(|one| {
        let name = one["name"].as_str().filter(|name| is_name(name, "-_:."))?;
        let own = one["builtin"] != true;
        let short = &one["menuDescription"];
        // What has no short words is for a terminal, such as /clear
        if !own && (short.is_null() || HIDDEN_SKILLS.contains(&name)) {
            return None;
        }
        let about = short.as_str().or(one["description"].as_str());
        let about = about.unwrap_or_default();
        // Where it comes from, which `own` says already
        let ending = one["descriptionEnding"].as_str().unwrap_or_default();
        let about = about.strip_suffix(ending).unwrap_or(about);
        Some(Skill {
            name: name.into(),
            about: line(about, 140),
            own,
        })
    });
    let mut skills: Vec<Skill> = skills.take(MOST_SKILLS).collect();
    skills.sort_by(|a, b| (!a.own, &a.name).cmp(&(!b.own, &b.name)));
    (
        Some(models).filter(|models| !models.list.is_empty()),
        skills,
    )
}

impl Models {
    fn find(&self, id: &str) -> Option<&Model> {
        self.list.iter().find(|model| model.id == id)
    }
}

impl With {
    /// Takes over what a request names, and says which field is wrong if one is.
    pub fn change(&mut self, request: &Value, models: &Models) -> Result<(), &'static str> {
        if let Some(model) = request["model"].as_str() {
            if !model.is_empty() && models.find(model).is_none() {
                return Err("model");
            }
            self.model = model.into();
        }
        let id = if self.model.is_empty() {
            &models.usual
        } else {
            &self.model
        };
        let its = models.find(id).map(|model| &model.efforts);
        let has = |effort: &str| match its {
            Some(its) => its.iter().any(|one| one == effort),
            None => EFFORTS.contains(&effort),
        };
        if let Some(effort) = request["effort"].as_str() {
            if !effort.is_empty() && !has(effort) {
                return Err("effort");
            }
            self.effort = effort.into();
        } else if !has(&self.effort) {
            // Another model may not know the level
            self.effort.clear();
        }
        for (name, value) in [
            ("thinking", &mut self.thinking),
            ("search", &mut self.search),
            ("memory", &mut self.memory),
        ] {
            match &request[name] {
                Value::Null => {}
                Value::Bool(on) => *value = *on,
                _ => return Err(name),
            }
        }
        Ok(())
    }

    /// The lines that tell a running Claude Code about everything but the model.
    pub fn lines(&self) -> [String; 2] {
        let or_usual = |value: Value, usual: bool| if usual { Value::Null } else { value };
        let deny: &[&str] = if self.search { &[] } else { &["WebSearch"] };
        let settings = json!({
            "effortLevel": or_usual(json!(self.effort), self.effort.is_empty()),
            "permissions": { "deny": deny },
            "autoMemoryEnabled": or_usual(json!(false), self.memory),
        });
        let show = or_usual(json!("summarized"), !self.thinking);
        [
            control(
                "settings",
                json!({ "subtype": "apply_flag_settings", "settings": settings }),
            ),
            control(
                "thinking",
                json!({ "subtype": "set_max_thinking_tokens",
                "max_thinking_tokens": null, "thinking_display": show }),
            ),
        ]
    }

    /// The line that switches a running Claude Code to the model. `usual` stands for none.
    pub fn model_line(&self, usual: &str) -> String {
        let model = match self.model.is_empty() {
            true => usual,
            false => &self.model,
        };
        let model = if model.is_empty() { "default" } else { model };
        control("model", json!({ "subtype": "set_model", "model": model }))
    }
}

fn control(id: &str, request: Value) -> String {
    json!({ "type": "control_request", "request_id": id, "request": request }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer() -> Value {
        json!({
            "models": [
                { "value": "default", "resolvedModel": "claude-sonnet-5-6", "description": "Sonnet 5.6 · For\nmost", "supportedEffortLevels": ["max", "low", "new"] },
                { "value": "sonnet", "resolvedModel": "claude-sonnet-5-6", "description": "Sonnet 5.6 · Again" },
                { "value": "opus[1m]", "description": "" },
                { "value": "--help" }, { "value": "a b" }, { "value": "" },
            ],
            "commands": [
                { "name": "verify", "builtin": true, "menuDescription": "Try it", "description": "Long" },
                { "name": "tidy", "source": "project", "description": "Tidy up (project)", "descriptionEnding": " (project)" },
                { "name": "clear", "builtin": true, "description": "Start again" },
                { "name": "schedule", "builtin": true, "menuDescription": "In the cloud" },
                { "name": "add-on:do", "description": "x" },
                { "name": "<b>" }, { "name": "--x" }, {},
            ],
        })
    }

    #[test]
    fn claude_says_what_there_is_to_choose() {
        let (models, skills) = offered(&answer());
        let models = models.unwrap();
        assert_eq!(models.usual, "claude-sonnet-5-6");
        let model = |id: &str, name: &str, about: &str, efforts: &[&str]| Model {
            id: id.into(),
            name: name.into(),
            about: about.into(),
            efforts: efforts.iter().map(|e| e.to_string()).collect(),
        };
        assert_eq!(
            models.list,
            [
                model(
                    "claude-sonnet-5-6",
                    "Sonnet 5.6",
                    "For most",
                    &["low", "max"]
                ),
                model("opus[1m]", "opus[1m]", "", &[]),
            ]
        );
        let skill = |name: &str, about: &str, own| Skill {
            name: name.into(),
            about: about.into(),
            own,
        };
        assert_eq!(
            skills,
            [
                skill("add-on:do", "x", true),
                skill("tidy", "Tidy up", true),
                skill("verify", "Try it", false),
            ]
        );
        assert_eq!(offered(&json!({})), (None, vec![]));
    }

    #[test]
    fn only_what_there_is_can_be_chosen() {
        let models = offered(&answer()).0.unwrap();
        let mut with = With::default();
        assert_eq!(with.change(&json!({}), &models), Ok(()));
        assert_eq!(with, With::default());
        for (request, field) in [
            (json!({ "model": "claude-other" }), "model"),
            (json!({ "effort": "huge" }), "effort"),
            // The usual model does not have it
            (json!({ "effort": "high" }), "effort"),
            (json!({ "search": "no" }), "search"),
            (json!({ "memory": 0 }), "memory"),
            (json!({ "thinking": [] }), "thinking"),
        ] {
            assert_eq!(with.clone().change(&request, &models), Err(field));
        }
        let all = json!({ "model": "claude-sonnet-5-6", "effort": "max", "thinking": false, "search": false, "memory": false });
        with.change(&all, &models).unwrap();
        assert_eq!(serde_json::to_value(&with).unwrap(), all);
        // A model without that level goes back to its usual one
        with.change(&json!({ "model": "opus[1m]" }), &models)
            .unwrap();
        assert_eq!((&with.model[..], &with.effort[..]), ("opus[1m]", ""));
        with.change(&json!({ "model": "" }), &models).unwrap();
        assert_eq!(with.model, "");
        // Before Claude said anything, every level is there
        let mut early = With::default();
        early
            .change(&json!({ "effort": "xhigh" }), &Models::default())
            .unwrap();
        assert_eq!(early.effort, "xhigh");
    }

    #[test]
    fn claude_code_is_told_in_its_own_words() {
        let request = |line: &str| serde_json::from_str::<Value>(line).unwrap()["request"].clone();
        let mut with = With::default();
        let [settings, thinking] = with.lines();
        assert_eq!(
            request(&settings),
            json!({ "subtype": "apply_flag_settings", "settings": {
                "effortLevel": null, "permissions": { "deny": [] }, "autoMemoryEnabled": null } })
        );
        assert_eq!(request(&thinking)["thinking_display"], "summarized");
        assert_eq!(request(&with.model_line(""))["model"], "default");
        assert_eq!(request(&with.model_line("a"))["model"], "a");
        with = With {
            model: "b".into(),
            effort: "low".into(),
            thinking: false,
            search: false,
            memory: false,
        };
        let [settings, thinking] = with.lines();
        assert_eq!(
            request(&settings)["settings"],
            json!({ "effortLevel": "low", "permissions": { "deny": ["WebSearch"] }, "autoMemoryEnabled": false })
        );
        assert_eq!(request(&thinking)["thinking_display"], Value::Null);
        assert_eq!(request(&with.model_line("a"))["model"], "b");
    }
}
