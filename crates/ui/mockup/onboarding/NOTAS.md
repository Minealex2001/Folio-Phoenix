# Primer uso con Quill de guía (maqueta `quill.html`, segunda versión, 2026-12-15, aprobada)

`quill.html` es el aspecto nuevo del recorrido; `index.html` es el anterior. Las reglas y los casos límite de más abajo no
cambian: cifrada preseleccionada, aviso serio al saltar la clave, la libreta se crea a mitad, informes de fallo y arranque
apagados. En los pasos con pestañas, «Continuar» recorre todas las pestañas antes de pasar al siguiente (dueño, 2026-12-15);
«Dejar como está» o «Ahora no» salta el paso entero.

Recorrido (10 pasos; 8 sin cifrar): **Bienvenido a Folio** (qué es, en tres frases) · **Hola, soy Quill** (presentación,
también antes de «Traer lo que ya tengo») · Tu libreta (nombre e icono) · Protección · Contraseña · Clave · Hazlo tuyo ·
En tu equipo · **Reuniones** · **Quill**. «Extras» desaparece (dueño, 2026-12-15): Reuniones y Quill son pasos
configurables, y los dos se pueden dejar con «Ahora no».

- **Fondo:** el paisaje de Inicio a toda la ventana (formas y mezclas de `crates/ui/src/hero.rs`). Cada paso adelanta la
  hora: de noche a día. Quill duerme en la colina de la bienvenida y se despierta en su presentación.
- **Quill guía** con una frase por paso y otra corta al elegir. Las frases están escritas: no hay ningún modelo en marcha.
  Cierra los ojos mientras se escribe la contraseña (gesto nuevo, `shy`).
- **A la derecha se ve lo que se decide:** la libreta con su nombre, su icono, el candado, la hoja de la clave y las copias;
  Folio en pequeño; una reunión de ejemplo; una conversación, la memoria o una petición de permiso.
- **Pestañas:** Hazlo tuyo (Color, Forma, Paisaje, Detalles), En tu equipo (Copias, Bloqueo, Sistema), Reuniones
  (Transcribir, Audio, Avisos), Quill (Cerebro, Memoria, Permisos). Todos los ajustes existen ya en la app; las frecuencias
  de copia y los plazos son ejemplos que hay que casar con los de `backup_ui.rs` y `meeting_prefs.rs`.
- **Folio Cloud** (2026-12-22, aprobada por el dueño): paso nuevo entre «En tu equipo» y «Reuniones», y primera opción de «¿Qué quieres
  traer?». «Solo en este equipo» viene elegido.
- **Descargas:** el botón dice cuánto ocupa; siguen en una píldora arriba a la derecha mientras se continúa.
- **Nueva libreta** usa el mismo marco con sus cuatro pasos.

---

# Primer uso de Folio: notas de la maqueta

Maqueta: `index.html`, en esta misma carpeta. Es un solo archivo, sin red. Tiene un prototipo clicable, un tablero con todas
las pantallas, los estados, el movimiento y las decisiones. Arriba a la izquierda hay controles para el tema, el acento,
«Reducir movimiento», el tamaño de ventana y el sistema (Windows, macOS o Linux).

## Dos momentos

- **A. Primer uso.** Ocurre una vez por instalación: bienvenida, crear la libreta, hacerla tuya, dejarla a salvo y
  entrar.
- **B. Nueva libreta.** Es la pantalla corta de hoy (`crates/app/src/onboarding.rs`), tal cual. Sale en la segunda
  libreta, o cuando no queda ninguna. Solo gana un selector «Nueva | Importar» encima del primer paso, que no añade
  pantallas al camino de siempre.
- **A reutiliza los pasos de B.** «Tu libreta», «Protección», «Contraseña» y «Clave» son los mismos, con el mismo
  marco de columna y escenario. No hay una segunda versión.

### Cómo decide la app entre A y B

La decisión la toma una marca por instalación en `settings.json` (`prefs.rs`), y no el hecho de que no haya libretas.
Por ejemplo: `onboarding: { done: true, version: 1, step: "look", at: … }`.

- La marca no existe → A.
- La marca existe y no hay libretas → B. Hoy `lock_app.rs` llama a `show_onboarding(true)` cuando el resultado es
  `OpenOutcome::NoNotebooks`; eso pasa a depender de la marca.
- `step` guarda por dónde iba A, para retomarlo. Nunca guarda la contraseña.

### Casos límite

| Caso | Qué pasa |
|---|---|
| Se borran los datos de la app (carpeta de datos vacía) | `settings.json` se va con ellos, así que sale A otra vez. Es lo correcto: para la app es una instalación nueva. |
| Libreta restaurada de una copia en un PC nuevo | Sale A, porque no hay marca. La bienvenida ofrece «Restaurar una copia (.foliobackup)», y después siguen «Hazlo tuyo», «En tu equipo» y «Extras». |
| Hay ajustes pero ninguna libreta (se borraron todas) | B, con «Papelera de libretas» visible si hay algo en ella. |
| Ajustes copiados de otro equipo con la marca puesta | B. Aceptable: esa persona ya conoce Folio. |
| «Volver a ver la bienvenida» (Ajustes › General) | Repite solo «Hazlo tuyo», «En tu equipo» y «Extras», con los valores actuales. No crea ni toca libretas. |

## (a) Qué hace el primer uso de la app anterior

Fuente: `FolioApp/lib/features/onboarding/onboarding_flow.dart`, unas 3.200 líneas, y `FolioApp/docs/FEATURES.md` §34.

1. **Bienvenida**, con dos tarjetas:
   - «Crear libreta», con un interruptor «Crear libreta sin cifrar» apagado por defecto.
   - «Tengo datos para importar», que lleva a: copia .zip, Folio Cloud, ZIP de Notion o API de Notion.
2. **«Tu contraseña maestra».**
   - Nombre, y un interruptor «Crear folios iniciales de ayuda» encendido por defecto.
   - Contraseña y confirmación con barra de fuerza: mínimo 10 caracteres y nivel «Buena».
   - Perfil del derivador de claves: Equilibrado o Reforzado (por defecto Reforzado).
   - Sin cifrar, esta pantalla muestra un aviso en su lugar.
   - **No hay clave de recuperación.**
3. **«¿Cómo vas a usar Folio?»**: hasta 3 perfiles (notas, tareas, proyectos, conocimiento, diario, estudio). Deciden
   qué páginas de inicio se crean.
4. **«Hazlo tuyo»**: tema (incluido OLED) y acento (incluido uno personalizado). Si la libreta está cifrada, también el
   bloqueo por inactividad y el bloqueo al minimizar.
5. **«Copias y escritorio»**:
   - Copias programadas **apagadas por defecto**, carpeta y subida a la nube.
   - En Windows: bandeja (cerrar a la bandeja activado) y avisos.
6. **«Privacidad y confianza»**:
   - Estadísticas de uso anónimas **activadas por defecto**.
   - Informes de fallo activados.
   - Un evento de instalación que se envía siempre.
7. **Folio Cloud**, si estaba disponible.
8. **«Conoce a Quill»**.
9. **«Todo listo»**: la libreta **se crea aquí, al final**.

Resumen: de 7 a 9 pantallas. Las de ajustes tenían «Atrás», «Omitir» y «Continuar». Una libreta extra seguía un
camino corto (bienvenida, configuración, perfil, listo).

En el Inicio había una lista **«Primera semana»** (`workspace_home_view.dart`, líneas 225–310 y 574–650):
- Visible 7 días y se podía ocultar en cada libreta.
- Puntos: crear un folio, crear un subfolio, buscar una vez y ver Folio Cloud.

## (b) Qué se queda, qué cambia y qué se quita

**Se queda**
- Bienvenida con dos salidas.
- Cifrado preseleccionado, con aviso si eliges sin cifrar.
- La regla de la contraseña (`strength.rs` es la misma regla).
- «Hazlo tuyo».
- Copias y bandeja.
- Una pregunta de privacidad.
- Quill como presentación.
- «Primera semana», que se marca sola.

**Cambia**
- **La libreta se crea a mitad**, como ya hace `onboarding.rs`. Por eso la clave de recuperación es real y se enseña
  una vez. A cambio, no se puede volver atrás pasado ese punto. Es lo mismo que hoy.
- **Copias automáticas activadas por defecto**, con la línea honesta sobre el mismo disco (sale de `backup_ui.rs`). Los
  valores son los de `backups.rs`: diarias, se guardan 10, en Documentos › Folio › Copias de seguridad.
- **Privacidad**:
  - Sin estadísticas de uso.
  - Informes de fallo **apagados** por defecto, con la opción de enviarlos automáticamente.
  - Al volver a abrir tras un fallo se enseña el informe y se pregunta esa vez.
  - **Esta decisión es tuya** (ver la pregunta 1).
- **Reuniones y Quill juntos** en «Extras», los dos opcionales:
  - Reuniones dice qué modelo baja y cuánto ocupa (Whisper Small, 190 MB, más 37 MB para separar voces), que todo es
    local y qué permisos pide cada sistema.
  - Quill sale como «Llegará» mientras no exista. La maqueta incluye también la versión de cuando exista: local, con
    tu clave o «Ahora no». Muestra el tamaño antes de descargar y no promete nada.
- **Importar**:
  - Se suman Markdown/Obsidian y el Folio anterior, junto a la copia y Notion.
  - La importación sigue en segundo plano mientras guardas la clave.
  - Si falla a mitad, lo importado se queda y se explica qué falta.
- **Final**: no hay pantalla «Todo listo». Folio se abre ya con la página «Empieza aquí» y «Primera semana»; la propia
  entrada es el final.
- **Textos por sistema**: bandeja en Windows y Linux (con aviso para GNOME sin extensión), barra de menús en macOS, y
  «al iniciar Windows» o «al iniciar sesión».

**Se quita**
- **Perfil de uso**: se cambia por una página de inicio corta y la lista.
- **Perfil del derivador de claves**: la app nueva tiene uno fijo.
- **Interruptor de páginas de ayuda**: siempre se crea «Empieza aquí», y se borra como cualquier página.
- **Bloqueo en «Hazlo tuyo»**: queda a 15 min por defecto (`prefs.rs`).
- **Folio Cloud**: no existe.
- **Avisos de Windows**.
- **Evento de instalación**: nada sale del equipo.
- **«Abrir una libreta existente»** desde una carpeta: la app nueva no lo tiene; la copia de seguridad cubre esa
  necesidad.

## (c) Qué existe ya en la app nueva y qué falta

Tamaño: S = horas, M = uno o dos días, L = varios días.

| Pieza | Estado | Tamaño |
|---|---|---|
| Pasos de la libreta (nombre, protección, contraseña, clave, lista): `onboarding.rs`, `keys.rs`, `recovery_ui.rs`, `strength.rs` | Existe | — |
| Restaurar `.foliobackup` como libreta nueva, papelera de libretas (`backups.rs`, `backup_ui.rs`) | Existe | — |
| Ajustes de apariencia, bandeja y arranque (`prefs.rs`, `settings_view.rs`, `tray.rs`, `autostart.rs`) | Existe en Windows | — |
| Marca de primer uso y paso guardado en `settings.json`; elegir A o B en `lock_app.rs` | Falta | S |
| Bienvenida (A) | Falta | S |
| Marco del primer uso: pasos de A en la columna y el mismo escenario que B | Falta | M |
| «Hazlo tuyo» con vista previa en vivo | Falta (los ajustes existen) | M |
| «En tu equipo» (copias, carpeta, segundo plano, privacidad) | Falta la pantalla; los ajustes existen salvo los informes de fallo | M |
| «Extras»: Reuniones con descarga en segundo plano (`crates/meeting/src/models.rs` ya descarga) | Falta la pantalla | M |
| Retomar tras cerrar a mitad, incluida la clave nueva con `keys::new_recovery_key` | Falta | M |
| Entrada animada en la app y página «Empieza aquí» (hoy `opener.rs` crea «Bienvenida» vacía) | Falta | S–M |
| «Primera semana», que se marca sola por eventos | Falta | M |
| Selector «Nueva / Importar» en B | Falta | S |
| Importar Folio anterior: `store.import_v1` existe, pero solo por línea de órdenes | Falta pantalla y detección; **no hay descifrado** de libretas antiguas cifradas | M + L |
| Importar Markdown/Obsidian | Falta | L |
| Importar Notion (ZIP) | Falta | L |
| Informe de fallo de importación y completar con otro ZIP | Falta | M |
| Informes de fallo de la app (registro local y envío con permiso) | No existe nada | L |
| Bandeja y arranque en macOS y Linux | Sin hacer (textos listos) | L |
| «Volver a ver la bienvenida» en Ajustes | Falta | S |

## Número de pantallas

- **Camino por defecto: 8 pantallas**: Bienvenida, Tu libreta, Protección, Contraseña, Clave, Hazlo tuyo, En tu equipo
  y Extras. Después se entra en Folio.
- **Sin cifrar: 6 pantallas.**
- **Por qué 8:**
  - Cuatro pantallas son la libreta de B y no se pueden juntar sin rediseñarla, cosa que se pidió no hacer.
  - Las otras tres de ajustes tienen «Dejar como está» o «Más tarde», así que pasarlas cuesta un clic cada una.
  - La app anterior llegaba a 9 y no tenía clave de recuperación.
- **Si se quiere acortar**: juntar «Hazlo tuyo» y «En tu equipo» deja 7 pantallas. Lo desaconsejo: «Hazlo tuyo»
  necesita la vista previa y la pantalla junta no cabría en 960 × 600 sin desplazarse.

## (d) Preguntas para el dueño

1. **Informes de fallo**: ¿apagados por defecto (propuesta) o activados como en la anterior? ¿Y estadísticas de uso:
   ninguna, como propongo?
2. **Cifrado por defecto**: ¿sigue preseleccionada «Cifrada con contraseña»? (Propuesta: sí.)
3. **Quill**: mientras no exista, ¿tarjeta «Llegará» en Extras (propuesta) o nada? ¿Y Folio Cloud fuera hasta que
   exista? (Propuesta: fuera.)
4. **Qué se puede saltar**:
   - Propuesta: la clave («Ahora no», como hoy), «Hazlo tuyo», «En tu equipo» y Extras.
   - El nombre y la protección no se saltan.
   - ¿Alguno más debería ser obligatorio?
5. **Largo**: ¿8 pantallas te parece bien, o prefieres juntar «Hazlo tuyo» y «En tu equipo» (7)?
6. **Folio anterior cifrado**: falta el descifrado en el importador. ¿Se ofrece igualmente en la bienvenida, o solo
   cuando esté hecho? (Propuesta: solo cuando esté hecho, o enseñar las libretas sin cifrar.)
7. **«Abrir al iniciar»**: ¿apagado por defecto (propuesta) o encendido?
