//! One task tried several ways: up to three agents that start from the same commit, each on a
//! branch of its own, with one spending limit together. A person compares them and keeps one.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::{
    files::{new_id, now},
    git, local,
    office::{Desk, Done, New, Office, Way, blank, no, sentence},
    record::{Agent, Attempt, Branch, Level, Queued, title_of},
    settings::{MOST_AGENTS, MOST_TRIES, TRIES_STOP},
};

const LETTERS: [char; 3] = ['A', 'B', 'C'];

/// What a try may spend now: a fair part of what is left. `spent` is what all of them have cost,
/// `held` what the runs of the others may still spend, and `without` how many others have
/// nothing set aside now, so that something is left for them.
pub fn part(limit: f64, spent: f64, held: f64, without: usize) -> f64 {
    (limit - spent - held) / (without + 1) as f64
}

/// Not a try any more. What the others spent comes off its limit.
fn alone(agent: &mut Agent) {
    if let Some(attempt) = agent.attempt.take() {
        spent_elsewhere(agent, attempt.gone);
    }
}

fn spent_elsewhere(agent: &mut Agent, cost: f64) {
    agent.limit = ((agent.limit - cost) * 100.0).round().max(1.0) / 100.0;
}

impl Office {
    /// Starts one agent for each way in `new`. Either all of them start or none.
    pub fn create(self: &Arc<Self>, new: New) -> Done<Vec<String>> {
        if new.task.trim().is_empty() {
            return Err(no("Say what the agent should do.").field("task"));
        }
        let many = new.ways.len() > 1;
        if new.ways.is_empty() || new.ways.len() > MOST_TRIES {
            let words = format!("One task can be tried in 1 to {MOST_TRIES} ways.");
            return Err(no(words).field("tries"));
        }
        if many && !new.own_copy {
            return Err(
                no("Several tries need a project that uses Git, each on its own branch.")
                    .field("tries"),
            );
        }
        for way in &new.ways {
            self.check_choice(&way.with)?;
        }
        self.check_files(&new.files)?;
        Self::check_limits(new.limit, new.minutes)?;
        if self.desks().len() + new.ways.len() > MOST_AGENTS {
            return Err(no(format!("There can be {MOST_AGENTS} agents at most."))
                .hint("Remove one that is done."));
        }
        let folder = self.folder(&new.folder)?;
        let title = match new.title.trim() {
            "" => title_of(&new.task),
            title => title_of(title),
        };
        let place = match new.own_copy {
            false => None,
            true => {
                let found = git::repository(&folder);
                let (repo, base) = found.ok_or_else(|| {
                    no("This folder has no Git branch with a commit.")
                        .field("folder")
                        .hint("Start it without its own branch, or make a first commit.")
                })?;
                let from = git::head(&repo).map_err(sentence)?;
                Some((repo, base, from))
            }
        };
        let group = new_id('g');
        let mut agents: Vec<Agent> = Vec::new();
        for (way, letter) in new.ways.iter().zip(LETTERS) {
            let mut agent = first(&new, way, &title, &folder);
            if many {
                agent.title = format!("{title}, try {letter}");
                agent.attempt = Some(Attempt {
                    group: group.clone(),
                    title: title.clone(),
                    letter,
                    gone: 0.0,
                });
            }
            let task = agent.queue[0].id.clone();
            if let Err(refusal) = self.give_files(&mut agent, &new.files, &task) {
                agents
                    .iter()
                    .chain([&agent])
                    .for_each(|a| self.never_mind(a));
                return Err(refusal);
            }
            if let Some((repo, base, from)) = &place {
                let made = self.own_branch(&agent, repo, base, from);
                match made {
                    Ok(branch) => agent.branch = Some(branch),
                    Err(problem) => {
                        agents
                            .iter()
                            .chain([&agent])
                            .for_each(|a| self.never_mind(a));
                        return Err(sentence(problem));
                    }
                }
            }
            agents.push(agent);
        }
        let ids = agents.iter().map(|a| a.id.clone()).collect();
        self.settle_in(agents);
        self.forget_uploads(&new.files);
        Ok(ids)
    }

    /// Takes away what was made for an agent that never started.
    fn never_mind(&self, agent: &Agent) {
        undo(agent);
        let _ = self.files.forget(&agent.id);
    }

    pub fn own_branch(
        &self,
        agent: &Agent,
        repo: &Path,
        base: &str,
        from: &str,
    ) -> Result<Branch, String> {
        // A long title would push the letter out of the name
        let name = match &agent.attempt {
            Some(attempt) => {
                let short: String = attempt.title.chars().take(30).collect();
                git::free_branch(repo, &format!("{short} try {}", attempt.letter))
            }
            None => git::free_branch(repo, &agent.title),
        };
        self.own_branch_named(agent, repo, base, from, name)
    }

    /// The agent's own copy, on a branch with this name. It is made if it is not there.
    pub fn own_branch_named(
        &self,
        agent: &Agent,
        repo: &Path,
        base: &str,
        from: &str,
        name: String,
    ) -> Result<Branch, String> {
        let tree = self.files.tree_of(&agent.id);
        git::add_tree(repo, &tree, &name, from)?;
        Ok(Branch {
            name,
            base: base.into(),
            from: from.into(),
            repo: repo.display().to_string(),
            tree: tree.display().to_string(),
            files: Vec::new(),
            commits: 0,
            merged: None,
            conflicts: Vec::new(),
        })
    }

    /// The other tries of a group.
    pub fn others(&self, group: &str, id: &str) -> Vec<Arc<Desk>> {
        let is = |desk: &Arc<Desk>| {
            let agent = &desk.lock().agent;
            agent.id != id && agent.attempt.as_ref().is_some_and(|a| a.group == group)
        };
        self.desks().into_iter().filter(is).collect()
    }

    /// How much the next run of an agent may spend, in US dollars. For a try, this is also set
    /// aside until its run is over, so that all of them together stay within the limit.
    pub fn budget(&self, desk: &Desk, agent: &Agent) -> f64 {
        let Some(attempt) = &agent.attempt else {
            return self.budget_beside_helper(desk);
        };
        // One at a time, or two tries would take the same money
        let _turn = self.till.lock().unwrap_or_else(|e| e.into_inner());
        let mut spent = agent.cost + attempt.gone;
        let (mut held, mut without) = (0.0, 0);
        for other in self.others(&attempt.group, &agent.id) {
            let state = other.lock();
            spent += state.agent.cost;
            let its = state.live.as_ref().map_or(0.0, |l| l.held);
            held += its;
            // A local model costs nothing
            let paid = !state.agent.with.model.starts_with(local::PREFIX);
            without += usize::from(its <= 0.0 && paid);
        }
        let left = part(agent.limit, spent, held, without);
        if let Some(live) = &mut desk.lock().live {
            live.held = left.max(0.0);
        }
        left
    }

    /// Takes a try that was removed off the bill of the others.
    pub fn regroup(&self, gone: &Agent) {
        let Some(attempt) = &gone.attempt else { return };
        let others = self.others(&attempt.group, &gone.id);
        for desk in &others {
            let mut state = desk.lock();
            if let Some(attempt) = &mut state.agent.attempt {
                attempt.gone += gone.cost;
            }
            if others.len() == 1 {
                alone(&mut state.agent);
            }
            self.changed(&mut state);
        }
    }

    /// Merges one try and removes the others with their branches. If it cannot be merged,
    /// nothing is removed.
    pub fn keep(self: &Arc<Self>, id: &str) -> Done<Value> {
        let desk = self.desk(id)?;
        let attempt = desk.lock().agent.attempt.clone();
        let attempt = attempt.ok_or_else(|| no("This agent is not one of several tries."))?;
        let answer = self.merge_branch(id)?;
        if answer["conflicts"] != json!([]) {
            return Ok(answer);
        }
        let others = self.others(&attempt.group, id);
        {
            let mut state = desk.lock();
            state.agent.title = attempt.title.clone();
            alone(&mut state.agent);
            self.save_chat(&state.agent);
            self.changed(&mut state);
        }
        let mut names = Vec::new();
        for other in &others {
            let mut state = other.lock();
            state.agent.queue.clear();
            names.push(state.agent.id.clone());
            drop(state);
            // One that is stopped already says so, which is fine
            let _ = self.stop(names.last().unwrap());
        }
        let (office, kept) = (self.clone(), desk.clone());
        thread::spawn(move || {
            for other in &others {
                office.drop_try(other, &kept);
            }
        });
        Ok(json!({ "conflicts": [], "removed": names }))
    }

    fn drop_try(&self, other: &Desk, kept: &Desk) {
        let until = Instant::now() + TRIES_STOP;
        while other.lock().busy && Instant::now() < until {
            thread::sleep(Duration::from_millis(50));
        }
        let (id, title, cost) = {
            let agent = &other.lock().agent;
            (agent.id.clone(), agent.title.clone(), agent.cost)
        };
        let removed = self.remove(&id, true);
        let mut state = kept.lock();
        match removed {
            Ok(()) => spent_elsewhere(&mut state.agent, cost),
            Err(problem) => {
                let words = format!("{title} was not removed: {}", problem.error);
                self.log(&mut state.agent, Level::Warn, &words);
            }
        }
        self.changed(&mut state);
    }
}

fn first(new: &New, way: &Way, title: &str, folder: &Path) -> Agent {
    let task = new.task.trim().to_string();
    Agent {
        title: title.to_string(),
        task: task.clone(),
        folder: folder.display().to_string(),
        limit: new.limit,
        minutes: new.minutes,
        role: way.role.clone(),
        // What a lead allows counts for its jobs only
        rights: way.rights.filter(|_| new.leads.is_none()),
        lead_rights: way.rights.filter(|_| new.leads.is_some()),
        helper: new.helper.clone(),
        leads: new.leads.clone(),
        helper_news: new.news.clone(),
        queue: vec![Queued {
            id: new_id('m'),
            text: task,
            with: way.with.clone(),
            answer: false,
            auto: false,
            same: false,
            by: new
                .leads
                .as_ref()
                .map_or(String::new(), |l| l.server.clone()),
        }],
        ..blank(new_id('a'), way.with.clone(), now())
    }
}

/// Takes the branch of an agent away that never started.
pub fn undo(agent: &Agent) {
    let Some(branch) = &agent.branch else { return };
    let (repo, tree) = (PathBuf::from(&branch.repo), PathBuf::from(&branch.tree));
    let gone =
        git::remove_tree(&repo, &tree).and_then(|()| git::delete_branch(&repo, &branch.name));
    if let Err(problem) = gone {
        eprintln!("could not remove the branch {}: {problem}", branch.name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::tests::agent;

    #[test]
    fn tries_share_one_limit() {
        // Three start one after the other: each gets a third
        assert_eq!(part(6.0, 0.0, 0.0, 2), 2.0);
        assert_eq!(part(6.0, 0.0, 2.0, 1), 2.0);
        assert_eq!(part(6.0, 0.0, 4.0, 0), 2.0);
        // What one did not use is there for the next, but not all of it
        assert_eq!(part(6.0, 1.5, 0.0, 2), 1.5);
        assert_eq!(part(6.0, 1.5, 1.5, 1), 1.5);
        assert!(part(6.0, 6.0, 0.0, 0) <= 0.0);
    }

    #[test]
    fn the_last_try_becomes_an_agent_of_its_own() {
        let mut one = agent();
        one.attempt = Some(Attempt {
            group: "g1".into(),
            title: "Fix".into(),
            letter: 'B',
            gone: 1.254,
        });
        alone(&mut one);
        assert_eq!((one.limit, one.attempt.clone()), (3.75, None));
        alone(&mut one);
        assert_eq!(one.limit, 3.75);
        spent_elsewhere(&mut one, 9.0);
        assert_eq!(one.limit, 0.01);
    }
}
