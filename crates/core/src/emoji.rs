//! The emojis: their names and groups (the `emojis` crate, from Unicode), a search that understands English names,
//! GitHub shortcodes and Spanish words for the common ones, and the categories a picker shows. Without interface.

use std::sync::OnceLock;

/// Newest Unicode version shown: newer emojis are missing from the system fonts of many machines
/// (Segoe UI Emoji on Windows 10, older Noto) and would draw as empty boxes.
const MAX_UNICODE: (u32, u32) = (15, 0);

/// Shown in «Recientes» after the user's own recent ones (the quick picks of the previous Folio).
pub const QUICK: &[&str] = &[
    "📄", "📝", "📌", "⭐", "✅", "💡", "📚", "🎯", "🚀", "🗂️", "📅", "🔥", "❤️", "🌱", "🎨", "🧠",
    "💼", "🏠",
];

/// A tab of the picker: «Recientes» or a Unicode group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Category {
    /// Message id of the label (tooltip and section heading); read it with [`Category::label`].
    label_id: &'static str,
    /// The emoji drawn on the tab (the picker shows no icons, only emojis).
    pub glyph: &'static str,
    group: Option<emojis::Group>,
}

impl Category {
    /// Label in the current language (tooltip and section heading).
    pub fn label(&self) -> &'static str {
        folio_i18n::tr_static(self.label_id)
    }
}

/// The tabs, in order: recent first, then the Unicode groups.
pub const CATEGORIES: [Category; 10] = [
    Category {
        label_id: "ui-emoji-recent",
        glyph: "🕘",
        group: None,
    },
    Category {
        label_id: "ui-emoji-cat-smileys",
        glyph: "😀",
        group: Some(emojis::Group::SmileysAndEmotion),
    },
    Category {
        label_id: "ui-emoji-cat-people",
        glyph: "👋",
        group: Some(emojis::Group::PeopleAndBody),
    },
    Category {
        label_id: "ui-emoji-cat-animals",
        glyph: "🐶",
        group: Some(emojis::Group::AnimalsAndNature),
    },
    Category {
        label_id: "ui-emoji-cat-food",
        glyph: "🍎",
        group: Some(emojis::Group::FoodAndDrink),
    },
    Category {
        label_id: "ui-emoji-cat-travel",
        glyph: "✈️",
        group: Some(emojis::Group::TravelAndPlaces),
    },
    Category {
        label_id: "ui-emoji-cat-activities",
        glyph: "⚽",
        group: Some(emojis::Group::Activities),
    },
    Category {
        label_id: "ui-emoji-cat-objects",
        glyph: "💡",
        group: Some(emojis::Group::Objects),
    },
    Category {
        label_id: "ui-emoji-cat-symbols",
        glyph: "🔣",
        group: Some(emojis::Group::Symbols),
    },
    Category {
        label_id: "ui-emoji-cat-flags",
        glyph: "🏁",
        group: Some(emojis::Group::Flags),
    },
];

/// Spanish words for the frequent emojis (lower case, without accents). Searched together with the
/// English names, so «casa», «house» and «home» all find 🏠.
const SPANISH: &[(&str, &str)] = &[
    ("😀", "cara sonriente feliz alegre sonrisa"),
    ("😃", "cara sonriente feliz alegre"),
    ("😄", "risa feliz alegre sonrisa"),
    ("😁", "sonrisa dientes feliz"),
    ("😆", "risa carcajada"),
    ("😅", "risa sudor nervios"),
    ("😂", "lagrimas de risa carcajada jaja"),
    ("🤣", "revolcarse de risa carcajada jaja"),
    ("🙂", "sonrisa leve"),
    ("😉", "guiño"),
    ("😊", "sonrisa sonrojado feliz"),
    ("😇", "angel aureola inocente"),
    ("🥰", "enamorado corazones amor"),
    ("😍", "enamorado ojos corazon amor"),
    ("😘", "beso"),
    ("😋", "delicioso rico sabroso"),
    ("😎", "gafas de sol guay chulo"),
    ("🤓", "empollon gafas estudio"),
    ("🤔", "pensando pensar duda"),
    ("🤨", "ceja sospecha duda"),
    ("😐", "neutral serio"),
    ("😴", "dormir sueño durmiendo"),
    ("😷", "mascarilla enfermo"),
    ("🤒", "fiebre enfermo termometro"),
    ("🤯", "explota cabeza alucinado"),
    ("🥳", "fiesta celebrar cumpleaños"),
    ("😢", "llorar triste lagrima"),
    ("😭", "llorar llanto triste"),
    ("😡", "enfadado enojado ira furia"),
    ("😱", "miedo grito susto"),
    ("🙄", "ojos en blanco"),
    ("😬", "mueca tension"),
    ("🤗", "abrazo"),
    ("🤫", "silencio secreto"),
    ("🫡", "saludo militar"),
    ("💀", "calavera muerte"),
    ("👻", "fantasma"),
    ("👽", "alien extraterrestre"),
    ("🤖", "robot"),
    ("💩", "caca"),
    ("❤️", "corazon rojo amor"),
    ("🧡", "corazon naranja"),
    ("💛", "corazon amarillo"),
    ("💚", "corazon verde"),
    ("💙", "corazon azul"),
    ("💜", "corazon morado"),
    ("🖤", "corazon negro"),
    ("💔", "corazon roto"),
    ("👍", "pulgar arriba bien vale si ok"),
    ("👎", "pulgar abajo mal no"),
    ("👏", "aplauso aplaudir"),
    ("🙌", "manos arriba celebrar"),
    ("🙏", "por favor gracias rezar"),
    ("👋", "hola adios saludo mano"),
    ("✌️", "victoria paz"),
    ("🤝", "apreton de manos acuerdo trato"),
    ("💪", "fuerza musculo biceps"),
    ("👀", "ojos mirar ver"),
    ("🧠", "cerebro mente pensar"),
    ("👤", "persona usuario silueta"),
    ("👥", "personas usuarios grupo equipo"),
    ("👶", "bebe"),
    ("🧑‍💻", "programador informatico ordenador"),
    ("🐶", "perro"),
    ("🐱", "gato"),
    ("🐭", "raton"),
    ("🐰", "conejo"),
    ("🦊", "zorro"),
    ("🐻", "oso"),
    ("🐼", "panda"),
    ("🐨", "koala"),
    ("🐯", "tigre"),
    ("🦁", "leon"),
    ("🐮", "vaca"),
    ("🐷", "cerdo"),
    ("🐸", "rana"),
    ("🐵", "mono"),
    ("🐔", "gallina pollo"),
    ("🐧", "pinguino"),
    ("🐦", "pajaro ave"),
    ("🦋", "mariposa"),
    ("🐝", "abeja"),
    ("🐢", "tortuga"),
    ("🐍", "serpiente"),
    ("🐙", "pulpo"),
    ("🐟", "pez pescado"),
    ("🐬", "delfin"),
    ("🐳", "ballena"),
    ("🦄", "unicornio"),
    ("🌱", "planta brote semilla crecer"),
    ("🌿", "hierba hoja planta"),
    ("🍀", "trebol suerte"),
    ("🌳", "arbol"),
    ("🌲", "arbol pino abeto"),
    ("🌵", "cactus"),
    ("🌸", "flor cerezo"),
    ("🌹", "rosa flor"),
    ("🌻", "girasol flor"),
    ("🍁", "hoja arce otoño"),
    ("☀️", "sol"),
    ("🌙", "luna noche"),
    ("⭐", "estrella favorito"),
    ("🌟", "estrella brillante"),
    ("✨", "brillos chispas magia"),
    ("⚡", "rayo energia electricidad"),
    ("🔥", "fuego llama"),
    ("🌈", "arcoiris"),
    ("☁️", "nube"),
    ("🌧️", "lluvia nube"),
    ("❄️", "nieve copo invierno frio"),
    ("🌊", "ola mar"),
    ("🌍", "mundo tierra planeta"),
    ("🍎", "manzana fruta"),
    ("🍌", "platano fruta"),
    ("🍓", "fresa fruta"),
    ("🍇", "uvas fruta"),
    ("🍋", "limon fruta"),
    ("🍊", "naranja mandarina fruta"),
    ("🍉", "sandia fruta"),
    ("🥑", "aguacate"),
    ("🍅", "tomate"),
    ("🥕", "zanahoria"),
    ("🍞", "pan"),
    ("🧀", "queso"),
    ("🍕", "pizza"),
    ("🍔", "hamburguesa"),
    ("🍟", "patatas fritas"),
    ("🌮", "taco"),
    ("🍝", "pasta espaguetis"),
    ("🍣", "sushi"),
    ("🍰", "tarta pastel"),
    ("🎂", "tarta cumpleaños"),
    ("🍪", "galleta"),
    ("🍫", "chocolate"),
    ("🍿", "palomitas"),
    ("☕", "cafe te"),
    ("🍵", "te infusion"),
    ("🍺", "cerveza"),
    ("🍷", "vino"),
    ("🍽️", "plato cubiertos comer comida"),
    ("🏠", "casa hogar"),
    ("🏡", "casa jardin hogar"),
    ("🏢", "oficina edificio empresa trabajo"),
    ("🏫", "escuela colegio"),
    ("🏥", "hospital"),
    ("🏦", "banco"),
    ("⛪", "iglesia"),
    ("🗺️", "mapa"),
    ("🏖️", "playa vacaciones"),
    ("⛰️", "montaña"),
    ("🏕️", "acampada camping"),
    ("🚗", "coche"),
    ("🚕", "taxi"),
    ("🚌", "autobus"),
    ("🚲", "bicicleta bici"),
    ("🚆", "tren"),
    ("✈️", "avion viaje vuelo"),
    ("🚀", "cohete lanzamiento"),
    ("⛵", "barco velero"),
    ("⚽", "futbol balon pelota"),
    ("🏀", "baloncesto"),
    ("🎾", "tenis"),
    ("🏆", "trofeo premio copa"),
    ("🥇", "medalla oro primero"),
    ("🎯", "diana objetivo meta"),
    ("🎮", "videojuego mando juego"),
    ("🎲", "dado juego"),
    ("🎨", "arte pintura paleta diseño"),
    ("🎵", "musica nota"),
    ("🎶", "musica notas cancion"),
    ("🎸", "guitarra"),
    ("🎹", "piano teclado"),
    ("🎬", "cine pelicula claqueta"),
    ("🎤", "microfono cantar"),
    ("🎧", "auriculares cascos musica"),
    ("🎉", "fiesta celebracion confeti"),
    ("🎁", "regalo"),
    ("🎈", "globo"),
    ("📄", "pagina documento hoja"),
    ("📃", "pagina documento"),
    ("📝", "nota apunte escribir memo"),
    ("📒", "libreta cuaderno"),
    ("📓", "cuaderno libreta"),
    ("📔", "cuaderno diario"),
    ("📕", "libro rojo"),
    ("📖", "libro abierto leer"),
    ("📚", "libros estudio biblioteca"),
    ("🔖", "marcador"),
    ("🏷️", "etiqueta"),
    ("📌", "chincheta fijar pin"),
    ("📍", "ubicacion lugar chincheta"),
    ("📎", "clip adjunto"),
    ("✂️", "tijeras cortar"),
    ("✏️", "lapiz escribir editar"),
    ("🖊️", "boligrafo pluma"),
    ("🖍️", "cera color"),
    ("📐", "escuadra regla"),
    ("📏", "regla"),
    ("📁", "carpeta"),
    ("📂", "carpeta abierta"),
    ("🗂️", "separadores fichero archivo"),
    ("🗃️", "archivador caja"),
    ("🗄️", "archivador"),
    ("🗑️", "papelera basura"),
    ("📅", "calendario fecha"),
    ("📆", "calendario"),
    ("🗓️", "calendario agenda"),
    ("📊", "grafico barras estadisticas"),
    ("📈", "grafico subida crecimiento"),
    ("📉", "grafico bajada"),
    ("📋", "portapapeles lista"),
    ("✅", "hecho listo completado tarea check"),
    ("☑️", "casilla marcada"),
    ("✔️", "check hecho"),
    ("❌", "cruz no error"),
    ("❓", "pregunta interrogacion"),
    ("❗", "exclamacion importante"),
    ("⚠️", "aviso advertencia cuidado"),
    ("🚫", "prohibido"),
    ("⛔", "prohibido stop"),
    ("💡", "idea bombilla"),
    ("🔦", "linterna"),
    ("🔍", "lupa buscar"),
    ("🔑", "llave clave"),
    ("🔒", "candado cerrado seguro privado"),
    ("🔓", "candado abierto"),
    ("🔔", "campana aviso notificacion"),
    ("📣", "megafono anuncio"),
    ("💬", "bocadillo mensaje chat comentario"),
    ("💭", "pensamiento"),
    ("📧", "correo email"),
    ("✉️", "sobre carta correo"),
    ("📨", "correo entrante"),
    ("📞", "telefono llamada"),
    ("📱", "movil telefono"),
    ("💻", "portatil ordenador"),
    ("🖥️", "ordenador pantalla"),
    ("⌨️", "teclado"),
    ("🖨️", "impresora"),
    ("💾", "disquete guardar"),
    ("📷", "camara foto"),
    ("🎥", "camara video"),
    ("📺", "television tele"),
    ("📻", "radio"),
    ("⏰", "despertador alarma"),
    ("⌛", "reloj de arena tiempo"),
    ("⏳", "reloj de arena espera"),
    ("🕐", "reloj hora"),
    ("💰", "dinero bolsa"),
    ("💵", "billete dolar dinero"),
    ("💶", "billete euro dinero"),
    ("💳", "tarjeta credito pago"),
    ("🧾", "recibo factura ticket"),
    ("💼", "maletin trabajo negocio"),
    ("🛒", "carrito compra"),
    ("🛍️", "bolsas compras"),
    ("🧰", "caja de herramientas"),
    ("🔧", "llave inglesa herramienta"),
    ("🔨", "martillo herramienta"),
    ("⚙️", "engranaje ajustes configuracion"),
    ("🧪", "tubo de ensayo experimento prueba"),
    ("🔬", "microscopio ciencia"),
    ("🔭", "telescopio"),
    ("💊", "pastilla medicina"),
    ("🩺", "estetoscopio medico salud"),
    ("🧹", "escoba limpieza"),
    ("🧺", "cesta colada"),
    ("🛏️", "cama dormir"),
    ("🎓", "graduacion birrete universidad estudios"),
    ("🏁", "bandera meta"),
    ("🚩", "bandera roja"),
    ("🏳️", "bandera blanca"),
    ("🇪🇸", "españa"),
    ("🇲🇽", "mexico"),
    ("🇦🇷", "argentina"),
    ("🇨🇴", "colombia"),
    ("🇨🇱", "chile"),
    ("🇵🇪", "peru"),
    ("🇺🇸", "estados unidos"),
    ("🇬🇧", "reino unido inglaterra"),
    ("🇫🇷", "francia"),
    ("🇩🇪", "alemania"),
    ("🇮🇹", "italia"),
    ("🇵🇹", "portugal"),
    ("♻️", "reciclar"),
    ("➕", "mas suma añadir"),
    ("➖", "menos resta"),
    ("➡️", "flecha derecha"),
    ("⬅️", "flecha izquierda"),
    ("⬆️", "flecha arriba"),
    ("⬇️", "flecha abajo"),
    ("🔄", "actualizar repetir"),
    ("🔗", "enlace link"),
    ("#️⃣", "almohadilla numero"),
    ("💯", "cien perfecto"),
    ("🆕", "nuevo"),
    ("🆗", "vale ok"),
    ("🔴", "circulo rojo"),
    ("🟢", "circulo verde"),
    ("🔵", "circulo azul"),
    ("🟡", "circulo amarillo"),
    ("⚪", "circulo blanco"),
    ("⚫", "circulo negro"),
];

/// One emoji of the data set.
struct Entry {
    glyph: &'static str,
    group: emojis::Group,
    /// Lower-case English name + shortcodes + Spanish words, accents removed.
    words: String,
}

fn shown(e: &emojis::Emoji) -> bool {
    let v = e.unicode_version();
    (v.major(), v.minor()) <= MAX_UNICODE
}

fn data() -> &'static [Entry] {
    static DATA: OnceLock<Vec<Entry>> = OnceLock::new();
    DATA.get_or_init(|| {
        emojis::iter()
            .filter(|e| shown(e))
            .map(|e| {
                let mut words = fold(e.name());
                for s in e.shortcodes() {
                    words.push(' ');
                    words.push_str(&fold(&s.replace('_', " ")));
                }
                if let Some((_, es)) = SPANISH
                    .iter()
                    .find(|(g, _)| emojis::get(g).is_some_and(|x| x == e))
                {
                    words.push(' ');
                    words.push_str(&fold(es));
                }
                Entry {
                    glyph: e.as_str(),
                    group: e.group(),
                    words,
                }
            })
            .collect()
    })
}

/// Lower case without accents (á → a, ñ → n, ü → u) and with `-`/`_`/`:` as spaces, for matching.
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            '-' | '_' | ':' => ' ',
            c => c,
        })
        .collect()
}

/// The emojis of one Unicode group in Unicode order (`tab` is an index into [`CATEGORIES`]; the
/// «Recientes» tab has no group and gives nothing here).
pub fn group_emojis(tab: usize) -> Vec<&'static str> {
    let Some(group) = CATEGORIES.get(tab).and_then(|c| c.group) else {
        return Vec::new();
    };
    data()
        .iter()
        .filter(|e| e.group == group)
        .map(|e| e.glyph)
        .collect()
}

/// Emojis matching `query` (every word of it must match the start of a word of the emoji), best
/// first: an exact word beats a prefix, Spanish and English alike. At most `limit`.
pub fn search(query: &str, limit: usize) -> Vec<&'static str> {
    let q = fold(query.trim());
    let terms: Vec<&str> = q.split_whitespace().collect();
    if terms.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<(u32, usize, &'static str)> = Vec::new();
    for (ix, e) in data().iter().enumerate() {
        let mut score = 0u32;
        let mut all = true;
        for t in &terms {
            let mut best = None;
            for w in e.words.split_whitespace() {
                if w == *t {
                    best = Some(0);
                    break;
                }
                if w.starts_with(t) {
                    best = Some(best.map_or(1, |b: u32| b.min(1)));
                }
            }
            match best {
                Some(b) => score += b,
                None => {
                    all = false;
                    break;
                }
            }
        }
        if all {
            hits.push((score, ix, e.glyph));
        }
    }
    hits.sort_by_key(|&(s, ix, _)| (s, ix));
    hits.into_iter().take(limit).map(|(_, _, g)| g).collect()
}

/// A readable name for an emoji: the first Spanish words when there are some, else the Unicode
/// (English) name. Empty for text that is not a known emoji.
pub fn display_name(glyph: &str) -> String {
    if let Some((_, es)) = SPANISH.iter().find(|(g, _)| *g == glyph) {
        let words: Vec<&str> = es.split_whitespace().take(3).collect();
        let s = words.join(" ");
        let mut c = s.chars();
        return match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => String::new(),
        };
    }
    emojis::get(glyph)
        .map(|e| {
            let n = e.name();
            let mut c = n.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .unwrap_or_default()
}

/// Whether `s` is a single emoji the data knows (the page icon may also be free text in old notebooks).
pub fn is_emoji(s: &str) -> bool {
    emojis::get(s.trim()).is_some()
}

/// Put `glyph` first in a recent list of at most `max`, without duplicates.
pub fn push_recent(recent: &mut Vec<String>, glyph: &str, max: usize) {
    recent.retain(|r| r != glyph);
    recent.insert(0, glyph.to_string());
    recent.truncate(max);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spanish_and_english_words_find_the_same_emoji() {
        assert_eq!(search("casa", 5).first(), Some(&"🏠"));
        assert!(search("house", 10).contains(&"🏠"));
        assert!(search("corazón", 10).contains(&"❤️"), "accents are ignored");
        assert!(search("CORAZON rojo", 10).contains(&"❤️"));
        assert!(search("cohete", 3).contains(&"🚀"));
        assert!(search("rocket", 3).contains(&"🚀"));
        assert!(search("", 3).is_empty());
        assert!(search("zzzzqqq", 3).is_empty());
    }

    #[test]
    fn exact_words_rank_before_prefixes() {
        // «sol» is a Spanish word of ☀️; «solo»/«soldier» only start with it
        let sol = search("sol", 8);
        assert!(sol[..3].contains(&"☀️"), "{sol:?}");
        assert!(search("lib", 50).contains(&"📚"));
    }

    #[test]
    fn every_spanish_entry_is_a_known_shown_emoji() {
        for (g, words) in SPANISH {
            let e = emojis::get(g).unwrap_or_else(|| panic!("{g} is not an emoji"));
            assert!(shown(e), "{g} is newer than the fonts we target");
            assert!(!words.trim().is_empty(), "{g}: no keywords");
        }
        for q in QUICK {
            assert!(emojis::get(q).is_some(), "{q}");
        }
    }

    #[test]
    fn groups_cover_the_data_and_skin_tones_are_left_out() {
        let total: usize = (1..CATEGORIES.len()).map(|i| group_emojis(i).len()).sum();
        assert_eq!(total, data().len());
        assert!(group_emojis(0).is_empty());
        assert!(group_emojis(1).starts_with(&["😀"]));
        assert!(!data().iter().any(|e| e.glyph == "👋🏽"));
    }
}
