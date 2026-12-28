# Importar: notas de la maqueta (2026-12-28)

**Aprobada por el dueño (2026-12-28).** Pasos 4 y siguientes de `docs/PLAN_IMPORTAR.md`. Sobre una captura de la app de ese día. Páginas y cifras, inventadas.

| Pantalla | Hoy | Qué cambia |
|---|---|---|
| ¿De dónde vienes? | Una lista de siete formatos con su explicación | Primero la aplicación; después, solo sus pasos |
| Notion | Solo el ZIP | «Conectar con Notion» o el ZIP |
| Terminado | Una lista de frases | Rehecha entera a petición del dueño (2026-12-28: «es feísima»): paisaje, título, cifras, y plegado lo que cambió o se quedó fuera. Para todo lo que se importa y exporta |
| Todo el panel | Un icono y un título, como cualquier diálogo | Mismo diseño que «Terminado» (dueño, 2026-12-28): paisaje fijo con «de dónde ⋯ Folio» y la flecha de volver; los pasos se deslizan debajo. Está hecho directamente en Folio (`impex_ui/frame.rs`): los pasos de `index.html` siguen con el aspecto anterior |
| Trayendo | La columna, hasta que acaba | Puede seguir en segundo plano, en la barra de estado |

Lo que dice Notion (<https://developers.notion.com>, leído el 2026-12-28) y condiciona el diseño:

- El permiso personal se crea en <https://www.notion.so/developers/tokens>, caduca (de 7 días a 1 año) y ve todo lo que ve quien lo crea. No está claro si se puede crear de solo lectura.
- La búsqueda no garantiza un inventario completo: hay que recorrer también las subpáginas y decir lo que falte.
- No se ha encontrado cómo listar los espacios de equipo: para conservarlos, el ZIP.
- Las direcciones de los archivos caducan en una hora: se descargan al leer cada página.

Los pasos de Evernote, OneNote y el ZIP hay que comprobarlos en cada aplicación antes de escribirlos en Folio.
Logotipos (dueño, 2026-12-28: «quiero los iconos»), marcas de sus propietarios, solo para identificar cada aplicación: Notion, de «SVG Logos» (CC0-1.0);
Evernote, de «Simple Icons» (CC0-1.0); OneNote y Obsidian, de «selfh.st icons» (CC-BY-4.0, piden citar el origen). Al hacerlo en Folio van a
`crates/ui/assets/services`, con una versión clara del de Notion para los temas oscuros.
