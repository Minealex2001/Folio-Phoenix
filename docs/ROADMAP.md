# Hoja de ruta de Folio

Este documento tiene tres partes. La primera es el texto pensado para la web. La segunda es la lista
interna de lo que falta para poder abrir el acceso anticipado. La tercera es el inventario de la app anterior
(Flutter) con lo que ya está en la nueva y lo que falta. La segunda y la tercera no son para publicar.

No hay fechas. Cada etapa se abre cuando se cumple su criterio, no cuando llega un día del calendario.

---

## Parte 1. Para la web

### Dónde estamos

Folio se ha reescrito desde cero, en Rust, para que sea rápido, funcione sin conexión y los datos se queden en tu
equipo. **La migración desde el Folio anterior está al 98 %**: 529 de las 538 funciones que se traen. Hay una
compilación de pruebas pública (Nightly) para Windows, macOS, Linux y Android; todavía no hay versión Beta ni Estable.

**Ya está en la Nightly, o llega con la próxima**

- **Páginas** hechas de bloques: ecuaciones, diagramas, columnas, lienzo infinito, bases de datos con varias vistas,
  PDF, vídeo y audio, plantillas y bloques sincronizados. Con enlaces entre páginas y vista de grafo.
- **Tareas y tableros** Kanban dentro de las propias páginas.
- **Calendario** con eventos propios, repeticiones y avisos, el calendario del sistema y cuentas de iCloud, CalDAV y
  Microsoft. Google, en cuanto esté dado de alta.
- **Reuniones:** graba, transcribe en tu ordenador, separa quién habla y las resume. El audio y el texto no salen del
  equipo si no quieres.
- **Quill**, el asistente que conoce tu libreta: responde citando tus páginas, recuerda lo importante y hace cambios
  pidiendo permiso. Con un modelo en tu ordenador o con tu cuenta de OpenAI, Claude, Gemini, Mistral o GitHub Copilot.
- **Libretas cifradas** con contraseña, copias de seguridad automáticas, historial de cada página y papelera.
- **Entrar y salir:** importar desde Notion, Obsidian, OneNote, Evernote, Word, Google Keep, Trello, Markdown, HTML y el Folio anterior; exportar a
  Markdown, HTML, texto y PDF.
- **Folio Cloud**, opcional y cifrado de extremo a extremo: tus libretas en todos tus equipos, compartirlas,
  comentarios y chat, equipos y páginas publicadas. En beta cerrada. También puedes tener tu propio servidor en casa.
- **Folio para Android**, en teléfono y tableta, y **Folio en el navegador**.
- **Integraciones:** Jira, GitHub, GitLab, Trello y YouTrack; avisos a Slack, Teams y Discord; Spotify; y un servidor
  MCP local para que otras apps usen tu libreta con tu permiso.
- En español, inglés, catalán, euskera, gallego y portugués de Brasil.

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

Las funciones de esta etapa ya están hechas y llegan con la próxima Nightly. Falta pulirlas con el uso de verdad.

- **Quill** responde bien en un ordenador corriente, con memoria que puedes ver, corregir y borrar.
- Resumen y acciones de cada reunión, escritos por Quill.
- Plantillas de página.
- Sincronización entre tus ordenadores, tu teléfono y el navegador.
- Queda repasar de arriba abajo el tema claro y la accesibilidad.

**Se abre cuando:** el acceso anticipado lleva un mes sin fallos que pierdan datos y Quill responde
bien en un ordenador corriente.

### Etapa 3. Versión 1.0

- Folio Cloud abierto a todo el mundo, con sus planes, y Quill sin configurar nada.
- Integraciones con las herramientas de trabajo, probadas con cuentas de todo tipo.
- Folio para Android fuera de la Nightly.
- Instaladores firmados en Windows y macOS.

### Más adelante

- Dibujar a mano con lápiz dentro de una página.
- Plan familiar.
- Permisos por página.
- Folio para iPhone y iPad.
- Extensiones hechas por la comunidad.

### Lo que no va a cambiar

- **Tus datos son tuyos.** Viven en tu equipo, en un formato que puedes exportar entero.
- **Funciona sin conexión.** La nube será siempre opcional.
- **La inteligencia artificial es elección tuya:** local, con tu clave o ninguna.
- **Nada sale de tu equipo sin que lo veas.**

---

## Parte 2. Interna: qué falta para abrir el acceso anticipado

Estado a 2026-12-13 (commit `2a43068`); importar, instalador, primer arranque, reuniones y «Adelantado», revisados el 2026-12-24. «Hecho» significa en `master`; lo que aún no ha probado el dueño
se indica. De macOS y Linux se dice «probado en CI» o «solo compila»; nadie lo ha visto en un Mac.

| Necesario | Estado | Notas |
|---|---|---|
| Editor, tareas, Kanban, calendario, grafo | Hecho | Todos los bloques de la app anterior (PR #13: ecuación, Mermaid, columnas, botón de plantilla, base de datos, lienzo, Drive), probados en Linux; Windows y macOS solo en CI. Calendario con fichas, series, avisos y calendarios propios (PR #19). Pendientes menores en `CLAUDE.md` |
| Reuniones con transcripción y hablantes | Hecho | Falta probar con llamadas reales largas. Añadido: reuniones desde el calendario y «Llamada detectada» (PR #20; Linux probado, Windows y macOS solo compilan). Audio de libretas cifradas leído por trozos (sin descifrarlo entero) |
| Libretas cifradas | Hecho | Desbloqueo rápido (PR #12): Linux probado en CI; Windows Hello y Touch ID solo compilan, los prueba el dueño |
| Folio en la bandeja, instancia única | Hecho | Icono provisional. macOS y Linux escritos (PR #3), sin ver en un Mac |
| **Instalador y actualizador** | Hecho, sin firma de código | PR #1, #2 y #17. Tres canales; Nightly aparte con sus datos y ya publicada en GitHub Releases desde `master`. Instaladores de Windows (propio, sin Inno Setup), macOS (dmg) y AppImage instalados y arrancados en CI. Actualizaciones firmadas con la clave propia. Falta: certificados de Windows y Apple (los compra el dueño, `docs/FIRMA.md`), ver una actualización real de punta a punta en el PC del dueño y estrenar el canal Beta |
| **Icono y nombre definitivos de la app** | Provisional | Icono de una sola fuente (`assets/icon/folio.svg`) en el ejecutable, instaladores y bandeja; falta el definitivo |
| **Copias de seguridad y restaurar** | Hecho | `.foliobackup` (ZIP + índice con SHA-256), automáticas por libreta, restaurar siempre como libreta nueva, asociación del archivo en Windows |
| **Papelera de libretas** | Hecho | 30 días; en el selector de libretas y en Ajustes › Copias de seguridad |
| Historial de página | Hecho | Lista de versiones y restaurar; repasarlo en el uso diario |
| **Importar** (Markdown, Notion, Folio anterior) | Hecho | Markdown, Obsidian, OneNote y Notion (corregido con una exportación real). El Folio anterior entra con migración guiada, también las libretas cifradas (PR #4), sin tocar el original; en macOS y Linux solo compila |
| **Exportar** (Markdown, HTML, PDF) | Hecho | El PDF no enlaza entre páginas ni parte palabras; vale así para el acceso anticipado |
| **Primer arranque guiado** | Hecho | Con Quill de guía (`onboarding.rs`, `onb_scene.rs`); «Nueva \| Importar» al crear otra libreta. Repasarlo en el PC del dueño con una instalación limpia |
| **Búsqueda** | Por revisar | Ctrl+K encuentra páginas y eventos y resalta los términos; comprobar que cubre todo el contenido (PR #10, solo el encargo) |
| **Avisos de fallo** | Hecho (PR #6 y #21) | Registro local sin datos privados, informe tras un fallo que se ofrece una vez con «Informes de fallo» encendido (apagado por defecto), copiar/guardar/abrir un aviso en GitHub; plantillas de avisos y peticiones. Sin ver en Windows ni en un Mac; faltan las etiquetas `fallo` y `petición` en GitHub |
| **Web**: descarga, novedades, canal de avisos | Sin empezar | La web actual es la de la app anterior |
| **Privacidad y condiciones** | Sin empezar | Los textos los pone el dueño. Código visible, licencia propietaria |
| **Licencias de terceros** | Hecho | Inventario, avisos y pantalla «Acerca de»; ver `docs/LICENCIAS.md` |
| **macOS y Linux** | En curso | Compilan, pasan las pruebas y arrancan en GitHub, con prueba de humo e instaladores («probado en CI»); Linux además probado a mano bajo Xvfb. Falta probar en un Mac de verdad (`docs/INSTALAR_EN_MAC.md`) y los guiones de prueba de interfaz fuera de Windows (PR #5, solo el encargo) |
| Rendimiento con una libreta grande | Medido con 10.000 y 50.000 páginas en Linux | `docs/RENDIMIENTO.md`; faltan Windows y macOS |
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

Ya está hecho aunque no era requisito del acceso anticipado. En `master`, salvo lo que se indica:

- Bases de datos dentro de las páginas (era de la 1.0).
- «Llamada detectada» (era de la 1.0).
- Cuentas de calendario: iCloud y CalDAV probadas contra Radicale; Microsoft y Google, solo contra un
  servidor falso, sin cuenta real (Google espera al registro del dueño). Calendario del sistema en solo lectura.
- Quill (era de la Beta): preguntar con citas, memoria automática, cambios con permiso, Quill en el editor
  y en las reuniones, GitHub Copilot por ACP y Quill como cliente MCP. Probado en Linux bajo Xvfb con el
  proveedor falso; sin probar con modelos reales en Windows y macOS (`docs/QUILL_ARQUITECTURA.md`).
- Servidor MCP local (era de la 1.0).
- Notas: árbol con arrastrar, carpetas, icono, portada y propiedades de página (PR #40).
- Interfaz en seis idiomas.
- Folio Cloud entero (fases C0 a C10: cuenta, sincronización, copias, compartir, equipos, publicar, pagos y licencias), Folio en el
  navegador y la app de Android. Los pagos, sin una cuenta de Stripe de verdad.
- **Solo en el PR #83, hasta que se fusione:** el final de la migración (bloques 1 a 9, música, el tiempo, Android igual que el
  escritorio, tableta y DeX, paquete para la Microsoft Store y firma de la app de Android).

Encargados y sin empezar (PR abiertos que solo llevan el encargo, comprobado el 2026-12-24): imágenes
remotas (#9).

Quill está en `master` y en Nightly, pero no es requisito del acceso anticipado: es lo más vistoso, pero nadie puede adoptar una
aplicación de notas que no instala, no importa lo que ya tiene o puede perder lo que escribe.

### Decisiones del dueño (2026-12-10)

- El acceso anticipado es gratuito, quizá con lista de espera al principio.
- El código es visible (repositorio público) con licencia propietaria: el dueño conserva todos los derechos.
- A los usuarios de la app anterior se les ofrece una migración guiada.
- Quill no entra en el acceso anticipado; en el primer uso aparece como «Próximamente». (Desde que Quill
  está en `master`, el primer uso lo presenta.)
- macOS y Linux, desde el acceso anticipado.

---

## Parte 3. Interna: inventario completo de la app anterior y estado de la migración

Estado a 2026-12-27, en la rama `claude/gracious-ride-4qvgti` (PR #83). El día 26 se contrastaron con el código, sin ejecutar la app, todas las
filas que no estaban como «Hecho»; las que ya lo estaban no se repasaron una a una.

Esta parte recorre `FolioApp/docs/FEATURES.md` entero: las secciones §1 a §56, el
apéndice de ajustes y los apéndices de correcciones. Cada función de la app Flutter tiene su fila, esté
migrada o no, para ver de un vistazo cómo va la migración.

Cómo leer la columna «Estado»:

- **Hecho:** consta como entregado en la rama de arriba (plan, `CLAUDE.md` o lectura del código).
  No quiere decir que el dueño lo haya probado; eso está en la Parte 2 y en `CLAUDE.md`.
- **A medias:** hay una parte; la nota dice cuál falta.
- **Falta:** no está.
- **Por decidir:** el dueño tiene que decir si se migra.
- **No se migra:** decisión tomada, o no es una función de la app de escritorio.

«Etapa» es una propuesta para lo que no está hecho: AA = acceso anticipado, Beta, 1.0, Después. Entre paréntesis (C5 a C9), la
fase de `docs/PLAN_FOLIO_CLOUD.md`.

### Avance de la migración

El inventario tiene **607 funciones**. Quitando las 66 que no se migran y las 3 que están por decidir o para después, quedan **538 por traer** (entre paréntesis, el recuento del 2026-12-24):

| Estado | Funciones | % |
|---|---|---|
| Hecho | 529 (390) | 98 % |
| A medias | 6 (48) | 1 % |
| Falta | 3 (111) | 1 % |

El recuento es por filas, y las filas no pesan lo mismo: una fila puede ser un atajo de teclado o toda la sincronización entre dispositivos. Sirve para ver la tendencia, no como medida de trabajo pendiente.

| Área | Total | Hecho | A medias | Falta | Por decidir | No se migra |
|---|---|---|---|---|---|---|
| §1 Plataformas | 7 | 5 | 1 | 0 | 0 | 1 |
| §2 Editor de bloques | 10 | 10 | 0 | 0 | 0 | 0 |
| §3 Tipos de bloque | 54 | 51 | 1 | 0 | 0 | 2 |
| §4 Texto enriquecido | 8 | 7 | 0 | 0 | 0 | 1 |
| §5 Barra de formato flotante | 9 | 7 | 0 | 0 | 0 | 2 |
| §6 Menú `/` | 8 | 8 | 0 | 0 | 0 | 0 |
| §7 Menciones `@` | 4 | 4 | 0 | 0 | 0 | 0 |
| §8 Atajos del editor | 11 | 11 | 0 | 0 | 0 | 0 |
| §9 Atajos Markdown al escribir | 8 | 7 | 0 | 0 | 0 | 1 |
| §10 Atajos de la app e historial de navegación | 12 | 12 | 0 | 0 | 0 | 0 |
| §11 a §14 Selección, arrastre, duplicado y apariencia | 15 | 15 | 0 | 0 | 0 | 0 |
| §15 y §16 Historial y deshacer | 11 | 11 | 0 | 0 | 0 | 0 |
| §17 a §19 Medios y pegado | 15 | 15 | 0 | 0 | 0 | 0 |
| §20 y §50 Reuniones | 30 | 30 | 0 | 0 | 0 | 0 |
| §21 Colaboración en tiempo real | 7 | 7 | 0 | 0 | 0 | 0 |
| §22 Sincronización P2P entre dispositivos | 12 | 7 | 0 | 0 | 0 | 5 |
| §23, §24 y §49 Quill | 49 | 48 | 0 | 0 | 0 | 1 |
| §24.1 Copias en NAS o servidor | 13 | 10 | 0 | 0 | 0 | 3 |
| §25 Folio Cloud | 41 | 31 | 3 | 1 | 1 | 5 |
| §26 y §56 Seguridad y almacenamiento | 22 | 21 | 0 | 0 | 0 | 1 |
| §27, §28 y §40 Importar y exportar | 9 | 9 | 0 | 0 | 0 | 0 |
| §29 Integraciones | 19 | 17 | 0 | 0 | 1 | 1 |
| §30 y §31 Búsqueda y captura rápida | 11 | 11 | 0 | 0 | 0 | 0 |
| §32 y §33 Temas e iconos | 18 | 17 | 0 | 0 | 1 | 0 |
| §34 a §36 Primer uso, actualizaciones y diagnóstico | 26 | 21 | 0 | 0 | 0 | 5 |
| §37 a §41 Zen, bloques sincronizados, grafo, lienzo | 25 | 24 | 0 | 0 | 0 | 1 |
| §42, §43 y §48 Inicio, tareas y widgets | 65 | 59 | 0 | 0 | 0 | 6 |
| §44 Papelera de páginas | 12 | 11 | 0 | 0 | 0 | 1 |
| §45 Servidor MCP local | 16 | 16 | 0 | 0 | 0 | 0 |
| §46 y §47 Personalización avanzada | 23 | 3 | 0 | 0 | 0 | 20 |
| §51 a §55 Licencias, Staff, organizaciones y tienda | 23 | 12 | 1 | 1 | 0 | 9 |
| Funciones que FEATURES.md menciona de paso | 14 | 12 | 0 | 1 | 0 | 1 |
| **Total** | **607** | **529** | **6** | **3** | **3** | **66** |

### §1 Plataformas

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 1 | Windows | Hecho | Se desarrolla y se prueba aquí | |
| 1 | macOS | Hecho | «Probado en CI»; sin ver en un Mac | |
| 1 | Linux | Hecho | «Probado en CI» y a mano bajo Xvfb | |
| 1 | Android | Hecho | También tableta, plegables y DeX, solo con pantallas simuladas (`PLAN_ANDROID.md`); falta el bloque «Dibujo», que es nuevo | |
| 1 | iOS | No se migra | Fuera de momento (dueño, 2026-12-25) | |
| 1 | Web | A medias | Folio en el navegador; sin grabar reuniones, calendarios conectados, música, integraciones ni copias a servidor | 1.0 (C5) |
| 1 | Local primero: los datos en disco, la nube opcional | Hecho | | |

### §2 Editor de bloques

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 2 | Editor de bloques propio | Hecho | | |
| 2 | Párrafo vacío fijo al final de la página | Hecho | Un clic debajo del último bloque deja un párrafo donde seguir | |
| 2 | Texto enriquecido en párrafo, encabezados, cita, callout, listas, todo y toggle | Hecho | | |
| 2 | Modo solo lectura | Hecho | «Bloquear página», página por página | |
| 2 | Saltar a un bloque desde el esquema lateral | Hecho | | |
| 2 | Numeración correlativa de listas, con anidación | Hecho | | |
| 2 | Barra de acciones debajo de bloques grandes (base de datos, columnas) | Hecho | De otra forma: las acciones están en el asa y en el menú del bloque, y los bloques grandes llevan las suyas en su cabecera | |
| 2 | Botones `+` de fila y columna en las tablas, y menú de pegar y eliminar | Hecho | Pegar en una celda reparte lo copiado de una hoja de cálculo o de una tabla Markdown | |
| 2 | Asa para redimensionar imagen | Hecho | | |
| 2 | Asa para redimensionar vídeo, embed, archivo y Spotify | Hecho | Asa en imagen, vídeo, PDF y embeds |  |

### §3 Tipos de bloque

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 3 | `paragraph` Párrafo | Hecho | | |
| 3 | `child_page` Enlace a subpágina | Hecho | «Subpágina» en el menú `/` | |
| 3 | `h1` Encabezado 1 | Hecho | | |
| 3 | `h2` Encabezado 2 | Hecho | | |
| 3 | `h3` Encabezado 3 | Hecho | | |
| 3 | `quote` Cita | Hecho | | |
| 3 | `divider` Separador | Hecho | | |
| 3 | `callout` Callout con icono | Hecho | | |
| 3 | `bullet` Viñetas, anidable | Hecho | | |
| 3 | `numbered` Lista numerada, anidable | Hecho | | |
| 3 | `todo` Casilla, anidable | Hecho | | |
| 3 | `toggle` Sección plegable | Hecho | | |
| 3 | `image` Imagen local, remota o URL | Hecho | | |
| 3 | `bookmark` Marcador con título y favicon | Hecho | Título, descripción, icono e imagen, al crearlo | |
| 3 | `video` Vídeo local o URL | Hecho | En la página, con el reproductor del sistema; el de una dirección, como tarjeta. Windows y macOS sin probar a mano | |
| 3 | `audio` Audio local | Hecho | En la página, con velocidad. Windows y macOS sin probar a mano | |
| 3 | `meeting_note` Nota de reunión | Hecho | Ver §20 | |
| 3 | `code` Código con resaltado | Hecho | 32 lenguajes | |
| 3 | `file` Archivo adjunto | Hecho | | |
| 3 | `table` Tabla editable | Hecho | | |
| 3 | `database` Base de datos | Hecho | Diez vistas, con gráficos, paneles, formulario y mapa; grupos y sumas; relaciones entre tablas, fórmulas y resúmenes, personas, lugares, fechas con hora y fin | |
| 3 | `kanban` Tablero | Hecho | | |
| 3 | `drive` Carpeta de archivos | Hecho | | |
| 3 | `equation` Ecuación LaTeX | Hecho | | |
| 3 | `mermaid` Diagrama | Hecho | | |
| 3 | `toc` Tabla de contenidos | Hecho | | |
| 3 | `breadcrumb` Migas | Hecho | | |
| 3 | `template_button` Botón de plantilla | Hecho | | |
| 3 | `column_list` Columnas | Hecho | | |
| 3 | `canvas` Lienzo | Hecho | | |
| 3 | `embed` Web o YouTube incrustado | A medias | Tarjeta con vista previa y tamaño a elegir que abre el navegador; sin reproductor incrustado (GPUI no tiene vista web) |  |
| 3 | `task` Tarea enriquecida (no está en el menú `/`) | Hecho | Mismo JSON que la anterior | |
| 3 | Kanban: columnas, tarjetas ligadas a tareas | Hecho | | |
| 3 | Kanban: cambiar entre tablero y editor clásico | Hecho | «Ocupar toda la página» en el menú del bloque y «Volver a la página» | |
| 3 | Kanban: usa todo el ancho; columnas con mínimo y scroll horizontal | Hecho | Fallo conocido: una columna con tres o más tarjetas corta la última | |
| 3 | Kanban: crear tarea abre el mismo panel de detalle | Hecho | Hoja de tarea | |
| 3 | Tarea: fechas de inicio y vencimiento | Hecho | Sin probar en la app | |
| 3 | Tarea: bloqueo y motivo | Hecho | Interruptor «Bloqueada» y motivo en la hoja de tarea | |
| 3 | Tarea: recurrencia (diaria, semanal, mensual, anual o RRULE) | Hecho | El mismo selector que los eventos del calendario | |
| 3 | Tarea: recordatorio | Hecho | Sin probar en la app | |
| 3 | Tarea: tiempo invertido | Hecho | Campo «Dedicado» en la hoja de tarea | |
| 3 | Tarea: prioridad | Hecho | | |
| 3 | Tarea: descripción | Hecho | | |
| 3 | Tarea: subtareas | Hecho | Reordenar y borrar, sin probar en la app | |
| 3 | Tarea: Jira en la tarea | Hecho | La clave de la incidencia, en la tarjeta (§29) | |
| 3 | Selector de estado según las columnas del primer tablero de la página | Hecho | | |
| 3 | Tarjetas bloqueadas en rojo y tachadas, sin arrastre | Hecho | | |
| 3 | Aviso si hay varios tableros en la página | No se migra | En la nueva todos funcionan: cada tablero tiene sus columnas y enseña las tareas de la página | |
| 3 | Tarea: etiquetas y persona asignada | Hecho | Se guardan y se buscan | |
| 3 | Tarea: estimación, puntos de historia, propiedades propias, «bloqueada por» | Hecho | Estimación y puntos se editan; «bloqueada por» y propiedades propias no tenían interfaz en la anterior: se conservan al importar |  |
| 3 | Tarea: metadatos de IA (generada, confianza, fecha sugerida) | No se migra | La anterior los guardaba sin enseñarlos; se conservan al importar |  |
| 3 | Tarea en el editor: casilla, barra rápida y vista ampliada | Hecho | | |
| 3 | Mover un bloque de tarea a otra página | Hecho | Desde el menú del bloque y desde la hoja de la tarea, con «Deshacer» | |
| 3 | Selector de tipo de bloque («Convertir en») | Hecho | Texto, código, tabla, ecuación, Mermaid, aviso y desplegable (PR #42) | |

### §4 Texto enriquecido

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 4 | Negrita | Hecho | | |
| 4 | Cursiva | Hecho | | |
| 4 | Subrayado | Hecho | | |
| 4 | Tachado | Hecho | | |
| 4 | Código en línea | Hecho | | |
| 4 | Enlace | Hecho | | |
| 4 | Guardado al perder el foco y con pausa al escribir | Hecho | | |
| 4 | Guardado doble Markdown + Delta de Quill | No se migra | La nueva guarda Markdown en línea; el Delta se convierte al importar | |

### §5 Barra de formato flotante

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 5 | Barra que aparece sobre el texto seleccionado | Hecho | Flota sobre la selección, con Quill; Ajustes › Editor: arriba, flotante o las dos (PR #37) | |
| 5 | Scroll horizontal de la barra con flechas | No se migra | La barra cabe entera | |
| 5 | Botón de apariencia del bloque | Hecho | | |
| 5 | Botones de negrita, cursiva, subrayado, código y tachado | Hecho | En la barra fija | |
| 5 | Botón de enlace con diálogo de URL y etiqueta | Hecho | | |
| 5 | Botón de mencionar página | Hecho | Y otro para la fecha de hoy | |
| 5 | Mención de usuario | No se migra | En la antigua solo escribía «@usuario» como texto, sin enlazar a nadie |  |
| 5 | Insertar fecha | Hecho | Botón de fecha de hoy en la barra flotante | |
| 5 | Matemáticas en línea | Hecho | Botón ∑ y «Ecuación en línea» en el menú `/` | |

### §6 Menú `/`

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 6 | Se abre al escribir `/` y filtra por lo escrito | Hecho | | |
| 6 | Los tipos usados hace poco salen primero | Hecho | Solo durante la sesión: no se recuerda al cerrar | |
| 6 | Flechas, Enter y Esc | Hecho | | |
| 6 | El elemento elegido se mantiene a la vista | Hecho | | |
| 6 | Comando: insertar la fecha de hoy | Hecho | «Fecha de hoy» | |
| 6 | Comando: mencionar página | Hecho | | |
| 6 | Comando: duplicar el bloque anterior | Hecho | | |
| 6 | Comando: convertir en | Hecho | | |

### §7 Menciones `@`

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 7 | Panel de páginas al escribir `@`, filtrado por título | Hecho | Además permite crear la página | |
| 7 | Flechas, Enter y Esc | Hecho | | |
| 7 | Inserta un enlace `folio://open/<id>` | Hecho | Se muestra plegado como ficha | |
| 7 | Orden por relevancia: exacta, prefijo, contiene | Hecho | | |

### §8 Atajos del editor

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 8 | Ctrl+Z deshacer | Hecho | Los atajos con modificadores los prueba el dueño | |
| 8 | Ctrl+Shift+Z / Ctrl+Y rehacer | Hecho | | |
| 8 | Ctrl+D duplicar bloque | Hecho | | |
| 8 | Ctrl+V pegado inteligente | Hecho | Ver §19 | |
| 8 | Tab sangrar | Hecho | | |
| 8 | Shift+Tab quitar sangría | Hecho | | |
| 8 | Enter crea un bloque nuevo | Hecho | | |
| 8 | Ajuste «Enter crea un bloque nuevo» | Hecho | Ajustes › Editor | |
| 8 | Shift+Enter salto de línea | Hecho | | |
| 8 | Retroceso al inicio de un bloque vacío lo borra | Hecho | | |
| 8 | Retroceso al inicio con texto lo fusiona con el anterior | Hecho | | |

### §9 Atajos Markdown al escribir

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 9 | `- ` o `* ` → viñeta | Hecho | | |
| 9 | `[] ` → casilla | Hecho | | |
| 9 | ` ``` ` → bloque de código, con lenguaje | Hecho | | |
| 9 | `# ` → encabezado 1 | Hecho | | |
| 9 | `## ` → encabezado 2 | Hecho | | |
| 9 | `### ` → encabezado 3 | Hecho | | |
| 9 | `# ` sin texto no convierte | No se migra | `# ` convierte aunque no haya texto detrás, como en Notion |  |
| 9 | Escribir `- ` en una línea nueva parte el párrafo | Hecho | | |

### §10 Atajos de la app e historial de navegación

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 10 | Ctrl+K búsqueda global | Hecho | | |
| 10 | Ctrl+N nueva página | Hecho | | |
| 10 | Ctrl+Shift+T captura rápida | Hecho | Lo prueba el dueño | |
| 10 | Ctrl+, ajustes | Hecho | | |
| 10 | Ctrl+L bloquear libreta | Hecho | | |
| 10 | Alt+] página siguiente | Hecho | Con Alt+→ (Cmd+] en macOS) y botón junto a las pestañas; lo prueba el dueño | |
| 10 | Alt+[ página anterior | Hecho | Con Alt+← (Cmd+[ en macOS) y botón junto a las pestañas; lo prueba el dueño | |
| 10 | Ctrl+W cerrar página | Hecho | Cierra la pestaña | |
| 10 | Remapear los atajos | Hecho | También los de cualquier aplicación |  |
| 10 | Botón 4 del ratón: atrás | Hecho | Lo prueba el dueño con un ratón real | |
| 10 | Botón 5 del ratón: adelante | Hecho | Lo prueba el dueño con un ratón real | |
| 10 | Historial de páginas visitadas, que se vacía al bloquear | Hecho | Páginas y pantallas, hasta 100 | |

### §11 a §14 Selección, arrastre, duplicado y apariencia

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 11 | Clic selecciona un bloque | Hecho | | |
| 11 | Ctrl+clic añade o quita de la selección | Hecho | Lo prueba el dueño | |
| 11 | Shift+clic selecciona un rango | Hecho | Lo prueba el dueño | |
| 11 | Selección arrastrando el ratón | Hecho | | |
| 11 | Duplicar, eliminar y mover sobre toda la selección | Hecho | | |
| 11 | La selección se limpia al cambiar de página o pulsar fuera | Hecho | | |
| 12 | Arrastrar y soltar bloques para reordenar | Hecho | Desde el asa, con sangría; también subir y bajar | |
| 12 | El foco vuelve al bloque que lo tenía | Hecho | El cursor queda al inicio del bloque movido | |
| 13 | Duplicar desde el menú del bloque | Hecho | | |
| 13 | Duplicar varios a la vez | Hecho | | |
| 13 | Los duplicados reciben identificadores nuevos | Hecho | | |
| 14 | Color de texto (6 opciones) | Hecho | | |
| 14 | Color de fondo (6 opciones) | Hecho | | |
| 14 | Tamaño S, M, L, XL | Hecho | | |
| 14 | Vista previa en vivo y «Restablecer» | Hecho | El menú sigue abierto mientras se prueban colores: el bloque es la vista previa | |

### §15 y §16 Historial y deshacer

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 15 | Lista de versiones de la página | Hecho | | |
| 15 | Una versión por cambio real, tras una pausa | Hecho | Solo si hay cambios, en un momento de calma y como poco cada 10 minutos | |
| 15 | Diferencias con la versión anterior | Hecho | | |
| 15 | Restaurar una versión sin tocar otras páginas | Hecho | Conserva el emoji | |
| 15 | Ocultar o borrar una versión | Hecho | Borrar una versión no toca las demás páginas, que era para lo que servía ocultarla | |
| 15 | Migración del formato v0 (`vault.bin`) | Hecho | Como importación del Folio anterior (PR #4) | |
| 15 | Una línea rota en los datos detiene la carga en vez de perder bloques | Hecho | Al importar el Folio anterior, una página dañada entra sin bloques y se cuenta | |
| 15 | Pantalla de recuperación: `.bak`, copia previa a la migración, ZIP, exportación de emergencia | Hecho | Dice qué pasa y ofrece la última copia o rescatar en una libreta nueva lo que aún se lee (`rescue.rs`), también de una cifrada | |
| 16 | Deshacer y rehacer por página, pilas independientes | Hecho | | |
| 16 | Límite de 100 pasos | Hecho | El límite es de 2.000 pasos | |
| 16 | La escritura seguida cuenta como un solo paso | Hecho | Pulsaciones a menos de un segundo | |

### §17 a §19 Medios y pegado

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 17 | Imagen desde el disco | Hecho | También pegando y arrastrando | |
| 17 | Imagen desde una URL | Hecho | Con «Cargar imagen» | |
| 17 | Un párrafo con una URL de imagen pasa a ser imagen | Hecho | Al pulsar Enter | |
| 17 | Vídeo desde el disco | Hecho | | |
| 17 | Vídeo desde una URL | Hecho | Una dirección que acaba en un vídeo o un audio se reproduce en la página; en la web, solo de los sitios que lo permiten |  |
| 17 | Audio desde el disco | Hecho | Audio desde el disco suena dentro de la página | |
| 17 | Archivo adjunto con nombre, tamaño y abrir | Hecho | | |
| 17 | Medios cifrados de las salas de colaboración | Hecho | Los adjuntos de libretas compartidas suben y bajan cifrados | |
| 18 | Ancho de imagen del 20 al 100 % con el asa | Hecho | | |
| 18 | Menú «Más pequeño», «Más grande», 50, 75, 100 % | Hecho | | |
| 19 | Pegar URL: como enlace | Hecho | | |
| 19 | Pegar URL: como embed | Hecho | «Insertar con vista previa» | |
| 19 | Pegar URL: como marcador, con el título de la web | Hecho | | |
| 19 | Pegar URL: como mención con el título; marca de YouTube | Hecho | «Enlace con su título» y marcador, también de YouTube |
| 19 | Pegar Markdown de varias líneas como bloques | Hecho | También en columnas; el Ctrl+V real lo prueba el dueño | |

### §20 y §50 Reuniones

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 20 | Estados del bloque: preparar, grabar, procesar, terminado | Hecho | | |
| 20 | Solo transcripción y hablantes; sin emociones ni biometría | Hecho | | |
| 20 | Transcripción local con Whisper | Hecho | Falta probar con voz real | |
| 20 | Transcripción en la nube (Quill Cloud) | Hecho | Transcribir en Quill Cloud al grabar y «Transcribir otra vez» |
| 20 | Descarga de modelos | Hecho | | |
| 20 | Proceso aparte para que un fallo no tumbe Folio | Hecho | | |
| 20 | La sesión sigue al cambiar de página | Hecho | | |
| 20 | Indicador de reunión en curso siempre visible | Hecho | En la tira de pestañas, no en el pie de la barra lateral | |
| 20 | Separación de hablantes | Hecho | | |
| 20 | Mezcla de micrófono y audio del sistema | Hecho | | |
| 20 | Captura del audio del sistema | Hecho | macOS y Linux «solo compila» | |
| 20 | Perfil de hardware | Hecho | Elige modelo por la GPU, su memoria y los núcleos del equipo |  |
| 20 | Idiomas y detección automática | Hecho | | |
| 20, 50 | Asistente en vivo: sugerencias durante la grabación | Hecho | Pestaña «Ayuda» al grabar, con sugerencias a petición y compromisos | |
| 20, 50 | Asistente en vivo: compromisos detectados a tareas | Hecho | «Ayuda» al grabar: el usuario crea la tarea con un clic |  |
| 20, 50 | Asistente en vivo: listas de comprobación según la agenda | Hecho | Orden del día de la página como lista marcable al grabar; no la genera la IA | |
| 20, 50 | Historial global de reuniones, con búsqueda y filtros | Hecho | | |
| 20, 50 | Preparación previa: resumen y agenda antes de la reunión | Hecho | Nota preparada y «Preparar con Quill» en la ficha del evento |  |
| 20, 50 | Sugerir empezar la nota al detectar una reunión | Hecho | Por calendario y por «Llamada detectada» | |
| 20, 50 | Marcadores en la línea de tiempo del audio | Hecho | El tipo se elige al marcar desde la página, la barra y la ventana flotante; después de la reunión se añaden, se cambian, se anotan y se quitan | |
| 20 | Silenciar el micrófono o el audio del sistema mientras se graba | Hecho | El reloj sigue y el tramo silenciado se graba como silencio. Protocolo del motor 4: un motor antiguo avisa y sigue grabando. Probado con fuentes de fichero, no con dispositivos reales | |
| 20 | Cambiar el nombre de una reunión terminada | Hecho | Desde la cabecera o la lista; si la página se llamaba igual, cambia con ella, y al renombrar la página la reunión la sigue | |
| 20 | Borrar una reunión o solo su audio, con confirmación | Hecho | Si es su propia página va a la papelera; si la página tiene más contenido se guarda antes una versión en el historial. Borrar solo el audio, sin probar en la app (el motor simulado no guarda audio) | |
| 20 | Avisos en vivo: micrófono silenciado al hablar, audio del sistema sin señal, duración y disco | Hecho | Probado con el motor simulado | |
| 20 | Notas con la hora mientras se graba | Hecho | Desde la página y la ventana flotante | |
| 20 | Corregir la transcripción: texto, quién lo dijo, borrar una línea | Hecho | | |
| 20 | Asistentes del evento como nombres de hablante | Hecho | ICS, Microsoft y calendario del sistema; macOS «solo compila» | |
| 20 | Saltar silencios al reproducir y coincidencias de búsqueda en la barra | Hecho | | |
| 20 | Recortar el audio y guardarlo como WAV | Hecho | Sin probar en la app con una libreta cifrada | |
| 20, 50 | Métricas: tiempo de palabra por hablante y duración | Hecho | «Quién habló» en la página de la reunión | Beta |

### §21 Colaboración en tiempo real

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 21 | Salas de colaboración | Hecho | Libretas compartidas (sustituyen las salas), con pantallas, cursores y chat | |
| 21 | Cifrado de extremo a extremo con código de unión | Hecho | Invitación cifrada por enlace o correo, con pantalla | |
| 21 | Chat de sala cifrado | Hecho | Chat de la libreta compartida, de extremo a extremo; también en Android (sin probar en un teléfono) |  |
| 21 | Contador de mensajes sin leer | Hecho | Contador de no leídos por página y punto en el icono |
| 21 | Subida de medios cifrados | Hecho | El motor cifra y sube los adjuntos, por partes si son grandes |
| 21 | Descarga, descifrado y caché de medios | Hecho | Los adjuntos que faltan se bajan, descifran y guardan en la libreta |
| 21 | Progreso de subida con tiempo estimado | Hecho | Barra y minutos que quedan en el estado de Folio Cloud, cuando hay bastante que subir |

### §22 Sincronización P2P entre dispositivos

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 22 | Descubrimiento de dispositivos en la red local | No se migra | Sincronización por red local, fuera del plan; entre equipos se usa Folio Cloud | |
| 22 | Emparejamiento con petición y aceptación | No se migra | Sincronización por red local, fuera del plan; entre equipos se usa Folio Cloud | |
| 22 | Dispositivos emparejados recordados | No se migra | Sincronización por red local, fuera del plan; entre equipos se usa Folio Cloud | |
| 22 | Relay para salir de la red local | No se migra | Sincronización por red local, fuera del plan; entre equipos se usa Folio Cloud | |
| 22 | Paquete de sincronización con adjuntos | Hecho | Por Folio Cloud, no por red local | |
| 22 | Fusión a tres vías por página y bloque | Hecho | Por Folio Cloud: documentos CRDT (Loro) que se juntan solos | |
| 22 | Marcas de borrado para no resucitar páginas | Hecho | Por Folio Cloud | |
| 22 | Resolver conflictos: tu versión, la otra, ambas | Hecho | Por Folio Cloud: tarjeta en la página para conservar o borrar, o elegir entre dos valores; el texto se junta solo | |
| 22 | Cola de conflictos que se conserva por libreta | Hecho | Por Folio Cloud | |
| 22 | Acceso a los conflictos desde el indicador, el editor, Inicio y Ajustes | Hecho | Barra de estado, página y Ajustes › Folio Cloud |  |
| 22 | Última dirección conocida si falla el descubrimiento | No se migra | Sincronización por red local, fuera del plan; entre equipos se usa Folio Cloud | |
| 22 | Canal cifrado y autenticado entre dispositivos | Hecho | Por Folio Cloud: cifrado de extremo a extremo y lotes firmados | |

### §23, §24 y §49 Quill

En `master` desde el PR #11 y siguientes; detalle en `docs/QUILL_ARQUITECTURA.md`. Estado leído en
el código y en ese documento, sin repasar cada fila en la app: casi todo está probado en Linux bajo
Xvfb con el proveedor falso; Windows y macOS solo compilan y faltan pruebas con modelos reales. Para Quill la app
anterior es un suelo, no la especificación (ver `CLAUDE.md`). Además de lo de esta tabla: GitHub Copilot por ACP,
Quill como cliente MCP, Quill en las reuniones (resumen, preguntas, nombres de hablantes), modelo por función,
dictado y chat temporal.

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 23 | Activar la IA con diálogo de consentimiento | Hecho | Consentimiento por proveedor de la nube |  |
| 23 | Subtítulo fijo «Asistente IA» | No se migra | Textos cortos: basta con el nombre y la mascota |  |
| 23 | Marca «generado por IA» en los bloques, que se quita al editar | Hecho | Marca en el margen de los bloques de Quill; se quita al editar a mano | |
| 23 | Ajustes › IA básico: estado, comparativa nube y local, proveedor y modelo | Hecho | Ajustes › Quill |  |
| 23 | Ajustes › IA experiencia: pensamiento, vista dividida, Copilot, instrucciones propias | Hecho | Pensamiento visible, panel de hasta 900 px, Copilot, modelo por función e instrucciones |  |
| 23 | Ajustes › IA avanzado: ventana de contexto, endpoint, clave, tiempo de espera, lista de modelos | Hecho | Claves solo en el llavero |  |
| 23 | Proveedor Ollama | Hecho |  |  |
| 23 | Proveedor LM Studio | Hecho |  |  |
| 23 | Proveedor Quill Cloud | Hecho | Quill Cloud como proveedor, con su tarjeta en Ajustes | |
| 23 | Proveedor OpenAI con clave propia | Hecho | Además Claude, Mistral, Meta, DeepSeek, GitHub Copilot y el motor de Folio | |
| 23 | Proveedor Gemini con clave propia | Hecho |  |  |
| 23 | Modo chat | Hecho | Panel, esquina y pantalla completa |  |
| 23 | Modo resumir la página | Hecho | Ficha «Resumir» del chat |  |
| 23 | Modo añadir al final de la página | Hecho | Herramienta `add_blocks`, con permiso | |
| 23 | Modo reemplazar la página | Hecho | Herramientas `edit_block` y `delete_blocks`, con permiso | |
| 23 | Modo editar secciones | Hecho | Quill dentro del editor sobre una selección |  |
| 23 | Modo crear página con contenido | Hecho | Herramienta `create_page` | |
| 23 | Uso de herramientas en bucle (hasta 14 pasos) | Hecho | Hasta 8 rondas |  |
| 23 | Ajuste para apagar el uso de herramientas | Hecho | Ajustes › Quill › Permisos, interruptor general y permiso por tipo |  |
| 23 | Generar imagen desde el chat | Hecho | Quill propone la imagen en el chat y la crea al aceptar | |
| 23 | Generar imagen: entrada propia con «usar la página como contexto» | Hecho | «Crear una imagen» en la página, con «Usar esta página» | |
| 23 | Imagen generada: tarjeta en el chat e «Insertar en la página» | Hecho | Tarjeta en el chat con «Insertar en la página» | |
| 23 | Modo Plan: propuesta editable | Hecho |  |  |
| 23 | Modo Plan: aprobar y ejecutar | Hecho | «Hacerlo» da permiso para todos los pasos |  |
| 23 | Modo Plan: ajustar y rechazar | Hecho | Se edita cada paso, se pide un cambio o se descarta |  |
| 23 | Modo Plan: confirmación extra para borrados permanentes | Hecho | Los borrados permanentes preguntan siempre |  |
| 23 | Panel: cabecera con título del hilo y contexto | Hecho |  |  |
| 23 | Panel: barra de tokens y tinta | Hecho | Medidor de contexto con compactación |  |
| 23 | Panel: acoplado estrecho, amplio y vista dividida | Hecho | Esquina, panel derecho (de 280 a 900 px) y pantalla completa |  |
| 23 | Hilos: selector con búsqueda, renombrar, eliminar, nuevo chat | Hecho | Buscar, renombrar, borrar y conversación nueva | |
| 23 | Hilos: título automático tras el primer turno | Hecho | Sale de la primera pregunta, sin modelo; se puede cambiar | |
| 23 | Mensajes: razonamiento, escritura progresiva, valoración | Hecho | Escritura progresiva y pensamiento plegado; la antigua no tenía valoración en el código |  |
| 23 | Compositor: fichas de contexto, `@` y adjuntos | Hecho |  |  |
| 23 | Estado vacío del chat | Hecho | Con sugerencias |  |
| 23 | Adjuntar archivos | Hecho |  |  |
| 23 | Instrucciones de sistema en español e inglés | Hecho | Siempre en inglés para el modelo; contesta en el idioma de la pregunta | |
| 23 | Insertar tareas y listas desde la respuesta | Hecho | Herramientas `create_task` y `add_blocks` | |
| 23 | Traducción bilingüe de la página | Hecho | «Traducir a…» y «Insertar traducciones» |  |
| 23 | Comandos de IA en el menú `/` | Hecho | `/quill` y «Quill: traducir la página» |  |
| 23 | Inspector de herramientas | Hecho | Pasos de cada respuesta con su estado, lo mismo que enseñaba la antigua |  |
| 23, 49 | Workflows guardados, de un clic | Hecho | Flujos: preguntas guardadas que se lanzan con un clic | |
| 23, 49 | Memoria de la libreta inyectada en las respuestas | Hecho | Automática: perfil y recuerdos parecidos, citados |  |
| 23, 49 | Pantalla para revisar, añadir, editar y borrar la memoria | Hecho | Quill › Memoria; también importar de otra IA |  |
| 23, 49 | Explorador de capacidades | Hecho | Ajustes › Quill › Permisos y Herramientas externas |  |
| 24 | Contexto `@`: página actual | Hecho | La página abierta es el contexto |  |
| 24 | Contexto `@`: otras páginas | Hecho |  |  |
| 24 | Contexto `@`: nota de reunión | Hecho | También preguntar desde la pantalla de la reunión |  |
| 24 | Contexto `@`: archivo del disco | Hecho |  |  |
| 24 | Etiqueta de transparencia en las menciones | Hecho | Cada respuesta dice si algo salió del equipo y a qué proveedor |  |

### §24.1 Copias en NAS o servidor

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 24.1 | Copia cifrada programada | Hecho | A una carpeta | |
| 24.1 | Copia incremental (solo lo que cambia) | Hecho | En el servidor o NAS: un adjunto solo se envía una vez. Las del equipo siguen siendo un archivo entero | |
| 24.1 | Exportación manual a un archivo | Hecho | `.foliobackup` | |
| 24.1 | Destino: carpeta de red SMB/UNC con credenciales | No se migra | Las credenciales de una carpeta de red las pide el sistema; con usuario y contraseña en Folio, WebDAV |  |
| 24.1 | Destino: WebDAV | Hecho | Contraseña en el llavero; fuera de la red de casa, solo https | |
| 24.1 | Combinar con la copia en Folio Cloud | Hecho | «Subir copias a Folio Cloud», una al día si hubo cambios | |
| 24.1 | Intervalo «en cada cambio» | No se migra | Mínimo 5 minutos y al cerrar: solo se guardan las últimas copias y se llenarían de la misma tarde |  |
| 24.1 | Intervalo de 30 minutos a 24 horas | Hecho | Lo elige el usuario | |
| 24.1 | Probar la conexión al configurar | Hecho | Escribe, lee y borra un archivo antes de darla por buena | |
| 24.1 | Número de copias a conservar | Hecho | Guarda 10 | |
| 24.1 | Listar y restaurar desde el NAS o servidor | Hecho | También las de otras libretas y de otros equipos | |
| 24.1 | Restaurar como libreta nueva | Hecho | | |
| 24.1 | Restaurar sobrescribiendo la libreta activa | No se migra | Decisión: siempre como libreta nueva | |

### §25 Folio Cloud

Rehecho desde cero, con servidor propio (`crates/cloud-server`) y todo cifrado de extremo a extremo; plan y fases en
`docs/PLAN_FOLIO_CLOUD.md`. Hechas las fases C0 a C4; en marcha la web (C5), Android (C6) y compartir (C7); sin empezar publicar
(C8) y pagos (C9). Probado sobre todo en Linux; Windows y macOS, en su mayor parte sin ver.

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 25 | Cuenta e inicio de sesión | Hecho | Correo, passkey, contraseña de cifrado y clave de recuperación | |
| 25 | Ajustes › Folio Cloud: cuenta, plan, tinta, copias, familia, publicación, zona peligrosa | A medias | Cuenta, plan, equipo, publicado, dispositivos; tinta en Ajustes › Quill; falta familia | 1.0 (C8, C9) |
| 25 | Nombre visible editable | Hecho | Ajustes › Folio Cloud › Tus datos; lo ven quienes comparten contigo |
| 25 | Descargar mis datos | Hecho | Una copia de cada libreta y un resumen de la cuenta | |
| 25 | Eliminar la cuenta con 30 días de gracia, cancelable | Hecho | | |
| 25 | Las libretas locales no se tocan al cerrar sesión o borrar la cuenta | Hecho | | |
| 25 | Plan gratuito (500 MiB) | Hecho | Plan «Gratis» en el servidor, 1 GB en la beta; el tamaño definitivo lo confirma el dueño | |
| 25 | Plan de pago (5 GiB, ampliaciones) | A medias | Planes comprables en la web; sin ampliaciones sueltas; Stripe real sin probar | 1.0 (C9) |
| 25 | Permisos por plan: copias, IA, publicar, colaborar | Hecho | Espacio, historial, copias, publicar, equipo y tinta por plan | |
| 25 | Sincronización entre dispositivos por la nube, con fusión | Hecho | Páginas, bases de datos, lienzos, adjuntos, calendarios propios, Quill y ajustes de la libreta; el audio de reuniones, solo si se activa | |
| 25 | Indicador único de guardado y sincronización | Hecho | En la barra de estado | |
| 25 | Hoja con el estado de cada libreta y «Sincronizar ahora» | Hecho | Panel de la barra de estado | |
| 25 | Sincronizar con la libreta bloqueada | Hecho | Opcional, apagado por defecto | |
| 25 | Subir al dejar de editar, bajar cada 30 s la activa y cada 15 min todas | Hecho | Al momento, por conexión abierta; también las libretas que no están abiertas | |
| 25 | Conflictos de la nube en el historial y con aviso en el editor | Hecho | Tarjetas en la página y lista en la barra de estado | |
| 25 | Ajuste para activar la sincronización por la nube | Hecho | Por libreta | |
| 25 | Perfil de ajustes de la app en la nube | No se migra | Descartado por ahora en el plan: los ajustes generales son de cada equipo | |
| 25 | Perfil de ajustes por libreta en la nube | Hecho | Los de «Solo esta libreta» | |
| 25 | Diálogo «restaurar o empezar de nuevo» al detectar un perfil | No se migra | Iba con el perfil de ajustes de la app | |
| 25 | Copia cifrada en la nube: subir a mano | Hecho | «Subir ahora» | |
| 25 | Copia en la nube: listar, importar, descargar y borrar | Hecho | Se restaura como libreta nueva; las recientes están protegidas contra borrado | |
| 25 | Copia en la nube tras la copia programada | Hecho | Una al día, si hubo cambios | |
| 25 | Cuota de almacenamiento y recorte de copias | Hecho | Con «Ver qué ocupa», liberar espacio y límite de copias por plan | |
| 25 | Importar todas las libretas al iniciar sesión | Hecho | «Añadir todas» en Libretas; las que tienen contraseña propia, una a una |  |
| 25 | IA en la nube con tinta | Hecho | Quill Cloud con tinta, saldo y aviso cuando se acaba | |
| 25 | Precios de referencia y catálogo en la app | No se migra | Decisión del dueño: planes y precios se ven y se pagan en la web |  |
| 25 | Transcripción en la nube por trozos | Hecho | La grabación se parte y comprime para transcribirla en la nube |
| 25 | Publicar una página en la web, con su dirección | Hecho | Publicar una página con su dirección |
| 25 | Listar y retirar páginas publicadas | Hecho | Ajustes › Folio Cloud › Publicado: listar y retirar |
| 25 | Compartir la libreta con un enlace público de solo lectura | Hecho | Página publicada «solo con el enlace», cifrada; es por página con subpáginas, no libreta viva | |
| 25 | Invitar a un editor con correo y código | Hecho | Diálogo de compartir: invitar por correo o enlace, con papel | |
| 25 | «Compartidas conmigo» en el selector de libretas; abandonar | Hecho | Aceptar invitaciones y abandonar desde la interfaz | |
| 25 | Cliente web | A medias | Cliente web completo salvo lo que dice la fila «Web» de §1 | 1.0 (C5) |
| 25 | Aplicación instalable desde el navegador (PWA) | Hecho | Abre sin conexión; probado en Chromium | |
| 25 | Facturación con Stripe: compra y portal | Hecho | Compra y portal con Stripe; solo probado con un Stripe falso | |
| 25 | Tarifa de estudiante con correo institucional | Hecho | Plan estudiante con código al correo del centro, en la web | |
| 25 | Familia | Falta | No hay plan Familia; previsto para después del lanzamiento | Después |
| 25 | Microsoft Store como canal de pago | Por decidir | Sin decidir; hoy solo se paga en la web |
| 25 | Recarga mensual de tinta | Hecho | Cada plan da sus gotas de tinta al mes |
| 25 | Telemetría con sesión | No se migra | Decisión: sin estadísticas de uso | |
| 25 | Entorno de pruebas y funciones del servidor | No se migra | Es del servidor | |

### §26 y §56 Seguridad y almacenamiento

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 26 | Cifrado opcional por libreta | Hecho | Cifrada viene preseleccionada | |
| 26 | Contraseña maestra con mostrar y ocultar | Hecho | Con medidor de fortaleza y mínimo de 10 | |
| 26 | Passkeys | No se migra | Son para la cuenta; una libreta se abre con el desbloqueo rápido del sistema |  |
| 26 | Windows Hello | Hecho | Solo compila; lo prueba el dueño. Además Touch ID y llavero | |
| 26 | Diálogo para verificar la identidad | Hecho | También antes de exportar una libreta cifrada | |
| 26 | Pantalla de bloqueo | Hecho | Con vista «libre/ocupado» del calendario | |
| 26 | Bloqueo automático por inactividad | Hecho | De 1 a 60 minutos o nunca; también al minimizar | |
| 26 | Límite de intentos de desbloqueo | Hecho | | |
| 26 | Elegir cifrado y contraseña en el primer uso | Hecho | | |
| 26 | Clave de desbloqueo rápido en el almacén seguro del sistema | Hecho | | |
| 26 | Perfil de Argon2id y mejora posterior | Hecho | Folio mide el equipo y elige el coste solo (64 MiB y de 3 a 16 pasadas) |  |
| 26 | En libretas cifradas el índice de búsqueda no queda en claro en el disco | Hecho | El índice va dentro de la base cifrada; hay prueba | |
| 26 | No sustituir una libreta con páginas por una vacía | Hecho | Por diseño: restaurar nunca sobrescribe una libreta | |
| 26 | Guardar lo pendiente antes de bloquear o cambiar de libreta | Hecho | | |
| 26 | Un solo escritor: nada se escribe en otra libreta al cambiar | Hecho | Un escritor por libreta, que se cierra antes de abrir la siguiente | |
| 26 | Los tres caminos de desbloqueo llevan a recuperación si la libreta no abre | Hecho | Pantalla «No se pudo abrir la libreta» con restaurar copia; sin prueba automática | |
| 26 | Restaurar una copia no deja restos del estado anterior | Hecho | Siempre como libreta nueva | |
| 26 | No hacer copia de una libreta vacía sobre un destino con contenido | Hecho | Por diseño: cada copia es un fichero nuevo. Una copia de libreta vacía sí cuenta entre las 10 que se guardan | |
| 56 | Formato de libreta en disco | Hecho | Formato propio; el de la anterior se importa | |
| 56 | Escritura atómica | Hecho | Transacciones de SQLite y ficheros con temporal y renombrado | |
| 56 | Comprobación de integridad al abrir | Hecho | Una vez por semana, en segundo plano; si hay daños avisa y ofrece rescatar, y el índice de búsqueda se rehace solo | |
| 56 | Copia previa antes de un cambio destructivo | Hecho | Copia automática antes de cada cambio de formato | |

### §27, §28 y §40 Importar y exportar

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 27 | Importar Notion (ZIP) | Hecho | Con teamspaces como secciones o libretas aparte, propiedades, archivos, relaciones, personas, formularios y mapas de verdad. Comprobado con una exportación real y conectando con el Notion del dueño (`docs/PLAN_IMPORTAR.md`) | |
| 27 | Importar Evernote (`.enex`) | Hecho | Etiquetas, tareas, archivos y enlaces entre notas; sin probar con una exportación real | |
| 27 | Importar HTML | Hecho | Ficheros `.html` sueltos o una carpeta de páginas, con enlaces entre ellas e imágenes | |
| 27 | Importar Markdown | Hecho | Ficheros, carpetas y Obsidian; también pegado | |
| 28 | Exportar Markdown | Hecho | Página, subárbol o libreta | |
| 28 | Exportar HTML | Hecho | | |
| 28 | Exportar texto plano | Hecho | Página, subárbol o libreta; de imágenes y archivos, solo el nombre | |
| 28 | Exportar PDF | Hecho | Sin enlaces entre páginas | |
| 40 | Importar PDF: solo anotaciones | Hecho | «Traer», en el visor de la página | |
| 40 | Importar PDF: texto completo | Hecho | «Traer todo el texto», en el menú del visor | |

### §29 Integraciones

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 29 | Jira Cloud: conectar con OAuth | Hecho | Con correo y token, también Jira en servidor propio; sin OAuth (haría falta registrar Folio en Atlassian). Sin probar con una cuenta | |
| 29 | Jira Cloud: traer incidencias | Hecho | «Traer tareas de…» en un tablero | |
| 29 | Jira Cloud: sincronizar tareas en los dos sentidos | Hecho | Con aviso de conflicto en la tarjeta | |
| 29 | GitHub: repositorios, incidencias, pull requests, estado de commits | Hecho | En los dos sentidos; sin estado de commits | |
| 29 | GitLab: proyectos, incidencias, merge requests | Hecho | También en servidor propio | |
| 29 | Trello: tableros, listas y tarjetas como tareas | Hecho |  | |
| 29 | YouTrack: sincronizar tareas | Hecho |  | |
| 29 | Discord: avisos | Hecho |  | |
| 29 | Slack: avisos y comandos `/folio` | Hecho | Avisos a Slack hechos; comandos `/folio` fuera de momento (dueño) | |
| 29 | Microsoft Teams: avisos con tarjetas | Hecho | Con Workflows | |
| 29 | Spotify: reproductor, buscador y listas | Hecho | Con Spotify Soloist, cola y letra; sin probar con una cuenta de verdad | 1.0 |
| 29 | YouTube Music | Después | Más adelante (dueño, 2026-12-26); no tiene API oficial | |
| 29 | Controles multimedia del sistema | Hecho | Pestaña Música: ver y controlar lo que suene en otras aplicaciones (en Android no: Play Protect bloquea la APK) |
| 29 | Puente HTTP local | Hecho | Mismo contrato; sin el catálogo de emojis por app | |
| 29 | Comandos entrantes desde servicios conectados | No se migra | De momento (dueño, 2026-12-26) | |
| 29 | Conversión de formato entre Folio y Slack, Discord, Teams | Hecho | De Markdown a Jira y al revés; los avisos son una línea de texto con enlace | |
| 29 | Avisos salientes (vencimientos, copias, sincronización) | Hecho |  | |
| 29 | Claves de las integraciones en el almacén seguro del sistema | Hecho | | |
| 29 | Lista de aplicaciones aprobadas, con revocar | Hecho | Ajustes › Integraciones › «Apps de este equipo» | |

### §30 y §31 Búsqueda y captura rápida

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 30 | Búsqueda global en títulos y contenido | Hecho | También celdas, notas y personas de las tareas, pies, enlaces, etiquetas, propiedades y reuniones | |
| 30 | Resultados con teclado | Hecho | | |
| 31 | Captura rápida con Ctrl+Shift+T | Hecho | | |
| 31 | Captura rápida desde la barra lateral | Hecho | «Nueva tarea» en el «+» de Notas | |
| 31 | Abre el mismo detalle que una tarjeta | Hecho | El aviso lleva a la tarea | |
| 31 | Elegir la página destino si hay varios tableros | Hecho | En Android y en el escritorio se elige la página y se recuerda; «Bandeja de entrada» es solo el sitio por defecto | AA |
| 31 | Fechas, prioridad y etiquetas en lenguaje natural | Hecho | La anterior lo tenía escrito pero sin usar | |
| 31 | Recordatorios de tareas vencidas o de hoy | Hecho | | |
| 31 | Avisos nativos en Windows, macOS y Linux | Hecho | Sin ver el aviso en pantalla | |
| 31 | Ajuste para apagar los avisos | Hecho | Ajustes › General | |
| 31 | Pasar una tarea recurrente a la fecha siguiente | Hecho | En el escritorio, Android y Quill | |

### §32 y §33 Temas e iconos

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 32 | Tema del sistema | Hecho | | |
| 32 | Tema claro | Hecho | Sin repasar en lo nuevo | |
| 32 | Tema oscuro | Hecho | | |
| 32 | Tema OLED | Hecho | | |
| 32 | Acento: seguir al sistema | Hecho | Acento «del sistema» en Ajustes › Apariencia |
| 32 | Acento: el de Folio | Hecho | Verde musgo y tres más | |
| 32 | Acento: color personalizado | Hecho | Color de acento a medida |
| 32 | Fuente propia | Hecho | Títulos con serifa o sin ella, a elegir | |
| 32 | Escala de la interfaz en Ajustes | Hecho | Tres tamaños: Compacto, Normal y Grande | |
| 32 | `Ctrl +`, `Ctrl -`, `Ctrl 0` | Hecho | Cambian el tamaño de la interfaz | |
| 32 | Tokens de diseño | Hecho | Sistema de diseño propio | |
| 33 | Selector de icono: emojis rápidos | Hecho | Recientes en el selector de la cabecera y del árbol (PR #40) | |
| 33 | Selector de icono: todos los emojis | Hecho | Búsqueda en español e inglés, categorías y teclado (PR #40) | |
| 33 | Selector de icono: importados | Hecho | | |
| 33 | Icono de texto libre | Hecho | Una o dos letras, desde el selector de emoji | |
| 33 | Quitar el icono | Hecho | PR #40 | |
| 33 | Importar iconos SVG y PNG | Hecho | Importar SVG o PNG como icono de página |
| 33 | Explorador de Iconify | Por decidir | Iconos propios por archivo; falta decidir si se conecta con Iconify |

### §34 a §36 Primer uso, actualizaciones y diagnóstico

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 34 | Primer uso guiado | Hecho | Con Quill de guía | |
| 34 | Flujo corto para una libreta más | Hecho | | |
| 34 | Perfil de uso (hasta 3 usos) | No se migra | La maqueta del primer uso con Quill (2026-12-15) no lo lleva | |
| 34 | Personalización: apariencia y bloqueo | Hecho | «Hazlo tuyo» | |
| 34 | Fiabilidad: copias y arranque | Hecho | «En tu equipo» | |
| 34 | Privacidad y confianza | Hecho | Sin estadísticas; informes de fallo apagados | |
| 34 | Presentación de Folio Cloud con compra | Hecho | Paso «Folio Cloud» del primer uso, con enlace a los planes si el servidor vende alguno |  |
| 34 | Presentación de Quill | Hecho | «Hola, soy Quill» y su propio paso | |
| 34 | Páginas iniciales según el perfil (4 a 6) | No se migra | Lo mismo: una página «Empieza aquí» | |
| 34 | Importar una copia desde un archivo | Hecho | | |
| 34 | Importar una copia desde Folio Cloud | Hecho | Primera opción de «¿Qué quieres traer?» | |
| 34 | Importar desde Notion | Hecho | | |
| 34 | Lista «Primera semana» en Inicio | Hecho | | |
| 34 | Tarjeta de invitado de Folio Cloud | Hecho | El módulo «Folio Cloud» sin sesión |  |
| 35 | Comprobar versiones en GitHub | Hecho | | |
| 35 | Aviso al arrancar y en «Acerca de» | No se migra | Está en la barra de estado y en «Acerca de»; sin ventana al arrancar |  |
| 35 | Notas de la versión antes de actualizar | Hecho | | |
| 35 | Descarga e instalación guiada | Hecho | En los tres sistemas; instalador propio en Windows | |
| 35 | Canales estable y beta | Hecho | Y Nightly aparte | |
| 35 | Comprobar el instalador antes de ejecutarlo | Hecho | SHA-256 y firma propia | |
| 36 | Informe manual de fallo a un servidor | No se migra | La nueva no envía nada: abre un aviso en GitHub | |
| 36 | Seguir el informe desde Ajustes | Hecho | Ajustes › General: abre en GitHub los avisos que has enviado |  |
| 36 | Banner «BETA» según la compilación | Hecho | «Beta» en la barra de estado de una versión candidata |  |
| 36 | Registro local sin datos privados | Hecho | | |
| 36 | Historial de sesiones de IA | Hecho | Las conversaciones de Quill se guardan en la libreta | |
| 36 | Telemetría opcional | No se migra | Decisión: sin estadísticas de uso | |

### §37 a §41 Zen, bloques sincronizados, grafo, lienzo

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 37 | Modo zen con F11 o botón | Hecho | F11 o el menú de la página | |
| 37 | Oculta barra, paneles y barra lateral | Hecho | | |
| 37 | Ancho fijo de 740 px centrado | Hecho | | |
| 37 | Pantalla completa del sistema, independiente del zen | Hecho | Mayús+F11 | |
| 38 | Bloque sincronizado: crear grupo | Hecho | |  |
| 38 | Bloque sincronizado: insertar en otra página | Hecho | |  |
| 38 | Bloque sincronizado: desvincular | Hecho | |  |
| 38 | Bloque sincronizado: los cambios se propagan | Hecho | |  |
| 38 | Bloque sincronizado: icono y contador | Hecho | Al pasar el ratón o escribir dentro |  |
| 39 | Grafo: enlaces y menciones | Hecho | | |
| 39 | Grafo: jerarquía de carpetas | Hecho | Con interruptor «Jerarquía de carpetas» | |
| 39 | Grafo: disposición por fuerzas con grupos | Hecho | | |
| 39 | Grafo: tamaño por número de enlaces, color por carpeta | Hecho | | |
| 39 | Grafo: etiquetas según el tamaño, leyenda | Hecho | | |
| 39 | Grafo: zoom y desplazamiento | Hecho | | |
| 39 | Grafo: arrastrar nodos | Hecho | El nodo queda fijado donde se suelta | |
| 39 | Grafo: clic abre la página | Hecho | | |
| 39 | Grafo: filtro «páginas sin enlaces» | Hecho | «Incluir páginas sin enlaces» | |
| 39 | Grafo: estado vacío | Hecho | Vacío, sin enlaces y error al leer; sin ver en la app | |
| 41 | Lienzo: desplazamiento y zoom sin límite | Hecho | | |
| 41 | Lienzo: notas, formas, imágenes | Hecho | | |
| 41 | Lienzo: conectores | Hecho | | |
| 41 | Lienzo: dibujo a mano | Hecho | | |
| 41 | Lienzo: vista dedicada al abrir la página | Hecho | Con «Ocupar toda la página» en el bloque | |
| 41 | Lienzo: aviso si hay varios en la página | No se migra | Cada lienzo guarda lo suyo | |

### §42, §43 y §48 Inicio, tareas y widgets

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 42 | Inicio cuando no hay página abierta | Hecho | | |
| 42 | Ajuste «Abrir en Inicio» tras desbloquear | No se migra | Siempre se abre en Inicio (dueño, 2026-12-24) | |
| 42 | Saludo según la hora | Hecho | | |
| 42 | Fecha y hora destacadas | Hecho | Fecha y saludo; la hora, con el módulo «Reloj» | |
| 42 | Reloj: 12 o 24 horas, segundos, zona horaria | Hecho | «Personalizar Inicio»: 12 horas, segundos y zona horaria |
| 42 | Una o dos columnas, automático o forzado | Hecho | Automático, una o dos, en «Personalizar Inicio» |
| 42 | Reordenar, mostrar y ocultar módulos | Hecho | «Personalizar Inicio»: arrastrar (también de una columna a la otra), subir, ocultar y añadir módulos |
| 42 | Módulo Folio Cloud | Hecho | Cuenta, estado, espacio y conflictos; sin cuenta, «Entrar» |  |
| 42 | Módulo estado de la libreta | Hecho | Módulo «Libreta»: cifrado, nube, tamaño, última copia |
| 42 | Módulo de bienvenida | Hecho | «Primera semana» | |
| 42 | Módulo novedades de la versión | Hecho | Módulo de novedades de la versión |
| 42 | Módulo buscar | Hecho | Módulo «Buscar» | |
| 42 | Módulo páginas raíz | Hecho | Módulo de páginas principales | |
| 42 | Módulo estadísticas | Hecho | Módulo «Libreta» cuenta páginas y tareas abiertas | |
| 42 | Módulo recientes | Hecho | | |
| 42 | Módulo tareas (14 días, franja semanal) | Hecho | «Hoy» y «Próximos días», junto a los eventos | |
| 42 | Preguntar a la IA por esas tareas | Hecho | Módulo «Quill» de Inicio |  |
| 42 | Módulo accesos rápidos | Hecho | Módulo «Accesos» |  |
| 42 | Módulo consejo del día | Hecho | Módulo «Consejo del día» |
| 42 | Módulo crear página | Hecho | Botón de nota en «Captura rápida» | |
| 43 | Tareas de la libreta, sin tablero | Hecho | | |
| 43 | Acceso desde la barra lateral y desde Inicio | Hecho | | |
| 43 | Filtro: todas | Hecho | | |
| 43 | Filtro: activas | Hecho | | |
| 43 | Filtro: hechas | Hecho | | |
| 43 | Filtro: hoy | Hecho | | |
| 43 | Filtro: próximos 7 días | Hecho | | |
| 43 | Filtro: atrasadas | Hecho | | |
| 43 | Filtro: sin fecha | Hecho | | |
| 43 | Búsqueda por título, página, etiquetas y persona | Hecho | | |
| 43 | Incluir o no las casillas simples | Hecho | | |
| 43 | Orden por vencimiento; subtareas fuera de la lista | Hecho | | |
| 43 | Abrir la página y el bloque de la tarea | Hecho | Se desplaza hasta el bloque | |
| 43 | Mover la tarea a otra página | Hecho | | |
| 48 | Catálogo de widgets con permisos | No se migra | Rejilla de widgets propia, fuera con el editor visual | |
| 48 | Rejilla que se reordena arrastrando | Hecho | Los módulos de Inicio se reordenan arrastrando |
| 48 | Editar, borrar y redimensionar cada widget | No se migra | Editar y redimensionar widgets era del editor visual; ocultar sí está |
| 48 | Columnas según el ancho | Hecho | Las columnas de Inicio siguen al ancho disponible |
| 48 | Widget `activity` | Hecho | Módulo «Actividad»: páginas y tareas; nada de Quill |  |
| 48 | Widget `agenda` | Hecho | «Hoy» y «Próximos días», parte fija | |
| 48 | Widget `ai` | Hecho | Módulo «Quill» |  |
| 48 | Widget `bookmarks` | Hecho | Módulo «Marcadores» |
| 48 | Widget `books` | No se migra | En la anterior era una maqueta sin datos |  |
| 48 | Widget `calendar` | Hecho | Minicalendario, parte fija | |
| 48 | Widget `clock` | Hecho | Módulo «Reloj» |
| 48 | Widget `create_page` | Hecho | Botón de nota en «Captura rápida» | |
| 48 | Widget `daily_notes` | No se migra | «Notas diarias» se quitó por decisión del dueño | |
| 48 | Widget `database_view` | Hecho | Módulo «Bases de datos»: lleva a cada una |
| 48 | Widget `favorite_page` | Hecho | Módulo «Favoritos» |
| 48 | Widget `folio_cloud` | Hecho | Módulo «Folio Cloud» |
| 48 | Widget `github` | Hecho | Módulo «Conexiones» de Inicio |
| 48 | Widget `habits` | Hecho | Módulo «Se repite»: las tareas que se repiten |
| 48 | Widget `mini_stats` | Hecho | «Libreta»: páginas, carpetas, tareas abiertas y hechas, tamaño y copia |  |
| 48 | Widget `music` | Hecho | Módulo «Música» |  |
| 48 | Widget `onboarding` | Hecho | «Primera semana» | |
| 48 | Widget `quick_actions` | Hecho | Módulo «Accesos» y captura rápida |  |
| 48 | Widget `recents` | Hecho | Parte fija | |
| 48 | Widget `root_pages` | Hecho | Módulo de páginas principales | |
| 48 | Widget `rss` | No se migra | En la anterior era una maqueta sin datos |  |
| 48 | Widget `search` | Hecho | Módulo «Buscar» | |
| 48 | Widget `tasks` | Hecho | Parte fija | |
| 48 | Widget `tip` | Hecho | Módulo de consejo |
| 48 | Widget `vault_status` | Hecho | Módulo «Libreta» |
| 48 | Widget `weather` | Hecho | «El tiempo», con MET Norway y una lista propia de ciudades |
| 48 | Widget `whats_new` | Hecho | Módulo de novedades |

### §44 Papelera de páginas

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 44 | Borrar una página la mueve a la papelera, con su subárbol | Hecho | | |
| 44 | Restaurar; si el padre no existe, vuelve a la raíz | Hecho | Hay prueba | |
| 44 | Eliminar definitivamente | Hecho | | |
| 44 | Vaciar la papelera | Hecho | Con confirmación | |
| 44 | Purga a los 30 días | Hecho | | |
| 44 | Siempre queda al menos una página activa | No se migra | Sin páginas se ve Inicio (decisión del dueño, 2026-12-24) |  |
| 44 | Lo que está en la papelera no sale en árbol, búsqueda, grafo ni tareas | Hecho | Leído en el código; sin una prueba que cubra los cuatro sitios | |
| 44 | Menú de la página: emoji | Hecho | Selector de emojis en la cabecera y en el árbol (PR #40) | |
| 44 | Menú de la página: mover y renombrar | Hecho | Arrastrar en el árbol, «Mover a…» con búsqueda y renombrar con doble clic (PR #40) | |
| 44 | Menú de la página: plantilla | Hecho | |  |
| 44 | Menú de la página: borrar con confirmación | Hecho | | |
| 44 | Entrada «Papelera» en la barra lateral con contador | Hecho | | |

### §45 Servidor MCP local

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 45 | Servidor MCP local, apagado por defecto | Hecho | Ajustes › Quill › «Conectar otras apps (MCP)» |  |
| 45 | Clave de acceso que se conserva | Hecho | Token en el llavero del sistema; se puede regenerar |  |
| 45 | Dirección y clave visibles en Ajustes | Hecho |  |  |
| 45 | «Copiar config de Cursor» | Hecho |  |  |
| 45 | «Copiar JSON de Claude Desktop» | Hecho | También Claude Code, GitHub Copilot y genérica |  |
| 45 | Solo escucha en el propio equipo | Hecho | `127.0.0.1:45831`, comprueba `Host` y `Origin` |  |
| 45 | Acciones de contenido: crear página, añadir, reemplazar, editar e insertar bloques, tareas, traducir | Hecho | Las herramientas de Quill, con permiso | |
| 45 | Acciones de gestión: carpetas, renombrar, mover, reordenar, duplicar, emoji, etiquetas, papelera | Hecho | También crear carpetas y duplicar páginas |  |
| 45 | Buscar páginas y listar hijas | Hecho |  |  |
| 45 | Leer el contenido de una página | Hecho |  |  |
| 45 | Lista de páginas legibles por libreta | Hecho | Una página cubre sus hijas |  |
| 45 | Diálogo: denegar, permitir una vez, permitir y recordar | Hecho |  |  |
| 45 | Gestionar la lista en Ajustes | Hecho |  |  |
| 45 | Aprobación por cliente la primera vez | Hecho |  |  |
| 45 | Volver a pedir permiso si cambian las capacidades | Hecho | Se vuelve a pedir cuando cambia la versión de la aplicación conectada |  |
| 45 | Revocar un cliente desde Ajustes › Integraciones | Hecho | Se revoca en Ajustes › Quill |  |

### §46 y §47 Personalización avanzada

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 46 | Editor visual: activar desde la barra | No se migra | Fuera (dueño, 2026-12-25) | |
| 46 | Editor visual: seleccionar elementos de la pantalla | No se migra | Fuera (dueño, 2026-12-25) | |
| 46 | Inspector: tamaño y posición | No se migra | Fuera (dueño, 2026-12-25) | |
| 46 | Inspector: radio de esquinas | No se migra | Fuera (dueño, 2026-12-25) | |
| 46 | Inspector: color y opacidad | No se migra | Fuera (dueño, 2026-12-25) | |
| 46 | Ancho de la barra lateral ajustable | Hecho | Barra lateral y panel derecho; doble clic, el ancho de Folio | |
| 46 | Paneles que se adaptan al tamaño de la ventana | Hecho | Plegado por ancho | |
| 46 | Cambio de tema con animación | Hecho | | |
| 46 | Editor de temas en Ajustes | No se migra | Fuera (dueño, 2026-12-25) | |
| 47 | Paquete Cozy | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Paquete Cyberpunk | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Paquete Glass | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Paquete macOS | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Paquete Material 3 | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Paquete MineAlex Games | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Paquete Minimal | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Paquete Notion | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Paquete Obsidian | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Paquete Paper | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Paquete Retro | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Instalar un paquete `.foliopack` | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Exportar el tema propio como paquete | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |
| 47 | Selector de paquetes con vista previa | No se migra | Fuera (dueño, 2026-12-25); en su lugar, más colores de acento | |

### §51 a §55 Licencias, Staff, organizaciones y tienda

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 51 | Lista de licencias de terceros en la app | Hecho | | |
| 51 | Texto completo de cada licencia | Hecho | | |
| 51 | Avisos de terceros en el repositorio y en los instaladores | Hecho | | |
| 52 | Staff: panel de métricas | Hecho | En el panel de administración de `folio-cloud`, no en la app | |
| 52 | Staff: gestión de usuarios | Hecho | En el panel de `folio-cloud`: cuentas, invitaciones, límites, suspender y borrar | |
| 52 | Staff: facturación e ingresos | Hecho | Suscripciones, licencias e ingresos del mes en el panel |  |
| 52 | Staff: catálogo de precios | Hecho | Planes con precio mensual, anual o único y descuentos, en el panel | |
| 52 | Staff: salas de colaboración | No se migra | | |
| 52 | Staff: diagnósticos e informes | Hecho | En el panel de `folio-cloud`: errores del servidor; la app no envía informes | |
| 52 | Staff: organizaciones | No se migra | | |
| 52 | Staff: moderación de plantillas | No se migra | | |
| 52 | Staff: páginas publicadas | Hecho | El panel lista, retira y restaura páginas publicadas | |
| 52 | Staff: libretas compartidas | No se migra | | |
| 52 | Staff: explorador de objetos | No se migra | | |
| 52 | Staff: registro de auditoría | Hecho | En el panel de `folio-cloud` | |
| 53 | Organizaciones de empresa y de centro educativo | Hecho | Equipos dueños de libretas; sin distinguir empresa o centro | |
| 53 | Verificación de dominios | Falta | Sin verificación de dominio de organización (solo la de estudiantes) |
| 53 | Roles y miembros | Hecho | Miembros y papeles en Equipo y en Compartir | |
| 53 | Políticas y cuotas compartidas | A medias | Plan de equipo con espacio por editor; sin políticas ni cuota común |
| 54 | Tienda de extensiones `.folioapp` | No se migra | Fuera (dueño, 2026-12-25); de momento | |
| 54 | Instalar, actualizar y desinstalar extensiones | No se migra | Fuera (dueño, 2026-12-25); de momento | |
| 54 | Firma y permisos de las extensiones | No se migra | Fuera (dueño, 2026-12-25); de momento | |
| 55 | Panel de telemetría de Staff | No se migra | | |

### Funciones que FEATURES.md menciona de paso

No tienen sección propia, pero aparecen dentro de otras.

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 15, 44 | Etiquetas y propiedades de página | Hecho | Propiedades de los 7 tipos de la app anterior; «Etiquetas» es una propiedad de selección múltiple (PR #40) | |
| 37, 44 | Comentarios de página | Hecho | De unas palabras o de la página, con respuestas y «Resuelto» |  |
| 44 | Permisos de página | Falta | Permisos solo por libreta, no por página | Después |
| 37 | Panel de retroenlaces | Hecho | Pestaña «Enlaces», con menciones sin enlazar y enlaces rotos | |
| 10, 42 | Galería de plantillas | Hecho | Solo escritorio y web |  |
| 44 | Crear una página desde una plantilla | Hecho | |  |
| 52 | Plantillas de la comunidad | No se migra | Va con la tienda de extensiones, fuera de momento por decisión del dueño |
| 3 | Bloque Spotify | Hecho | Tarjeta con vista previa y «Reproducir» con la cuenta conectada | 1.0 |
| 29 | Bloque multimedia del sistema | Hecho | Tarjeta propia con título, artista y enlace; se añade desde la barra de Música |  |
| 1 | Bandeja del sistema | Hecho | Icono provisional | |
| 34 | Abrir Folio al iniciar el sistema | Hecho | Apagado por defecto; el arranque real lo prueba el dueño | |
| 22, 25 | Varias libretas y cambio de libreta | Hecho | | |
| 25 | Papelera de libretas | Hecho | 30 días | |
| — | Idiomas de la interfaz (la anterior tenía 6) | Hecho | Los seis idiomas, completos y elegibles en Ajustes | |

### Lo que tiene la nueva y no estaba en el inventario

No cuenta en los totales de arriba.

| Función | Estado | Nota |
|---|---|---|
| Página incrustada, en vivo y editable | Hecho | `docs/PLAN_OBSIDIAN.md` |
| Importar una bóveda de Obsidian | Hecho | Con lienzos `.canvas`, Dataview como código, Tasks y Excalidraw |
| Importar OneNote | Hecho | Desde sus archivos, sin internet |
| Importar Word, Google Keep y Trello | Hecho | Keep y Trello, sin una exportación real; `docs/PLAN_IMPORTAR.md` |
| Lienzo con tarjetas de página, de enlace y de archivo, y grupos | Hecho | |
| Color de letra y resaltado de texto en nueve colores | Hecho | Los de Notion; sin probar a mano |
| Enlaces a un bloque | Hecho | |
| Secciones por libreta | Hecho | Como los teamspaces de Notion |
| Ajustes por libreta | Hecho | |
| Calendario con cuentas | Hecho | iCloud, CalDAV, Microsoft y Google, sin cuentas reales; Google espera al registro del dueño |
| Voces conocidas en las reuniones | Hecho | |
| Quill con búsqueda en la web, y guardar una web como página | Hecho | Buscadores sin probar con claves reales |
| Quill usa servidores MCP de otras apps | Hecho | |
| Consumo y gasto estimado de Quill | Hecho | |
| Barra de título y menú propios | Hecho | macOS y Linux «solo compila» |
| Instalador propio en Windows y DMG con diseño | Hecho | |
| Servidor de Folio Cloud en casa | Hecho | Imagen de Docker con asistente; sin probar en un NAS de verdad. Con licencias de empresa (C10) |

### No son funciones de la app

Los apéndices finales de `FEATURES.md` no se migran porque no describen funciones: el script de
compilación de Flutter, los arreglos del toolchain de Windows y de Firebase, las correcciones de julio
de 2026 (ya recogidas arriba como comportamientos donde afectan al usuario) y las fases del backend
Spring Boot, que vive en un repositorio aparte.
