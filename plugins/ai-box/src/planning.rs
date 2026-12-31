//! Claude's list of steps, its plan, and its questions to the person. With "Plan first", Claude
//! only looks until the person says yes to its plan.

use plugin_kit::Refusal;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    boxes::{Boxes, Done, State},
    chat::line,
    record::{Entry, Project, cut},
    settings::{ANSWER, STEPS, TEXT},
};

/// Something that Claude Code asked before it goes on. It waits for the answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Permission {
    pub request: String,
    pub input: Value,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Open,
    Now,
    Done,
}

/// One line of Claude's list.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Step {
    pub id: String,
    pub text: String,
    pub stage: Stage,
}

/// What happened to the list.
#[derive(Debug, PartialEq)]
pub enum Steps {
    /// Older versions of Claude Code say the whole list each time.
    All(Vec<Step>),
    New(Step),
    Change {
        id: String,
        text: Option<String>,
        stage: Option<Stage>,
    },
    Gone(String),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Offer {
    pub label: String,
    #[serde(default)]
    pub about: String,
}

/// One question to the person, with answers to pick from.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Asked {
    pub text: String,
    #[serde(default)]
    pub title: String,
    /// More than one answer may be picked.
    #[serde(default)]
    pub many: bool,
    pub offers: Vec<Offer>,
}

/// What Claude Code wants a yes for.
#[derive(Debug, PartialEq)]
pub enum Wants {
    /// To change something. In a plan, that has to wait.
    Change(Permission),
    /// A yes to its plan.
    Plan(Permission, String),
    Answers(Permission, Vec<Asked>),
}

fn stage(value: &Value) -> Option<Stage> {
    match value.as_str()? {
        "pending" => Some(Stage::Open),
        "in_progress" => Some(Stage::Now),
        "completed" => Some(Stage::Done),
        _ => None,
    }
}

/// A block in which Claude uses one of its tools for the list.
pub fn steps(block: &Value) -> Option<Steps> {
    let input = &block["input"];
    match block["name"].as_str()? {
        "TodoWrite" => {
            let all = input["todos"].as_array()?.iter().take(STEPS).enumerate();
            let all = all.map(|(n, one)| Step {
                id: n.to_string(),
                text: line(one["content"].as_str().unwrap_or_default(), 200),
                stage: stage(&one["status"]).unwrap_or(Stage::Open),
            });
            Some(Steps::All(all.collect()))
        }
        "TaskUpdate" => {
            let id = line(input["taskId"].as_str()?, 40);
            if input["status"] == "deleted" {
                return Some(Steps::Gone(id));
            }
            let text = input["subject"].as_str().map(|text| line(text, 200));
            let stage = stage(&input["status"]);
            Some(Steps::Change { id, text, stage })
        }
        _ => None,
    }
}

/// A new step gets its number only in the answer of the tool.
pub fn new_step(line_of_claude: &Value) -> Option<Steps> {
    let task = &line_of_claude["tool_use_result"]["task"];
    Some(Steps::New(Step {
        id: line(task["id"].as_str()?, 40),
        text: line(task["subject"].as_str()?, 200),
        stage: Stage::Open,
    }))
}

/// What a request for a permission is about. None: there is nothing to say yes to.
pub fn wants(request: &Value) -> Option<Wants> {
    let id = request["request_id"].as_str()?.to_string();
    let (name, input) = (
        &request["request"]["tool_name"],
        &request["request"]["input"],
    );
    let permission = Permission {
        request: id,
        input: input.clone(),
    };
    Some(match name.as_str()? {
        "ExitPlanMode" => {
            let mut plan = input["plan"].as_str().unwrap_or_default().to_string();
            cut(&mut plan, TEXT);
            Wants::Plan(permission, plan)
        }
        "AskUserQuestion" => {
            let all = input["questions"].as_array().into_iter().flatten().take(8);
            Wants::Answers(permission, all.map(asked).collect())
        }
        _ => Wants::Change(permission),
    })
}

fn asked(one: &Value) -> Asked {
    let word = |value: &Value, most| line(value.as_str().unwrap_or_default(), most);
    let offers = one["options"].as_array().into_iter().flatten().take(10);
    Asked {
        text: word(&one["question"], 1000),
        title: word(&one["header"], 60),
        many: one["multiSelect"] == true,
        offers: offers
            .map(|offer| Offer {
                label: word(&offer["label"], 200),
                about: word(&offer["description"], 500),
            })
            .collect(),
    }
}

/// Tools that change something, or could. Looking at files and pages is part of planning.
pub fn changes(tool: &str) -> bool {
    ["Bash", "Edit", "MultiEdit", "NotebookEdit", "Write"].contains(&tool)
}

fn reply(request: &str, response: Value) -> String {
    json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request,
        "response": response } })
    .to_string()
}

pub fn allow(permission: &Permission) -> String {
    let answer = json!({ "behavior": "allow", "updatedInput": permission.input });
    reply(&permission.request, answer)
}

pub fn deny(permission: &Permission, why: &str) -> String {
    let answer = json!({ "behavior": "deny", "message": why });
    reply(&permission.request, answer)
}

/// The line that makes a running Claude plan first, or not.
pub fn mode(plan: bool) -> String {
    let mode = if plan { "plan" } else { "bypassPermissions" };
    let request = json!({ "subtype": "set_permission_mode", "mode": mode });
    json!({ "type": "control_request", "request_id": "mode", "request": request }).to_string()
}

/// Changes the list. Says whether it is another one now.
pub fn change(list: &mut Vec<Step>, news: Steps) -> bool {
    let old = list.clone();
    match news {
        Steps::All(all) => *list = all,
        Steps::New(step) => {
            list.retain(|one| one.id != step.id);
            // All of the last job is done, so this is the first step of a new one
            if !list.is_empty() && list.iter().all(|one| one.stage == Stage::Done) {
                list.clear();
            }
            if list.len() < STEPS {
                list.push(step);
            }
        }
        Steps::Change { id, text, stage } => {
            if let Some(step) = list.iter_mut().find(|one| one.id == id) {
                step.text = text.unwrap_or_else(|| step.text.clone());
                step.stage = stage.unwrap_or(step.stage);
            }
        }
        Steps::Gone(id) => list.retain(|one| one.id != id),
    }
    *list != old
}

fn over() -> Refusal {
    Refusal::new("This question is over.").code("over")
}

impl Boxes {
    pub(crate) fn hear_steps(&self, state: &mut State, id: &str, news: Steps) {
        let Ok(project) = state.project(id) else {
            return;
        };
        if change(&mut project.steps, news) {
            self.save(project);
            self.tell(state, id);
        }
    }

    /// Claude Code says whether it plans. Claude can also begin to plan by itself.
    pub(crate) fn hear_mode(&self, state: &mut State, id: &str, plan: bool) {
        let Ok(project) = state.project(id) else {
            return;
        };
        if project.plan != plan {
            project.plan = plan;
            self.save(project);
            self.tell(state, id);
        }
    }

    pub(crate) fn hear_wants(&self, state: &mut State, id: &str, tool: &str, wants: Wants) {
        let (permission, entry) = match wants {
            Wants::Change(permission) => {
                let waits = changes(tool) && state.project(id).is_ok_and(|project| project.plan);
                let line = match waits {
                    true => deny(
                        &permission,
                        "The user wants to see your plan first. Until they say yes to it, only look and change \
                         nothing. Then call ExitPlanMode.",
                    ),
                    false => allow(&permission),
                };
                state.send(id, &line);
                return;
            }
            Wants::Plan(permission, text) => (
                permission,
                Entry::Plan {
                    text,
                    answer: None,
                    words: String::new(),
                    over: false,
                },
            ),
            Wants::Answers(permission, questions) => (
                permission,
                Entry::Questions {
                    questions,
                    answers: None,
                    over: false,
                },
            ),
        };
        self.wait_for_person(state, id, entry, permission);
    }

    /// The person's answer to a plan. `words` are what should be different.
    pub fn answer_plan(&self, id: &str, n: usize, yes: bool, words: &str) -> Done {
        let words = words.trim();
        if words.len() > ANSWER {
            return Err(Refusal::new("The answer is too long.").field("text"));
        }
        self.settle(id, n, |entry, permission| {
            let Entry::Plan {
                answer, words: w, ..
            } = entry
            else {
                return Err(over());
            };
            (*answer, *w) = (Some(yes), words.into());
            Ok(match (yes, words.is_empty()) {
                (true, true) => allow(permission),
                // Claude Code has no place for words beside a yes
                (true, false) => {
                    let mut with = permission.clone();
                    let plan = with.input["plan"].as_str().unwrap_or_default();
                    with.input["plan"] = format!("{plan}\n\nThe user adds: {words}").into();
                    allow(&with)
                }
                (false, true) => deny(
                    permission,
                    "The user said no to this plan. Ask them what they want to be different.",
                ),
                (false, false) => deny(
                    permission,
                    &format!("The user wants another plan. They said: {words}"),
                ),
            })
        })
    }

    /// The person's answers to Claude's questions, one for each. None at all: they want none.
    pub fn answer_questions(&self, id: &str, n: usize, given: &[String]) -> Done {
        if given.iter().map(String::len).sum::<usize>() > ANSWER {
            return Err(Refusal::new("The answer is too long.").field("answers"));
        }
        self.settle(id, n, |entry, permission| {
            let Entry::Questions {
                questions, answers, ..
            } = entry
            else {
                return Err(over());
            };
            let given: Vec<String> = given.iter().map(|text| text.trim().into()).collect();
            let missing = given.len() != questions.len() || given.iter().any(String::is_empty);
            if !given.is_empty() && missing {
                return Err(Refusal::new("Answer every question, or skip them all.").field("answers"));
            }
            let line = match given.is_empty() {
                true => deny(
                    permission,
                    "The user skipped the questions. Go on with what you think is best, and say what you chose.",
                ),
                false => {
                    // Claude Code finds each answer by the exact words of its question
                    let asked = permission.input["questions"].as_array().into_iter().flatten();
                    let asked = asked.filter_map(|one| one["question"].as_str());
                    let pairs = asked.zip(&given).map(|(q, a)| (q.to_string(), json!(a)));
                    let mut with = permission.clone();
                    with.input["answers"] = Value::Object(pairs.collect());
                    allow(&with)
                }
            };
            *answers = Some(given);
            Ok(line)
        })
    }

    /// Turns "Plan first" on or off, also in a chat that runs.
    pub fn plan_first(&self, id: &str, on: bool) -> Done {
        let mut state = self.state();
        let project: &mut Project = state.project(id)?;
        if project.plan != on {
            project.plan = on;
            self.save(project);
            state.send(id, &mode(on));
            self.tell(&state, id);
        }
        Ok(json!({}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(id: &str, stage: Stage) -> Step {
        Step {
            id: id.into(),
            text: format!("step {id}"),
            stage,
        }
    }

    #[test]
    fn the_list_follows_claude() {
        let mut list = Vec::new();
        assert!(change(&mut list, Steps::New(step("1", Stage::Open))));
        assert!(change(&mut list, Steps::New(step("2", Stage::Open))));
        let update = |id: &str, more: Value| {
            let mut input = json!({ "taskId": id });
            input
                .as_object_mut()
                .unwrap()
                .extend(more.as_object().unwrap().clone());
            steps(&json!({ "name": "TaskUpdate", "input": input })).unwrap()
        };
        assert!(change(
            &mut list,
            update(
                "1",
                json!({ "status": "in_progress", "subject": "new\nwords" })
            )
        ));
        assert_eq!(list[0].text, "new words");
        assert_eq!(list[0].stage, Stage::Now);
        // What it does not know, and what changes nothing
        assert!(!change(
            &mut list,
            update("9", json!({ "status": "completed" }))
        ));
        assert!(!change(&mut list, update("1", json!({ "owner": "me" }))));
        assert!(change(
            &mut list,
            update("2", json!({ "status": "deleted" }))
        ));
        assert_eq!(list.len(), 1);
        // A new job begins a new list, but only when the old one is done
        assert!(change(
            &mut list,
            update("1", json!({ "status": "completed" }))
        ));
        assert!(change(&mut list, Steps::New(step("3", Stage::Open))));
        assert_eq!(list, [step("3", Stage::Open)]);
    }

    #[test]
    fn a_list_does_not_grow_for_ever() {
        let mut list = Vec::new();
        for n in 0..STEPS + 5 {
            change(&mut list, Steps::New(step(&n.to_string(), Stage::Open)));
        }
        assert_eq!(list.len(), STEPS);
        let todos: Vec<_> = (0..STEPS + 5)
            .map(|_| json!({ "content": "x", "status": "completed" }))
            .collect();
        let all = steps(&json!({ "name": "TodoWrite", "input": { "todos": todos } })).unwrap();
        assert!(change(&mut list, all));
        assert_eq!(list.len(), STEPS);
        assert!(list.iter().all(|one| one.stage == Stage::Done));
    }

    #[test]
    fn only_what_changes_something_waits_for_the_plan() {
        for tool in ["Bash", "Edit", "MultiEdit", "NotebookEdit", "Write"] {
            assert!(changes(tool), "{tool}");
        }
        for tool in ["Read", "WebFetch", "Agent", "mcp__box__ask_for_site"] {
            assert!(!changes(tool), "{tool}");
        }
    }
}
