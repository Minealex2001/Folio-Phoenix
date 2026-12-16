//! What Quill says in the first use: a line when a step opens, one per tab, and a few words about what was
//! just chosen. Texts from the approved mockup (`crates/ui/mockup/onboarding/quill.html`), adjusted where the
//! real option is another one.

use folio_llm::ProviderKind;
use folio_ui::hero::{Scene, Tint};

use super::{DevicePane, Step};
use crate::meeting_prefs::Retention;
use crate::prefs::{Accent, FormatBar};
use crate::quill::setup::Path;

/// On entering a step.
pub(super) fn step(step: Step) -> &'static str {
    match step {
        Step::Welcome | Step::Hello => "",
        Step::Resume => "Guardé tu sitio. ¿Seguimos?",
        Step::Import => "¡No empezamos de cero, entonces! ¿De dónde vienes?",
        Step::Name => "Lo primero: ¿cómo se llama? Lo voy escribiendo en la tapa.",
        Step::Protection => "Yo le pondría candado. Pero decides tú.",
        Step::Password => "Elige una que recuerdes. Yo cierro los ojos, palabra.",
        Step::Key => "Esto es importante: si un día olvidas la contraseña, esta clave abre tu libreta.",
        Step::Done => "Lista para estrenar.",
        Step::Look => "Ahora lo divertido. Toca lo que quieras, que a la derecha se ve al momento.",
        Step::Device => "Vamos a dejarlo todo a salvo. Con copias duermo más tranquilo.",
        Step::Meet => "Yo tomo nota mientras hablas. Dime cómo, o lo dejamos para otro día.",
        Step::Quill => "Y ahora, yo. ¿Con qué quieres que piense?",
    }
}

/// On turning to a tab.
pub(super) fn tab(step: Step, tab: usize, pane: DevicePane) -> &'static str {
    let pick = |l: &[&'static str]| l.get(tab).copied().unwrap_or("");
    match step {
        Step::Look => pick(&[
            "El tema, el color y la letra.",
            "Dónde está cada cosa. A mí también me puedes colocar.",
            "El paisaje de tu Inicio. Elige el que te apetezca ver al abrir.",
            "Los detalles pequeños, que también cuentan.",
        ]),
        Step::Device => match pane {
            DevicePane::Copies => "Una copia a tiempo arregla muchos disgustos.",
            DevicePane::Lock => "¿Cuándo echo el candado?",
            DevicePane::System => "Cómo me porto en tu equipo.",
            DevicePane::Search => "Cuando busques en la web, ¿con qué lo abro? Los resultados, ni los miro.",
        },
        Step::Meet => pick(&["Con qué oído escucho.", "De dónde sale el sonido y cuánto lo guardo.", "Cuándo te aviso."]),
        Step::Quill => pick(&["¿Con qué quieres que piense?", "Lo que recuerdo de un día para otro.", "Hasta dónde me dejas llegar."]),
        _ => "",
    }
}

pub(super) fn accent(a: Accent) -> &'static str {
    match a.label() {
        "Ámbar" => "Cálido, como una lámpara de mesa.",
        "Azul" => "Azul de cuaderno. Me gusta.",
        "Violeta" => "Anda, qué elegante.",
        _ => "El de siempre. Va conmigo.",
    }
}

pub(super) fn scene(s: Scene) -> &'static str {
    match s {
        Scene::Hills => "Aquí nací yo.",
        Scene::Mountains => "Aire fresco. Abrígate.",
        Scene::Sea => "Casi se oyen las olas.",
        Scene::Dunes => "Silencio del bueno.",
    }
}

pub(super) fn tint(t: Tint) -> &'static str {
    if t == Tint::Hour { "El cielo cambiará como el de tu ventana." } else { "Qué bien le sienta." }
}

pub(super) fn format_bar(b: FormatBar) -> &'static str {
    match b {
        FormatBar::Float => "Aparece al seleccionar texto, y luego se va.",
        FormatBar::Top => "Siempre arriba, como en un procesador de textos.",
        FormatBar::Both => "Arriba y al seleccionar.",
    }
}

pub(super) fn week(first: u32) -> &'static str {
    match first {
        6 => "Domingo primero.",
        5 => "Sábado primero.",
        _ => "Los lunes, como debe ser.",
    }
}

pub(super) fn copies_every(minutes: u32) -> &'static str {
    match minutes {
        360 => "Cada seis horas. Muy prudente.",
        1440 => "Una al día, mi favorita.",
        10_080 => "Una a la semana. Algo es algo.",
        _ => "",
    }
}

pub(super) fn language(code: &str) -> &'static str {
    match code {
        "es" => "Español, perfecto.",
        "en" => "English it is.",
        _ => "Ya me entero yo de en qué habláis.",
    }
}

pub(super) fn retention(r: Retention) -> &'static str {
    match r {
        Retention::Always => "Guardo el audio siempre. Ocupa su sitio.",
        Retention::Year => "Un año entero.",
        Retention::Days90 => "Tres meses de audio, y el texto para siempre.",
        Retention::Days30 => "Un mes y lo borro.",
        Retention::AfterSummary => "En cuanto escriba el resumen, borro el audio.",
    }
}

/// The audio's rule as the sample meeting shows it.
pub(super) fn retention_foot(r: Retention) -> &'static str {
    match r {
        Retention::Always => "El audio se conserva siempre",
        Retention::Year => "El audio se borra al año; el texto se queda",
        Retention::Days90 => "El audio se borra a los 90 días; el texto se queda",
        Retention::Days30 => "El audio se borra a los 30 días; el texto se queda",
        Retention::AfterSummary => "El audio se borra al resumir; el texto se queda",
    }
}

pub(super) fn brain(p: Path) -> &'static str {
    match p {
        Path::Engine => "Pienso aquí dentro. Nadie más se entera.",
        Path::Server => "Me apaño con lo que ya tienes.",
        Path::Key => "Lo que lea sale de aquí, hacia ese proveedor. Lo diré en cada respuesta.",
        Path::Copilot => "Con tu licencia. Lo que lea va a GitHub, y lo diré siempre.",
        Path::Fake => "De mentira, para probar.",
    }
}

pub(super) fn provider(k: ProviderKind) -> &'static str {
    match k {
        ProviderKind::Mistral => "Europea. Es la que te recomiendo.",
        ProviderKind::DeepSeek => "Ojo: procesa y guarda en China.",
        _ => "Con tu cuenta. Tú pagas lo que use.",
    }
}

/// A switch: what Quill says when it is turned on, and off.
pub(super) fn switch(id: &str, on: bool) -> &'static str {
    let (off, yes) = match id {
        "copies" => ("Sin copias, si el disco falla no puedo ayudarte.", "Así duermo tranquilo."),
        "autostart" => ("Vale, me despiertas tú.", "Estaré listo cuando enciendas el equipo."),
        "tray" => ("Al cerrar la ventana, me voy del todo.", "Cierras la ventana y sigo por aquí."),
        "crash" => ("Se queda en tu equipo, sin molestar.", "Te lo enseño y decides tú."),
        "lockmin" => ("Minimizar no la cierra.", "Minimizas y echo el candado."),
        "quick" => ("Con la contraseña, como siempre.", "Un gesto y dentro."),
        "motion" => ("Todo quieto, como un cuadro.", "Que corra el aire."),
        "calm" => ("Con movimiento, entonces.", "Todo quieto y al grano."),
        "speakers" => ("Vale: «Tú» y «Otros», sin más.", "Sabré quién dijo cada cosa."),
        "detect" => ("Me avisas tú cuando haya que grabar.", "Preguntaré antes, siempre."),
        "warn" => ("Sin avisos, entonces.", "Te aviso cuando toque."),
        "float" => ("Sin ventana flotante.", "Me quedo en una esquina mientras hablas."),
        "notes" => ("No aprenderé de tus notas. Leerlas para contestar, sí.", "Iré recordando lo importante de tus notas."),
        "meetings" => ("Lo de las reuniones, se queda en las reuniones.", "Me acordaré de lo que acordéis."),
        "chats" => ("Cada chat, desde cero.", "Lo que me cuentes, no se me olvida."),
        _ => ("", ""),
    };
    if on { yes } else { off }
}

pub(super) fn rule(r: folio_quill::tools::Rule) -> &'static str {
    use folio_quill::tools::Rule;
    match r {
        Rule::Ask => "Te preguntaré cada vez.",
        Rule::Always => "Lo haré sin preguntar. Siempre podrás deshacerlo.",
        Rule::Never => "Eso, ni tocarlo.",
    }
}
