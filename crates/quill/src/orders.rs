//! What is asked aloud of the phone or of the computer: the light, a call, an alarm, a message… Folio understands it by
//! itself, with no model and no network: Spanish and English, and the commonest orders in Catalan, Basque, Galician and
//! Brazilian Portuguese. What it does not know is a question for Quill: better that than something nobody asked for.

use folio_store::dateparse::{self, fold};

use crate::reach::Via;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    Torch { on: bool },
    Silent { on: bool },
    Vibrate,
    /// `steps`: up or down; 100 and -100 are all of it and nothing.
    Volume { steps: i32 },
    Media { what: MediaKey },
    /// Something in particular.
    Listen { what: String },
    /// `seconds` 0: nobody said how long.
    Timer { seconds: u32 },
    Alarm { hour: u32, minute: u32 },
    Call { who: String },
    /// `via`: only when it was said. Without `text`, nobody said what.
    Write { who: String, text: String, via: Option<Via> },
    Open { name: String },
    Go { place: String },
    Wifi,
    Bluetooth,
    Web { text: String },
    Task { line: String },
    Event { line: String },
    /// Of the computer.
    Power { what: PowerAct },
    /// Something to be done with what is in the clipboard: `ask`, as it was said.
    Copied { ask: String },
    /// What else was asked for in the same sentence, and is none of those: a question for Quill, after what was done.
    Rest { text: String },
    /// None of those: for Quill.
    Ask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKey {
    Play,
    Pause,
    Next,
    Previous,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerAct {
    Off,
    Restart,
    Sleep,
    Lock,
}

/// What is said of a message that waits to be sent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    /// Send it. Only when nothing else is said: a doubt never is.
    Yes,
    No,
    /// Another text.
    Text { text: String },
    /// Another way.
    By { via: Via },
    Other,
}

/// The words as they were said, without what goes around them and with it, and the same without capitals or accents.
#[derive(Clone)]
struct Said<'a> {
    words: Vec<&'a str>,
    raw: Vec<&'a str>,
    plain: Vec<String>,
}

fn plain(w: &str) -> String {
    fold(w).chars().filter(|c| *c != '·').map(|c| match c { 'ç' => 'c', '’' => '\'', c => c }).collect()
}

impl<'a> Said<'a> {
    fn new(s: &'a str) -> Said<'a> {
        let (raw, words): (Vec<&str>, Vec<&str>) = s.split_whitespace().map(|w| (w, w.trim_matches(|c: char| ",.;:¿?¡!\"«»“”…".contains(c)))).filter(|(_, w)| !w.is_empty()).unzip();
        Said { plain: words.iter().map(|w| plain(w)).collect(), words, raw }
    }

    fn cut(&mut self, from: usize, to: usize) {
        self.words.drain(from..to);
        self.raw.drain(from..to);
        self.plain.drain(from..to);
    }

    fn starts(&self, at: usize, p: &str) -> Option<usize> {
        let mut i = at;
        for w in p.split(' ') {
            if self.plain.get(i)? != w {
                return None;
            }
            i += 1;
        }
        Some(i)
    }

    /// Where what follows the longest of `all` starts.
    fn first(&self, all: &[&str]) -> Option<usize> {
        all.iter().filter_map(|p| self.starts(0, p)).max()
    }

    fn has(&self, p: &str) -> bool {
        (0..self.plain.len()).any(|i| self.starts(i, p).is_some())
    }

    fn any(&self, all: &[&str]) -> bool {
        all.iter().any(|p| self.has(p))
    }

    fn rest(&self, from: usize) -> String {
        self.words[from.min(self.words.len())..].join(" ")
    }

    /// The same with its commas and its questions, for somebody else to read.
    fn text(&self, from: usize) -> String {
        self.raw[from.min(self.raw.len())..].join(" ").trim_matches(|c: char| ",;:\"«»“” ".contains(c)).trim_end_matches('.').to_string()
    }

    /// The same, as a question of its own.
    fn question(&self) -> String {
        let s = self.text(0);
        let at = s.find(char::is_alphanumeric).unwrap_or(0);
        let (before, from) = s.split_at(at);
        let mut c = from.chars();
        before.chars().chain(c.next().into_iter().flat_map(char::to_uppercase)).chain(c).collect()
    }

    fn part(&self, from: usize, to: usize) -> Said<'a> {
        Said { words: self.words[from..to].to_vec(), raw: self.raw[from..to].to_vec(), plain: self.plain[from..to].to_vec() }
    }
}

const HELLO: &[&str] = &[
    "oye quill", "hola quill", "hey quill", "ok quill", "quill", "por favor", "puedes", "podrias", "me puedes", "me podrias", "quiero que", "quiero", "necesito que", "please", "can you", "could you", "would you",
    "i want you to", "oye", "hey",
];
const ON: &[&str] = &["enciende", "enciendeme", "encender", "encienda", "prende", "prender", "activa", "activar", "pon", "ponme", "poner", "conecta", "conectar", "turn on", "turn", "switch on", "switch", "enable", "put", "encen", "encendre", "posa", "posa'm", "acende", "acender", "liga", "ligar", "piztu"];
const OFF: &[&str] = &["apaga", "apagame", "apagar", "apague", "quita", "quitar", "quitame", "desactiva", "desactivar", "desconecta", "desconectar", "turn off", "switch off", "disable", "desliga", "desligar", "itzali"];

/// How many a word says.
fn number(w: &str) -> Option<u32> {
    if let Ok(n) = w.parse() {
        return Some(n);
    }
    const SMALL: [(&str, &str); 30] = [
        ("cero", "zero"), ("uno", "one"), ("dos", "two"), ("tres", "three"), ("cuatro", "four"), ("cinco", "five"), ("seis", "six"), ("siete", "seven"), ("ocho", "eight"), ("nueve", "nine"), ("diez", "ten"),
        ("once", "eleven"), ("doce", "twelve"), ("trece", "thirteen"), ("catorce", "fourteen"), ("quince", "fifteen"), ("dieciseis", "sixteen"), ("diecisiete", "seventeen"), ("dieciocho", "eighteen"),
        ("diecinueve", "nineteen"), ("veinte", "twenty"), ("veintiuno", ""), ("veintidos", ""), ("veintitres", ""), ("veinticuatro", ""), ("veinticinco", ""), ("veintiseis", ""), ("veintisiete", ""), ("veintiocho", ""),
        ("veintinueve", ""),
    ];
    const TENS: [(&str, &str); 7] = [("treinta", "thirty"), ("cuarenta", "forty"), ("cincuenta", "fifty"), ("sesenta", "sixty"), ("setenta", "seventy"), ("ochenta", "eighty"), ("noventa", "ninety")];
    if matches!(w, "un" | "una" | "a" | "an") {
        return Some(1);
    }
    let of = |all: &[(&str, &str)]| all.iter().position(|(es, en)| w == *es || (!en.is_empty() && w == *en)).map(|i| i as u32);
    of(&SMALL).or_else(|| of(&TENS).map(|i| 30 + i * 10)).or_else(|| w.split_once('-').and_then(|(a, b)| Some(number(a)? + number(b)?)))
}

/// The number that starts at `i` («cuarenta y cinco», «twenty five») and where it ends.
fn number_at(p: &[String], i: usize) -> Option<(u32, usize)> {
    let n = number(p.get(i)?)?;
    if n >= 20 && n % 10 == 0 && p[i].parse::<u32>().is_err() {
        let j = if p.get(i + 1).is_some_and(|w| w == "y") { i + 2 } else { i + 1 };
        if let Some(u) = p.get(j).and_then(|w| number(w)).filter(|u| (1..10).contains(u) && !matches!(p[j].as_str(), "un" | "una" | "a" | "an")) {
            return Some((n + u, j + 1));
        }
    }
    Some((n, i + 1))
}

fn unit(w: &str) -> Option<u32> {
    match w {
        "segundo" | "segundos" | "second" | "seconds" | "segon" | "segons" => Some(1),
        "minuto" | "minutos" | "minute" | "minutes" | "min" | "minut" | "minuts" => Some(60),
        "hora" | "horas" | "hour" | "hours" | "hores" => Some(3600),
        _ => None,
    }
}

/// How long is said, in seconds; 0 if it is not.
fn long(p: &[String]) -> u32 {
    let (mut all, mut last, mut i) = (0, 0, 0);
    while i < p.len() {
        let half = matches!(p[i].as_str(), "media" | "medio" | "half");
        if half {
            // «media hora», «half an hour»; after an hour or a minute, half of it more.
            let j = i + 1 + usize::from(p.get(i + 1).is_some_and(|w| w == "an" || w == "a"));
            if let Some(u) = p.get(j).and_then(|w| unit(w)) {
                all += u / 2;
                i = j + 1;
                continue;
            }
            all += last / 2;
        } else if p[i] == "cuarto" {
            // «un cuarto de hora», «una hora y cuarto»
            all += 900;
        } else if let Some((n, j)) = number_at(p, i) {
            if let Some(u) = p.get(j).and_then(|w| unit(w)) {
                all += n.min(100_000) * u;
                last = u;
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    all.min(86_400)
}

/// The hours as they are said become figures («mañana a las diez y media de la noche»: «mañana a las 22:30»), which is
/// how the line of a task is read, and it starts with a capital.
fn figures(s: &str) -> String {
    let words: Vec<&str> = s.split_whitespace().collect();
    let p: Vec<String> = words.iter().map(|w| fold(w.trim_matches(|c: char| ",.;¿?¡!".contains(c)))).collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < p.len() {
        let es = matches!(p[i].as_str(), "las" | "la") && i > 0 && matches!(p[i - 1].as_str(), "a" | "para" | "sobre");
        let en = p[i] == "at";
        let time = (es || en).then(|| number_at(&p, i + 1)).flatten().filter(|(h, _)| *h < 24 && !matches!(p[i + 1].as_str(), "a" | "an"));
        let Some((mut h, mut j)) = time else {
            out.push(words[i].into());
            i += 1;
            continue;
        };
        let mut m = 0;
        let next = |j: usize| p.get(j).map(String::as_str);
        if es {
            if let (Some(k @ ("y" | "menos")), Some(what)) = (next(j), next(j + 1)) {
                let n = match what {
                    "media" => Some((30, j + 2)),
                    "cuarto" => Some((15, j + 2)),
                    _ => number_at(&p, j + 1).filter(|(n, _)| *n < 60),
                };
                if let Some((n, to)) = n {
                    // «a las diez y dos amigos» is not a time: only what is said of one.
                    if n % 5 == 0 {
                        (m, j) = (n, to);
                        if k == "menos" {
                            h = (h + 23) % 24;
                            m = (60 - n) % 60;
                        }
                    }
                }
            } else if let Some((n, to)) = number_at(&p, j).filter(|(n, _)| *n < 60 && n % 5 == 0 && *n > 0) {
                (m, j) = (n, to);
            }
        } else if let Some((n, to)) = number_at(&p, j).filter(|(n, _)| *n < 60 && *n >= 10) {
            (m, j) = (n, to);
        }
        if next(j).is_some_and(|w| matches!(w, "o'clock" | "horas" | "h")) {
            j += 1;
        }
        // «a las 10:30» is one word already, and is left as it is.
        let part = match (next(j), next(j + 1), next(j + 2)) {
            (Some("de" | "por"), Some("la"), Some(w @ ("manana" | "tarde" | "noche" | "madrugada"))) => Some((matches!(w, "tarde" | "noche"), 3)),
            (Some("in"), Some("the"), Some(w @ ("morning" | "afternoon" | "evening"))) => Some((w != "morning", 3)),
            (Some("at"), Some("night"), _) => Some((true, 2)),
            (Some(w @ ("am" | "pm" | "a.m" | "p.m")), _, _) => Some((w.starts_with('p'), 1)),
            _ => None,
        };
        if let Some((late, n)) = part {
            j += n;
            if late && h < 12 {
                h += 12;
            } else if !late && h == 12 {
                h = 0;
            }
        }
        out.push(words[i].into());
        out.push(format!("{h}:{m:02}"));
        i = j;
    }
    let s = out.join(" ");
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// The applications a message goes by, as they are said.
const APPS: &[(&str, Via)] = &[
    ("whatsapp", Via::WhatsApp), ("whatsap", Via::WhatsApp), ("whats app", Via::WhatsApp), ("whats", Via::WhatsApp), ("wasap", Via::WhatsApp), ("wasapp", Via::WhatsApp), ("guasap", Via::WhatsApp), ("telegram", Via::Telegram),
    ("sms", Via::Sms), ("mensaje de texto", Via::Sms), ("text message", Via::Sms), ("missatge de text", Via::Sms), ("mensaxe de texto", Via::Sms), ("mensagem de texto", Via::Sms),
];
const BY: &[&str] = &["por", "por el", "con", "via", "by", "over", "through", "on", "using", "per", "amb", "pelo", "polo"];
const MESSAGE: &[&str] = &["mensaje", "mensajito", "message", "text", "missatge", "mensaxe", "mensagem"];
const A: &[&str] = &["un", "una", "unha", "um", "uma", "a", "an", "el", "o"];
/// What is said between whom it is for and what they are told. `que` alone is one too.
const SAYS: &[&str] = &[
    "que diga que", "que diga", "que ponga que", "que ponga", "diciendole que", "diciendole", "diciendo que", "diciendo", "y dile que", "y di que", "saying that", "saying", "that says that", "that says", "and say that", "and say",
    "and tell them that", "and tell them", "dient que", "dient-li que", "dicindo que", "dizendo que", "que digui que", "e diz que",
];
const THAT: &[&str] = &["que", "de que", "that"];

/// Where the longest of `all` that starts at `i` ends.
fn longest(s: &Said<'_>, i: usize, all: &[&str]) -> Option<usize> {
    all.iter().filter_map(|p| s.starts(i, p)).max()
}

/// The application named at `i`, and where its name ends.
fn app(s: &Said<'_>, i: usize) -> Option<(Via, usize)> {
    APPS.iter().filter_map(|(p, v)| Some((*v, s.starts(i, p)?))).max_by_key(|(_, j)| *j)
}

/// «por WhatsApp».
fn by(s: &Said<'_>, i: usize) -> Option<(Via, usize)> {
    BY.iter().filter_map(|p| app(s, s.starts(i, p)?)).max_by_key(|(_, j)| *j)
}

/// «un mensaje de WhatsApp», «un SMS», «a message»: by what, if it is said, and where it ends.
fn message(s: &Said<'_>, i: usize) -> Option<(Option<Via>, usize)> {
    let i = longest(s, i, A).unwrap_or(i);
    if let Some((v, j)) = app(s, i) {
        return Some((Some(v), longest(s, j, MESSAGE).unwrap_or(j)));
    }
    let j = longest(s, i, MESSAGE)?;
    let of = longest(s, j, &["de", "per", "por"]).and_then(|k| app(s, k));
    Some(of.map_or((None, j), |(v, k)| (Some(v), k)))
}

/// Something to be told to somebody.
fn write(s: &Said<'_>) -> Option<Order> {
    const SEND: &[&str] = &["envia", "enviale", "enviar", "enviarle", "manda", "mandale", "mandar", "mandarle", "send", "envia-li", "envialle", "mandalle", "envie", "mande"];
    const WRITE: &[&str] = &["escribe", "escribele", "escribir", "escribirle", "write", "escriu", "escriu-li", "escribelle", "escreve", "escreva", "escrever"];
    const TELL: &[&str] = &["dile", "decirle", "digale", "avisa", "avisale", "avisar", "tell", "text", "message", "whatsapp", "digues", "digue-li", "digues-li", "dille", "diga", "diz", "avise"];
    /// They do not say whom it is for, or it is not for a person.
    const NOBODY: &[&str] = &[
        "me", "us", "him", "her", "them", "it", "mi", "nos", "ella", "ellos", "ellas", "mano", "maquina", "continuacion", "final", "principio", "pie", "margen", "pagina", "nota", "notas", "libreta", "lista", "diario", "page", "notebook",
        "note", "notes", "list", "top", "bottom", "end", "un", "una", "an", "um", "uma", "unha", "sobre", "about", "hoy", "manana", "luego", "today", "tomorrow", "todo", "quill", "folio",
    ];
    let (send, tell) = (s.first(SEND), s.first(TELL));
    let n = send.or(tell).or_else(|| s.first(WRITE))?;
    let end = s.plain.len();
    // Where whom it is for ends, and where what they are told starts.
    let mut at = (n..end).find_map(|i| {
        let says = if tell.is_some() { None } else { longest(s, i, SAYS) };
        if let Some(j) = says.or_else(|| longest(s, i, THAT)) {
            return Some((i, j));
        }
        s.raw[i].ends_with(':').then_some((i + 1, i + 1))
    });
    if at.is_none() && tell.is_some() {
        // «Tell Ann I'm late».
        at = (n + 1..end).find(|i| matches!(s.plain[*i].as_str(), "i" | "i'm" | "i'll" | "i've" | "we" | "we're" | "we'll" | "we've")).map(|i| (i, i));
    }
    let (to, from) = at.unwrap_or((end, end));
    let mut head = s.part(n, to);
    let (mut via, mut named) = (None, false);
    let mut i = 0;
    while i < head.plain.len() {
        if let Some((v, j)) = by(&head, i).map(|(v, j)| (Some(v), j)).or_else(|| message(&head, i)) {
            (via, named) = (via.or(v), true);
            head.cut(i, j);
        } else {
            i += 1;
        }
    }
    let to = longest(&head, 0, &["a", "al", "para", "pra", "pro", "ao", "to", "for", "a en"]);
    if to.is_none() && !["send", "write", "tell", "text", "message", "whatsapp"].iter().any(|w| s.first(&[w]).is_some()) {
        return None;
    }
    let at_all = to.unwrap_or(0);
    let from_who = longest(&head, at_all, &["el", "la", "los", "las", "the", "my", "mi", "mis", "a", "o", "os", "as", "en", "meu", "minha"]).unwrap_or(at_all);
    let who = head.part(from_who.min(head.plain.len()), head.plain.len());
    // Said without a text, what is said after it is not of the name.
    let who = if from == end { unthanked(&who) } else { who };
    let mut name = who.words.join(" ");
    if let Some(p) = who.plain.first().filter(|p| p.len() > 2 && p.starts_with("l'")) {
        // «a l'Anna»
        name = name.chars().skip(p.chars().take(2).count()).collect();
    }
    let hour = number(who.plain.first()?).is_some_and(|n| n < 25);
    if name.is_empty() || who.plain.len() > 6 || hour || who.plain.iter().any(|w| NOBODY.contains(&w.as_str())) || (send.is_some() && !named) {
        return None;
    }
    // «Dile a Ana que llego tarde por WhatsApp», but not «que le mando las fotos por WhatsApp».
    let mut body = s.part(from, end);
    let last = (1..body.plain.len()).find_map(|i| by(&body, i).filter(|(_, j)| *j == body.plain.len()).map(|(v, _)| (i, v)));
    const SENDING: &[&str] = &["mand", "envi", "pas", "escrib", "escriv", "llam", "habl", "send", "sent", "writ", "call", "talk", "text", "truc", "lig", "fal", "respon", "contest", "answer", "repl"];
    if let Some((i, v)) = last.filter(|(i, _)| via.is_none() && !body.plain[..*i].iter().any(|w| SENDING.iter().any(|p| w.starts_with(p)))) {
        via = Some(v);
        body.cut(i, body.plain.len());
    }
    let text = body.text(0);
    if text.is_empty() && (tell.is_some() || (!named && who.plain.len() > 3)) {
        return None;
    }
    Some(Order::Write { who: name, text, via })
}

fn power(s: &Said<'_>) -> Option<PowerAct> {
    const OFF: &[&str] = &["apaga", "apagar", "shut down", "turn off", "switch off", "power off", "desliga", "desligar", "itzali"];
    const RESTART: &[&str] = &["reinicia", "reiniciar", "restart", "reboot", "berrabiarazi"];
    const SLEEP: &[&str] = &["suspende", "suspender", "suspen"];
    const LOCK: &[&str] = &["bloquea", "bloquear", "lock", "bloqueja", "bloqueia", "blokeatu"];
    const ONE: &[&str] = &[
        "ordenador", "el ordenador", "o ordenador", "mi ordenador", "este ordenador", "equipo", "el equipo", "este equipo", "pc", "el pc", "mi pc", "o pc", "computador", "el computador", "o computador", "la computadora", "computadora",
        "el portatil", "portatil", "the computer", "my computer", "this computer", "computer", "the pc", "my pc", "the laptop", "my laptop", "el mac", "the mac", "l'ordinador", "el portatil", "ordenagailua",
    ];
    let whole = |n: usize, all: &[&str]| longest(s, n, all).is_some_and(|j| j == s.plain.len() || (j + 1 == s.plain.len() && matches!(s.plain[j].as_str(), "ya" | "ahora" | "now" | "ara" | "agora" | "orain")));
    for (all, what) in [(OFF, PowerAct::Off), (RESTART, PowerAct::Restart), (SLEEP, PowerAct::Sleep), (LOCK, PowerAct::Lock)] {
        if s.first(all).is_some_and(|n| whole(n, ONE) || (what == PowerAct::Lock && whole(n, &["la pantalla", "the screen", "a pantalla", "pantaila", "a tela"]))) {
            return Some(what);
        }
    }
    let put = ["pon", "put"].iter().find_map(|p| s.starts(0, p)).and_then(|n| longest(s, n, ONE))?;
    (longest(s, put, &["en reposo", "en suspension", "a dormir", "to sleep"]) == Some(s.plain.len())).then_some(PowerAct::Sleep)
}

const COPIED: &[&str] = &[
    "lo que he copiado", "lo copiado", "el texto copiado", "lo que copie", "lo que acabo de copiar", "lo que tengo copiado", "el portapapeles", "del portapapeles", "what i copied", "what i just copied", "what i've copied",
    "what i have copied", "the copied text", "the clipboard", "my clipboard", "el que he copiat", "el porta-retalls", "del porta-retalls", "o que copiei", "o portapapeis", "do portapapeis", "a area de transferencia",
];

/// Without its article: «la cámara», «the camera».
fn bare(s: &Said<'_>, from: usize) -> String {
    let from = s.starts(from, "la aplicacion de").or_else(|| s.starts(from, "la aplicacion")).or_else(|| s.starts(from, "la app de")).or_else(|| s.starts(from, "la app")).unwrap_or(from);
    let from = ["el", "la", "los", "las", "the", "my", "mi", "o", "os"].iter().find_map(|a| s.starts(from, a)).unwrap_or(from);
    s.rest(from)
}

fn greeted(said: &str) -> Said<'_> {
    let mut s = Said::new(said);
    while let Some(n) = s.first(HELLO).filter(|n| *n > 0) {
        s.cut(0, n);
    }
    s
}

/// Without «por favor» at its end.
fn unthanked<'a>(s: &Said<'a>) -> Said<'a> {
    let mut s = s.clone();
    for end in ["por favor", "please", "gracias", "thanks", "si us plau", "mesedez"] {
        let (n, k) = (s.plain.len(), end.split(' ').count());
        if n > k && s.starts(n - k, end).is_some() {
            s.cut(n - k, n);
        }
    }
    s
}

/// What is asked for.
pub fn order(said: &str) -> Order {
    known(&greeted(said)).unwrap_or(Order::Ask)
}

/// The same when more than one thing may be asked for: «pon el móvil en silencio y una alarma a las siete». It is parted
/// only when what is before is an order; what comes after one and is not is [`Order::Rest`], the last. Never empty.
pub fn orders(said: &str) -> Vec<Order> {
    let Some(all) = parts(&greeted(said), 6) else { return vec![Order::Ask] };
    let (rest, mut all): (Vec<_>, Vec<_>) = all.into_iter().partition(|o| matches!(o, Order::Rest { .. }));
    if rest.is_empty() {
        return all;
    }
    // What leaves the window would leave the question unanswered: then all of it is one.
    if !all.iter().all(at_once) {
        return vec![Order::Ask];
    }
    let text = rest.into_iter().filter_map(|o| if let Order::Rest { text } = o { Some(text) } else { None }).collect::<Vec<_>>().join(". ");
    all.push(Order::Rest { text });
    all
}

fn parts(s: &Said<'_>, most: usize) -> Option<Vec<Order>> {
    let whole = known(s);
    // What is told or written down goes on until the end.
    if matches!(whole, Some(Order::Write { .. } | Order::Task { .. } | Order::Event { .. } | Order::Copied { .. })) || most < 2 {
        return whole.map(|o| vec![o]);
    }
    // The first cut after which nothing was understood: its order, and where the rest starts.
    let mut lost: Option<(Order, usize)> = None;
    for i in 0..s.plain.len().saturating_sub(1) {
        // «… y …», or after a comma or the end of a sentence.
        let word = i > 0 && AND.contains(&s.plain[i].as_str());
        if !word && !s.raw[i].ends_with([',', ';', '.', '?', '!', '…']) {
            continue;
        }
        let end = if word { i } else { i + 1 };
        let left = s.part(0, end);
        let Some(done) = known(&left) else { continue };
        let right = asked(s.part(i + 1, s.plain.len()));
        let Some(first) = right.plain.first() else { return Some(vec![done]) };
        // «Una hora y diez minutos», «las siete y media»: it is still how long, or when.
        let some = !matches!(first.as_str(), "un" | "una" | "a" | "an") || right.plain.get(1).is_some_and(|w| unit(w).is_some());
        if matches!(done, Order::Timer { .. } | Order::Alarm { .. }) && ((some && number(first).is_some()) || matches!(first.as_str(), "media" | "medio" | "cuarto" | "half")) || (!word && done == (Order::Timer { seconds: 0 })) {
            continue;
        }
        let same = || Some(vec![same_verb(s, &done, &right)?]);
        if let Some(rest) = parts(&right, most - 1).or_else(same) {
            let lost = lost.filter(|(o, _)| *o == done).map(|(_, from)| Order::Rest { text: asked(s.part(from, end)).question() });
            return Some(std::iter::once(done).chain(lost).chain(rest).collect());
        }
        // Not when it may be one thing («música y velas en la lista») or why («…, que no veo»).
        let why = !word && (right.plain.len() < 2 || WHY.contains(&first.as_str())) && !right.raw.iter().any(|w| w.contains(['?', '¿']) && w.len() > 1);
        let one = whole.is_none() && (left.plain.len() < 2 || right.any(NOTES));
        if lost.is_none() && !why && !one && whole.as_ref().is_none_or(|w| *w == done) {
            lost = Some((done, i + 1));
        }
    }
    match lost {
        Some((o, from)) => Some(vec![o, Order::Rest { text: asked(s.part(from, s.plain.len())).question() }]),
        None => whole.map(|o| vec![o]),
    }
}

const AND: &[&str] = &["y", "e", "and", "i", "eta"];
const WHY: &[&str] = &["que", "porque", "pues", "asi", "because", "so", "perque"];
const NOTES: &[&str] = &["lista", "pagina", "nota", "notas", "libreta", "tablero", "list", "page", "note", "notes", "notebook", "board", "llista", "zerrenda", "orria"];

/// What does not end anything: more can be done after it.
fn at_once(o: &Order) -> bool {
    matches!(o, Order::Torch { .. } | Order::Silent { .. } | Order::Vibrate | Order::Volume { .. } | Order::Media { .. } | Order::Alarm { .. }) || matches!(o, Order::Timer { seconds } if *seconds > 0)
}

/// Without what joins it to what came before, nor what is only said: «y luego», «por favor», «ya está».
fn asked(mut s: Said<'_>) -> Said<'_> {
    const JOINS: &[&str] = &["luego", "despues", "tambien", "ademas", "then", "also", "despres", "tambe", "depois", "tamen", "tambem", "gero"];
    const SAID: &[&str] = &["gracias", "muchas gracias", "thanks", "thank you", "gracies", "moltes gracies", "grazas", "obrigado", "obrigada", "eskerrik asko", "si us plau", "mesedez", "ya", "ya esta", "nada mas", "eso es todo", "that's it", "that's all", "anda", "venga", "vale", "ok"];
    loop {
        let n = [HELLO, AND, JOINS].iter().filter_map(|all| s.first(all)).max().or_else(|| s.first(SAID).filter(|n| *n == s.plain.len()));
        match n.filter(|n| *n > 0) {
            Some(n) => s.cut(0, n),
            None => return s,
        }
    }
}

/// «… y una alarma a las siete», with the verb of what came before.
fn same_verb(s: &Said<'_>, left: &Order, right: &Said<'_>) -> Option<Order> {
    let one = match left {
        Order::Alarm { .. } => "una alarma",
        Order::Timer { .. } => "un temporizador",
        Order::Torch { .. } | Order::Silent { .. } | Order::Vibrate | Order::Volume { .. } | Order::Media { .. } | Order::Wifi | Order::Bluetooth => "",
        _ => return None,
    };
    let verb = s.plain.first().filter(|v| ON.contains(&v.as_str()) || OFF.contains(&v.as_str()))?;
    let rest = match longest(right, 0, &["otra", "otro"]) {
        Some(n) if !one.is_empty() => format!("{one} {}", right.rest(n)),
        Some(_) => return None,
        None => right.rest(0),
    };
    // Only what the verb goes with: not a note, nor a name that was left alone.
    known(&Said::new(&format!("{verb} {rest}"))).filter(|o| matches!(o, Order::Torch { .. } | Order::Silent { .. } | Order::Vibrate | Order::Volume { .. } | Order::Media { .. } | Order::Wifi | Order::Bluetooth | Order::Alarm { .. } | Order::Timer { .. }))
}

/// What is answered to a message that waits: whether it goes, how it changes, by what.
pub fn reply(said: &str) -> Reply {
    const YES: &[&str] = &[
        "si", "vale", "ok", "okay", "okey", "claro", "claro que si", "por supuesto", "adelante", "dale", "perfecto", "de acuerdo", "correcto", "esta bien", "asi esta bien", "envialo", "enviaselo", "enviala", "envia", "mandalo", "mandaselo",
        "mandala", "manda", "hazlo", "puedes enviarlo", "puedes mandarlo", "yes", "yeah", "yep", "sure", "of course", "go ahead", "send", "send it", "do it", "that's fine", "d'acord", "endavant", "envia'l", "envia-ho", "envia-la", "bai",
        "bidali", "ados", "noski", "bai noski", "enviao", "mandao", "de acordo", "sim", "envie", "mande", "pode enviar", "pode mandar", "esta bem",
    ];
    const NO: &[&str] = &[
        "no", "nop", "claro que no", "mejor no", "ahora no", "todavia no", "aun no", "dejalo", "dejalo estar", "dejala", "cancela", "cancelalo", "cancelar", "olvidalo", "no lo envies", "no lo mandes", "no envies nada", "nope", "not now",
        "don't", "don't send it", "do not send it", "cancel", "cancel it", "forget it", "leave it", "never mind", "nevermind", "deixa-ho", "deixa-ho estar", "no l'enviis", "no ho enviis", "cancella", "millor no", "ez", "ez bidali", "utzi",
        "ezeztatu", "non", "deixao", "non o envies", "mellor non", "nao", "nao envie", "nao mande", "deixa", "deixa pra la", "cancele", "melhor nao",
    ];
    /// They say nothing by themselves.
    const BESIDES: &[&str] = &["por favor", "please", "gracias", "thanks", "thank you", "quill", "ya", "now", "entonces", "pues", "si us plau", "gracies", "mesedez", "obrigado", "obrigada", "grazas"];
    const RATHER: &[&str] = &["mejor", "no", "si", "no mejor", "vale", "vale pero", "espera", "no espera", "actually", "no actually", "instead", "millor", "mellor", "melhor", "hobe"];
    const SAY: &[&str] = &[
        "dile que", "dile", "di que", "ponle que", "pon que", "escribe que", "que diga que", "que diga", "que ponga que", "que ponga", "cambia el texto a", "cambia el texto por", "cambia el mensaje a", "cambia el mensaje por", "cambialo a",
        "cambialo por", "tell him that", "tell him", "tell her that", "tell her", "tell them that", "tell them", "say that", "say", "make it say", "change it to", "change the text to", "change the message to", "digues-li que", "digue-li que",
        "canvia el text a", "canvia el text per", "dille que", "cambia o texto a", "cambia o texto por", "diga que", "diz que", "diga a ele que", "diga a ela que", "diga-lhe que", "muda o texto para", "mude o texto para", "troca o texto por",
    ];
    let mut s = Said::new(said);
    while let Some(n) = s.first(&["oye quill", "hey quill", "ok quill", "oye", "hey"]).filter(|n| *n > 0 && *n < s.plain.len()) {
        s.cut(0, n);
    }
    let rather = s.first(RATHER);
    for i in [Some(0), rather].into_iter().flatten() {
        if let Some(j) = longest(&s, i, SAY) {
            let text = s.text(j);
            let mut c = text.chars();
            return c.next().map_or(Reply::Other, |f| Reply::Text { text: f.to_uppercase().chain(c).collect() });
        }
    }
    let s = unthanked(&s);
    // «mejor por WhatsApp», «envíaselo por SMS», «Telegram»
    for i in [Some(0), rather, s.first(&["envialo", "enviaselo", "mandalo", "mandaselo", "hazlo", "send it", "envia'l", "envia-ho", "enviao", "envia", "envie", "manda"])].into_iter().flatten() {
        if let Some((via, j)) = by(&s, i).or_else(|| app(&s, i))
            && (j == s.plain.len() || longest(&s, j, &["mejor", "instead", "millor", "mellor", "melhor", "hobe"]) == Some(s.plain.len()))
        {
            return Reply::By { via };
        }
    }
    if said.contains('?') {
        return Reply::Other;
    }
    let (mut yes, mut no, mut i) = (false, false, 0);
    while i < s.plain.len() {
        let of = |all: &[&str]| longest(&s, i, all).unwrap_or(0);
        let (y, n, b) = (of(YES), of(NO), of(BESIDES));
        let j = y.max(n).max(b);
        if j == 0 {
            return Reply::Other;
        }
        if j == n {
            no = true;
        } else if j == y {
            yes = true;
        }
        i = j;
    }
    match (yes, no) {
        (true, false) => Reply::Yes,
        (false, true) => Reply::No,
        _ => Reply::Other,
    }
}

fn known(full: &Said<'_>) -> Option<Order> {
    let s = &unthanked(full);
    let short = s.plain.len() <= 8;
    let off = s.first(OFF).is_some() || (s.first(&["turn", "switch"]).is_some() && s.has("off"));
    let on = !off && s.first(ON).is_some();
    let filled = |s: String| Some(s).filter(|s| !s.is_empty());

    // What is to be written down goes before: «recuérdame encender la linterna».
    if let Some(n) = s.first(&["recuerdame que tengo que", "recuerdame que", "recuerdame", "recordarme que", "recordarme", "acuerdame de", "remind me to", "remind me that", "remind me", "no me dejes olvidar"]) {
        return Some(Order::Task { line: figures(&filled(s.rest(n))?) });
    }
    const PUT: &[&str] = &["anade", "anademe", "anadir", "crea", "creame", "crear", "pon", "ponme", "poner", "apunta", "apuntame", "apuntar", "anota", "anotame", "anotar", "agrega", "agregar", "agenda", "add", "create", "put", "schedule", "make", "write down"];
    if let Some(n) = s.first(PUT) {
        for w in ["en el calendario", "al calendario", "en mi calendario", "a mi calendario", "en la agenda", "a la agenda", "to my calendar", "to the calendar", "on my calendar", "in my calendar"] {
            if let Some((i, j)) = (n..s.plain.len()).find_map(|i| s.starts(i, w).map(|j| (i, j))) {
                let line = [s.words[n..i].join(" "), s.rest(j)].join(" ");
                return Some(Order::Event { line: figures(&filled(line.trim().into())?) });
            }
        }
        for w in ["un evento de", "un evento", "evento", "una cita con", "una cita", "cita", "an event", "event", "an appointment"] {
            if let Some(j) = s.starts(n, w) {
                // Whom it is with stays in its name.
                let j = if w == "una cita con" { n + 1 } else { j };
                return Some(Order::Event { line: figures(&filled(s.rest(j))?) });
            }
        }
        for w in ["una tarea para", "una tarea de", "una tarea", "la tarea de", "la tarea", "tarea", "a task to", "a task", "task", "un recordatorio para", "un recordatorio de", "a reminder to"] {
            if let Some(j) = s.starts(n, w) {
                return Some(Order::Task { line: figures(&filled(s.rest(j))?) });
            }
        }
        if s.first(&["apunta", "apuntame", "apuntar", "anota", "anotame", "anotar", "write down"]).is_some() {
            return Some(Order::Task { line: figures(&filled(s.rest(s.starts(n, "que").unwrap_or(n)))?) });
        }
        if s.first(&["agenda", "schedule"]).is_some() {
            return Some(Order::Event { line: figures(&filled(s.rest(n))?) });
        }
    }

    if let Some(n) = s.first(&["llama a", "llama al", "llamar a", "llamar al", "llamame a", "telefonea a", "call", "phone", "ring", "truca a", "truca al", "trucar a", "chama a", "chama ao", "liga para", "liga para a", "ligar para", "ligar para a", "liga pra", "telefona a"]) {
        return Some(Order::Call { who: filled(bare(s, n))? });
    }
    // (whole: «gracias» may be what is to be told)
    if let Some(w) = write(full) {
        return Some(w);
    }
    if let Some(what) = power(s) {
        return Some(Order::Power { what });
    }
    if s.any(COPIED) && s.first(&["borra", "borrar", "vacia", "vaciar", "limpia", "clear", "empty", "delete", "esborra", "apaga"]).is_none() {
        return Some(Order::Copied { ask: full.raw.join(" ") });
    }

    if s.any(&["temporizador", "cuenta atras", "timer", "temporitzador", "tenporizadorea"]) && s.first(&["que", "cuanto", "how", "what", "is", "hay"]).is_none() {
        return Some(Order::Timer { seconds: long(&s.plain) });
    }
    let wake = s.first(&["despiertame", "despertarme", "wake me up", "wake me"]).is_some();
    if wake || (s.plain.len() <= 12 && s.any(&["alarma", "despertador", "alarm"]) && (on || s.first(PUT).is_some() || s.first(&["alarma", "alarm", "set"]).is_some())) {
        let line = figures(&s.words.join(" "));
        // The day does not matter: a clock takes the next time it is that hour.
        if let Some((hour, minute)) = dateparse::parse(&line, 20_000, &[]).time {
            return Some(Order::Alarm { hour, minute });
        }
        let n = long(&s.plain);
        return (n > 0).then_some(Order::Timer { seconds: n });
    }

    if short && (on || off) {
        if s.any(&["linterna", "flashlight", "torch", "llanterna", "lanterna"]) {
            return Some(Order::Torch { on });
        }
        if s.any(&["wifi", "wi-fi", "datos moviles", "mobile data"]) {
            return Some(Order::Wifi);
        }
        if s.has("bluetooth") {
            return Some(Order::Bluetooth);
        }
        if s.any(&["vibracion", "vibrar", "vibrate"]) {
            return on.then_some(Order::Vibrate);
        }
        if s.any(&["silencio", "no molestar", "silent", "silent mode", "do not disturb", "silenci", "silencioso", "no molestis", "nao perturbe", "nao perturbar"]) {
            return Some(Order::Silent { on });
        }
        if s.any(&["sonido", "sound"]) {
            return Some(Order::Silent { on: !on });
        }
    }
    if short && (s.first(&["silencia", "silenciar", "silence", "mute", "silenciar", "isilarazi"]).is_some() || s.first(&["modo silencio", "silent mode", "no molestar"]) == Some(s.plain.len())) {
        return Some(Order::Silent { on: true });
    }
    if short && s.any(&["volumen", "volume", "volum", "bolumena"]) {
        if s.any(&["maximo", "a tope", "max", "maximum", "all the way up"]) {
            return Some(Order::Volume { steps: 100 });
        }
        if s.any(&["sube", "subir", "subeme", "up", "raise", "mas", "puja", "apuja", "sobe", "aumenta", "igo"]) {
            return Some(Order::Volume { steps: 3 });
        }
        if s.any(&["quita", "quitar", "minimo"]) {
            return Some(Order::Volume { steps: -100 });
        }
        if s.any(&["baja", "bajar", "bajame", "down", "lower", "menos", "baixa", "abaixa", "abaixar", "jaitsi"]) {
            return Some(Order::Volume { steps: -3 });
        }
    }
    let whole = |all: &[&str]| s.first(all) == Some(s.plain.len());
    if whole(&["pausa", "pausa la musica", "para la musica", "quita la musica", "pause", "pause the music", "stop the music", "deten la musica", "atura la musica", "pausa a musica", "para a musica", "gelditu musika"]) {
        return Some(Order::Media { what: MediaKey::Pause });
    }
    if whole(&["pon musica", "ponme musica", "pon la musica", "reanuda la musica", "sigue con la musica", "play", "play music", "play some music", "resume the music", "continue the music", "posa musica", "pon a musica", "toca musica", "poe musica", "jarri musika"]) {
        return Some(Order::Media { what: MediaKey::Play });
    }
    if whole(&["siguiente cancion", "la siguiente cancion", "pasa de cancion", "pasa la cancion", "siguiente", "cancion siguiente", "next song", "next", "skip", "skip this song", "seguent", "seguent canco", "la seguent canco", "canco seguent", "seguinte cancion", "proxima musica", "a proxima musica", "hurrengo abestia"]) {
        return Some(Order::Media { what: MediaKey::Next });
    }
    if whole(&["cancion anterior", "la cancion anterior", "anterior", "previous song", "previous", "last song", "canco anterior", "la canco anterior", "musica anterior", "a musica anterior", "aurreko abestia"]) {
        return Some(Order::Media { what: MediaKey::Previous });
    }
    if let Some(n) = s.first(&["pon musica de", "ponme musica de", "pon la cancion", "ponme la cancion", "pon una cancion de", "ponme una cancion de", "pon el disco", "pon la lista", "reproduce", "escuchar", "play"]) {
        return Some(Order::Listen { what: filled(s.rest(n))? });
    }
    if let Some(n) = s.first(&["llevame a", "llevame al", "como llego a", "como llego al", "como se va a", "como se va al", "navega a", "navega hasta", "navega al", "ruta a", "ruta hasta", "ruta al", "take me to", "navigate to", "directions to", "how do i get to", "com arribo a", "porta'm a", "como chego a", "como chego ao", "leva-me a", "leva-me ao", "levame a"]) {
        return Some(Order::Go { place: filled(s.rest(n))? });
    }
    if let Some(n) = s.first(&[
        "busca en google", "buscar en google", "buscame en google", "busca en internet", "buscar en internet", "buscame en internet", "busca en la web", "busca en la red", "search google for", "search the web for", "search the internet for",
        "google",
    ]) {
        return Some(Order::Web { text: filled(s.rest(n))? });
    }
    // «Busca recetas en Google».
    if let Some(n) = s.first(&["busca", "buscar", "buscame", "search for", "search"]) {
        for w in ["en google", "en internet", "en la web", "on google", "on the web", "on the internet"] {
            let k = w.split(' ').count();
            if s.plain.len() > n + k && s.starts(s.plain.len() - k, w).is_some() {
                return Some(Order::Web { text: s.words[n..s.plain.len() - k].join(" ") });
            }
        }
    }
    if let Some(n) = s.first(&["abre", "abreme", "abrir", "lanza", "open", "launch", "obre", "abra", "abrir", "ireki"]).filter(|_| short) {
        return Some(Order::Open { name: filled(bare(s, n))? });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn o(s: &str) -> Order {
        order(s)
    }
    fn task(s: &str) -> String {
        match o(s) {
            Order::Task { line } => line,
            e => panic!("{s}: {e:?}"),
        }
    }

    #[test]
    fn the_phone() {
        for s in ["Enciende la linterna", "Oye Quill, ¿puedes encender la linterna, por favor?", "Turn on the flashlight", "turn the torch on please"] {
            assert_eq!(o(s), Order::Torch { on: true }, "{s}");
        }
        for s in ["Apaga la linterna.", "Turn the flashlight off", "turn off the torch"] {
            assert_eq!(o(s), Order::Torch { on: false }, "{s}");
        }
        for s in ["Pon el móvil en silencio", "Silencia el teléfono", "Activa el modo no molestar", "put my phone on silent", "Turn on do not disturb"] {
            assert_eq!(o(s), Order::Silent { on: true }, "{s}");
        }
        for s in ["Quita el silencio", "Desactiva no molestar", "Pon el sonido", "turn off silent mode"] {
            assert_eq!(o(s), Order::Silent { on: false }, "{s}");
        }
        assert_eq!(o("Pon el móvil en vibración"), Order::Vibrate);
        assert_eq!(o("Sube el volumen"), Order::Volume { steps: 3 });
        assert_eq!(o("turn the volume down"), Order::Volume { steps: -3 });
        assert_eq!(o("Pon el volumen al máximo"), Order::Volume { steps: 100 });
        assert_eq!(o("Siguiente canción"), Order::Media { what: MediaKey::Next });
        assert_eq!(o("Pon música"), Order::Media { what: MediaKey::Play });
        assert_eq!(o("Pon música de Bach"), Order::Listen { what: "Bach".into() });
        assert_eq!(o("Apaga el wifi"), Order::Wifi);
        assert_eq!(o("Abre la cámara"), Order::Open { name: "cámara".into() });
        assert_eq!(o("Llévame a la Plaza Mayor"), Order::Go { place: "la Plaza Mayor".into() });
        assert_eq!(o("Busca en Google recetas de lentejas"), Order::Web { text: "recetas de lentejas".into() });
        assert_eq!(o("Busca recetas de lentejas en Google"), Order::Web { text: "recetas de lentejas".into() });
    }

    #[test]
    fn people() {
        assert_eq!(o("Llama a Marta"), Order::Call { who: "Marta".into() });
        assert_eq!(o("Call mum please"), Order::Call { who: "mum".into() });
        assert_eq!(o("Envía un mensaje a Marta Ruiz diciendo que llego tarde"), Order::Write { who: "Marta Ruiz".into(), text: "llego tarde".into(), via: None });
        assert_eq!(o("Mándale un WhatsApp a Luis"), Order::Write { who: "Luis".into(), text: "".into(), via: Some(Via::WhatsApp) });
        assert_eq!(o("Send a message to Ann saying I am on my way"), Order::Write { who: "Ann".into(), text: "I am on my way".into(), via: None });
    }

    #[test]
    fn the_clock() {
        for (s, n) in [
            ("Temporizador de diez minutos", 600), ("Pon un temporizador de una hora y media", 5400), ("Pon un temporizador de media hora", 1800), ("timer for twenty five minutes", 1500),
            ("Temporizador de un minuto y treinta segundos", 90), ("Temporizador de un cuarto de hora", 900), ("Temporizador de cuarenta y cinco minutos", 2700), ("set a timer for half an hour", 1800), ("Pon un temporizador", 0),
        ] {
            assert_eq!(o(s), Order::Timer { seconds: n }, "{s}");
        }
        for (s, hour, minute) in [
            ("Pon una alarma a las siete y media", 7, 30), ("Despiértame mañana a las 8", 8, 0), ("Alarma a las ocho menos cuarto", 7, 45), ("Pon una alarma a las 7:15", 7, 15), ("wake me up at six thirty", 6, 30),
            ("Pon una alarma a las nueve de la noche", 21, 0), ("set an alarm at 7 am", 7, 0),
        ] {
            assert_eq!(o(s), Order::Alarm { hour, minute }, "{s}");
        }
        assert_eq!(o("Despiértame en veinte minutos"), Order::Timer { seconds: 1200 });
    }

    #[test]
    fn what_is_written_down() {
        assert_eq!(task("Recuérdame llamar al taller mañana a las diez"), "Llamar al taller mañana a las 10:00");
        assert_eq!(task("Recuérdame encender la linterna"), "Encender la linterna");
        assert_eq!(task("Añade una tarea para comprar pan a las cinco y media de la tarde"), "Comprar pan a las 17:30");
        assert_eq!(task("Remind me to call the garage tomorrow at ten in the morning"), "Call the garage tomorrow at 10:00");
        assert_eq!(task("Apunta comprar dos barras de pan"), "Comprar dos barras de pan");
        let p = dateparse::parse("llamar al taller mañana a las 10:00", 20_000, &[]);
        assert_eq!((p.title.as_str(), p.due_day, p.time), ("llamar al taller", Some(20_001), Some((10, 0))));
        assert_eq!(o("Pon en el calendario cena con Marta el viernes a las nueve de la noche"), Order::Event { line: "Cena con Marta el viernes a las 21:00".into() });
        assert_eq!(o("Crea un evento reunión de padres mañana a las cinco"), Order::Event { line: "Reunión de padres mañana a las 5:00".into() });
        assert_eq!(o("Add dentist tomorrow at 4 pm to my calendar"), Order::Event { line: "Dentist tomorrow at 16:00".into() });
    }

    #[test]
    fn the_rest_is_for_quill() {
        for s in [
            "¿Qué decidimos ayer sobre el presupuesto del viaje?", "¿Dónde dejé la linterna?", "¿Qué tengo mañana en el calendario?", "Busca lo del viaje", "Resume la página del huerto", "¿Quién llama a la puerta en el cuento?",
            "What did we say about the alarm of the house?", "¿Cuánto cuesta el wifi?", "", "Quill", "Llama a",
        ] {
            assert_eq!(o(s), Order::Ask, "{s}");
        }
    }

    fn w(who: &str, text: &str, via: Option<Via>) -> Order {
        Order::Write { who: who.into(), text: text.into(), via }
    }

    #[test]
    fn messages() {
        for (s, order) in [
            ("Escribe a Ana que llego tarde", w("Ana", "llego tarde", None)),
            ("Quill, escríbele a mi madre que ya he llegado.", w("madre", "ya he llegado", None)),
            ("Dile a Ana que compre pan, leche y huevos", w("Ana", "compre pan, leche y huevos", None)),
            ("Dile a Ana que muchas gracias", w("Ana", "muchas gracias", None)),
            ("Mándale un WhatsApp a Luis: ya he llegado", w("Luis", "ya he llegado", Some(Via::WhatsApp))),
            ("Manda un SMS al taller diciendo que voy a las diez", w("taller", "voy a las diez", Some(Via::Sms))),
            ("Escribe a Ana por Telegram que llego tarde", w("Ana", "llego tarde", Some(Via::Telegram))),
            ("Mándale a Ana por WhatsApp que ya salgo", w("Ana", "ya salgo", Some(Via::WhatsApp))),
            ("Dile a Ana que llego tarde por WhatsApp", w("Ana", "llego tarde", Some(Via::WhatsApp))),
            ("Dile a Ana que le mando las fotos por WhatsApp", w("Ana", "le mando las fotos por WhatsApp", None)),
            ("Envía un mensaje de WhatsApp a Marta Ruiz que diga ¿vienes?", w("Marta Ruiz", "¿vienes?", Some(Via::WhatsApp))),
            ("Manda un mensaje de texto a Luis", w("Luis", "", Some(Via::Sms))),
            ("Escribe a Ana", w("Ana", "", None)),
            ("Escribe a Ana, por favor", w("Ana", "", None)),
            ("Tell Ana that I'm running late", w("Ana", "I'm running late", None)),
            ("Tell Ana I'm running late", w("Ana", "I'm running late", None)),
            ("Text my mum that dinner is ready", w("mum", "dinner is ready", None)),
            ("Send Ana a WhatsApp saying I'm here", w("Ana", "I'm here", Some(Via::WhatsApp))),
            ("Send a text message to the garage: I'll come at ten", w("garage", "I'll come at ten", Some(Via::Sms))),
            ("Escriu a l'Anna que arribo tard", w("Anna", "arribo tard", None)),
            ("Envia un whatsapp a la Núria dient que ja he arribat", w("Núria", "ja he arribat", Some(Via::WhatsApp))),
            ("Mándalle unha mensaxe a Uxía que chego tarde", w("Uxía", "chego tarde", None)),
            ("Manda uma mensagem para a Ana dizendo que vou me atrasar", w("Ana", "vou me atrasar", None)),
        ] {
            assert_eq!(o(s), order, "{s}");
        }
        for s in [
            "Escribe a mano la lista", "Escribe un poema", "Escribe al final de la página que mañana hay fiesta", "Escribe a Ana una carta de amor", "Manda a Luis a por pan", "Envía el archivo a Ana", "Tell me about the trip", "Tell me that story",
            "Send me a message", "Write to the page that it rains", "Dile que venga", "¿Qué le escribo a Ana?", "Dime que hora es", "Escribe un correo a Ana", "Text of the meeting",
        ] {
            assert_eq!(o(s), Order::Ask, "{s}");
        }
    }

    #[test]
    fn more_than_one() {
        let of = |s: &str| orders(s);
        assert_eq!(of("Pon el móvil en silencio y una alarma a las siete"), vec![Order::Silent { on: true }, Order::Alarm { hour: 7, minute: 0 }]);
        assert_eq!(of("Enciende la linterna y luego llama a Marta"), vec![Order::Torch { on: true }, Order::Call { who: "Marta".into() }]);
        assert_eq!(of("Turn on the torch and turn the volume up"), vec![Order::Torch { on: true }, Order::Volume { steps: 3 }]);
        assert_eq!(of("Pon una alarma a las siete y otra a las ocho"), vec![Order::Alarm { hour: 7, minute: 0 }, Order::Alarm { hour: 8, minute: 0 }]);
        assert_eq!(of("Baja el volumen y escribe a Ana que llego tarde y sin cenar"), vec![Order::Volume { steps: -3 }, w("Ana", "llego tarde y sin cenar", None)]);
        // One of the parts is not an order, or it is what is told: nothing is parted.
        for (s, one) in [
            ("Pon una alarma a las siete y media", Order::Alarm { hour: 7, minute: 30 }),
            ("Llama a Marta y Luis", Order::Call { who: "Marta y Luis".into() }),
            ("Dile a Ana que compre pan y llama a su madre", w("Ana", "compre pan y llama a su madre", None)),
            ("Temporizador de una hora y diez minutos", Order::Timer { seconds: 4200 }),
            ("Recuérdame comprar pan y encender la linterna", Order::Task { line: "Comprar pan y encender la linterna".into() }),
            ("Pon música de Bach y Mozart", Order::Listen { what: "Bach y Mozart".into() }),
            ("¿Qué dijimos de Marta y del viaje?", Order::Ask),
            ("", Order::Ask),
        ] {
            assert_eq!(of(s), vec![one], "{s}");
        }
    }

    #[test]
    fn what_is_not_understood_is_not_lost() {
        let rest = |t: &str| Order::Rest { text: t.into() };
        for (s, all) in [
            ("Enciende la linterna y pon m", vec![Order::Torch { on: true }, rest("Pon m")]),
            ("Baja el volumen y dime qué tengo mañana", vec![Order::Volume { steps: -3 }, rest("Dime qué tengo mañana")]),
            // (too long to be one order)
            ("Sube el volumen y luego dime qué decidimos ayer sobre el viaje a Lisboa.", vec![Order::Volume { steps: 3 }, rest("Dime qué decidimos ayer sobre el viaje a Lisboa")]),
            ("Pon una alarma a las siete y media, ¿qué tengo mañana?", vec![Order::Alarm { hour: 7, minute: 30 }, rest("¿Qué tengo mañana?")]),
            ("Turn the volume down and tell me what's next", vec![Order::Volume { steps: -3 }, rest("Tell me what's next")]),
            ("Puja el volum i digue'm què tinc demà", vec![Order::Volume { steps: 3 }, rest("Digue'm què tinc demà")]),
            ("Pon música y dime qué tengo mañana", vec![Order::Media { what: MediaKey::Play }, rest("Dime qué tengo mañana")]),
            // In the middle: what comes after it is done too, and it goes last.
            ("Baja el volumen y dime qué tengo hoy y pon una alarma a las siete", vec![Order::Volume { steps: -3 }, Order::Alarm { hour: 7, minute: 0 }, rest("Dime qué tengo hoy")]),
            ("Enciende la linterna, sube el volumen", vec![Order::Torch { on: true }, Order::Volume { steps: 3 }]),
            // Nothing else was asked for.
            ("Enciende la linterna y ya está, gracias", vec![Order::Torch { on: true }]),
            ("Oye Quill, enciende la linterna, por favor, y gracias", vec![Order::Torch { on: true }]),
            ("Enciende la linterna, ¿vale?", vec![Order::Torch { on: true }]),
            ("Enciende la linterna, que no veo nada", vec![Order::Torch { on: true }]),
            ("Pon un temporizador de una hora y diez minutos y sube el volumen", vec![Order::Timer { seconds: 4200 }, Order::Volume { steps: 3 }]),
            // It may be one thing, or what it does would end the window: all of it is for Quill.
            ("Pon música y velas en la lista de la fiesta", vec![Order::Ask]),
            ("Apaga el wifi y dime qué tengo", vec![Order::Ask]),
        ] {
            assert_eq!(orders(s), all, "{s}");
        }
    }

    #[test]
    fn the_computer() {
        for (s, what) in [
            ("Apaga el ordenador", PowerAct::Off), ("Shut down the computer", PowerAct::Off), ("Reinicia el PC", PowerAct::Restart), ("Restart my computer now", PowerAct::Restart), ("Suspende el equipo", PowerAct::Sleep),
            ("Pon el ordenador en reposo", PowerAct::Sleep), ("Put the computer to sleep", PowerAct::Sleep), ("Bloquea la pantalla", PowerAct::Lock), ("Lock my computer", PowerAct::Lock), ("Desliga o computador", PowerAct::Off),
        ] {
            assert_eq!(o(s), Order::Power { what }, "{s}");
        }
        for s in ["Apaga el ordenador a las diez", "¿Cómo apago el ordenador?", "Apaga la pantalla del ordenador", "Reinicia la cuenta", "Apaga el móvil", "No apagues el ordenador"] {
            assert!(!matches!(o(s), Order::Power { .. }), "{s}");
        }
        assert_eq!(o("Resume lo que he copiado"), Order::Copied { ask: "Resume lo que he copiado".into() });
        assert_eq!(o("Translate what I copied into French"), Order::Copied { ask: "Translate what I copied into French".into() });
        assert_eq!(o("Vacía el portapapeles"), Order::Ask);
    }

    #[test]
    fn other_languages() {
        for (s, order) in [
            ("Encén la llanterna", Order::Torch { on: true }), ("Apaga la llanterna", Order::Torch { on: false }), ("Acende a lanterna", Order::Torch { on: true }), ("Desliga a lanterna", Order::Torch { on: false }),
            ("Piztu linterna", Order::Torch { on: true }), ("Itzali linterna", Order::Torch { on: false }), ("Truca a la Marta", Order::Call { who: "Marta".into() }), ("Liga para a Marta", Order::Call { who: "Marta".into() }),
            ("Apuja el volum", Order::Volume { steps: 3 }), ("Abaixa o volume", Order::Volume { steps: -3 }), ("Igo bolumena", Order::Volume { steps: 3 }), ("Següent cançó", Order::Media { what: MediaKey::Next }),
            ("Próxima música", Order::Media { what: MediaKey::Next }), ("Obre la càmera", Order::Open { name: "càmera".into() }), ("Temporitzador de 10 minuts", Order::Timer { seconds: 600 }), ("Posa el mòbil en silenci", Order::Silent { on: true }),
        ] {
            assert_eq!(o(s), order, "{s}");
        }
    }

    #[test]
    fn what_is_said_of_a_message() {
        for s in ["Sí", "sí, envíalo", "Vale.", "Envíalo ya", "Claro que sí", "bai", "Bai, bidali", "sim", "Sim, pode enviar", "Yes, send it", "D'acord, envia'l", "si, por favor", "Oye Quill, sí", "Sí, gracias"] {
            assert_eq!(reply(s), Reply::Yes, "{s}");
        }
        for s in ["No", "Déjalo", "No, déjalo", "Cancela", "ez", "não", "Não, deixa", "No, thanks", "Don't send it", "claro que no", "Ahora no", "Mejor no", "Non"] {
            assert_eq!(reply(s), Reply::No, "{s}");
        }
        for (s, t) in [
            ("Mejor dile que llego en diez minutos", "Llego en diez minutos"), ("No, dile que no voy", "No voy"), ("Cambia el texto a ya estoy, baja", "Ya estoy, baja"), ("Tell her I'll be ten minutes", "I'll be ten minutes"),
            ("Actually, say that I'm not coming", "I'm not coming"), ("Digues-li que ja vinc", "Ja vinc"), ("Diga que já estou indo", "Já estou indo"),
        ] {
            assert_eq!(reply(s), Reply::Text { text: t.into() }, "{s}");
        }
        for (s, via) in [("Mejor por WhatsApp", Via::WhatsApp), ("por SMS", Via::Sms), ("No, por Telegram", Via::Telegram), ("Sí, por WhatsApp", Via::WhatsApp), ("Envíaselo por SMS", Via::Sms), ("Send it over WhatsApp instead", Via::WhatsApp), ("WhatsApp", Via::WhatsApp), ("Melhor pelo WhatsApp", Via::WhatsApp)] {
            assert_eq!(reply(s), Reply::By { via }, "{s}");
        }
        for s in ["", "Sí, pero espera", "No sé", "Yes but not now", "¿Sí?", "Sí… no", "Vale, no", "Si llego tarde", "Send it tomorrow", "Dile", "¿Qué tiempo hace?", "Ya veremos", "Espera", "gracias", "Sí, a Luis", "no estoy seguro"] {
            assert_eq!(reply(s), Reply::Other, "{s}");
        }
    }
}
