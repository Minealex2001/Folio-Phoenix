# Hoja de ruta de Folio

Este documento tiene dos partes. La primera es el texto pensado para la web. La segunda es la lista
interna de lo que falta para poder abrir el acceso anticipado; no es para publicar.

No hay fechas. Cada etapa se abre cuando se cumple su criterio, no cuando llega un día del calendario.

---

## Parte 1. Para la web

### Dónde estamos

Folio se está reescribiendo desde cero para escritorio, en Rust, para que sea rápido, funcione sin
conexión y los datos se queden en tu equipo. Hoy se usa a diario en desarrollo. Hay una compilación de
pruebas pública (Nightly) para Windows, macOS y Linux; todavía no hay versión Beta ni Estable.

**Ya funciona**

- Páginas hechas de bloques, con enlaces entre páginas y vista de grafo.
- Bloques para casi todo: ecuaciones, diagramas, columnas, lienzo infinito, carpetas de archivos y bases de
  datos con varias vistas (tabla, tablero, calendario, galería…).
- Tareas y tableros Kanban dentro de las propias páginas.
- Calendario con eventos propios, repeticiones y avisos, suscripción a calendarios externos y cuentas de
  iCloud y otros servidores CalDAV.
- Reuniones: graba el micrófono y el audio del equipo, transcribe en tu ordenador y separa quién habla.
  El audio y el texto no salen del equipo. Se pueden empezar desde un evento del calendario, y Folio avisa
  cuando detecta una llamada y ofrece grabarla.
- Libretas cifradas con contraseña, con desbloqueo rápido del sistema.
- Copias de seguridad automáticas, historial de cada página y papelera.
- Importar desde Markdown, Notion y el Folio anterior; exportar a Markdown, HTML y PDF.
- Instaladores y actualizaciones automáticas firmadas.
- Folio en segundo plano, en la bandeja del sistema o la barra de menús.

### Etapa 1. Acceso anticipado

Para un grupo pequeño de personas que quieren probarlo pronto y aceptan asperezas. Gratuito; al principio puede ir con lista de espera. En Windows, macOS y Linux desde el primer día.

**Objetivo:** que alguien pueda instalar Folio, usarlo como su aplicación de notas de cada día y no
perder nada.

- Instalador y actualizaciones automáticas.
- Tus notas no se pierden: copias de seguridad automáticas, restaurar una copia, historial de cada
  página y papelera.
- Traer lo que ya tienes: importar desde Markdown, desde Notion y, con una migración guiada, desde el Folio anterior.
- Llevarte lo tuyo: exportar páginas y libretas a Markdown, HTML y PDF.
- Primer arranque guiado: crear la libreta, elegir si va cifrada, guardar la clave de recuperación.
- Búsqueda en toda la libreta.
- Un sitio donde avisar de fallos y pedir cosas, y una lista pública de lo que se ha arreglado.

**Se abre cuando:** una persona nueva puede instalarlo, importar sus notas y trabajar una semana sin
ayuda nuestra y sin perder datos.

### Etapa 2. Beta abierta

Para cualquiera que quiera usarlo.

- **Quill, el asistente que conoce tu libreta.** Le preguntas y responde citando tus páginas. Funciona
  con un modelo que se ejecuta en tu ordenador, sin instalar nada más, o con tu propia clave de OpenAI,
  Claude o Gemini. Siempre te dice si algo ha salido de tu equipo.
- Memoria de Quill: recuerda lo importante de tus notas, chats y reuniones; la puedes ver, corregir y
  borrar.
- Quill puede actuar: crear páginas y tareas, preparar una reunión, resumirla. Antes de cambiar nada,
  pregunta.
- Resumen y acciones de cada reunión, escritos por Quill.
- Plantillas de página.
- Sincronización entre tus ordenadores.
- Tema claro y accesibilidad repasados de arriba abajo.

**Se abre cuando:** el acceso anticipado lleva un mes sin fallos que pierdan datos y Quill responde
bien en un ordenador corriente.

### Etapa 3. Versión 1.0

- Conexiones con las herramientas de trabajo: Outlook y Google Calendar (además de iCloud y CalDAV, que ya
  están), Jira, y las que más se pidan.
- Quill te ayuda durante la reunión con lo que ya hay en tu libreta.
- Folio Cloud opcional: copias y sincronización en la nube, y Quill sin configurar nada.

### Más adelante

- Colaboración en tiempo real y libretas compartidas.
- Aplicación para móvil.
- Extensiones hechas por la comunidad.

### Lo que no va a cambiar

- **Tus datos son tuyos.** Viven en tu equipo, en un formato que puedes exportar entero.
- **Funciona sin conexión.** La nube será siempre opcional.
- **La inteligencia artificial es elección tuya:** local, con tu clave o ninguna.
- **Nada sale de tu equipo sin que lo veas.**

---

## Parte 2. Interna: qué falta para abrir el acceso anticipado

Estado a 2026-12-13 (commit `2a43068`). «Hecho» significa en `master`; lo que aún no ha probado el dueño
se indica. De macOS y Linux se dice «probado en CI» o «solo compila»; nadie lo ha visto en un Mac.

| Necesario | Estado | Notas |
|---|---|---|
| Editor, tareas, Kanban, calendario, grafo | Hecho | Todos los bloques de la app anterior (PR #13: ecuación, Mermaid, columnas, botón de plantilla, base de datos, lienzo, Drive), probados en Linux; Windows y macOS solo en CI. Calendario con fichas, series, avisos y calendarios propios (PR #19). Pendientes menores en `CLAUDE.md` |
| Reuniones con transcripción y hablantes | Hecho | Falta probar con llamadas reales largas. Añadido: reuniones desde el calendario y «Llamada detectada» (PR #20; Linux probado, Windows y macOS solo compilan). Abierto: audio en libretas cifradas sin descifrarlo entero (PR #7, solo el encargo) |
| Libretas cifradas | Hecho | Desbloqueo rápido (PR #12): Linux probado en CI; Windows Hello y Touch ID solo compilan, los prueba el dueño |
| Folio en la bandeja, instancia única | Hecho | Icono provisional. macOS y Linux escritos (PR #3), sin ver en un Mac |
| **Instalador y actualizador** | Hecho, sin firma de código | PR #1, #2 y #17. Tres canales; Nightly aparte con sus datos y ya publicada en GitHub Releases desde `master`. Instaladores de Windows, macOS (dmg) y AppImage instalados y arrancados en CI. Actualizaciones firmadas con la clave propia. Falta: certificados de Windows y Apple (los compra el dueño, `docs/FIRMA.md`), ver una actualización real de punta a punta en el PC del dueño y estrenar el canal Beta |
| **Icono y nombre definitivos de la app** | Provisional | Icono de una sola fuente (`assets/icon/folio.svg`) en el ejecutable, instaladores y bandeja; falta el definitivo |
| **Copias de seguridad y restaurar** | Hecho | `.foliobackup` (ZIP + índice con SHA-256), automáticas por libreta, restaurar siempre como libreta nueva, asociación del archivo en Windows |
| **Papelera de libretas** | Hecho | 30 días; en el selector de libretas y en Ajustes › Copias de seguridad |
| Historial de página | Hecho | Lista de versiones y restaurar; repasarlo en el uso diario |
| **Importar** (Markdown, Notion, Folio anterior) | Hecho | Markdown, Obsidian y Notion (Notion sin probar con una exportación real). El Folio anterior entra con migración guiada, también las libretas cifradas (PR #4), sin tocar el original; en macOS y Linux solo compila |
| **Exportar** (Markdown, HTML, PDF) | Hecho | El PDF no enlaza entre páginas ni parte palabras; vale así para el acceso anticipado |
| **Primer arranque guiado** | Hecho | `first_run.rs`, `onboarding.rs`: 8 pantallas en el primer uso; «Nueva \| Importar» al crear otra libreta. Repasarlo en el PC del dueño con una instalación limpia |
| **Búsqueda** | Por revisar | Ctrl+K encuentra páginas y eventos y resalta los términos; comprobar que cubre todo el contenido (PR #10, solo el encargo) |
| **Avisos de fallo** | Hecho (PR #6 y #21) | Registro local sin datos privados, informe tras un fallo que se ofrece una vez con «Informes de fallo» encendido (apagado por defecto), copiar/guardar/abrir un aviso en GitHub; plantillas de avisos y peticiones. Sin ver en Windows ni en un Mac; faltan las etiquetas `fallo` y `petición` en GitHub |
| **Web**: descarga, novedades, canal de avisos | Sin empezar | La web actual es la de la app anterior |
| **Privacidad y condiciones** | Sin empezar | Los textos los pone el dueño. Código visible, licencia propietaria |
| **Licencias de terceros** | Hecho | Inventario, avisos y pantalla «Acerca de»; ver `docs/LICENCIAS.md` |
| **macOS y Linux** | En curso | Compilan, pasan las pruebas y arrancan en GitHub, con prueba de humo e instaladores («probado en CI»); Linux además probado a mano bajo Xvfb. Falta probar en un Mac de verdad (`docs/INSTALAR_EN_MAC.md`) y los guiones de prueba de interfaz fuera de Windows (PR #5, solo el encargo) |
| Rendimiento con una libreta grande | Sin medir | Probar con miles de páginas (PR #8, solo el encargo) |
| Repaso de calidad pantalla por pantalla | En curso | Hecho en Reuniones y en el calendario; falta en el resto, y tema claro y «Reducir movimiento» en lo nuevo |

### Orden propuesto

Los pasos 1 y 2 están hechos; del 3 falta la firma y el icono definitivo; del 4, la web.

1. ~~**No perder datos:** copias de seguridad, restaurar una copia, papelera de libretas.~~ Hecho.
2. ~~**Entrar y salir:** importar Markdown, Notion y el Folio anterior; exportar a Markdown y PDF.~~ Hecho.
3. **Distribuir:** instalador y actualizador hechos; quedan el icono definitivo y los certificados de firma.
4. **Recibir a la gente:** primer arranque y avisos de fallo hechos; quedan la web con descarga y
   novedades y los textos de privacidad y condiciones.
5. Búsqueda en toda la libreta, repaso de calidad de las pantallas que no son Reuniones ni calendario, y
   prueba con una libreta grande.
6. Pruebas que solo puede hacer el dueño: un Mac de verdad, Windows Hello, una actualización real, una
   llamada larga, los atajos con modificadores.

### Adelantado de etapas posteriores

Ya está en `master` aunque no era requisito del acceso anticipado:

- Bases de datos dentro de las páginas (era de la 1.0).
- «Llamada detectada» (era de la 1.0).
- Cuentas de calendario: iCloud y CalDAV probadas contra Radicale; Microsoft probada solo contra un
  servidor falso, sin cuenta real; Google sin hacer.

Encargados y sin empezar (PR abiertos que solo llevan el encargo): Quill «preguntar a la libreta» (#11),
plantillas de página (#14), enlaces `folio://` y atajos globales (#15), visor de PDF (#16), imágenes
remotas (#9).

Quill queda fuera del acceso anticipado a propósito: es lo más vistoso, pero nadie puede adoptar una
aplicación de notas que no instala, no importa lo que ya tiene o puede perder lo que escribe.

### Decisiones del dueño (2026-12-10)

- El acceso anticipado es gratuito, quizá con lista de espera al principio.
- El código es visible (repositorio público) con licencia propietaria: el dueño conserva todos los derechos.
- A los usuarios de la app anterior se les ofrece una migración guiada.
- Quill no entra en el acceso anticipado; en el primer uso aparece como «Próximamente».
- macOS y Linux, desde el acceso anticipado.