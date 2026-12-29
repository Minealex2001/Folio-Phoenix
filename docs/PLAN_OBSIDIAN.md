# Importar Obsidian: plan (2026-12-19; decisiones del dueño en los puntos 3 y 7; estado al final)

Pedido por el dueño después de las secciones y OneNote. La app antigua no importaba Obsidian (solo tenía un tema
llamado así). Hoy el importador de Markdown (`crates/interop`) ya lee una bóveda como carpeta; este plan es lo que
falta para que «importar mi bóveda» salga bien sin retoques.

## Qué hay ya (probado en `obsidian_vault_wikilinks_and_front_matter`)

- Carpeta de bóveda → árbol de páginas; `.obsidian/` y lo oculto se ignoran.
- `[[nota]]`, `[[ruta/nota|alias]]`, `[[nota#Título]]` → enlaces internos; `![[imagen.png]]` → bloque imagen, buscando
  el adjunto por nombre en toda la bóveda.
- Front matter: `tags`/`tag` → etiquetas de la página; el resto se guarda en `frontMatter` (sin mostrar).
- Callouts `> [!tipo] Título`, `$$…$$` y ```` ```math ```` → ecuación, ```` ```mermaid ```` → diagrama, tablas, tareas.

## Decidido por el dueño que afecta

- Una bóveda es una libreta: **solo se importa como libreta nueva** (2026-12-19). «Importar páginas…» dentro de una
  libreta acepta `.md` sueltos, que pueden venir de Obsidian.

## Lo que falta, por orden

1. **Detectar la bóveda** (`.obsidian/` en la carpeta o el ZIP) y llamarla «Obsidian» en el diálogo y el resumen,
   como OneNote y Notion. Leer `.obsidian/app.json` para la carpeta de adjuntos y el formato de enlaces; las carpetas
   de plantillas y de notas diarias (`templates.json`, `daily-notes.json`) se marcan, no se saltan.
2. **Carpetas como carpetas** (`isFolder`), no como páginas vacías. «Nota de carpeta» (una nota con el nombre de su
   carpeta, dentro o al lado): esa nota es la página y la carpeta sus subpáginas.
3. **Página incrustada** (decidido por el dueño, 2026-12-19): `![[otra nota]]` se ve **como en Obsidian, la página
   dentro de la página**, en vivo (si cambia la otra, cambia aquí). `![[nota#Título]]` muestra solo esa sección y
   `![[nota#^id]]` solo ese bloque. Es un **bloque nuevo de Folio** («Página incrustada»), no solo de importación: se
   puede crear desde `/` y al pegar un enlace a una página. En **Ajustes › Editor**, una opción para verlas como
   enlace en vez de la página dentro; **por defecto, la página dentro**. Faltan: maqueta (cómo se distingue lo
   incrustado, editar dentro o solo leer, qué pasa con una página incrustada en sí misma o en un bucle, borrada o
   bloqueada), exportar a Markdown como `![[…]]` y el resto de formatos con el contenido copiado.
4. **Referencias a bloques** `[[nota#^id]]` y las marcas `^id` al final de un párrafo: enlazar al bloque si Folio
   tiene ancla de bloque (no la encontré en los enlaces `folio://open/…`: comprobarlo antes); si no, a la página.
   Quitar el `^id` del texto.
   **Hecho (2026-12-19): enlaces a un bloque.** Formato `folio://open/<página>#<bloque>` (un título es un bloque
   más: no hay sintaxis aparte). Abrirlo abre la página, lleva el bloque a la vista y lo ilumina un momento (quieto con
   «Reducir movimiento»); si el bloque ya no está, abre la página y lo avisa. Se abre desde los enlaces del texto, la
   cabecera de una página incrustada de una sección o un bloque, las tarjetas del lienzo y los vínculos (ya llevaban el
   bloque). Menú del bloque › «Copiar enlace al bloque»; pegarlo en Folio escribe un enlace «Página › inicio del
   bloque…». Los vínculos entrantes lo cuentan como enlace a la página. Importar: `[[nota#^id]]` y `[[nota#Título]]` (y
   `[x](nota.md#^id)`) van al bloque (el importador pone el id tras insertar, como en las incrustadas); si no está, a la
   página. Exportar: Markdown `nota.md#^id` (con `^id` en el bloque) o `nota.md#Título`; HTML `nota.html#<id>` con
   un ancla en el bloque. Después (2026-12-19): en el menú `@`, `Título#…` (o `Título › …`) lista los títulos y bloques
   de esa página («Título › bloque…», con teclado y ratón); las celdas de base de datos y atrás/adelante llevan al
   bloque; PDF: un enlace a un bloque de la misma página salta dentro del PDF (`/GoTo`), uno a otra página abre su PDF
   (al principio: printpdf 0.13.1 solo escribe `/GoTo` y `/URI`, no `/GoToR` a un destino de otro fichero).
5. **Formato en línea**: `==resaltado==` es una marca de Folio (hecho, 2026-12-19: `Marks::highlight`, se escribe
   `==así==` en el texto del bloque, botón «Resaltar» y Ctrl+Shift+H). Colores por resaltado (dueño, 2026-12-19): amarillo
   (por defecto), verde, rosa, azul y naranja, con tonos por tema (`Tokens::highlighters`); los demás se escriben
   `=={green}así==` (`Highlight::opener`); un nombre desconocido es amarillo. «Resaltar» usa el último color y la flecha de
   al lado abre los colores y «Quitar resaltado» (barra flotante y fija). Markdown: amarillo `==…==`, los demás como el
   plugin Highlightr, `<mark style="background: #RRGGBBA6;">`; al importar, `<mark>` con estilo (color más cercano), clases
   `hltr-*` y `highlight-*` de Notion, y el color de OneNote más cercano; HTML con su color y caja de color en PDF), `%%comentario%%` (se
   quita y se cuenta en el resumen), `#etiqueta` y `#a/b` en el texto (a etiquetas de la página; el texto se queda).
   Color de letra (2026-12-29): `~={red}así=~` (`Marks::ink`; la forma del complemento «Fast Text Color»), con el nombre
   obligatorio y uno de nueve: gris, marrón, naranja, amarillo, verde, azul, morado, rosa y rojo. El resaltado tiene ahora
   los mismos nueve. Se combina con las demás marcas, se elige en el mismo menú que el resaltado y repite el último con
   Ctrl+Shift+L. En Markdown se escribe tal cual; en HTML, `<span class="ink-red">`.
6. **Propiedades** de Obsidian (fecha, número, casilla, lista, texto) → propiedades de Folio con su tipo, como ya se
   hace con Notion (`notion_props.rs`); `aliases` y `cssclasses` se quedan en `frontMatter`.
7. **Lienzos con tarjetas como Obsidian** (decidido por el dueño, 2026-12-19, «importante»). Corrijo lo que dije
   antes: el lienzo de Folio no es solo de dibujo a mano; ya tiene notas de texto, formas, imágenes, marcos,
   conectores con etiqueta y color, y bloques de Folio dentro (`folio-core::canvas`, `canvas_*.rs`). Para hacer lo
   mismo que un lienzo de Obsidian (formato abierto JSON Canvas, jsoncanvas.org) falta:
   - **Tarjeta de página**: una página de la libreta dentro del lienzo, en vivo; el mismo componente que la página
     incrustada del punto 3. También archivos (imagen, PDF, audio, vídeo).
   - **Tarjeta de enlace web**: título, imagen y resumen de la página (reusar `embed_preview.rs`), y abrirla.
   - **Markdown en las tarjetas de texto** (negrita, listas, enlaces `[[…]]`, tareas), editable en el sitio.
   - **Conectores**: de qué lado sale y a qué lado llega cada flecha, punta en un extremo, en los dos o en ninguno.
   - **Grupos** con nombre y color de fondo (hoy marcos), y los seis colores de Obsidian.
   - Importar `.canvas` a un bloque lienzo de una página con el nombre del fichero; exportar un lienzo a `.canvas`.
   Lleva maqueta antes (`crates/ui/mockup/`), como toda pantalla nueva, y respeta la compatibilidad con el JSON de
   la app antigua (claves desconocidas se conservan).
8. **Plugins comunes**, solo lo que se puede leer sin el plugin: Dataview (la consulta queda como bloque de código con
   una nota en el resumen), Excalidraw (`.excalidraw.md`: el dibujo, si trae la imagen exportada; si no, aviso), Tasks
   (fechas `📅 2026-12-20` y prioridad en tareas → fecha y prioridad de la tarea de Folio).
9. **Adjuntos** que no sean imagen (`![[doc.pdf]]`, audio, vídeo) → bloque de archivo; los que nadie enlaza, como hoy
   (no se importan y se dice).

## Cómo se prueba

- Bóveda de prueba hecha a mano en `crates/interop/src/tests.rs` con cada punto de arriba (nombres inventados).
- Una bóveda pública grande (por ejemplo la de ayuda de Obsidian, si su licencia lo permite) pasada por el importador
  en una carpeta temporal, solo recuentos; nunca la bóveda del dueño en el repositorio.
- En la app: «Nueva libreta › Importar» con una bóveda, y «Importar páginas…» con `.md` sueltos.

## Reparto sugerido

1. Un agente para 1, 2, 4, 5, 6 y 9 (`crates/interop`, importador y Markdown). El diálogo (`impex_ui.rs`) solo cambia
   el nombre que muestra.
2. Maquetas de la página incrustada y del lienzo con tarjetas (`crates/ui/mockup/obsidian/incrustada.html` y
   `lienzo.html`, 2026-12-19); falta que el dueño las valide.
3. Página incrustada (bloque, ajuste, importar y exportar) y lienzo con tarjetas en paralelo, compartiendo el
   componente de «página dentro». El 8 al final.

## Estado (2026-12-19, rama `claude/obsidian`)

- Importador (puntos 1, 2, 4, 5, 6 y 9), «Página incrustada» (punto 3, `page_embed.rs`) y lienzo con tarjetas
  (punto 7, `canvas_cards.rs`, `jsoncanvas.rs`) hechos en tres ramas y unidos aquí.
- **Lienzo, lo que faltaba** (probado en la app en una sola sesión con una bóveda de prueba):
  - Doble clic en el cuerpo de una tarjeta de página: la página se edita dentro, con `PageEmbedView` sobre la tarjeta
    (marco verde y aviso «Editas…»); Esc o un clic fuera terminan. La tarjeta se actualiza al momento cuando la página
    cambia en cualquier sitio (`page_embed::page_changed`), además del sondeo de 2 s.
  - Importar `.canvas`: cada uno es una página con el nombre del fichero y un lienzo que ocupa la página (`fullPage`);
    las notas enlazadas son tarjetas de página, las imágenes y archivos se copian como adjuntos, lo que falta se
    cuenta en el resumen. `![[Tablero.canvas]]` en una nota es una página incrustada del lienzo. Un `.canvas` suelto
    también se importa.
  - Exportar a Markdown: cada lienzo se escribe además como `<página>.canvas` junto a la página y se incrusta con
    `![[…]]` (rutas desde la raíz, como Obsidian). El comentario `folio` sigue llevando el lienzo entero; al volver a
    importar una exportación de Folio el `.canvas` (marcado con `folioExport`) no crea otra página.
  - Grupos: arrastrar uno mueve todo lo que queda dentro de él por posición (además de `frameChildIds`, que se
    mantiene al día); un solo paso de deshacer.
  - Enlaces en las tarjetas (`[[nota]]`, menciones, direcciones web): un clic los abre; un `[[título]]` sin página
    ofrece «Crear página».
- **Hecho después** (rama `claude/obsidian-d`, probado en la app en una sola sesión, tema oscuro y claro, «Reducir
  movimiento»):
  - Arrastrar una página de la barra lateral a un lienzo a la vista (en la página o a pantalla completa): el lienzo se
    marca con un borde de acento mientras está encima, el fantasma de la fila se ve entero y al soltar queda una
    tarjeta de página en ese punto (un paso de deshacer). Soltar fuera de un lienzo hace lo de siempre. Las secciones
    no se sueltan en un lienzo.
  - Un grupo se elige y se arrastra también desde su fondo vacío, como en Obsidian (la ayuda de Obsidian no lo
    detalla); con Mayús, ahí empieza un rectángulo de selección. Doble clic en el fondo sigue creando una nota.
  - Enlaces de una nota recién escrita: mientras se edita una nota sus enlaces no están dibujados, así que el clic que
    terminaba la edición no los veía; ahora ese clic se vuelve a mirar en cuanto la nota se dibuja.
  - Página incrustada: con la página de destino bloqueada ya no sale el marco de edición ni «Editas…»; el menú es
    más ancho (no corta «Convertir en texto…»); el buscador de una sección o un bloque dice «Buscar un título…» /
    «Buscar un bloque…»; una nota importada que falta muestra su nombre en la cabecera en vez de «Sin título».
  - Soltar una página de la barra lateral en el texto de una página abierta: una línea de acento (aparece con un
    fundido y se desliza entre huecos; sin movimiento con «Reducir movimiento») marca el hueco y al soltar queda un
    párrafo con la mención `[@Título](folio://open/<id>)`, como el selector `@` (un paso de deshacer). Con **Alt** queda
    una «Página incrustada» (sin probar: el dueño, a mano). Sobre la propia página, una sección o una página bloqueada
    no hace nada (sobre sí misma ni sale la línea); queda al nivel del bloque de encima; reordenar en la barra lateral no cambia (`page_ext::page_zone_at`, registro por fotograma).
  - El hueco vacío al pie de las páginas incrustadas: era la franja de 40 px para hacer clic bajo un documento
    (`CompositeView`), pensada para la descripción de una tarea; en una incrustada mide 8 px.
  - Las tarjetas de página de un lienzo muestran al momento lo editado dentro: la lectura pedida al terminar se hacía
    antes de que se guardara el cambio (adelantaba la cola del escritor); ahora va detrás, y si ya había una lectura en
    marcha se repite al acabar. La lectura periódica de fondo sigue sin forzar los cambios pendientes.
  - Punto 8 (plugins): Dataview queda como bloque de código con nota en el resumen; Tasks (`📅 AAAA-MM-DD` y
    🔺⏫🔼🔽⏬) pasa a la fecha y la prioridad de la tarea; Excalidraw (`X.excalidraw.md`) muestra la imagen que el
    plugin exporta al lado (`X.excalidraw.png`/`.svg`) o, si no la hay, un aviso en la página y en el resumen.
