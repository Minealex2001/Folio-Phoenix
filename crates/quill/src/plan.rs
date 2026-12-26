//! Plan mode of the chat: Quill first says the steps it would take, without touching anything; the user changes
//! them and, with «Hacerlo», Quill carries them out telling which one it is at.
//!
//! The steps come as a numbered list in the answer, not through a tool: that way a model without tools can plan too.

use folio_llm::{ToolCall, ToolSpec};
use serde_json::{Value, json};

/// The model says it finished a step of the plan.
pub const T_STEP_DONE: &str = "plan_step_done";

/// More steps than these are not a plan anybody reads.
pub const MAX_STEPS: usize = 20;

/// Goes at the end of the system prompt while «Plan» is on.
pub fn propose_rule() -> &'static str {
    "\n\nPLAN MODE. Do not do what the user asks yet: propose how you would do it. You may only read (search the notebook, open pages, look at \
tasks and the calendar); nothing can be changed now, so never say that something is done. Read first what you need to be specific: real page \
names, dates and amounts. Then answer with one short sentence at most and a numbered list (\"1. \", \"2. \"…) with the steps, in the order you \
would take them: each one a single concrete change on one line, in the language of the question, without sub-lists, headings, tool names or \
ids. Between one and eight steps. Nothing after the list. If the user asks for something that needs no change, just answer it, without a list."
}

/// The request that carries out the steps the user approved.
pub fn carry_out(steps: &[String]) -> String {
    let list: Vec<String> = steps.iter().enumerate().map(|(i, s)| format!("{}. {}", i + 1, one_line(s))).collect();
    format!(
        "I approve this plan. Carry it out now, step by step and in this order, with your tools. As soon as a step is finished, call \
{T_STEP_DONE} with its number, before starting the next one. Do not add steps of your own nor ask me to confirm. If a step cannot be done, \
go on with those that do not depend on it. At the end, say in one or two sentences what was done and what was not.\n\n{}",
        list.join("\n")
    )
}

pub fn step_done_spec(steps: usize) -> ToolSpec {
    ToolSpec {
        name: T_STEP_DONE.into(),
        description: "Tell the user that a step of the approved plan is finished. Call it once per step, right after finishing it.".into(),
        parameters: json!({
            "type": "object",
            "properties": { "step": { "type": "integer", "minimum": 1, "maximum": steps.max(1), "description": "Number of the step in the plan" } },
            "required": ["step"]
        }),
    }
}

/// The step a [`T_STEP_DONE`] call is about, counted from 0.
pub fn step_of(call: &ToolCall) -> Option<usize> {
    let v = call.arguments.get("step")?;
    let n = v.as_u64().or_else(|| v.as_str().and_then(|s| s.trim().parse().ok()))?;
    usize::try_from(n).ok()?.checked_sub(1)
}

/// What `line` says after its number, if it is an item of a numbered list.
fn numbered(line: &str) -> Option<&str> {
    let l = line.trim_start_matches(['*', '#', ' ', '\t']);
    let n = l.bytes().take_while(u8::is_ascii_digit).count();
    if n == 0 || n > 2 {
        return None;
    }
    let rest = l[n..].strip_prefix(['.', ')'])?;
    let rest = rest.trim_start_matches('*');
    rest.starts_with([' ', '\t']).then(|| rest.trim()).filter(|r| !r.is_empty())
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A step as it is shown: without the bold marks and the source numbers of an answer.
fn clean(s: &str) -> String {
    one_line(&crate::prompt::strip_markers(s).replace("**", "").replace("__", ""))
}

/// The plan in an answer: what it says before the steps, and them. `None`: it is an answer without a plan.
pub fn parse(answer: &str) -> Option<(String, Vec<String>)> {
    let mut before = Vec::new();
    let mut steps: Vec<String> = Vec::new();
    for line in answer.lines() {
        match numbered(line) {
            Some(s) if steps.len() < MAX_STEPS => steps.push(clean(s)),
            Some(_) => break,
            None if steps.is_empty() => before.push(line),
            // the rest of a step written in several lines, or its details
            None => {
                let more = clean(line.trim().trim_start_matches(['-', '*', '•']).trim_start());
                if !more.is_empty() && line.starts_with([' ', '\t']) {
                    if let Some(last) = steps.last_mut() {
                        if !last.ends_with(['.', ':', ';', ',']) {
                            last.push(';');
                        }
                        last.push(' ');
                        last.push_str(&more);
                    }
                }
            }
        }
    }
    steps.retain(|s| !s.is_empty());
    (!steps.is_empty()).then(|| (before.join("\n").trim().to_string(), steps))
}

/// How far a plan went.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PlanState {
    /// Waiting for the user.
    #[default]
    Offered,
    Running,
    Done,
    /// Stopped, or it failed, half way.
    Halted,
    /// «Descartar», or another one was asked for instead.
    Dropped,
}

impl PlanState {
    const IDS: [(PlanState, &'static str); 5] =
        [(PlanState::Offered, "offered"), (PlanState::Running, "running"), (PlanState::Done, "done"), (PlanState::Halted, "halted"), (PlanState::Dropped, "dropped")];
}

/// The plan of an answer, as the chat shows and keeps it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlanCard {
    pub steps: Vec<String>,
    /// The first ones that are done.
    pub done: usize,
    pub state: PlanState,
}

impl PlanCard {
    pub fn new(steps: Vec<String>) -> Self {
        Self { steps, ..Default::default() }
    }

    /// Step `i` is finished. A model may skip telling one: those before it are done too.
    pub fn step_done(&mut self, i: usize) {
        if self.state == PlanState::Running && i < self.steps.len() {
            self.done = self.done.max(i + 1);
        }
    }

    /// The answer that carried it out ended. Only the steps it told are done, whatever it says.
    pub fn ended(&mut self, well: bool) {
        if self.state == PlanState::Running {
            self.state = if well && self.done == self.steps.len() { PlanState::Done } else { PlanState::Halted };
        }
    }

    pub fn to_json(&self) -> Value {
        let state = PlanState::IDS.iter().find(|(s, _)| *s == self.state).map(|(_, id)| *id);
        json!({ "steps": self.steps, "done": self.done, "state": state })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let steps: Vec<String> = v.get("steps")?.as_array()?.iter().filter_map(|s| s.as_str().map(str::to_string)).collect();
        if steps.is_empty() {
            return None;
        }
        let state = v.get("state").and_then(Value::as_str).and_then(|id| PlanState::IDS.iter().find(|(_, i)| *i == id)).map(|(s, _)| *s).unwrap_or_default();
        // one that was running when Folio closed stopped there
        let state = if state == PlanState::Running { PlanState::Halted } else { state };
        let done = v.get("done").and_then(Value::as_u64).unwrap_or(0) as usize;
        Some(Self { done: done.min(steps.len()), steps, state })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_steps_of_an_answer() {
        let (intro, steps) = parse("Haría esto [1]:\n\n1. Crear la página **«Mudanza»** [1]\n2) Añadir las tareas\n   - con su fecha\n\n3. Llevarla a Casa\n\n¿Lo hago?").unwrap();
        assert_eq!(intro, "Haría esto [1]:");
        assert_eq!(steps, ["Crear la página «Mudanza»", "Añadir las tareas; con su fecha", "Llevarla a Casa"]);
        assert_eq!(parse("**1.** Uno\n**2.** Dos").unwrap().1, ["Uno", "Dos"]);
        for none in ["El lanzamiento es el 12 de mayo.", "2026. Fue el año", "- uno\n- dos", ""] {
            assert_eq!(parse(none), None, "{none}");
        }
        assert_eq!(parse(&(1..60).map(|i| format!("{i}. paso\n")).collect::<String>()).unwrap().1.len(), MAX_STEPS);
    }

    #[test]
    fn a_plan_goes_on_step_by_step_and_is_kept() {
        let mut p = PlanCard::new(vec!["a".into(), "b".into(), "c".into()]);
        p.step_done(0);
        assert_eq!(p.done, 0, "it has not started");
        p.state = PlanState::Running;
        p.step_done(1);
        p.step_done(0);
        p.step_done(9);
        assert_eq!(p.done, 2);
        let back = PlanCard::from_json(&p.to_json()).unwrap();
        assert_eq!((back.state, back.done), (PlanState::Halted, 2), "Folio closed in the middle");
        let mut short = p.clone();
        short.ended(true);
        assert_eq!((short.state, short.done), (PlanState::Halted, 2), "the last one was never told");
        p.step_done(2);
        p.ended(true);
        assert_eq!((p.state, p.done), (PlanState::Done, 3));
        assert_eq!(PlanCard::from_json(&p.to_json()), Some(p.clone()));
        p.ended(false);
        assert_eq!(p.state, PlanState::Done);
        assert_eq!(PlanCard::from_json(&json!({"steps": []})), None);
    }

    #[test]
    fn the_request_names_every_step_in_order() {
        let r = carry_out(&["Uno\ny medio".into(), "Dos".into()]);
        assert!(r.ends_with("1. Uno y medio\n2. Dos"));
        let call = |a: Value| ToolCall { id: "x".into(), name: T_STEP_DONE.into(), raw: a.to_string(), valid_json: true, arguments: a };
        assert_eq!(step_of(&call(json!({"step": 2}))), Some(1));
        assert_eq!(step_of(&call(json!({"step": "1"}))), Some(0));
        assert_eq!(step_of(&call(json!({"step": 0}))), None);
        assert_eq!(step_of(&call(json!({}))), None);
    }
}
