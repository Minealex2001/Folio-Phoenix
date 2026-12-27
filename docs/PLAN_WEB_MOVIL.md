# Folio en la web, Android e iOS: plan (borrador)

Fecha: 2026-12-20. **Estado: propuesta para que el dueño decida.** Por ahora son maquetas y plan; la app no cambia. Decidido hasta ahora: la
maqueta móvil de la segunda versión (2026-12-20). La web «es Folio en el navegador» (dueño, 2026-12-20): sigue la app de
escritorio, con más o menos funciones según lo que permita el navegador.

Maquetas (se abren en el navegador, sin red):

- Móvil: `crates/ui/mockup/movil/index.html` (segunda versión). Muestra iPhone y Android a la vez, con 24 pantallas que se
  pueden tocar y arrastrar (la 24, «Dibujo», con el lápiz). La primera versión está en `v1.html`.
- Tableta (propuesta, 2026-12-20): `crates/ui/mockup/tableta/index.html`. iPad y tableta Android, en horizontal y vertical, con
  9 pantallas; los dibujos se pintan de verdad con el ratón o con un lápiz.
- Web: `crates/ui/mockup/web/index.html`. Pantallas: entrar, Inicio, página, página publicada, tableta o ventana estrecha y
  sin conexión.

Las dos tienen tema claro y oscuro, los cuatro acentos, serifa o sans y «Reducir movimiento». Las notas de cada maqueta
explican lo que se ve.

**2026-12-24:** la web en un teléfono ya usa este diseño (`crates/app/src/phone.rs`); lo que falta, en `docs/PLAN_FOLIO_CLOUD.md`, C5d.
Las apps nativas de Android e iOS siguen sin empezar.

---

## 1. Qué hay hoy

**App de Flutter** (`docs/referencia/plataforma-y-distribucion.md`, `colaboracion.md`, `sync-y-copias.md`):

- La misma base compila para Windows, macOS, Linux, Android, iOS y la web.
- **Web:** guarda una libreta v0 en IndexedDB. No tiene bandeja, atajos globales, protocolo, instancia única, pantalla
  completa ni actualizador. En el pie de la barra lateral ofrece «Instalar Folio» y «Descargar app de escritorio».
- **Páginas públicas:** el enlace público de una libreta (`/s/{token}` en `folio.com.es`) monta la misma app en solo lectura.
  «Publicar en la web» sube una página en HTML. Las dos dejan el contenido **sin cifrar** en el servidor y lo avisan.
- **Móvil:** es la interfaz de escritorio adaptada.
  - En vertical, el editor está en solo lectura hasta pulsar «modo edición».
  - El selector de bloques y la colaboración salen en una hoja inferior.
  - Los controles que en escritorio aparecen al pasar el ratón están siempre visibles.
- **Sincronización:**
  - P2P en red local.
  - Por Folio Cloud, contra el servidor Spring (`api.folio.com.es`). Cifrada de extremo a extremo, con fusión por página y
    bloque.

**App de Rust:**

- Solo escritorio (`docs/PLAN_MIGRACION.md`, §3: «Móvil fuera de alcance por ahora»). En §7 siguen abiertas dos decisiones:
  cuándo vuelve el móvil (no antes de la fase 7) y si habrá cliente web.
- **Todavía no hay sincronización.** La P2P es de la fase 6 y la de Cloud, de la 7.

## 2. Principios

Son los mismos que en escritorio, aplicados aquí:

1. **El mismo Folio, con alma.**
   - Superficies, acento, serifa, paisaje de Inicio y movimiento, como en escritorio. No es Material ni el aspecto de Apple
     sin más.
   - Lo que cambia por sistema es lo que la gente espera de él: navegación, gestos, hojas, atrás, teclado, avisos y widgets.
2. **Nada de cascarones.**
   - Una pantalla solo sale cuando funciona con datos de verdad.
   - Lo que una plataforma no puede hacer se dice en la interfaz, no se esconde. Ejemplo: grabar el audio de una llamada en el
     teléfono.
3. **Cifrado de extremo a extremo.** El servidor nunca puede leer una libreta. La web descifra en el navegador y el teléfono,
   en el teléfono.
4. **Un solo núcleo.**
   - Modelo, almacén, búsqueda, importador de Markdown, i18n, Quill y sincronización se escriben una vez, en Rust.
   - Ninguna plataforma tiene su propia copia de la lógica.
5. **Español e inglés**, desde los mismos `.ftl`.
6. **Honestidad al informar.** Para lo que no se pueda probar en un aparato de verdad se usan las tres etiquetas de siempre:
   «solo compila», «probado en CI» (diciendo qué) y «sin hacer».

## 3. Lo primero: la sincronización

Sin sincronización, Folio en el teléfono o en la web es otra libreta suelta, y no es lo que pide el dueño. Por eso **la
sincronización va antes que cualquier interfaz nueva**. También sirve en escritorio, para tener la misma libreta en dos PC.

> **2026-12-20:** el detalle está ya en `docs/PLAN_FOLIO_CLOUD.md`, con el servidor (relevo nuevo en Rust, opción «b»,
> decidido por el dueño), el cifrado, las fases y los pagos. Lo que sigue es el resumen de partida.

Propuesta (se detalla en su propio documento antes de escribir código):

- **Motor en Rust** (crate `folio-sync`), compartido por las cinco plataformas.
- **Registro de cambios por bloque** en vez de instantáneas completas.
  - Flutter enviaba la libreta entera y fusionaba a tres bandas.
  - Con cambios pequeños, el teléfono gasta menos batería y datos, y un conflicto queda en un bloque.
  - Se conservan las reglas de Flutter:
    - Las ediciones en bloques distintos se suman.
    - Si el mismo bloque cambia en dos sitios, se guardan las dos versiones y se pregunta.
    - Lo borrado no resucita.
    - Un lado vacío nunca pisa uno lleno.
- **Cifrado:** cada cambio y cada adjunto viajan cifrados con la clave de la libreta, que no sale de los equipos del usuario.
  Para añadir un aparato nuevo basta con entrar con el correo y la passkey; cada libreta con contraseña pide la suya (sin QR,
  decidido por el dueño el 2026-12-20).
- **Transporte:** un servidor que solo guarda y reparte datos cifrados. Opciones (**decide el dueño**):
  - **a)** Adaptar el servidor Spring que ya existe (`api.folio.com.es`).
  - **b)** Un relé nuevo y pequeño.
  - P2P en red local, después.
- Copias, papelera e historial no cambian. La sincronización no sustituye a las copias.

## 4. Arquitectura

### 4.1 Núcleo compartido

Hoy el núcleo da por hecho que está en un escritorio. Para llevarlo a otras plataformas hay que separar cuatro cosas, cada una
detrás de una interfaz, igual que ya se hace con `tray.rs` o `syncal.rs`:

| Pieza | Escritorio (hoy) | Web | Android / iOS |
|---|---|---|---|
| Base de datos cifrada | `rusqlite` + SQLCipher (`folio-store`) | SQLite en WebAssembly con OPFS y SQLCipher o SQLite3MultipleCiphers (crate `sqlite-wasm-rs`; falta comprobar que funcione con `rusqlite`) | El mismo `rusqlite` + SQLCipher, compilado para ARM |
| Ficheros (adjuntos, copias) | `std::fs` + `dirs` | OPFS | Carpeta de la app |
| Llavero | `folio-secrets` (Credential Manager, Keychain, Secret Service) | Clave en memoria; «recordar», con una llave de acceso del equipo (WebAuthn) | Keychain con Face ID / Keystore con BiometricPrompt |
| Red | `reqwest` / hilos | `fetch` del navegador | La de la plataforma (o `reqwest`) |

`folio-core`, `folio-i18n`, `folio-interop` y la parte de recuperar y citar de `folio-quill` no dependen del sistema. Deberían
compilar tal cual (sin comprobar).

### 4.2 Interfaz web: GPUI en el navegador (recomendado probarlo antes de decidir)

**Probado el 2026-12-23: funciona** (`docs/INFORME_WEB.md`). GPUI 0.3.0 ya trae la web, con WebGL2 si no hay WebGPU, y `folio-store`
guarda una libreta cifrada en OPFS. El plan B no hace falta. Firefox, Safari y un IME de verdad, sin probar.

- **Novedad:** el 9 de diciembre de 2026 Zed sacó GPUI a su propio repositorio. Según su anuncio, el mismo código Rust que
  dibuja su app en escritorio «compila a WebAssembly y la dibuja en una pestaña del navegador»
  ([zed.dev/blog/gpui-own-repository](https://zed.dev/blog/gpui-own-repository)).
- Si funciona para Folio, la web usaría **los mismos componentes de `folio-ui`** y casi las mismas pantallas que el escritorio.
  Es el camino más barato y el que mejor conserva el tacto.
- **Riesgos por comprobar:**
  - Hay que ver si la versión 0.3.0 que usa Folio lo trae, o si hace falta subir de versión.
  - Puede que necesite WebGPU (un fork de la comunidad lo pide). Hay que ver en qué navegadores funciona.
  - Escritura con IME, corrector y accesibilidad (lectores de pantalla), que en una interfaz dibujada en un lienzo suelen ser
    lo más flojo.
  - Tamaño de la descarga y tiempo de arranque.
  - Selección de texto y Ctrl+F del navegador.
- **Plan B:** una interfaz web en TypeScript sobre el núcleo en WebAssembly. Supone reescribir las pantallas una vez más.

### 4.3 Interfaz móvil: nativa sobre el núcleo de Rust (recomendado)

- **GPUI en móvil no está listo.**
  - En iOS solo hay trabajo experimental.
  - En Android no hay nada oficial. Existe un crate de la comunidad (`gpui-mobile` 0.1.0) que se declara en desarrollo
    temprano y depende de piezas de Zed sin publicar ([docs.rs/gpui-mobile](https://docs.rs/crate/gpui-mobile/0.1.0)).
- Además, el teléfono no es un escritorio pequeño. Tiene teclado en pantalla, selección táctil, gesto atrás, hojas, widgets,
  menú Compartir, Actividad en directo y avisos con acciones. Todo eso se hace mejor y más fácil con las herramientas del
  sistema.
- **Propuesta:**
  - SwiftUI en iOS y Jetpack Compose en Android, con el aspecto de Folio (sus tokens exportados desde `folio-ui`).
  - Las dos llaman al núcleo de Rust con enlaces generados por UniFFI.
  - El núcleo es el mismo en las tres. Las pantallas se hacen dos veces, pero son pocas y más sencillas que las de escritorio.
- **Alternativas descartadas por ahora:**
  - **GPUI en móvil:** se vuelve a mirar en cada fase. Si madura, podría sustituir a las dos interfaces nativas.
  - **WebView con la interfaz web (estilo Tauri):** tendría el mismo tacto de «web metida en una app» que no gustaba de Flutter.
  - **Mantener Flutter en móvil sobre el núcleo de Rust:** volver a la interfaz que «no tenía alma».
- **El editor es lo más caro.** Un editor por bloques con texto enriquecido, selección y teclado táctil, hecho dos veces.
  - Por eso la primera versión móvil edita los bloques de texto habituales:
    - párrafo y títulos;
    - listas y casillas;
    - cita y aviso (callout);
    - tareas;
    - imagen, enlace y mención.
  - El resto se ve y se navega. Cada uno se edita en una hoja propia cuando se haga (ver §5).

## 5. Qué hace cada plataforma en su primera versión

Leyenda: **Sí** · **Ver** (se ve bien y se navega, pero no se edita en esta versión) · **No** (y por qué) · **Después**.

| Función | Web v1 | Móvil v1 | Móvil v2 |
|---|---|---|---|
| Entrar, abrir y desbloquear libretas sincronizadas | Sí (contraseña; «recordar» con llave de acceso) | Sí (Face ID / huella) | |
| Libreta solo local, sin cuenta | Sí (en el navegador) | Sí | |
| Inicio (paisaje, hoy, próximos, recientes) | Sí | Sí | Widgets |
| Árbol, secciones, favoritas, papelera | Sí | Sí | |
| Editor: bloques de texto habituales | Sí | Sí | |
| Editor: tabla, columnas, base de datos, lienzo, Mermaid, ecuación | Sí (los mismos componentes que en escritorio, si sale GPUI web) | Ver | Edición en hoja, uno a uno |
| Captura rápida con fechas entendidas | Sí | Sí | Desde el widget y Compartir |
| Tareas y tablero | Sí | Sí (lista; tablero con pulsación larga) | |
| Calendario (propios, ICS, cuentas) | Sí | Sí (agenda y semana) | Calendario del sistema |
| Buscar | Sí | Sí | |
| Quill: chat con citas, acciones con permiso | Sí, con la clave del usuario | Sí, con la clave del usuario | Modelo pequeño en el teléfono; «usar el Quill de mi PC» (idea) |
| Quill: motor local, servidor MCP | No (es cosa del equipo) | No | |
| Reuniones: grabar | Micrófono | Micrófono | |
| Reuniones: audio de una llamada de otra app | No (el navegador no puede) | No: Android solo deja capturar el audio de otras apps si es multimedia o de juegos, no el de llamadas ([developer.android.com](https://developer.android.com/media/platform/av-capture)); en iOS no hay una forma oficial de grabar el audio de Teams o Meet (sin verificar a fondo) | |
| Reuniones: transcribir | En el PC al sincronizar, o en la nube si se elige | En el PC al sincronizar | En el teléfono (Whisper pequeño) |
| Detección de llamadas, bandeja, arranque con el sistema | No | No | |
| Importar (Notion, Obsidian, OneNote) | Después | No (se hace en el PC) | |
| Exportar página (Markdown, PDF) | Sí | Compartir como PDF | |
| Página publicada (enlace público) | La genera el servidor (HTML, sin la app) | Se publica desde «Compartir» | |
| Compartir libreta con otra persona y ver su presencia | Después (fase 7, colaboración) | Después | |

## 6. Decisiones de interfaz que proponen las maquetas

**Móvil** (segunda versión, **elegida por el dueño el 2026-12-20**; rehecha tras mirar Notion, Obsidian, Craft, Capacities y
Anytype en móvil; la primera, descartada, queda en `crates/ui/mockup/movil/v1.html` como referencia):

- **Lo que se ha tomado de cada una:**
  - Notion (mayo de 2026, [notas de versión](https://www.notion.com/releases/2026-05-04)): las secciones van en pestañas arriba
    y se cambia de una a otra deslizando.
  - Obsidian (móvil 1.16.1, [registro de cambios](https://obsidian.md/changelog/2026-12-09-mobile-v1.16.1)):
    - barra inferior con los botones que elige el usuario;
    - deslizar por la barra cambia de pestaña;
    - tirar hacia abajo abre la paleta;
    - barra del editor configurable y que cambia según el bloque;
    - cajones laterales y selector de pestañas en tarjetas.
  - Craft ([gestos](https://support.craft.do/en/introduction/mobile-features/gestures)): deslizar sobre un bloque lo
    selecciona o, con el cursor dentro, lo sangra; círculos para elegir varios; mantener pulsado para el menú.
  - Capacities y Anytype: el contenido delante y pocos botones. El móvil es compañero del escritorio, no una copia.
- **Las cuatro secciones del escritorio arriba** (Inicio · Tareas · Calendario · Reuniones), deslizables, con una sola marca
  que se desliza. Desaparece la pestaña «Páginas».
- **El árbol es la barra lateral, como cajón izquierdo.** Se abre desde el borde o con el botón de la libreta.
- **El panel derecho de la página es el cajón derecho:** Esquema, Historial, Enlaces y Grafo.
- **Barra inferior de herramientas:** Árbol · Buscar · Nuevo · Pestañas · Quill.
  - Se elige y se ordena en Ajustes › Barras y gestos (en la web: Ajustes › Apariencia › Barra y gestos, hecho el 2026-12-24).
  - Deslizar por ella cambia de pestaña.
- **Pestañas como en escritorio:** el número de abiertas en la barra y un selector en tarjetas.
- **Tirar hacia abajo abre la paleta** (lo de Ctrl+K). La acción se puede cambiar.
- **«+» abre un abanico:** página, tarea, evento o grabar reunión. Mantenerlo crea una página al momento. La tarea abre la
  captura rápida, que entiende las fechas.
- **Quill en un solo sitio:** el último botón de la barra (el escritorio ya permite ponerlo «al pie de la barra»).
  - Se abre en hoja que se agranda, con la página como contexto.
  - Las acciones piden permiso con los tres botones de siempre.
- **La reunión en curso tiene sitio fijo:** una píldora encima de la barra y, en iOS, la isla.
- **Editor:**
  - Tocar el texto edita.
  - La barra encima del teclado añade botones según el bloque (en una lista, sangrar y quitar sangría; en una tabla, filas y
    columnas). Se desliza para ver más y se configura en Ajustes.
  - «+» abre todos los bloques del registro de extensiones, con buscador.
  - Deslizar sobre un bloque lo selecciona, con una barra de acciones abajo.
  - Mantener pulsado lo levanta para arrastrarlo y abre su menú, con «Copiar enlace al bloque».
- **Cada sistema con sus costumbres:**
  - iOS: barra de cristal flotante y «‹».
  - Android: barra inferior fija, botón «+» cuadrado-redondeado y atrás del sistema.
- **Grabar reunión:**
  - Solo micrófono, y la pantalla lo dice.
  - Al salir de la app sigue grabando, con una Actividad en directo en iOS y un aviso fijo en Android.
  - Transcribir: «en este teléfono» o «al sincronizar con el PC».
- **Fuera de la app:**
  - Widget «Hoy».
  - Aviso de reunión con «Unirse y grabar».
  - «Guardar en Folio» desde el menú Compartir.
  - Con la libreta bloqueada, el widget y los avisos no enseñan títulos.

**Web:**

- **Sin tira de pestañas propia ni barra de título:** las pestañas son las del navegador.
  - Cada página tiene su dirección (`/app/p/<id>/<título>`).
  - Atrás y adelante del navegador son los de Folio.
  - Ctrl+clic abre en otra pestaña.
- **Entrar en dos pasos:**
  - Primero, la cuenta.
  - Después, qué libreta abrir y su contraseña, con la libreta descifrada en el navegador.
  - «Recordar 30 días», o «Equipo compartido», que no guarda nada al cerrar.
- **Sin conexión:** se sigue escribiendo. Una barra amarilla y la barra de estado dicen cuántos cambios esperan. Se puede
  instalar como app (PWA).
- **Pie de la barra lateral:** «Folio para tu equipo» (reuniones, Quill local, bandeja), y se puede cerrar.
- **Página publicada:** HTML ligero que genera el servidor, no la app.
  - Carga rápido, se lee bien en el móvil y lleva índice, «Duplicar en mi Folio» y «Hecho con Folio».
  - Al publicar se avisa de que queda sin cifrar, como en Flutter.
- **Tableta en la web:** la vista estrecha sirve para la web en ventana pequeña. Por encima de unos 1100 px, todo igual que en
  escritorio. La app de iPad y Android sigue el apartado siguiente.

**Tableta (maqueta `crates/ui/mockup/tableta/`, aprobada por el dueño el 2026-12-27; hecha en Android, `FOLIO_MOVIL.md`):**

- No es un teléfono grande. La interfaz se elige por el **ancho de la ventana**, no por el aparato: por debajo de 600 px, la
  del teléfono (pantalla dividida a un tercio, Slide Over, ventanas pequeñas); de 600 a 840, la vertical; desde 840, la
  horizontal. Son los cortes de Android; la app antigua usaba 700 (`breakpoints.dart`).
- **Horizontal:** el escritorio con los dedos. Barra lateral con el menú de cuatro en iconos y el árbol, tira de pestañas,
  panel derecho con su barra de iconos, barra de estado y Quill en su botón flotante. Controles de 36 a 44 px.
- **Vertical:** la barra lateral queda en un riel de iconos (las cuatro secciones y el árbol, que sale encima); el panel
  derecho se abre por encima de la página; sin barra de estado.
- **Teclado:** los atajos del escritorio con Cmd o Ctrl. El menú de Folio (`app_menu.rs`) va en la barra de menús de iPadOS
  y, en Android, en el botón «≡», como en Windows y Linux.
- Arrastrar texto, enlaces y páginas entre Folio y otras apps, como en el sistema.

**Lápiz, en tableta y teléfono (propuesta del 2026-12-20, en las dos maquetas):**

- **Qué hay hoy:** la app antigua solo dibujaba en el lienzo (pluma, resaltador y borrador), guardando la presión por punto
  (`FolioCanvasStroke.pressures`). Folio en Rust lee y guarda ese trazo (`folio_core::canvas::Stroke`), pero el escritorio no
  rellena la presión.
- **Bloque nuevo «Dibujo»:** tinta dentro de la página, del ancho del texto, que crece hacia abajo, con fondo liso, líneas,
  cuadrícula o puntos. Usa el mismo trazo que el lienzo, más la inclinación y el tipo «lápiz», para verse igual en todas partes.
- **El lápiz dibuja y el dedo desplaza.** No hay modo dibujo: tocar un dibujo con el lápiz ya pinta y saca la paleta. El lápiz en
  un hueco de la página (debajo del último bloque o entre dos) crea un Dibujo. La mano de la paleta deja dibujar con el dedo.
- **Escribir a mano en el texto:** la escritura a mano del sistema (Scribble en iPadOS, la del lápiz en Android) dentro del
  editor de Folio; tachar borra, rodear selecciona. En iPadOS, un editor propio necesita `UIIndirectScribbleInteraction` y hay que
  apagar Scribble cerca de un dibujo.
- **Paleta:** deshacer y rehacer, pluma, lápiz, rotulador, borrador y lazo, cinco colores (texto, rojo, azul, acento, ámbar) y tres
  grosores. Flotante en tableta, pegada al borde en el lienzo, en lugar de la barra inferior en el teléfono.
- **Lazo:** mover, color, copiar, borrar, convertir en texto y pedir a Quill. Mantener el trazo quieto al final lo endereza.
- **Lo escrito a mano se puede buscar y Quill lo lee:** reconocimiento en el aparato (por ejemplo ML Kit Digital Ink, sin red,
  unos 20 MB por idioma, en Android e iOS); el texto reconocido se guarda cifrado con la libreta, como el índice de Quill.
- **Gestos propios:** doble toque y apretar del Apple Pencil hacen lo que diga el sistema (`UIPencilInteraction`); el botón del
  lápiz en Android borra mientras se pulsa; al pasar el lápiz por encima se ve dónde caerá el trazo.
- **Teléfono:** en Android con S Pen u otro lápiz, igual que en tableta. En iPhone no hay Apple Pencil: el dibujo se ve en la
  página con un botón «Dibujar» y dentro se pinta con el dedo.
- **Escritorio y web:** el bloque Dibujo tiene que existir en escritorio antes de salir en el móvil, o las páginas hechas en el
  iPad se verían rotas en el PC. En escritorio se ve y se dibuja con el ratón; la presión de un lápiz en Windows, macOS y Linux
  depende de que GPUI la entregue: sin investigar.
- **Motor:** se propone la tinta de cada sistema (PencilKit en iPad, Jetpack Ink API en Android) con la paleta de Folio encima,
  convirtiendo al trazo de Folio al guardar (PencilKit da fuerza, azimut y altitud por punto). La Ink API se anunció en alfa en
  2024: mirar su estado al empezar.

## 7. Fases

Cada fase termina como siempre: funciona de principio a fin, se ha usado cada control, está en los dos idiomas y lleva su
movimiento.

0. **Decisiones y pruebas de concepto** (unas 2 o 3 semanas, sin interfaz para el usuario):
   - GPUI en WebAssembly con la galería de `folio-ui` (`crates/ui/examples/gallery.rs`). Se mide: navegadores, IME, tamaño y
     arranque.
   - `folio-store` en WebAssembly con OPFS y cifrado (`sqlite-wasm-rs`).
   - Una app vacía de iOS y otra de Android que llaman a `folio-core` por UniFFI, compiladas y arrancadas en CI. Los
     ejecutores de GitHub tienen simulador de iOS (macOS) y emulador de Android (Linux).
   - Elegir el servidor de sincronización (§3) y escribir su documento.
1. **Sincronización** (prerrequisito; también para dos PC):
   - motor, servidor, emparejar aparatos y conflictos;
   - pantalla «Dispositivos» en Ajustes;
   - estado en la barra de estado.
2. **Web v1:** lo de la columna «Web v1» de §5, con la página publicada. Detrás de un interruptor hasta que el dueño la
   apruebe.
3. **Móvil v1, «la compañera»:** desbloqueo, Inicio, Páginas, editor de texto, captura, Tareas, Calendario, Buscar y Quill con
   clave.
   - Distribución de prueba: TestFlight en iOS y prueba interna en Google Play.
4. **Móvil v2:**
   - reuniones con micrófono y transcripción en el teléfono;
   - widgets y Compartir;
   - avisos con acciones;
   - tableta y lápiz (bloque Dibujo; antes, el bloque en escritorio);
   - edición en hoja de los bloques complejos;
   - Quill local pequeño, si el teléfono puede.
5. **Tiendas y canales:**
   - Publicar en App Store y Google Play.
   - Nightly, Beta y Estable como en escritorio: Nightly es otra app (`app.folio.nightly`) con sus propios datos; Beta va por
     TestFlight y la pista de pruebas de Play.
   - La web, con un subdominio por canal.

Las fases 2 y 3 pueden ir en paralelo cuando la 1 esté hecha. El reparto se haría por crate y por plataforma, con agentes y
las interfaces definidas antes.

## 8. Riesgos

- **El editor táctil, dos veces.** Es el mayor coste. Por eso v1 solo edita los bloques de texto.
- **GPUI en la web puede no estar a la altura** (IME, accesibilidad, WebGPU). El plan B cuesta una interfaz más. La fase 0
  lo decide antes de gastar.
- **Pruebas sin aparato:** sin un iPhone o un Android a mano, todo queda en «probado en CI» (simulador o emulador). Hay que
  saber qué teléfonos tiene el dueño.
- **Reglas de las tiendas:**
  - Apple y Google piden su sistema de pago para lo que se compre dentro de la app. Afecta a Folio Cloud y la tinta.
  - Apple revisa cada versión.
  - Las claves de firma solo pueden ir en los secretos de Actions (el repositorio es público).
- **Batería y segundo plano en el teléfono:**
  - La sincronización y Quill no pueden quedarse escuchando como en el PC. Se usan las tareas en segundo plano de cada sistema.
  - Grabar en segundo plano necesita los permisos y el aviso de cada sistema.
- **La web y los datos:**
  - El navegador puede borrar el almacenamiento de un sitio. Se pide almacenamiento persistente y se avisa si no lo da.
  - En un equipo ajeno no hay que dejar nada.

## 9. Preguntas para el dueño

1. ¿Te gusta el orden? Primero sincronización, luego web y móvil en paralelo.
2. Servidor de sincronización: ¿adaptar el Spring que ya existe (`api.folio.com.es`) o uno nuevo y pequeño?
3. Web: ¿hacemos la prueba de GPUI en el navegador antes de decidir (recomendado), o prefieres ir directo a otra opción?
4. Móvil: ¿te parece bien la propuesta (interfaz nativa con el aspecto de Folio sobre el núcleo de Rust), sabiendo que las
   pantallas se hacen dos veces?
5. ~~Móvil: ¿segunda versión o primera?~~ Respondida el 2026-12-20: la segunda.
6. Primera versión móvil: ¿te vale «la compañera» (texto editable, lo complejo solo a la vista) o hay algo que tiene que estar
   desde el primer día?
7. ¿Qué teléfonos tienes para probar (iPhone, Android, iPad)?
8. ¿La web vive en `folio.com.es/app` y las páginas publicadas en `folio.com.es/p/…`, o en otro dominio?
9. ¿Se mantiene «usar Folio sin cuenta» en la web, con una libreta que vive solo en el navegador como en Flutter?
10. Cuentas de desarrollador de Apple y Google: ¿las tienes o las das de alta cuando toque (fase 3)?
11. Tableta (maqueta `tableta/`): sí, «el escritorio con los dedos» en horizontal y el riel en vertical (dueño, 2026-12-27).
12. Lápiz: ¿bloque Dibujo dentro de la página (propuesta) o solo el lienzo, como en la app antigua?
13. Lápiz: ¿tinta del sistema (PencilKit, Ink API) con la paleta de Folio (propuesta) o un motor propio igual en todas partes?
14. Lápiz: ¿marcar imágenes y PDF entra ahora o más adelante? ¿Tienes iPad con Apple Pencil o tableta con lápiz para probar?
