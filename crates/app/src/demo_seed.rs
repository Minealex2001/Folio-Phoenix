//! Test-only seed of a lived-in demo notebook (invented Spanish content) for presentation
//! screenshots. `FOLIO_SHOWCASE_DIR=<dir>` makes it; does nothing otherwise.
//! Pages have no icon: the store has no API to set one.

use folio_core::Block;
use folio_core::calendar::{Calendar, ItemData, OwnEvent, When, Wall};
use folio_store::Store;
use folio_store::queries::iso_date;
use serde_json::{Map, Value, json};

const DAY_MS: i64 = 86_400_000;

fn blk(kind: &str, text: &str) -> Block {
    Block { id: String::new(), kind: kind.into(), text: text.into(), depth: 0, checked: None, extra: Map::new() }
}

/// Appends blocks to a page, in order, then drops the empty first paragraph a new page has.
struct Page<'a> {
    st: &'a mut Store,
    id: String,
    last: Option<String>,
}

impl Page<'_> {
    fn add(&mut self, b: Block) -> String {
        let first = format!("{}_b0", self.id);
        let (prev, next) = match &self.last {
            Some(l) => (Some(l.as_str()), None),
            None => (None, Some(first.as_str())),
        };
        let id = self.st.insert_block(&self.id, prev, next, &b).unwrap().id;
        self.last = Some(id.clone());
        id
    }
    fn p(&mut self, kind: &str, text: &str) {
        self.add(blk(kind, text));
    }
    fn nested(&mut self, kind: &str, text: &str, depth: u32) {
        let mut b = blk(kind, text);
        b.depth = depth;
        self.add(b);
    }
    fn todo(&mut self, text: &str, done: bool) {
        let mut b = blk("todo", text);
        b.checked = Some(done);
        self.add(b);
    }
    fn task(&mut self, v: Value) {
        self.add(blk("task", &v.to_string()));
    }
    fn done(self) {
        let _ = self.st.delete_block(&self.id, &format!("{}_b0", self.id));
    }
}

fn page<'a>(st: &'a mut Store, parent: Option<&str>, title: &str) -> (Page<'a>, String) {
    let id = st.create_page(parent, title).unwrap().id;
    (Page { st, id: id.clone(), last: None }, id)
}

fn link(title: &str, id: &str) -> String {
    crate::mention::markdown(title, id).trim_end().to_string()
}

fn task(title: &str, col: &str, status: &str, prio: &str, due: i64, who: &str, tags: &[&str], subs: &[(&str, bool)]) -> Value {
    let subtasks: Vec<Value> = subs.iter().enumerate().map(|(i, (t, d))| json!({"id": format!("s{i}"), "title": t, "status": if *d { "done" } else { "todo" }})).collect();
    json!({"v": 4, "title": title, "status": status, "columnId": col, "priority": prio, "dueDate": iso_date(due),
           "assignee": who, "tags": tags, "subtasks": subtasks})
}

fn ev(cal: &str, id: &str, title: &str, start: When, end: Option<When>, location: &str, rrule: Option<&str>) -> OwnEvent {
    let mut d = ItemData::new(title, start, end);
    d.location = location.into();
    d.rrule = rrule.map(str::to_string);
    OwnEvent { id: id.into(), calendar_id: cal.into(), data: d }
}

type Turns<'a> = &'a [(&'a str, &'a str)];

#[allow(clippy::too_many_arguments)]
fn meeting(pid: &mut Page, wav: &std::path::Path, title: &str, started_ms: i64, minutes: i64, turns: Turns, summary: Value, marks: Value, tags: &[&str]) {
    quiet_wav(wav, minutes as u32 * 60, started_ms as u32);
    let (stored, _) = crate::attach::add_any_file(pid.st, wav).unwrap();
    let dur = minutes * 60_000;
    let n = turns.len() as i64;
    let segs: Vec<Value> = turns.iter().enumerate().map(|(i, (s, t))| json!({"startMs": dur * i as i64 / n + (i as i64 % 3) * 2_000, "speaker": s, "text": t})).collect();
    let text = turns.iter().map(|(s, t)| format!("{s}: {t}")).collect::<Vec<_>>().join("\n");
    let mut b = blk("meeting_note", &text);
    for (k, v) in [
        ("url", Value::from(stored.path)),
        ("meetingNoteTitle", title.into()),
        ("meetingNoteSegments", segs.into()),
        ("meetingNoteDurationMs", dur.into()),
        ("meetingNoteModel", "Whisper Large v3 Turbo".into()),
        ("meetingNoteLanguage", "es".into()),
        ("meetingNoteStartedAtMs", started_ms.into()),
        ("meetingNoteSummary", summary),
        ("meetingNoteBookmarks", marks),
        ("meetingNoteTags", tags.to_vec().into()),
    ] {
        b.extra.insert(k.into(), v);
    }
    pid.add(b);
}

fn quiet_wav(path: &std::path::Path, secs: u32, seed0: u32) {
    let mut w = folio_meeting::wav::WavWriter::create(path, 1, 8_000).unwrap();
    let mut seed = seed0;
    let buf: Vec<i16> = (0..8_000 * secs).map(|_| { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); ((seed >> 24) as i16 - 128) / 8 }).collect();
    w.write(&buf).unwrap();
    w.finish().unwrap();
}

#[test]
fn seed_showcase_notebook() {
    let Ok(dir) = std::env::var("FOLIO_SHOWCASE_DIR") else { return };
    let dir = std::path::PathBuf::from(dir);
    folio_store::fs::create_dir_all(&dir).unwrap();
    let now = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).unwrap().as_millis() as i64;
    let today = now.div_euclid(DAY_MS);
    let monday = today - (today + 3).rem_euclid(7);
    let at = |d: i64, h: i64, m: i64| (today + d) * DAY_MS + (h - 1) * 3_600_000 + m * 60_000; // Spain, winter
    let opts = folio_store::StoreOptions { synchronous: folio_store::Synchronous::Normal, actor: "folio-app".into(), cache_kib: 16 * 1024, ..Default::default() };
    let made = crate::opener::create_notebook_with(&dir, "Estudio Cometa", "leaf", None, false).unwrap();
    let mut st = crate::keys::open_store(&made.info.db, opts).unwrap();

    // ---- page tree
    let root = st.page_tree().unwrap()[0].meta.id.clone();
    st.rename_page(&root, "Cometa — app de viajes").unwrap();
    let mut mk = |parent: Option<&str>, t: &str| st.create_page(parent, t).unwrap().id;
    let road = mk(Some(&root), "Hoja de ruta 2027");
    let launch = mk(Some(&root), "Lanzamiento de la versión 2.0");
    let design = mk(Some(&root), "Decisiones de diseño");
    let team = mk(None, "Equipo");
    let rituals = mk(Some(&team), "Reuniones y rituales");
    let sprint = mk(Some(&rituals), "Planificación del sprint 14");
    let review = mk(Some(&rituals), "Revisión de diseño: mapa offline");
    let support = mk(Some(&rituals), "Sincronía con soporte");
    let onboarding = mk(Some(&team), "Guía de bienvenida");
    let research = mk(None, "Investigación");
    let interviews = mk(Some(&research), "Entrevistas con viajeros");
    let ideas = mk(Some(&research), "Ideas sueltas");
    let week = mk(None, "Semana en curso");

    // ---- the rich page
    {
        let mut p = Page { st: &mut st, id: root.clone(), last: None };
        p.p("h1", "Cometa en una página");
        p.p("paragraph", &format!("Cometa ayuda a **planificar viajes en grupo** sin hojas de cálculo: itinerario, gastos compartidos y mapas que funcionan sin cobertura. Esta página es el punto de partida del equipo; el detalle vive en {} y {}.", link("Hoja de ruta 2027", &road), link("Lanzamiento de la versión 2.0", &launch)));
        p.add({ let mut b = blk("callout", "Objetivo del trimestre: llegar a **5.000 viajes planificados** y bajar el tiempo de creación de un itinerario a menos de 3 minutos."); b.extra.insert("icon".into(), "🎯".into()); b });
        p.p("h2", "Qué hay en esta versión");
        for t in ["Mapas sin conexión por región, con descarga en segundo plano", "Gastos compartidos con reparto automático y liquidación al final del viaje", "Itinerario colaborativo: cada persona propone y el grupo vota", "Recordatorios de salida según el tráfico y el aeropuerto"] { p.p("bullet", t); }
        p.p("h2", "Principios que seguimos");
        p.p("quote", "Si tienes que explicar la pantalla, la pantalla está mal. — Lucía, tras la primera ronda de pruebas");
        p.p("paragraph", &format!("Las decisiones de interfaz están en {}; lo que hemos aprendido de los viajeros, en {}. Para el ritmo del equipo mira {}.", link("Decisiones de diseño", &design), link("Entrevistas con viajeros", &interviews), link("Reuniones y rituales", &rituals)));
        p.p("h2", "Antes de la próxima release");
        p.todo("Cerrar el diseño del mapa offline", true);
        p.todo("Medir el consumo de batería con el mapa descargado", true);
        p.todo("Redactar las notas de la versión 2.0", false);
        p.todo("Preparar la demo para el comité del jueves", false);
        p.p("h3", "Ejemplo: cálculo del reparto");
        p.add({ let mut b = blk("code", "fn reparto(gastos: &[Gasto], personas: usize) -> Vec<Saldo> {\n    let total: f64 = gastos.iter().map(|g| g.importe).sum();\n    let parte = total / personas as f64;\n    gastos.saldos().map(|s| s.restar(parte)).collect()\n}"); b.extra.insert("codeLanguage".into(), "rust".into()); b });
        p.p("divider", "");
        p.add({ let mut b = blk("bookmark", "Cómo diseñar para el viajero distraído"); b.extra.insert("url".into(), "https://ejemplo.org/diseno-viajero-distraido".into()); b });
        p.add(blk("toc", ""));
        p.done();
    }

    // ---- other plain pages
    {
        let mut p = Page { st: &mut st, id: road.clone(), last: None };
        p.p("paragraph", &format!("Tres apuestas para el año, apoyadas en {}. Todo lo que no encaje aquí espera en {}.", link("Decisiones de diseño", &design), link("Ideas sueltas", &ideas)));
        p.p("h2", "Primer trimestre");
        for t in ["Versión 2.0 con mapas sin conexión", "Pagos integrados para gastos compartidos", "Primera versión en tablet"] { p.p("numbered", t); }
        p.p("h2", "Segundo trimestre");
        for t in ["Invitaciones por enlace, sin crear cuenta", "Plantillas de viaje: escapada, ruta en coche, interrail"] { p.p("numbered", t); }
        p.done();
        let mut p = Page { st: &mut st, id: design.clone(), last: None };
        p.p("callout", "Toda decisión se apunta con fecha y motivo. Si la cambiamos, la tachamos, no la borramos.");
        p.p("h3", "Mapa offline: descarga por región, no por ruta");
        p.p("paragraph", &format!("Las rutas cambian; las regiones no. Lo discutimos en {}.", link("Revisión de diseño: mapa offline", &review)));
        p.p("h3", "Votación en el itinerario con tres reacciones");
        p.p("paragraph", &format!("Más de tres opciones confundía en las pruebas con grupos de seis personas (ver {}).", link("Entrevistas con viajeros", &interviews)));
        p.done();
        let mut p = Page { st: &mut st, id: team.clone(), last: None };
        p.p("paragraph", "Somos cinco: Marta (producto), Iván (móvil), Lucía (diseño), Diego (backend) y Noa (soporte).");
        p.p("paragraph", &format!("Si acabas de llegar, empieza por {}.", link("Guía de bienvenida", &onboarding)));
        p.done();
        let mut p = Page { st: &mut st, id: onboarding.clone(), last: None };
        p.p("paragraph", &format!("Antes de nada, lee la {}.", link("Hoja de ruta 2027", &road)));
        for t in ["Pedir acceso al repositorio y a la cuenta de pruebas", "Instalar la versión de desarrollo en tu móvil", "Leer la hoja de ruta y las decisiones de diseño", "Apuntarte a la sincronía de los lunes"] { p.todo(t, false); }
        p.done();
        let mut p = Page { st: &mut st, id: interviews.clone(), last: None };
        p.p("quote", "Voy con el mapa descargado porque en la montaña no hay nada. Lo malo es que siempre se me olvida descargarlo.");
        p.p("paragraph", &format!("Patrón repetido en 6 de 8 entrevistas: descargan el mapa tarde o nunca. De ahí la descarga automática, recogida en {}.", link("Decisiones de diseño", &design)));
        p.p("bullet", "Les molesta que alguien deba “llevar las cuentas”");
        p.p("bullet", "Quieren ver quién ha votado qué, pero sin presión");
        p.done();
        let mut p = Page { st: &mut st, id: ideas.clone(), last: None };
        p.p("paragraph", &format!("Candidatas para la {}.", link("Hoja de ruta 2027", &road)));
        for t in ["Modo “vuelta a casa”: ruta más corta con transbordos", "Álbum compartido del viaje", "Aviso si el vuelo se retrasa más de 40 minutos"] { p.p("bullet", t); }
        p.done();
        let mut p = Page { st: &mut st, id: rituals.clone(), last: None };
        p.p("paragraph", "Sincronía los lunes, revisión de diseño cada dos semanas y planificación al inicio de cada sprint.");
        p.done();
    }

    // ---- kanban
    {
        let col = |id: &str, t: &str, c: u32| json!({"id": id, "title": t, "colorArgb": c});
        let cfg = json!({"v": 1, "viewMode": "kanban", "includeSimpleTodos": false, "columns": [
            col("todo", "Por hacer", 0xFF90A4AE), col("in_progress", "En curso", 0xFF42A5F5), col("review", "En revisión", 0xFFAB47BC), col("done", "Hecho", 0xFF66BB6A)]});
        let d = |n: i64| today + n;
        let mut p = Page { st: &mut st, id: launch.clone(), last: None };
        p.p("paragraph", "Tablero del sprint 14. Fecha objetivo de publicación: el jueves de la semana que viene.");
        p.add(blk("kanban", &cfg.to_string()));
        p.task(task("Pantalla de descarga del mapa offline", "in_progress", "in_progress", "high", d(1), "Iván", &["móvil"], &[("Estados de progreso", true), ("Reanudar descarga", false), ("Mensaje sin espacio", false)]));
        p.task(task("Liquidación de gastos al terminar el viaje", "review", "in_progress", "highest", d(0), "Diego", &["backend"], &[("Endpoint de saldos", true), ("Redondeo por persona", true)]));
        p.task(task("Revisar textos de los avisos de salida", "todo", "todo", "medium", d(3), "Lucía", &["diseño"], &[]));
        p.task(task("Prueba de carga del itinerario colaborativo", "todo", "todo", "high", d(2), "Diego", &["backend"], &[("Escenario de 200 usuarios", false), ("Informe de resultados", false)]));
        p.task(task("Icono y capturas para la tienda", "in_progress", "in_progress", "medium", d(4), "Lucía", &["diseño", "tienda"], &[]));
        p.task(task("Corregir el fallo de zona horaria en recordatorios", "review", "in_progress", "high", d(-1), "Iván", &["móvil"], &[]));
        p.task(task("Notas de la versión 2.0", "todo", "todo", "low", d(5), "Marta", &["producto"], &[]));
        p.task(task("Guion de la demo del jueves", "todo", "todo", "medium", d(2), "Marta", &["producto"], &[("Esquema", true), ("Ensayo con el equipo", false)]));
        p.task(task("Migrar el almacenamiento de imágenes", "done", "done", "medium", d(-3), "Diego", &["backend"], &[]));
        p.task(task("Pruebas con viajeros: segunda ronda", "done", "done", "high", d(-4), "Noa", &["investigación"], &[]));
        p.done();

        let mut p = Page { st: &mut st, id: week.clone(), last: None };
        p.p("paragraph", &format!("Lo que tengo que mover yo esta semana, fuera del tablero de {}.", link("Lanzamiento de la versión 2.0", &launch)));
        p.task(task("Enviar el informe de pruebas al comité", "todo", "todo", "highest", d(0), "Tú", &["producto"], &[]));
        p.task(task("Responder a los viajeros del grupo beta", "todo", "in_progress", "medium", d(1), "Tú", &["soporte"], &[("Agrupar por tema", true), ("Redactar respuesta tipo", false)]));
        p.task(task("Reservar sala para la demo", "todo", "todo", "low", d(6), "Tú", &[], &[]));
        p.task(task("Renovar el dominio de la web", "todo", "todo", "high", d(-2), "Tú", &["admin"], &[]));
        p.todo("Llamar a la imprenta por las pegatinas", false);
        p.todo("Pedir presupuesto del seguro de viajes", false);
        p.todo("Archivar la encuesta del primer trimestre", true);
        p.done();
    }

    // ---- calendar
    st.cal_ensure_defaults().unwrap();
    st.cal_put_calendar(&Calendar { id: "cal_equipo".into(), name: "Equipo".into(), color: "violet".into(), visible: true, sort: 2 }).unwrap();
    let t = |d: i64, h: u32, m: u32| When::Floating(Wall::new(d, h * 60 + m));
    let wk = |n: i64| monday + n;
    for e in [
        ev("cal_equipo", "e1", "Sincronía del equipo", t(monday, 10, 0), Some(t(monday, 10, 30)), "Sala Aurora", Some("FREQ=WEEKLY;BYDAY=MO")),
        ev("cal_trabajo", "e2", "Planificación del sprint 14", t(wk(0), 11, 0), Some(t(wk(0), 12, 30)), "Sala Aurora", None),
        ev("cal_trabajo", "e3", "Revisión de diseño: mapa offline", t(wk(1), 16, 0), Some(t(wk(1), 17, 0)), "Videollamada", None),
        ev("cal_trabajo", "e4", "Sincronía con soporte", t(wk(2), 12, 0), Some(t(wk(2), 12, 45)), "Videollamada", None),
        ev("cal_equipo", "e5", "Demo para el comité", t(wk(3), 10, 30), Some(t(wk(3), 11, 30)), "Sala grande", None),
        ev("cal_trabajo", "e6", "Entrega: versión 2.0 en las tiendas", When::Date(wk(3) + 7), None, "", None),
        ev("cal_personal", "e7", "Dentista", t(wk(2), 18, 0), Some(t(wk(2), 18, 45)), "Clínica Norte", None),
        ev("cal_personal", "e8", "Cena de equipo", t(wk(4), 21, 0), Some(t(wk(4), 23, 0)), "Restaurante La Plaza", None),
        ev("cal_equipo", "e9", "Jornada de puertas abiertas", When::Date(wk(0) + 14), Some(When::Date(wk(0) + 16)), "Oficina", None),
        ev("cal_personal", "e10", "Vacaciones de Marta", When::Date(wk(0) + 21), Some(When::Date(wk(0) + 26)), "", None),
        ev("cal_trabajo", "e11", "Retrospectiva del sprint 13", t(wk(0) - 3, 15, 0), Some(t(wk(0) - 3, 16, 0)), "Sala Aurora", None),
        ev("cal_trabajo", "e12", "Cierre de trimestre", When::Date(wk(0) + 19), None, "", None),
        ev("cal_equipo", "e13", "Taller con viajeros", t(wk(0) + 9, 17, 0), Some(t(wk(0) + 9, 19, 0)), "Oficina", None),
    ] { st.cal_put_event(&e).unwrap(); }

    // ---- meetings
    let wav = dir.join("silencio.wav");
    let m1: Turns = &[
        ("Marta", "Buenos días. Hoy cerramos el alcance del sprint 14 y repartimos el trabajo."),
        ("Tú", "Perfecto. Yo traigo el resultado de la segunda ronda de pruebas con viajeros."),
        ("Iván", "Antes de nada: la pantalla de descarga del mapa sigue sin estados de error."),
        ("Marta", "Eso es prioritario, sin ello no publicamos. ¿Cuánto te lleva?"),
        ("Iván", "Dos días si no cambia el diseño. Reanudar descargas es lo más delicado."),
        ("Tú", "En las pruebas, cuatro de seis personas cerraron la app a mitad de descarga."),
        ("Marta", "Entonces reanudar es obligatorio. Lo ponemos como subtarea de Iván."),
        ("Iván", "De acuerdo. Y necesito que Lucía confirme el mensaje de falta de espacio."),
        ("Tú", "Se lo pido hoy y lo tienes mañana por la mañana."),
        ("Marta", "Siguiente punto: la liquidación de gastos. ¿Cómo va?"),
        ("Iván", "Diego dice que el endpoint está y que falta el redondeo por persona."),
        ("Marta", "Ese redondeo me preocupa, la gente va a comprobarlo con la calculadora."),
        ("Tú", "Propongo que la última persona absorba el céntimo, como hacen otras apps."),
        ("Marta", "Me parece justo, lo dejamos escrito en las decisiones de diseño."),
        ("Iván", "¿Y la demo del jueves? Necesitamos una versión estable el miércoles."),
        ("Marta", "Congelamos el miércoles a mediodía. Después, solo correcciones."),
        ("Tú", "Yo preparo el guion y lo ensayamos el martes por la tarde."),
        ("Marta", "Genial. Resumo: mapa offline con reanudación, redondeo acordado y congelación el miércoles."),
        ("Iván", "Anotado. Me pongo con ello ahora mismo."),
    ];
    let m2: Turns = &[
        ("Lucía", "Os enseño la última versión del mapa offline. Fijaos en la barra de progreso."),
        ("Tú", "Se ve muy limpia. ¿Qué pasa si hay varias regiones descargándose a la vez?"),
        ("Diego", "Las ponemos en cola, de una en una, para no saturar la conexión."),
        ("Lucía", "En el diseño aparece la cola como una lista corta debajo de la región activa."),
        ("Tú", "Me gusta. Pero el botón de pausar queda muy pegado al de cancelar."),
        ("Lucía", "Tienes razón, lo separo y cambio el color del de cancelar."),
        ("Diego", "Una duda técnica: ¿mostramos el tamaño total antes de descargar?"),
        ("Lucía", "Sí, y avisamos si la conexión es de datos móviles."),
        ("Tú", "Eso lo pidieron varios viajeros en las entrevistas, así que va."),
        ("Diego", "Entonces necesito el tamaño de cada región desde el servidor. Lo añado hoy."),
        ("Lucía", "Perfecto. ¿Y los iconos de cada región? Tengo dos propuestas."),
        ("Tú", "La segunda, la de los contornos, se entiende mejor a tamaño pequeño."),
        ("Diego", "Estoy de acuerdo, la primera parece un sello."),
        ("Lucía", "Hecho. Subo la versión final a la biblioteca de diseño antes de comer."),
        ("Tú", "Cierro la reunión: cola de descargas, separar botones, mostrar tamaño y datos móviles."),
        ("Diego", "Y yo preparo el cambio del servidor."),
    ];
    let m3: Turns = &[
        ("Noa", "Os traigo lo que más se repite en soporte esta semana."),
        ("Tú", "Adelante, tomo nota."),
        ("Noa", "Lo primero: gente que no encuentra cómo invitar a alguien que no tiene cuenta."),
        ("Marta", "Eso estará en el segundo trimestre con las invitaciones por enlace."),
        ("Noa", "Vale, pero necesitan una respuesta ahora. ¿Qué les digo?"),
        ("Tú", "Que de momento deben crear la cuenta, y yo escribo un texto para que lo copies."),
        ("Noa", "Lo segundo: los recordatorios de salida llegan una hora tarde a veces."),
        ("Iván", "Es el fallo de zona horaria. Ya está corregido y va en la 2.0."),
        ("Noa", "Genial. Tercero, buenas noticias: varias personas elogian los gastos compartidos."),
        ("Marta", "Eso nos viene bien para la demo. ¿Puedes pasarme dos comentarios?"),
        ("Noa", "Claro, los anonimizo y te los envío esta tarde."),
        ("Tú", "Resumen: texto de invitación, aviso del fallo de horas y comentarios para la demo."),
        ("Noa", "Perfecto, nos vemos el jueves."),
    ];
    let sum = |narr: &str, kp: &[&str], dec: &[&str], acts: Value| json!({"narrative": narr, "keyPoints": kp, "decisions": dec.iter().map(|d| json!({"text": d})).collect::<Vec<_>>(), "actionItems": acts});
    let mk_marks = |v: &[(i64, &str, &str)]| Value::from(v.iter().enumerate().map(|(i, (ms, ty, l))| json!({"id": format!("m{i}"), "timestampMs": ms, "type": ty, "label": l})).collect::<Vec<_>>());
    {
        let mut p = Page { st: &mut st, id: sprint.clone(), last: None };
        p.p("paragraph", &format!("Alcance, reparto y fecha de congelación de {}.", link("Lanzamiento de la versión 2.0", &launch)));
        meeting(&mut p, &wav, "Planificación del sprint 14", at(-3, 11, 0), 9, m1,
            sum("El equipo cerró el alcance del sprint 14: el mapa offline con reanudación de descargas es obligatorio para publicar, el redondeo de la liquidación lo absorbe la última persona y la versión se congela el miércoles a mediodía.",
                &["Mapa offline: falta gestionar errores y reanudar descargas", "Cuatro de seis personas cerraron la app a mitad de descarga en las pruebas", "Congelación de código el miércoles a mediodía"],
                &["La última persona absorbe el céntimo del reparto", "Congelar la versión el miércoles a las 12:00"],
                json!([{"title": "Confirmar el mensaje de falta de espacio", "assignee": "Lucía", "dueDate": iso_date(today - 2)}, {"title": "Preparar el guion de la demo", "assignee": "Tú", "dueDate": iso_date(today + 2)}])),
            mk_marks(&[(60_000, "important", "Alcance del sprint"), (190_000, "decision", "Reanudar descargas es obligatorio"), (400_000, "decision", "El céntimo lo absorbe la última persona")]), &["sprint", "planificación"]);
        p.done();
        let mut p = Page { st: &mut st, id: review.clone(), last: None };
        p.p("paragraph", "Sesión con Lucía y Diego sobre la cola de descargas.");
        meeting(&mut p, &wav, "Revisión de diseño: mapa offline", at(-1, 16, 0), 7, m2,
            sum("Revisión de la pantalla del mapa offline. Se acordó poner las descargas en cola, separar los botones de pausar y cancelar y mostrar el tamaño de cada región antes de descargar.",
                &["Cola de descargas visible bajo la región activa", "Aviso al usar datos móviles", "Iconos de contorno para las regiones"],
                &["Descargas en cola, de una en una", "Se muestra el tamaño y se avisa si hay datos móviles"],
                json!([{"title": "Separar y recolorear los botones de pausar y cancelar", "assignee": "Lucía", "dueDate": iso_date(today + 1)}, {"title": "Devolver el tamaño de cada región desde el servidor", "assignee": "Diego", "dueDate": iso_date(today + 1)}])),
            mk_marks(&[(75_000, "question", "¿Varias regiones a la vez?"), (300_000, "decision", "Tamaño y aviso de datos móviles")]), &["diseño"]);
        p.done();
        let mut p = Page { st: &mut st, id: support.clone(), last: None };
        p.p("paragraph", "Lo que más se repite en las consultas de la semana.");
        meeting(&mut p, &wav, "Sincronía con soporte", at(0, 9, 30), 6, m3,
            sum("Noa trasladó los tres temas más repetidos en soporte: invitar a quien no tiene cuenta, recordatorios de salida con retraso y los elogios a los gastos compartidos.",
                &["Las invitaciones por enlace llegan en el segundo trimestre", "El fallo de horas de los recordatorios ya está corregido"],
                &["Texto provisional para quien quiere invitar sin cuenta"],
                json!([{"title": "Escribir el texto de invitación para soporte", "assignee": "Tú", "dueDate": iso_date(today)}, {"title": "Enviar comentarios anonimizados para la demo", "assignee": "Noa", "dueDate": iso_date(today)}])),
            mk_marks(&[(90_000, "important", "Invitar sin cuenta"), (240_000, "note", "Comentarios para la demo")]), &["soporte"]);
        p.done();
    }
    st.checkpoint().unwrap();
    drop(st);
    crate::keys::forget(&made.info.db);
    folio_store::fs::remove_file(&wav).unwrap();
}
