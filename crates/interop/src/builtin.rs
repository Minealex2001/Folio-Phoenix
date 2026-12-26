//! Folio's own templates: written in `tpl.ftl` as Markdown, so they are in the language of the moment.

use folio_core::Block;
use folio_store::{TemplateBody, TemplatePage};

pub struct Builtin {
    pub id: &'static str,
    pub emoji: &'static str,
    pub category: &'static str,
    /// The page's title carries the day.
    dated: bool,
}

const fn b(id: &'static str, emoji: &'static str, category: &'static str, dated: bool) -> Builtin {
    Builtin { id, emoji, category, dated }
}

/// What a template is for; also what the ones people make can be of.
pub const CATEGORIES: [&str; 4] = ["personal", "work", "study", "home"];

pub const ALL: [Builtin; 8] = [
    b("week", "📅", "personal", true),
    b("meeting", "🤝", "work", true),
    b("project", "🚀", "work", false),
    b("reading", "📖", "study", false),
    b("journal", "🌅", "personal", true),
    b("class", "🧪", "study", false),
    b("recipe", "🍲", "home", false),
    b("trip", "✈️", "home", false),
];

/// The line of a template that is a Kanban board.
const BOARD: &str = "::board::";

impl Builtin {
    pub fn name(&self) -> String {
        folio_i18n::tr(&format!("tpl-{}-name", self.id))
    }

    pub fn description(&self) -> String {
        folio_i18n::tr(&format!("tpl-{}-about", self.id))
    }

    /// `day`: today, as it goes in the title of those of a day.
    pub fn body(&self, day: &str) -> TemplateBody {
        let mut blocks = crate::markdown_to_blocks(&folio_i18n::tr(&format!("tpl-{}-body", self.id)));
        for b in blocks.iter_mut().filter(|b| b.text.trim() == BOARD) {
            *b = Block { id: String::new(), kind: "kanban".into(), text: String::new(), depth: 0, checked: None, extra: Default::default() };
        }
        let name = self.name();
        let title = if self.dated { format!("{name} · {day}") } else { name };
        TemplateBody { pages: vec![TemplatePage { id: "t".into(), title, emoji: Some(self.emoji.into()), blocks, ..Default::default() }] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_one_has_its_words_and_makes_a_page() {
        for b in &ALL {
            let body = b.body("3 oct");
            let blocks = &body.pages[0].blocks;
            assert!(blocks.len() > 4, "{}: {}", b.id, blocks.len());
            assert!(!blocks.iter().any(|x| x.text.contains("tpl-") || x.text.contains("::")), "{}", b.id);
            assert!(!b.name().contains("tpl-") && !b.description().contains("tpl-"));
            assert!(CATEGORIES.contains(&b.category));
        }
        assert!(ALL[2].body("").pages[0].blocks.iter().any(|b| b.kind == "kanban"));
        assert!(ALL[1].body("3 oct").pages[0].title.ends_with(" · 3 oct"));
    }
}
