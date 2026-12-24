//! What is asked of the phone aloud: the light, a call, an alarm… Folio understands it by itself, in Spanish and in
//! English, with no model and no network. What it does not know is a question for Quill.

use folio_store::dateparse::{self, fold};

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Enum)]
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
    Write { who: String, text: String, whatsapp: bool },
    Open { name: String },
    Go { place: String },
    Wifi,
    Bluetooth,
    Web { text: String },
    Task { line: String },
    Event { line: String },
    /// None of those: for Quill.
    Ask,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum MediaKey {
    Play,
    Pause,
    Next,
    Previous,
}

/// The words as they were said, and the same without capitals or accents.
struct Said<'a> {
    words: Vec<&'a str>,
    plain: Vec<String>,
}

impl<'a> Said<'a> {
    fn new(s: &'a str) -> Said<'a> {
        let words: Vec<&str> = s.split_whitespace().map(|w| w.trim_matches(|c: char| ",.;:¿?¡!\"«»".contains(c))).filter(|w| !w.is_empty()).collect();
        Said { plain: words.iter().map(|w| fold(w)).collect(), words }
    }

    fn cut(&mut self, from: usize, to: usize) {
        self.words.drain(from..to);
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
}

const HELLO: &[&str] = &[
    "oye quill", "hola quill", "hey quill", "ok quill", "quill", "por favor", "puedes", "podrias", "me puedes", "me podrias", "quiero que", "quiero", "necesito que", "please", "can you", "could you", "would you",
    "i want you to", "oye", "hey",
];
const ON: &[&str] = &["enciende", "enciendeme", "encender", "encienda", "prende", "prender", "activa", "activar", "pon", "ponme", "poner", "conecta", "conectar", "turn on", "turn", "switch on", "switch", "enable", "put"];
const OFF: &[&str] = &["apaga", "apagame", "apagar", "apague", "quita", "quitar", "quitame", "desactiva", "desactivar", "desconecta", "desconectar", "turn off", "switch off", "disable"];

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
        "segundo" | "segundos" | "second" | "seconds" => Some(1),
        "minuto" | "minutos" | "minute" | "minutes" | "min" => Some(60),
        "hora" | "horas" | "hour" | "hours" => Some(3600),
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

/// Who, and what they are told.
fn message(s: &Said<'_>, from: usize) -> Option<(String, String)> {
    const SAYS: &[&str] = &["que diga que", "que diga", "diciendole que", "diciendo que", "diciendo", "y dile que", "que ponga", "saying that", "saying", "that says", "and say", "and tell them"];
    let at = (from + 1..s.plain.len()).find_map(|i| SAYS.iter().filter_map(|p| s.starts(i, p)).max().map(|j| (i, j)));
    let (who, text) = match at {
        Some((i, j)) => (s.words[from..i].join(" "), s.rest(j)),
        None => (s.rest(from), String::new()),
    };
    (!who.is_empty()).then_some((who, text))
}

/// Without its article: «la cámara», «the camera».
fn bare(s: &Said<'_>, from: usize) -> String {
    let from = s.starts(from, "la aplicacion de").or_else(|| s.starts(from, "la aplicacion")).or_else(|| s.starts(from, "la app de")).or_else(|| s.starts(from, "la app")).unwrap_or(from);
    let from = ["el", "la", "los", "las", "the", "my", "mi"].iter().find_map(|a| s.starts(from, a)).unwrap_or(from);
    s.rest(from)
}

/// What is asked for.
#[uniffi::export]
pub fn order(said: String) -> Order {
    let mut s = Said::new(&said);
    while let Some(n) = s.first(HELLO).filter(|n| *n > 0) {
        s.cut(0, n);
    }
    for end in ["por favor", "please", "gracias"] {
        let (n, k) = (s.plain.len(), end.split(' ').count());
        if n > k && s.starts(n - k, end).is_some() {
            s.cut(n - k, n);
        }
    }
    known(&s).unwrap_or(Order::Ask)
}

fn known(s: &Said<'_>) -> Option<Order> {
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

    if let Some(n) = s.first(&["llama a", "llama al", "llamar a", "llamar al", "llamame a", "telefonea a", "call", "phone", "ring"]) {
        return Some(Order::Call { who: filled(bare(s, n))? });
    }
    if let Some(n) = s.first(&["envia", "enviale", "enviar", "manda", "mandale", "mandar", "escribe", "escribele", "send", "write"]) {
        for (w, whatsapp) in [
            ("un mensaje de whatsapp a", true), ("un whatsapp a", true), ("un wasap a", true), ("whatsapp a", true), ("a whatsapp message to", true), ("a whatsapp to", true), ("un mensaje a", false), ("un mensaje al", false),
            ("mensaje a", false), ("un sms a", false), ("a message to", false), ("a text to", false), ("a text message to", false),
        ] {
            if let Some((who, text)) = s.starts(n, w).and_then(|j| message(s, j)) {
                return Some(Order::Write { who, text, whatsapp });
            }
        }
    }

    if s.any(&["temporizador", "cuenta atras", "timer"]) && s.first(&["que", "cuanto", "how", "what", "is", "hay"]).is_none() {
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
        if s.any(&["linterna", "flashlight", "torch"]) {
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
        if s.any(&["silencio", "no molestar", "silent", "silent mode", "do not disturb"]) {
            return Some(Order::Silent { on });
        }
        if s.any(&["sonido", "sound"]) {
            return Some(Order::Silent { on: !on });
        }
    }
    if short && (s.first(&["silencia", "silenciar", "silence", "mute"]).is_some() || s.first(&["modo silencio", "silent mode", "no molestar"]) == Some(s.plain.len())) {
        return Some(Order::Silent { on: true });
    }
    if short && s.any(&["volumen", "volume"]) {
        if s.any(&["maximo", "a tope", "max", "maximum", "all the way up"]) {
            return Some(Order::Volume { steps: 100 });
        }
        if s.any(&["sube", "subir", "subeme", "up", "raise", "mas"]) {
            return Some(Order::Volume { steps: 3 });
        }
        if s.any(&["quita", "quitar", "minimo"]) {
            return Some(Order::Volume { steps: -100 });
        }
        if s.any(&["baja", "bajar", "bajame", "down", "lower", "menos"]) {
            return Some(Order::Volume { steps: -3 });
        }
    }
    let whole = |all: &[&str]| s.first(all) == Some(s.plain.len());
    if whole(&["pausa", "pausa la musica", "para la musica", "quita la musica", "pause", "pause the music", "stop the music", "deten la musica"]) {
        return Some(Order::Media { what: MediaKey::Pause });
    }
    if whole(&["pon musica", "ponme musica", "pon la musica", "reanuda la musica", "sigue con la musica", "play", "play music", "play some music", "resume the music", "continue the music"]) {
        return Some(Order::Media { what: MediaKey::Play });
    }
    if whole(&["siguiente cancion", "la siguiente cancion", "pasa de cancion", "pasa la cancion", "siguiente", "cancion siguiente", "next song", "next", "skip", "skip this song"]) {
        return Some(Order::Media { what: MediaKey::Next });
    }
    if whole(&["cancion anterior", "la cancion anterior", "anterior", "previous song", "previous", "last song"]) {
        return Some(Order::Media { what: MediaKey::Previous });
    }
    if let Some(n) = s.first(&["pon musica de", "ponme musica de", "pon la cancion", "ponme la cancion", "pon una cancion de", "ponme una cancion de", "pon el disco", "pon la lista", "reproduce", "escuchar", "play"]) {
        return Some(Order::Listen { what: filled(s.rest(n))? });
    }
    if let Some(n) = s.first(&["llevame a", "llevame al", "como llego a", "como llego al", "como se va a", "como se va al", "navega a", "navega hasta", "navega al", "ruta a", "ruta hasta", "ruta al", "take me to", "navigate to", "directions to", "how do i get to"]) {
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
    if let Some(n) = s.first(&["abre", "abreme", "abrir", "lanza", "open", "launch"]).filter(|_| short) {
        return Some(Order::Open { name: filled(bare(s, n))? });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn o(s: &str) -> Order {
        order(s.into())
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
        assert_eq!(o("Envía un mensaje a Marta Ruiz diciendo que llego tarde"), Order::Write { who: "Marta Ruiz".into(), text: "llego tarde".into(), whatsapp: false });
        assert_eq!(o("Mándale un WhatsApp a Luis"), Order::Write { who: "Luis".into(), text: "".into(), whatsapp: true });
        assert_eq!(o("Send a message to Ann saying I am on my way"), Order::Write { who: "Ann".into(), text: "I am on my way".into(), whatsapp: false });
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
}
