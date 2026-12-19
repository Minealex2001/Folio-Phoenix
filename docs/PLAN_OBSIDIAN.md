# Importar Obsidian: plan (2026-12-19, sin empezar)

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
3. **Incrustar notas** `![[otra nota]]` y `![[nota#Título]]`: hoy no hay bloque de «nota incrustada». Propuesta: un
   enlace a la página en su propio bloque (mención grande) y una línea en el resumen. Alternativa: copiar el texto
   (se pierde la sincronía). **Decidir con el dueño.**
4. **Referencias a bloques** `[[nota#^id]]` y las marcas `^id` al final de un párrafo: enlazar al bloque si Folio
   tiene ancla de bloque (no la encontré en los enlaces `folio://open/…`: comprobarlo antes); si no, a la página.
   Quitar el `^id` del texto.
5. **Formato en línea** que hoy queda como texto: `==resaltado==` (Folio no tiene resaltado en el texto, solo negrita,
   cursiva, código, tachado, subrayado y fórmulas: o se añade la marca o se pierde y se dice), `%%comentario%%` (se
   quita y se cuenta en el resumen), `#etiqueta` y `#a/b` en el texto (a etiquetas de la página; el texto se queda).
6. **Propiedades** de Obsidian (fecha, número, casilla, lista, texto) → propiedades de Folio con su tipo, como ya se
   hace con Notion (`notion_props.rs`); `aliases` y `cssclasses` se quedan en `frontMatter`.
7. **Lienzos** `.canvas` (JSON Canvas, formato abierto): el lienzo de Folio es de dibujo a mano, no de tarjetas.
   Propuesta: una página por lienzo con sus tarjetas de texto como bloques y las de nota como enlaces, en orden de
   posición, y una línea en el resumen. **Decidir con el dueño** si vale o se espera a tener un lienzo de tarjetas.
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

Un agente para 1, 2, 4, 5, 6 y 9 (`crates/interop`, importador y Markdown); 3, 7 y 8 después de que el dueño decida.
El diálogo (`impex_ui.rs`) solo cambia el nombre que muestra.
