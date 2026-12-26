//! Emoji picker: the emoji data (from the `emojis` crate: Unicode names and groups), a search that
//! understands English names, GitHub shortcodes and Spanish words for the common emojis, and the
//! [`EmojiPicker`] popover body (search slot, «Quitar», category tabs, grid, name of the highlighted one).
//!
//! The picker is stateless like every component here: the owner keeps the query, the tab, the
//! highlighted cell and the scroll handle, computes the cells with [`cells`] and gets clicks back.

use std::rc::Rc;
use std::sync::OnceLock;

use gpui::{
    AnyElement, App, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement,
    RenderOnce, ScrollHandle, SharedString, StatefulInteractiveElement, Styled, Window, div,
};

use gpui::prelude::FluentBuilder as _;

use crate::interact::{Feel, handler, interactive};
use crate::primitives::Button;
use crate::tokens;

type PictureOf = fn(&str, &mut App) -> Option<std::sync::Arc<gpui::Image>>;
struct Pictures(PictureOf);
impl gpui::Global for Pictures {}

/// Who gives the pictures that are icons.
pub fn set_pictures(f: PictureOf, cx: &mut App) {
    cx.set_global(Pictures(f));
}

/// The icon of a page or a callout: an emoji or a letter, as text, or a picture of the notebook
/// (`folio_core::icon::is_picture`), drawn at `size`. Never the name of the picture.
#[derive(IntoElement)]
pub struct Glyph {
    icon: SharedString,
    size: gpui::Pixels,
}

impl Glyph {
    pub fn new(icon: impl Into<SharedString>) -> Self {
        Self { icon: icon.into(), size: gpui::px(16.) }
    }
    /// Side of a picture; an emoji follows the size of the text.
    pub fn size(mut self, size: gpui::Pixels) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for Glyph {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui::StyledImage as _;
        let i = self.icon.trim();
        if !(i.starts_with("attachments/") || i.starts_with("custom_icon:")) {
            return div().flex_none().child(self.icon).into_any_element();
        }
        let found = cx.try_global::<Pictures>().map(|p| p.0).and_then(|f| f(i, cx));
        match found {
            Some(p) => gpui::img(p).size(self.size).flex_none().object_fit(gpui::ObjectFit::Contain).into_any_element(),
            None => {
                let c = tokens(cx).text_faint;
                crate::Icon::new(crate::IconName::FileText).size(self.size).color(c).into_any_element()
            }
        }
    }
}

/// Cells per row of the grid.
pub const COLUMNS: usize = 9;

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

/// What the grid shows: one or more sections of emojis.
pub struct Cells {
    /// (heading, emojis) in order; the flat index of a cell counts across sections.
    pub sections: Vec<(SharedString, Vec<SharedString>)>,
}

impl Cells {
    /// Number of cells.
    pub fn len(&self) -> usize {
        self.sections.iter().map(|(_, v)| v.len()).sum()
    }
    /// No cells at all.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// The emoji of flat index `ix`.
    pub fn get(&self, ix: usize) -> Option<&SharedString> {
        let mut i = ix;
        for (_, v) in &self.sections {
            if i < v.len() {
                return v.get(i);
            }
            i -= v.len();
        }
        None
    }
    /// The highlighted cell after an arrow key: `dx` ±1 along the row, `dy` ±1 row. Rows are counted
    /// inside each section (sections start a new row), as they are drawn.
    pub fn step(&self, from: usize, dx: i32, dy: i32) -> usize {
        let n = self.len();
        if n == 0 {
            return 0;
        }
        let from = from.min(n - 1);
        if dx != 0 {
            return (from as i64 + dx as i64).clamp(0, n as i64 - 1) as usize;
        }
        // (section start, row in section, column) of every cell, in order: move by rows.
        let pos = |ix: usize| {
            let mut start = 0;
            for (_, v) in &self.sections {
                if ix < start + v.len() {
                    let local = ix - start;
                    return (start, v.len(), local / COLUMNS, local % COLUMNS);
                }
                start += v.len();
            }
            (0, 0, 0, 0)
        };
        let (start, len, row, col) = pos(from);
        let rows = len.div_ceil(COLUMNS);
        if dy > 0 {
            if row + 1 < rows {
                return (start + ((row + 1) * COLUMNS + col).min(len - 1)).min(n - 1);
            }
            // first row of the next section
            let next = start + len;
            if next < n {
                let (s2, l2, _, _) = pos(next);
                return s2 + col.min(l2 - 1);
            }
            from
        } else if dy < 0 {
            if row > 0 {
                return start + (row - 1) * COLUMNS + col;
            }
            if start == 0 {
                return from;
            }
            // last row of the previous section
            let (s2, l2, _, _) = pos(start - 1);
            let last_row = (l2 - 1) / COLUMNS;
            s2 + (last_row * COLUMNS + col).min(l2 - 1)
        } else {
            from
        }
    }
    /// Child of the grid element (section headings and rows, in order) that holds flat index `ix`.
    pub fn child_of(&self, ix: usize) -> usize {
        let mut start = 0;
        let mut child = 0;
        for (_, v) in &self.sections {
            child += 1; // the heading
            if ix < start + v.len() {
                return child + (ix - start) / COLUMNS;
            }
            start += v.len();
            child += v.len().div_ceil(COLUMNS);
        }
        child
    }
    /// Row of the grid (as drawn, section headings not counted) of flat index `ix`.
    pub fn row_of(&self, ix: usize) -> usize {
        let mut start = 0;
        let mut rows = 0;
        for (_, v) in &self.sections {
            if ix < start + v.len() {
                return rows + (ix - start) / COLUMNS;
            }
            start += v.len();
            rows += v.len().div_ceil(COLUMNS);
        }
        rows
    }
}

/// The cells for a query or a tab: search results across every group, the user's `recent` ones
/// plus the quick picks, or a group.
pub fn cells(query: &str, tab: usize, recent: &[String]) -> Cells {
    if !query.trim().is_empty() {
        let found = search(query, 300);
        let label = if found.is_empty() {
            folio_i18n::tr!("ui-emoji-no-results")
        } else {
            folio_i18n::tr!("ui-emoji-results")
        };
        return Cells {
            sections: vec![(
                label.into(),
                found.into_iter().map(SharedString::from).collect(),
            )],
        };
    }
    if tab == 0 {
        let mut sections = Vec::new();
        if !recent.is_empty() {
            sections.push((
                folio_i18n::tr!("ui-emoji-recent").into(),
                recent
                    .iter()
                    .map(|s| SharedString::from(s.clone()))
                    .collect(),
            ));
        }
        let quick: Vec<SharedString> = QUICK
            .iter()
            .filter(|q| !recent.iter().any(|r| r == *q))
            .map(|q| SharedString::from(*q))
            .collect();
        sections.push((folio_i18n::tr!("ui-emoji-frequent").into(), quick));
        return Cells { sections };
    }
    let label = CATEGORIES.get(tab).map(|c| c.label()).unwrap_or("");
    Cells {
        sections: vec![(
            label.into(),
            group_emojis(tab)
                .into_iter()
                .map(SharedString::from)
                .collect(),
        )],
    }
}

/// Put `glyph` first in a recent list of at most `max`, without duplicates.
pub fn push_recent(recent: &mut Vec<String>, glyph: &str, max: usize) {
    recent.retain(|r| r != glyph);
    recent.insert(0, glyph.to_string());
    recent.truncate(max);
}

type PickHandler = Rc<dyn Fn(&SharedString, &mut Window, &mut App)>;
type IndexHandler = Rc<dyn Fn(&usize, &mut Window, &mut App)>;

/// Body of the emoji popover: search slot and «Quitar» on top, category tabs, the scrollable grid and
/// the name of the highlighted emoji. Put it inside a [`crate::overlays::Popover`] (or `floating`).
#[derive(IntoElement)]
pub struct EmojiPicker {
    id: ElementId,
    search: Option<AnyElement>,
    cells: Cells,
    tab: usize,
    searching: bool,
    selected: Option<usize>,
    scroll: ScrollHandle,
    on_pick: Option<PickHandler>,
    on_tab: Option<IndexHandler>,
    on_hover: Option<IndexHandler>,
    on_remove: Option<crate::interact::Handler>,
    as_text: Option<(SharedString, crate::interact::Handler)>,
    under: Option<AnyElement>,
}

impl EmojiPicker {
    /// A picker showing `cells` with the tab `tab` of [`CATEGORIES`] active; `scroll` is the grid's
    /// scroll handle (kept by the owner so the highlighted row can be scrolled into view).
    pub fn new(id: impl Into<ElementId>, cells: Cells, tab: usize, scroll: ScrollHandle) -> Self {
        Self {
            id: id.into(),
            search: None,
            cells,
            tab,
            searching: false,
            selected: None,
            scroll,
            on_pick: None,
            on_tab: None,
            on_hover: None,
            on_remove: None,
            as_text: None,
            under: None,
        }
    }
    /// The search field (owned by the caller).
    pub fn search(mut self, field: impl IntoElement) -> Self {
        self.search = Some(field.into_any_element());
        self
    }
    /// Something of the owner's under the grid (its own pictures).
    pub fn under(mut self, el: impl IntoElement) -> Self {
        self.under = Some(el.into_any_element());
        self
    }
    /// Offer `text`, as typed, as the icon itself.
    pub fn as_text(mut self, text: impl Into<SharedString>, f: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.as_text = Some((text.into(), crate::interact::handler(f)));
        self
    }
    /// A query is typed: the tabs are dimmed (results come from every group).
    pub fn searching(mut self, yes: bool) -> Self {
        self.searching = yes;
        self
    }
    /// Highlighted cell (keyboard or mouse), as a flat index into the cells.
    pub fn selected(mut self, ix: Option<usize>) -> Self {
        self.selected = ix;
        self
    }
    /// Called with the emoji clicked.
    pub fn on_pick(mut self, f: impl Fn(&SharedString, &mut Window, &mut App) + 'static) -> Self {
        self.on_pick = Some(Rc::new(f));
        self
    }
    /// Called with the index of the tab clicked.
    pub fn on_tab(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_tab = Some(Rc::new(f));
        self
    }
    /// Called with the flat index of the cell under the mouse.
    pub fn on_hover(mut self, f: impl Fn(&usize, &mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Rc::new(f));
        self
    }
    /// Show «Quitar» (the page has an icon) and call this when it is pressed.
    pub fn on_remove(
        mut self,
        f: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_remove = Some(handler(f));
        self
    }
}

impl RenderOnce for EmojiPicker {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = tokens(cx).clone();
        let cell = t.control_md + t.space_0_5;
        let top = div()
            .flex()
            .items_center()
            .gap(t.space_2)
            .children(self.search.map(|s| div().flex_1().min_w_0().child(s)))
            .children(self.on_remove.clone().map(|h| {
                Button::new(("emoji-remove", 0usize), folio_i18n::tr!("common-remove"))
                    .ghost()
                    .sm()
                    .on_click(move |e, w, cx| h(e, w, cx))
            }));
        let tabs = div().flex().items_center().gap(t.space_0_5).children(
            CATEGORIES.iter().enumerate().map(|(i, c)| {
                let active = i == self.tab && !self.searching;
                let on_tab = self.on_tab.clone();
                let el = div()
                    .id(("emoji-tab", i))
                    .size(t.control_sm)
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(t.radius_sm)
                    .when(active, |d| d.bg(t.chip))
                    .text_size(t.text_lg)
                    .line_height(t.control_sm)
                    // Inactive tabs are quieter: the emoji keeps its colours, so it is faded instead
                    // (the hover fill comes from `interactive`, which owns the hover style).
                    .opacity(if active { 1. } else { 0.6 })
                    .child(c.glyph)
                    .tooltip(crate::primitives::Tooltip::text(c.label()));
                let h = on_tab.map(|f| handler(move |_, w, cx| f(&i, w, cx)));
                interactive(el, &t, false, h, Feel::bg(t.surface_raised_hover, t.chip))
            }),
        );
        // Grid: one heading per section, rows of COLUMNS cells, all direct children of the scrolled
        // element so `ScrollHandle::scroll_to_item(Cells::child_of(ix))` brings a cell into view.
        let mut grid = div()
            .id(("emoji-grid", 0usize))
            .h(t.cover_height * 2.)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .gap(t.space_0_5);
        let mut flat = 0usize;
        for (s_ix, (label, items)) in self.cells.sections.iter().enumerate() {
            grid = grid.child(
                div()
                    .flex_none()
                    .pt(if s_ix == 0 { t.space_0_5 } else { t.space_2 })
                    .pb(t.space_1)
                    .text_size(t.text_xs)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_faint)
                    .child(label.clone()),
            );
            for chunk in items.chunks(COLUMNS) {
                let mut row = div().flex_none().flex();
                for g in chunk {
                    let ix = flat;
                    flat += 1;
                    let selected = self.selected == Some(ix);
                    let pick = self.on_pick.clone();
                    let hover = self.on_hover.clone();
                    let glyph = g.clone();
                    let el = div()
                        .id(("emoji-cell", ix))
                        .size(cell)
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(t.radius_sm)
                        .text_size(t.text_h2)
                        .line_height(cell)
                        .when(selected, |d| d.bg(t.chip))
                        .on_hover(move |on: &bool, w, cx| {
                            if *on && let Some(h) = &hover {
                                h(&ix, w, cx);
                            }
                        })
                        .child(g.clone());
                    let h = pick.map(|f| handler(move |_, w, cx| f(&glyph, w, cx)));
                    row = row.child(interactive(
                        el,
                        &t,
                        false,
                        h,
                        Feel::bg(t.surface_raised_hover, t.chip),
                    ));
                }
                grid = grid.child(row);
            }
        }
        if self.cells.is_empty() {
            grid = grid.child(
                div()
                    .flex_none()
                    .py(t.space_4)
                    .text_size(t.text_sm)
                    .text_color(t.text_faint)
                    .child(folio_i18n::tr!("ui-emoji-try-another")),
            );
        }
        if let Some((text, h)) = self.as_text {
            grid = grid.child(
                div().flex_none().pt(t.space_1).child(
                    crate::primitives::Button::new("emoji-as-text", folio_i18n::tr!("ui-emoji-as-text", text = text.as_ref())).sm().outline().on_click(move |e, w, cx| h(e, w, cx)),
                ),
            );
        }
        let current = self.selected.and_then(|i| self.cells.get(i)).cloned();
        let footer = div()
            .h(t.control_md)
            .flex()
            .items_center()
            .gap(t.space_2)
            .border_t_1()
            .border_color(t.border_subtle)
            .pt(t.space_1_5)
            .when_some(current, |d, g| {
                let name = display_name(&g);
                d.child(div().text_size(t.text_xl).child(g)).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(t.text_xs)
                        .text_color(t.text_secondary)
                        .child(name),
                )
            });
        div()
            .id(self.id)
            .w(cell * COLUMNS as f32)
            .flex()
            .flex_col()
            .gap(t.space_2)
            .child(top)
            .child(tabs)
            .child(grid)
            .children(self.under)
            .child(footer)
    }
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

    #[test]
    fn recents_and_cells() {
        let mut r = vec!["🚀".to_string(), "📄".to_string()];
        push_recent(&mut r, "📄", 3);
        assert_eq!(r, ["📄", "🚀"]);
        push_recent(&mut r, "⭐", 2);
        assert_eq!(r, ["⭐", "📄"]);
        let c = cells("", 0, &r);
        assert_eq!(c.sections[0].1.len(), 2);
        // the quick picks do not repeat the recent ones
        assert!(!c.sections[1].1.iter().any(|g| g.as_ref() == "📄"));
        assert_eq!(c.get(0).map(|s| s.as_ref()), Some("⭐"));
        assert_eq!(
            c.get(2).map(|s| s.as_ref()),
            c.sections[1].1.first().map(|s| s.as_ref())
        );
        let none = cells("zzzzqqq", 0, &r);
        assert!(none.is_empty());
        assert_eq!(none.sections[0].0.as_ref(), "Sin resultados");
    }

    #[test]
    fn arrow_keys_move_by_cells_and_rows_across_sections() {
        let s = |n: usize| {
            (0..n)
                .map(|i| SharedString::from(i.to_string()))
                .collect::<Vec<_>>()
        };
        // section A: 2 cells (one row), section B: 20 cells (rows of 9)
        let c = Cells {
            sections: vec![("A".into(), s(2)), ("B".into(), s(20))],
        };
        assert_eq!(c.step(0, 1, 0), 1);
        assert_eq!(c.step(0, -1, 0), 0);
        assert_eq!(
            c.step(1, 0, 1),
            3,
            "down from A's 2nd cell lands in B's first row, same column"
        );
        assert_eq!(c.step(2, 0, 1), 11);
        assert_eq!(c.step(11, 0, -1), 2);
        assert_eq!(
            c.step(2, 0, -1),
            0,
            "up from B's first row goes to A's last row"
        );
        assert_eq!(c.step(19, 0, 1), 21, "the short last row clamps");
        assert_eq!(c.step(11, 0, 1), 20);
        assert_eq!(c.step(21, 0, 1), 21);
        assert_eq!(c.row_of(0), 0);
        assert_eq!(c.row_of(2), 1);
        assert_eq!(c.row_of(11), 2);
        assert_eq!(c.child_of(0), 1);
        assert_eq!(
            c.child_of(2),
            3,
            "heading A, row A, heading B, then B's first row"
        );
        assert_eq!(c.child_of(11), 4);
    }

    #[test]
    fn category_tabs_are_emojis_of_their_group() {
        for (i, c) in CATEGORIES.iter().enumerate() {
            assert!(is_emoji(c.glyph), "{} is not an emoji", c.glyph);
            if i > 0 {
                assert!(group_emojis(i).contains(&c.glyph), "{} is not in «{}»", c.glyph, c.label());
            }
        }
    }

    #[test]
    fn names_prefer_spanish() {
        assert_eq!(display_name("🏠"), "Casa hogar");
        assert_eq!(display_name("🦖"), "T-Rex");
        assert!(is_emoji("📄") && !is_emoji("hola"));
    }
}
