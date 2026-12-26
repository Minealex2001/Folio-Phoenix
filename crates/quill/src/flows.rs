//! «Flujos»: requests kept to be made again, with `{{word}}` for what changes each time. They are of each person in a
//! notebook (`settings.notebook`, a field each: `flow.<id>`).

use folio_i18n::tr;
use serde_json::{Map, Value, json};

/// The field of the notebook's settings a flow is in.
pub const FIELD: &str = "flow.";
const MAX_WORD: usize = 40;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flow {
    pub name: String,
    pub prompt: String,
    /// The plan is seen first.
    pub plan: bool,
    /// When it was made (ms), for the order of the list.
    pub made: i64,
}

impl Flow {
    pub fn to_json(&self) -> Value {
        json!({ "name": self.name, "prompt": self.prompt, "plan": self.plan, "made": self.made })
    }

    pub fn from_json(v: &Value) -> Option<Self> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let f = Self { name: s("name"), prompt: s("prompt"), plan: v.get("plan").and_then(Value::as_bool).unwrap_or(true), made: v.get("made").and_then(Value::as_i64).unwrap_or(0) };
        (!f.prompt.trim().is_empty()).then_some(f)
    }

    /// The words to ask for, in order, once each.
    pub fn words(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (_, w) in holes(&self.name).into_iter().chain(holes(&self.prompt)) {
            if !out.iter().any(|o| o == w) {
                out.push(w.to_string());
            }
        }
        out
    }

    /// The request with what was said for each word.
    pub fn filled(&self, said: &[(String, String)]) -> String {
        fill(&self.prompt, |w| said.iter().find(|(k, _)| k == w).map(|(_, v)| v.trim().to_string()).unwrap_or_default())
    }

    /// The name as the list shows it: `{{persona}}` as «…».
    pub fn title(&self) -> String {
        fill(&self.name, |_| "…".into())
    }
}

/// Those to start from, while there are none.
pub fn examples() -> [Flow; 3] {
    let f = |name: String, prompt: String| Flow { name, prompt, plan: true, made: 0 };
    [
        f(tr!("quillui-chat-flow-week"), tr!("quillui-chat-flow-week-prompt")),
        f(format!("{} {{{{{}}}}}", tr!("quillui-chat-flow-minutes"), tr!("quillui-chat-flow-word-person")), tr!("quillui-chat-flow-minutes-prompt", person = format!("{{{{{}}}}}", tr!("quillui-chat-flow-word-person")))),
        f(tr!("quillui-chat-flow-translate"), tr!("quillui-chat-flow-translate-prompt", language = format!("{{{{{}}}}}", tr!("quillui-chat-flow-word-language")))),
    ]
}

/// Every `{{word}}` of `s`: where it is, and the word.
fn holes(s: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(a) = s[from..].find("{{").map(|i| from + i) {
        let Some(b) = s[a + 2..].find("}}").map(|i| a + 2 + i) else { break };
        let w = s[a + 2..b].trim();
        if !w.is_empty() && w.chars().count() <= MAX_WORD && !w.contains(['{', '}', '\n']) {
            out.push((a..b + 2, w));
            from = b + 2;
        } else {
            from = a + 1;
        }
    }
    out
}

fn fill(s: &str, mut with: impl FnMut(&str) -> String) -> String {
    let (mut out, mut at) = (String::new(), 0);
    for (r, w) in holes(s) {
        out.push_str(&s[at..r.start]);
        out.push_str(&with(w));
        at = r.end;
    }
    out.push_str(&s[at..]);
    out
}

/// The flows in the notebook's settings, the oldest first. One that was deleted is `null` there.
pub fn of(prefs: &Map<String, Value>) -> Vec<(String, Flow)> {
    let mut v: Vec<(String, Flow)> = prefs.iter().filter_map(|(k, v)| Some((k.strip_prefix(FIELD)?.to_string(), Flow::from_json(v)?))).collect();
    v.sort_by(|a, b| (a.1.made, &a.0).cmp(&(b.1.made, &b.0)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_asked_once_and_put_in() {
        let f = Flow { name: "Acta para {{persona}}".into(), prompt: "Acta para {{ persona }}, tono {{tono}}. {{persona}} y {{}} y {{sin cerrar".into(), plan: true, made: 1 };
        assert_eq!(f.words(), ["persona", "tono"]);
        assert_eq!(f.title(), "Acta para …");
        // what is said is not read again as a flow
        let said = [("persona".to_string(), " {{tono}} ".to_string())];
        assert_eq!(f.filled(&said), "Acta para {{tono}}, tono . {{tono}} y {{}} y {{sin cerrar");
        let plain = Flow { prompt: "Resume la semana".into(), ..Default::default() };
        assert!(plain.words().is_empty());
        assert_eq!(plain.filled(&[]), "Resume la semana");
    }

    #[test]
    fn deleted_and_damaged_ones_are_not_listed() {
        let a = Flow { name: "A".into(), prompt: "a".into(), plan: false, made: 2 };
        let b = Flow { name: "B".into(), prompt: "b".into(), plan: true, made: 1 };
        let m = json!({"flow.x": a.to_json(), "flow.y": b.to_json(), "flow.z": null, "flow.w": {"name": "vacío"}, "favorites": []});
        assert_eq!(of(m.as_object().unwrap()), [("y".to_string(), b), ("x".to_string(), a)]);
    }
}
