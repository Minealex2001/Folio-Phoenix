//! The search engines Quill can use (Ajustes › Quill › Web). Only engines with an official search API for other
//! apps, used with the user's own key (or their own server): Folio never reads an engine's result pages, which
//! their terms forbid or don't allow. Survey and sources: docs/PLAN_MIGRACION.md, «Quill y la web».
//!
//! Not offered, and why (said once in Ajustes, not as options): Google (its Custom Search JSON API is closed to
//! new customers), Bing (its Search API was retired on 2025-08-11), DuckDuckGo and Startpage (no search API).
//! Qwant and Ecosia have none of their own either, but their joint European index has one: Staan.

/// How the engines are grouped in Ajustes, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    /// Run from the European Union (or Europe), with their own index.
    Europe,
    /// Privacy first: no tracking of searches, or your own server.
    Private,
    /// Built for assistants: they return longer passages of each page.
    General,
}

impl Group {
    pub const ALL: [Group; 3] = [Group::Europe, Group::Private, Group::General];

    pub fn label(self) -> &'static str {
        match self {
            Group::Europe => "Europeos",
            Group::Private => "Privados",
            Group::General => "Generales",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Group::Europe => "Con sede y servidores en Europa.",
            Group::Private => "No guardan quién busca qué, o van en tu propio servidor.",
            Group::General => "Pensados para asistentes: devuelven más texto de cada página.",
        }
    }
}

/// What an engine needs to work.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Needs {
    /// The user's API key (kept in the system keychain, `quill/web/<id>`).
    Key,
    /// The address of the user's own server; no key.
    Url,
}

/// One engine of the catalogue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Engine {
    Staan,
    Mojeek,
    Linkup,
    Brave,
    Kagi,
    Searxng,
    Tavily,
    Exa,
    Perplexity,
    You,
}

impl Engine {
    pub const ALL: [Engine; 10] = [
        Engine::Staan,
        Engine::Mojeek,
        Engine::Linkup,
        Engine::Brave,
        Engine::Kagi,
        Engine::Searxng,
        Engine::Tavily,
        Engine::Exa,
        Engine::Perplexity,
        Engine::You,
    ];

    /// Stable id (preferences, keychain entry `quill/web/<id>`, log).
    pub fn id(self) -> &'static str {
        match self {
            Engine::Staan => "staan",
            Engine::Mojeek => "mojeek",
            Engine::Linkup => "linkup",
            Engine::Brave => "brave",
            Engine::Kagi => "kagi",
            Engine::Searxng => "searxng",
            Engine::Tavily => "tavily",
            Engine::Exa => "exa",
            Engine::Perplexity => "perplexity",
            Engine::You => "you",
        }
    }

    pub fn from_id(s: &str) -> Option<Engine> {
        Self::ALL.into_iter().find(|e| e.id() == s)
    }

    /// Name shown in Ajustes and in «Buscó en la web con …».
    pub fn name(self) -> &'static str {
        match self {
            Engine::Staan => "Qwant y Ecosia (Staan)",
            Engine::Mojeek => "Mojeek",
            Engine::Linkup => "Linkup",
            Engine::Brave => "Brave Search",
            Engine::Kagi => "Kagi",
            Engine::Searxng => "SearXNG",
            Engine::Tavily => "Tavily",
            Engine::Exa => "Exa",
            Engine::Perplexity => "Perplexity",
            Engine::You => "You.com",
        }
    }

    pub fn group(self) -> Group {
        match self {
            Engine::Staan | Engine::Mojeek => Group::Europe,
            Engine::Brave | Engine::Kagi | Engine::Searxng => Group::Private,
            Engine::Linkup | Engine::Tavily | Engine::Exa | Engine::Perplexity | Engine::You => Group::General,
        }
    }

    /// Where it is run from, for the line under its name (empty: not confirmed, say nothing).
    pub fn country(self) -> &'static str {
        match self {
            Engine::Staan => "Francia y Alemania",
            Engine::Mojeek => "Reino Unido",
            // Its legal pages could not be read to confirm where it is run from.
            Engine::Linkup => "",
            Engine::Searxng => "Tu servidor",
            Engine::Brave | Engine::Kagi | Engine::Tavily | Engine::Exa | Engine::Perplexity | Engine::You => "Estados Unidos",
        }
    }

    /// Run from the European Union (the «UE» tag).
    pub fn eu(self) -> bool {
        matches!(self, Engine::Staan)
    }

    pub fn needs(self) -> Needs {
        if self == Engine::Searxng { Needs::Url } else { Needs::Key }
    }

    /// One short line on what it is (Spanish).
    pub fn blurb(self) -> &'static str {
        match self {
            Engine::Staan => "El índice europeo de Qwant y Ecosia. Por ahora, mejor en francés, inglés y alemán.",
            Engine::Mojeek => "Índice propio, sin rastreo.",
            Engine::Linkup => "Búsqueda para asistentes.",
            Engine::Brave => "Índice propio, sin rastreo.",
            Engine::Kagi => "De pago, sin anuncios ni rastreo.",
            Engine::Searxng => "Metabuscador en tu propio servidor. Necesita el formato JSON activado.",
            Engine::Tavily => "Búsqueda pensada para asistentes.",
            Engine::Exa => "Búsqueda por significado.",
            Engine::Perplexity => "La búsqueda de Perplexity, sin su respuesta.",
            Engine::You => "Búsqueda con fragmentos largos.",
        }
    }

    /// Where the user gets a key (opened in the system browser).
    pub fn signup_url(self) -> &'static str {
        match self {
            Engine::Staan => "https://staan.ai",
            Engine::Mojeek => "https://www.mojeek.com/services/search/web-search-api/",
            Engine::Linkup => "https://app.linkup.so",
            Engine::Brave => "https://brave.com/search/api/",
            Engine::Kagi => "https://kagi.com/settings/api",
            Engine::Searxng => "https://docs.searxng.org/admin/settings/settings_search.html",
            Engine::Tavily => "https://app.tavily.com",
            Engine::Exa => "https://dashboard.exa.ai",
            Engine::Perplexity => "https://www.perplexity.ai/account/api",
            Engine::You => "https://you.com/platform",
        }
    }

    /// The logo, as a path in folio-ui's assets (`search-engines/<id>.svg`, shared with [`BrowserEngine::logo`]).
    pub fn logo(self) -> String {
        format!("search-engines/{}.svg", self.id())
    }

    /// Two letters and a colour, only while a logo can't be drawn.
    pub fn mark(self) -> (&'static str, u32) {
        match self {
            Engine::Staan => ("St", 0x2f7d6d),
            Engine::Mojeek => ("Mj", 0x7a8f3a),
            Engine::Linkup => ("Li", 0x4a5fc1),
            Engine::Brave => ("Br", 0xd2552f),
            Engine::Kagi => ("Ka", 0xc79a2e),
            Engine::Searxng => ("Sx", 0x3d6f9e),
            Engine::Tavily => ("Ta", 0x5a6c8c),
            Engine::Exa => ("Ex", 0x3c3c8a),
            Engine::Perplexity => ("Px", 0x2a7c84),
            Engine::You => ("Yo", 0x8a4fb0),
        }
    }

    /// In a group, in the order shown.
    pub fn in_group(g: Group) -> impl Iterator<Item = Engine> {
        Self::ALL.into_iter().filter(move |e| e.group() == g)
    }
}

/// The sections of «Abrir búsquedas en el navegador con» (Ajustes › General), in this order. An engine can be in
/// several. The first two are shown; the others are under «Más buscadores» (the owner's layout, 2026-12-16).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BrowserSection {
    Recommended,
    Privacy,
    Europe,
    Regional,
    /// They answer with generated text, not only links: kept apart.
    Ai,
}

impl BrowserSection {
    pub const ALL: [BrowserSection; 5] = [BrowserSection::Recommended, BrowserSection::Privacy, BrowserSection::Europe, BrowserSection::Regional, BrowserSection::Ai];

    pub fn label(self) -> &'static str {
        match self {
            BrowserSection::Recommended => "Recomendados",
            BrowserSection::Privacy => "Privacidad",
            BrowserSection::Europe => "Europa",
            BrowserSection::Regional => "Regionales",
            BrowserSection::Ai => "Con IA",
        }
    }

    /// Shown at once; `false`: under «Más buscadores».
    pub fn main(self) -> bool {
        matches!(self, BrowserSection::Recommended | BrowserSection::Privacy)
    }

    /// Its engines, in the order shown.
    pub fn engines(self) -> &'static [BrowserEngine] {
        use BrowserEngine::*;
        match self {
            BrowserSection::Recommended => &[Qwant, Mojeek, Brave, DuckDuckGo, Startpage, Ecosia, Google, Bing],
            BrowserSection::Privacy => &[Good, MetaGer, Swisscows, Kagi, Marginalia, Searxng],
            BrowserSection::Europe => &[Qwant, Ecosia, Mojeek, Good, MetaGer, Swisscows, Lilo, Seznam, Marginalia],
            BrowserSection::Ai => &[PerplexityAi, ChatGpt, YouAi, Phind, CopilotSearch],
            BrowserSection::Regional => &[Yandex, Baidu, Naver, Seznam, CocCoc, Yahoo],
        }
    }
}

/// The small tags next to each engine: what happens to the query.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tag {
    OwnIndex,
    UsesBing,
    UsesGoogle,
    UsesBrave,
    Meta,
    Europe,
    Private,
    Paid,
    Regional,
    Ai,
}

impl Tag {
    pub fn label(self) -> &'static str {
        match self {
            Tag::OwnIndex => "Índice propio",
            Tag::UsesBing => "Usa Bing",
            Tag::UsesGoogle => "Usa Google",
            Tag::UsesBrave => "Usa Brave",
            Tag::Meta => "Metabuscador",
            Tag::Europe => "Europeo",
            Tag::Private => "Privado",
            Tag::Paid => "De pago",
            Tag::Regional => "Regional",
            Tag::Ai => "Responde con IA",
        }
    }
}

/// Engines for «Buscar en …»: the search opens in the user's browser, where the user searches; Folio never reads
/// that page, so any engine with a results page can be here, API or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BrowserEngine {
    Qwant,
    Mojeek,
    Brave,
    DuckDuckGo,
    Startpage,
    Ecosia,
    Google,
    Bing,
    Good,
    MetaGer,
    Swisscows,
    Kagi,
    Marginalia,
    Searxng,
    Lilo,
    Seznam,
    Yandex,
    Baidu,
    Naver,
    CocCoc,
    Yahoo,
    PerplexityAi,
    ChatGpt,
    YouAi,
    Phind,
    CopilotSearch,
}

impl BrowserEngine {
    pub const ALL: [BrowserEngine; 26] = [
        BrowserEngine::Qwant,
        BrowserEngine::Mojeek,
        BrowserEngine::Brave,
        BrowserEngine::DuckDuckGo,
        BrowserEngine::Startpage,
        BrowserEngine::Ecosia,
        BrowserEngine::Google,
        BrowserEngine::Bing,
        BrowserEngine::Good,
        BrowserEngine::MetaGer,
        BrowserEngine::Swisscows,
        BrowserEngine::Kagi,
        BrowserEngine::Marginalia,
        BrowserEngine::Searxng,
        BrowserEngine::Lilo,
        BrowserEngine::Seznam,
        BrowserEngine::Yandex,
        BrowserEngine::Baidu,
        BrowserEngine::Naver,
        BrowserEngine::CocCoc,
        BrowserEngine::Yahoo,
        BrowserEngine::PerplexityAi,
        BrowserEngine::ChatGpt,
        BrowserEngine::YouAi,
        BrowserEngine::Phind,
        BrowserEngine::CopilotSearch,
    ];

    /// Stable id (preferences, and the logo file `search-engines/<id>.svg` in folio-ui's assets).
    pub fn id(self) -> &'static str {
        match self {
            BrowserEngine::Qwant => "qwant",
            BrowserEngine::Mojeek => "mojeek",
            BrowserEngine::Brave => "brave",
            BrowserEngine::DuckDuckGo => "duckduckgo",
            BrowserEngine::Startpage => "startpage",
            BrowserEngine::Ecosia => "ecosia",
            BrowserEngine::Google => "google",
            BrowserEngine::Bing => "bing",
            BrowserEngine::Good => "good",
            BrowserEngine::MetaGer => "metager",
            BrowserEngine::Swisscows => "swisscows",
            BrowserEngine::Kagi => "kagi",
            BrowserEngine::Marginalia => "marginalia",
            BrowserEngine::Searxng => "searxng",
            BrowserEngine::Lilo => "lilo",
            BrowserEngine::Seznam => "seznam",
            BrowserEngine::Yandex => "yandex",
            BrowserEngine::Baidu => "baidu",
            BrowserEngine::Naver => "naver",
            BrowserEngine::CocCoc => "coccoc",
            BrowserEngine::Yahoo => "yahoo",
            BrowserEngine::PerplexityAi => "perplexity",
            BrowserEngine::ChatGpt => "chatgpt",
            BrowserEngine::YouAi => "you",
            BrowserEngine::Phind => "phind",
            BrowserEngine::CopilotSearch => "copilot",
        }
    }

    pub fn from_id(s: &str) -> Option<BrowserEngine> {
        Self::ALL.into_iter().find(|e| e.id() == s)
    }

    /// The logo, as a path in folio-ui's assets.
    pub fn logo(self) -> String {
        format!("search-engines/{}.svg", self.id())
    }

    pub fn name(self) -> &'static str {
        match self {
            BrowserEngine::Qwant => "Qwant",
            BrowserEngine::Mojeek => "Mojeek",
            BrowserEngine::Brave => "Brave Search",
            BrowserEngine::DuckDuckGo => "DuckDuckGo",
            BrowserEngine::Startpage => "Startpage",
            BrowserEngine::Ecosia => "Ecosia",
            BrowserEngine::Google => "Google",
            BrowserEngine::Bing => "Microsoft Bing",
            BrowserEngine::Good => "GOOD",
            BrowserEngine::MetaGer => "MetaGer",
            BrowserEngine::Swisscows => "Swisscows",
            BrowserEngine::Kagi => "Kagi",
            BrowserEngine::Marginalia => "Marginalia",
            BrowserEngine::Searxng => "SearXNG",
            BrowserEngine::Lilo => "Lilo",
            BrowserEngine::Seznam => "Seznam",
            BrowserEngine::Yandex => "Yandex",
            BrowserEngine::Baidu => "Baidu",
            BrowserEngine::Naver => "Naver",
            BrowserEngine::CocCoc => "Cốc Cốc",
            BrowserEngine::Yahoo => "Yahoo",
            BrowserEngine::PerplexityAi => "Perplexity",
            BrowserEngine::ChatGpt => "ChatGPT Search",
            BrowserEngine::YouAi => "You.com",
            BrowserEngine::Phind => "Phind",
            BrowserEngine::CopilotSearch => "Microsoft Copilot Search",
        }
    }

    /// Country and one short line, for the small text under the name.
    pub fn note(self) -> &'static str {
        match self {
            BrowserEngine::Qwant => "Francia · Sin perfiles de usuario.",
            BrowserEngine::Mojeek => "Reino Unido · El más independiente: no depende de Google ni de Bing.",
            BrowserEngine::Brave => "Estados Unidos · Índice propio, sin perfiles.",
            BrowserEngine::DuckDuckGo => "Estados Unidos · Sin historial; la mayoría de resultados, de Bing.",
            BrowserEngine::Startpage => "Países Bajos · Resultados de Google sin enviarle quién eres.",
            BrowserEngine::Ecosia => "Alemania · Planta árboles; muchas búsquedas pasan por Bing o Google.",
            BrowserEngine::Google => "Estados Unidos · Índice propio, con perfil publicitario.",
            BrowserEngine::Bing => "Estados Unidos · Índice propio de Microsoft, con perfil.",
            BrowserEngine::Good => "Alemania · Sin perfiles; usa el índice de Brave.",
            BrowserEngine::MetaGer => "Alemania · Metabuscador privado.",
            BrowserEngine::Swisscows => "Suiza · Privado y familiar; fuera del alemán, sobre todo Bing.",
            BrowserEngine::Kagi => "Estados Unidos · Sin publicidad.",
            BrowserEngine::Marginalia => "Suecia · Índice propio de la web pequeña e independiente.",
            BrowserEngine::Searxng => "Tu servidor · Metabuscador que alojas tú.",
            BrowserEngine::Lilo => "Francia · Metabuscador solidario, sobre Qwant.",
            BrowserEngine::Seznam => "Chequia · Índice propio, sobre todo en checo.",
            BrowserEngine::Yandex => "Rusia · Índice propio; no es una opción privada.",
            BrowserEngine::Baidu => "China · Índice propio; no es una opción privada.",
            BrowserEngine::Naver => "Corea del Sur · Índice propio, en coreano.",
            BrowserEngine::CocCoc => "Vietnam · Índice propio, en vietnamita.",
            BrowserEngine::Yahoo => "Estados Unidos · Resultados de Bing.",
            BrowserEngine::PerplexityAi => "Estados Unidos · Responde con IA y cita fuentes.",
            BrowserEngine::ChatGpt => "Estados Unidos · La búsqueda de ChatGPT, de OpenAI.",
            BrowserEngine::YouAi => "Estados Unidos · Respuestas con IA y enlaces.",
            BrowserEngine::Phind => "Estados Unidos · Respuestas con IA para programar.",
            BrowserEngine::CopilotSearch => "Estados Unidos · Respuestas con IA sobre Bing.",
        }
    }

    pub fn tags(self) -> &'static [Tag] {
        match self {
            BrowserEngine::Qwant => &[Tag::Europe, Tag::Private, Tag::UsesBing],
            BrowserEngine::Mojeek => &[Tag::OwnIndex, Tag::Europe, Tag::Private],
            BrowserEngine::Brave => &[Tag::OwnIndex, Tag::Private],
            BrowserEngine::DuckDuckGo => &[Tag::UsesBing, Tag::Private],
            BrowserEngine::Startpage => &[Tag::UsesGoogle, Tag::Private, Tag::Europe],
            BrowserEngine::Ecosia => &[Tag::UsesBing, Tag::UsesGoogle, Tag::Europe],
            BrowserEngine::Google => &[Tag::OwnIndex],
            BrowserEngine::Bing => &[Tag::OwnIndex],
            BrowserEngine::Good => &[Tag::UsesBrave, Tag::Europe, Tag::Private],
            BrowserEngine::MetaGer => &[Tag::Meta, Tag::Europe, Tag::Private, Tag::Paid],
            BrowserEngine::Swisscows => &[Tag::UsesBing, Tag::Europe, Tag::Private],
            BrowserEngine::Kagi => &[Tag::OwnIndex, Tag::Private, Tag::Paid],
            BrowserEngine::Marginalia => &[Tag::OwnIndex, Tag::Europe, Tag::Private],
            BrowserEngine::Searxng => &[Tag::Meta, Tag::Private],
            BrowserEngine::Lilo => &[Tag::Meta, Tag::Europe],
            BrowserEngine::Seznam => &[Tag::OwnIndex, Tag::Europe, Tag::Regional],
            BrowserEngine::Yandex => &[Tag::OwnIndex, Tag::Regional],
            BrowserEngine::Baidu => &[Tag::OwnIndex, Tag::Regional],
            BrowserEngine::Naver => &[Tag::OwnIndex, Tag::Regional],
            BrowserEngine::CocCoc => &[Tag::OwnIndex, Tag::Regional],
            BrowserEngine::Yahoo => &[Tag::UsesBing, Tag::Regional],
            BrowserEngine::PerplexityAi => &[Tag::Ai],
            BrowserEngine::ChatGpt => &[Tag::Ai],
            BrowserEngine::YouAi => &[Tag::Ai],
            BrowserEngine::Phind => &[Tag::Ai],
            BrowserEngine::CopilotSearch => &[Tag::Ai, Tag::UsesBing],
        }
    }

    /// The sections it is listed in.
    pub fn sections(self) -> impl Iterator<Item = BrowserSection> {
        BrowserSection::ALL.into_iter().filter(move |s| s.engines().contains(&self))
    }

    /// Needs the address of the user's own server (SearXNG).
    pub fn needs_url(self) -> bool {
        self == BrowserEngine::Searxng
    }

    /// The results page for `query`, to open in the system browser. `server` is the user's SearXNG address; `None`
    /// when SearXNG has no valid `http(s)` address.
    pub fn url(self, query: &str, server: Option<&str>) -> Option<String> {
        let (base, param) = match self {
            BrowserEngine::Qwant => ("https://www.qwant.com/", "q"),
            BrowserEngine::Mojeek => ("https://www.mojeek.com/search", "q"),
            BrowserEngine::Brave => ("https://search.brave.com/search", "q"),
            BrowserEngine::DuckDuckGo => ("https://duckduckgo.com/", "q"),
            BrowserEngine::Startpage => ("https://www.startpage.com/do/search", "q"),
            BrowserEngine::Ecosia => ("https://www.ecosia.org/search", "q"),
            BrowserEngine::Google => ("https://www.google.com/search", "q"),
            BrowserEngine::Bing => ("https://www.bing.com/search", "q"),
            BrowserEngine::Good => ("https://good-search.org/de/", "q"),
            BrowserEngine::MetaGer => ("https://metager.org/meta/meta.ger3", "eingabe"),
            BrowserEngine::Swisscows => ("https://swisscows.com/web", "query"),
            BrowserEngine::Kagi => ("https://kagi.com/search", "q"),
            BrowserEngine::Marginalia => ("https://marginalia-search.com/search", "query"),
            BrowserEngine::Searxng => ("", "q"),
            BrowserEngine::Lilo => ("https://search.lilo.org/", "q"),
            BrowserEngine::Seznam => ("https://search.seznam.cz/", "q"),
            BrowserEngine::Yandex => ("https://yandex.com/search/", "text"),
            BrowserEngine::Baidu => ("https://www.baidu.com/s", "wd"),
            BrowserEngine::Naver => ("https://search.naver.com/search.naver", "query"),
            BrowserEngine::CocCoc => ("https://coccoc.com/search", "query"),
            BrowserEngine::Yahoo => ("https://search.yahoo.com/search", "p"),
            BrowserEngine::PerplexityAi => ("https://www.perplexity.ai/search", "q"),
            BrowserEngine::ChatGpt => ("https://chatgpt.com/", "q"),
            BrowserEngine::YouAi => ("https://you.com/search", "q"),
            BrowserEngine::Phind => ("https://www.phind.com/search", "q"),
            BrowserEngine::CopilotSearch => ("https://www.bing.com/copilotsearch", "q"),
        };
        let mut u = if self == BrowserEngine::Searxng {
            let s = server?.trim().trim_end_matches('/');
            let u = url::Url::parse(&format!("{s}/search")).ok()?;
            if !matches!(u.scheme(), "http" | "https") {
                return None;
            }
            u
        } else {
            url::Url::parse(base).expect("static url")
        };
        u.query_pairs_mut().append_pair(param, query.trim());
        Some(u.into())
    }
}

/// Engines people may look for and can't have, with the reason (one line in Ajustes).
pub const NOT_OFFERED: &str = "Google, Bing, DuckDuckGo y Startpage no dejan que otras apps busquen en ellos: Google ya no da claves nuevas, Bing cerró su API en 2025 y los otros dos no tienen. Qwant y Ecosia llegan por Staan.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalogue_is_consistent() {
        for e in Engine::ALL {
            assert_eq!(Engine::from_id(e.id()), Some(e));
            assert!(e.id().chars().all(|c| c.is_ascii_lowercase()));
            assert!(e.signup_url().starts_with("https://"));
        }
        let mut n = 0;
        for g in Group::ALL {
            n += Engine::in_group(g).count();
        }
        assert_eq!(n, Engine::ALL.len());
        assert!(Engine::in_group(Group::Europe).all(|e| !e.country().is_empty() && e.country() != "Estados Unidos"));
        assert_eq!(Engine::Searxng.needs(), Needs::Url);
        for b in BrowserEngine::ALL {
            assert_eq!(BrowserEngine::from_id(b.id()), Some(b));
            assert_eq!(b.url("x", None).is_some(), !b.needs_url(), "{b:?}");
        }
        assert!(BrowserEngine::ALL.iter().all(|b| b.sections().count() > 0 && !b.tags().is_empty()), "every engine is listed and tagged");
        let main: std::collections::HashSet<_> = BrowserSection::ALL.iter().filter(|s| s.main()).flat_map(|s| s.engines()).collect();
        assert!((12..=15).contains(&main.len()), "12–15 at first sight");
        assert_eq!(BrowserEngine::Google.url(" café & té ", None).unwrap(), "https://www.google.com/search?q=caf%C3%A9+%26+t%C3%A9");
        assert_eq!(BrowserEngine::Searxng.url("a", Some("https://s.example.org/")).unwrap(), "https://s.example.org/search?q=a");
        assert_eq!(BrowserEngine::Searxng.url("a", Some("file:///x")), None);
    }
}
