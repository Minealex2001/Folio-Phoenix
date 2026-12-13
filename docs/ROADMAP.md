# Hoja de ruta de Folio

Este documento tiene tres partes. La primera es el texto pensado para la web. La segunda es la lista
interna de lo que falta para poder abrir el acceso anticipado. La tercera es lo que tenía la app anterior
(Flutter) y aún no está en la nueva. La segunda y la tercera no son para publicar.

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
---

## Parte 3. Interna: lo que queda de la app anterior por traer

Estado a 2026-12-13. Sale de cruzar el inventario de `docs/PLAN_MIGRACION.md` (sección 5) y
`docs/referencia/diferencias-con-el-plan.md` con el código de `crates/`. **Se comprobó leyendo el código,
no usando la app**: «falta» significa que no hay implementación; «a medias» dice qué hay y qué no. Lo que
no aparece aquí está hecho (o se decidió no migrarlo, ver el final).

La columna «Etapa» es una propuesta: AA = acceso anticipado, Beta, 1.0, Después. El dueño decide.

### Editor y páginas

| Función de la app anterior | Estado | Qué falta | Etapa |
|---|---|---|---|
| Arrastrar y soltar bloques | A medias | Se mueven con subir/bajar y se duplican; no se arrastran con el ratón | AA |
| Buscar en la página (Ctrl+F) | Falta | Solo existe la búsqueda global | AA |
| Barra de formato flotante | A medias | El formato en línea funciona con la barra fija y atajos; no hay barra sobre la selección | AA |
| «Convertir en» | A medias | 8 destinos de texto; faltan toggle, callout, código y separador | AA |
| Pegar Markdown de fuera | A medias | El pegado de URL es inteligente; Markdown externo entra como texto plano | AA |
| Selector de emoji e icono de página | A medias | El emoji se muestra y se conserva, pero no hay forma de ponerlo ni cambiarlo | AA |
| Página hija, índice (TOC) y migas como bloques | A medias | Se dibujan si vienen de una libreta importada; no se pueden crear desde el menú `/` | AA |
| Marcador con vista previa | A medias | Muestra título y dominio; no descarga título, descripción ni imagen | Beta |
| Vídeo y audio | A medias | Tarjeta de archivo que abre el reproductor del sistema; sin reproductor dentro de la página | Beta |
| Embeds web y YouTube | A medias | Tarjeta que abre el navegador; sin contenido incrustado | Beta |
| Visor de PDF | Falta | Encargado (PR #16) | Beta |
| Bloques sincronizados | A medias | Se reconoce `syncGroupId` y se marca; no se pueden crear ni se reflejan los cambios entre páginas | Beta |
| Modo solo lectura de una página | Falta | | Beta |
| Propiedades de página tipadas, etiquetas y filtro por etiqueta | Falta | Solo hay propiedades dentro de las bases de datos y etiquetas en tareas | Beta |
| Plantillas: galería, guardar página como plantilla, plantillas del menú `/` («Reunión», «Sprint», «Roadmap») | A medias | Existe el botón de plantilla y las plantillas del lienzo; lo demás, encargado (PR #14) | Beta |
| Comentarios y permisos de página | Falta | Va con la colaboración | Después |
| Bloques Spotify y multimedia del sistema | Falta | Spotify es una tarjeta que abre fuera; el del sistema sale como tarjeta genérica | 1.0 |

### Estructura de la app

| Función de la app anterior | Estado | Qué falta | Etapa |
|---|---|---|---|
| Historial de navegación (atrás y adelante, botones 4/5 del ratón) | Falta | Las pestañas sí están | AA |
| Paleta de comandos | A medias | Ctrl+K busca; como comando solo tiene «Vista de grafo» | AA |
| Buscador de Ajustes | A medias | Filtra categorías, no cada ajuste | AA |
| Pantalla completa (F11), modo zen y zoom de la interfaz | Falta | | AA |
| Atajos remapeables | Falta | «Atajos» en Ajustes es un «Próximamente»; van fijos en el código | Beta |
| Atajos globales del sistema | Falta | Encargado (PR #15) | Beta |
| Enlaces `folio://` desde fuera de Folio | A medias | Funcionan dentro del texto; el sistema no los abre con Folio (PR #15) | Beta |
| Páginas iniciales de ayuda | A medias | Una página «Empieza aquí» y la lista «Primera semana»; la anterior creaba varias | AA |
| Inicio configurable (módulos, reloj, widgets) | A medias | Inicio fijo; no se elige qué se ve. La anterior tenía 29 widgets | Beta |
| Novedades tras actualizar | A medias | Se ven las notas de la versión disponible en «Acerca de»; no hay pantalla de novedades después | AA |
| Idiomas (la anterior tenía 6) | Falta | Solo español, textos fijos en el código | Beta |
| Tema OLED y escala de la interfaz | Falta | Hay claro, oscuro, sistema y 4 acentos | Beta |
| Iconos personalizados e Iconify | Falta | | Después |
| Paquetes visuales (`.foliopack`), editor visual, rejilla de widgets | Falta | Decisión abierta: mantener, rediseñar o descartar | Por decidir |

### Seguridad y datos

| Función de la app anterior | Estado | Qué falta | Etapa |
|---|---|---|---|
| Perfil de Argon2id elegible y mejora posterior | A medias | El almacén lo sabe hacer y está probado; la app no lo ofrece | Beta |
| Pantalla de recuperación | A medias | Ante una libreta que no abre se ofrece restaurar una copia; no hay copia previa a migración ni copia de emergencia | AA |
| Passkeys | Falta | Lo cubre en parte el desbloqueo rápido del sistema (Windows Hello, Touch ID, llavero) | Después |
| Copia programada a SMB y WebDAV | A medias | Copias automáticas a una carpeta; sin destinos de red | Beta |
| Sincronización P2P por red local y resolución de conflictos | Falta | Es «Sincronización entre tus ordenadores» de la Beta | Beta |
| Importar HTML | Falta | HTML solo se exporta | Beta |
| Importar PDF con anotaciones | Falta | | 1.0 |
| Exportar TXT y JSON de página | Falta | Hay Markdown, HTML y PDF | Beta |

### Tareas y reuniones

| Función de la app anterior | Estado | Qué falta | Etapa |
|---|---|---|---|
| Tareas recurrentes | Por comprobar | La recurrencia se guarda y se exporta a `.ics`; no se encontró el código que pasa la tarea a la siguiente fecha al completarla | AA |
| Transcripción en la nube | Falta | Solo local, a propósito por ahora | 1.0 |
| Volver a transcribir una reunión guardada | Falta | | Beta |
| Métricas de la reunión | Falta | Los marcadores sí están | Beta |
| Elección de modelo según el equipo | A medias | Elige por memoria de la GPU; no mira RAM ni CPU | Beta |
| Asistente en vivo y resumen | Falta | Depende de Quill | Beta / 1.0 |

### Quill e inteligencia artificial

Todo falta; en la app es un «Próximamente». De la app anterior: chat con modos y uso de herramientas,
proveedores locales y con clave propia, modo Plan, hilos y contexto con `@`, memoria de la libreta,
workflows, generación de imágenes, inspector de capacidades, servidor MCP local e IA en la nube. La
primera entrega («preguntar a la libreta») está encargada (PR #11). Etapa: Beta; la nube, 1.0.

### Integraciones, colaboración y Cloud

Todo falta salvo las cuentas de calendario. Etapa: 1.0 o después.

- **Integraciones:** Jira, YouTrack, Trello, GitHub, GitLab, Slack, Teams, Discord, Spotify, YouTube Music,
  tiempo, RSS, puente HTTP local y gestión de aplicaciones aprobadas. En Ajustes › Integraciones salen
  como lista de «Más adelante».
- **Colaboración:** salas en tiempo real y chat, medios cifrados de sala, compartir libreta (enlace,
  editores invitados), libretas compartidas conmigo.
- **Folio Cloud:** cuenta, planes y facturación, copias y sincronización en la nube, perfil de ajustes en
  la nube, publicación web de páginas, exportar y borrar la cuenta, telemetría opcional.
- **Plataforma:** organizaciones y equipos, plantillas de la comunidad, tienda de extensiones, móvil.

### No se migra o está por decidir

- No se migra: el backend Spring (repositorio aparte), la consola y el panel de Staff.
- Por decidir (preguntas abiertas en `docs/referencia/diferencias-con-el-plan.md`, apartado d): cliente
  web, RSS y Libros (en la anterior eran maquetas), YouTube Music y Discord, relay de sincronización,
  Microsoft Store, tarifas de estudiante y familia.
