# Hoja de ruta de Folio

Este documento tiene tres partes. La primera es el texto pensado para la web. La segunda es la lista
interna de lo que falta para poder abrir el acceso anticipado. La tercera es el inventario de la app anterior
(Flutter) con lo que ya está en la nueva y lo que falta. La segunda y la tercera no son para publicar.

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

## Parte 3. Interna: inventario de la app anterior y qué queda por traer

Estado a 2026-12-13. Recorre `FolioApp/docs/FEATURES.md` entero, sección por sección (§1 a §56 y el
apéndice de ajustes). Quedan fuera sus apéndices finales, que son notas de compilación, correcciones
antiguas y las fases del backend Spring: no son funciones de la app.

Cómo leer la columna «Estado»:

- **Hecho:** consta como entregado en `master` (plan, `CLAUDE.md` o la lectura de código del 2026-12-13).
  No quiere decir que el dueño lo haya probado; eso está en la Parte 2 y en `CLAUDE.md`.
- **A medias:** hay una parte; la nota dice cuál falta.
- **Falta:** no está.
- **Sin comprobar:** el detalle no se ha mirado en la app nueva. Hay que verlo antes de darlo por hecho.
- **No se migra / Por decidir:** decisión tomada o pendiente del dueño.

«Etapa» es una propuesta para lo que no está hecho: AA = acceso anticipado, Beta, 1.0, Después.

### Plataformas (§1)

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 1 | Windows, macOS, Linux | Hecho | macOS y Linux «probado en CI», sin ver en un Mac | |
| 1 | Android e iOS | Falta | | Después |
| 1 | Web | Por decidir | | |

### Editor (§2 a §19, §38, §41)

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 2 | Editor de bloques propio, con esquema lateral que salta al bloque | Hecho | | |
| 2 | Párrafo vacío fijo al final de la página | Sin comprobar | | AA |
| 2 | Modo solo lectura | Falta | | Beta |
| 2 | Numeración correlativa de listas con anidación | Sin comprobar | | AA |
| 2 | Asa para redimensionar medios | A medias | Solo en imágenes; vídeo, embed y archivo son tarjetas | Beta |
| 2 | Botones `+` de fila y columna en las tablas | Sin comprobar | La tabla editable está | AA |
| 3 | Párrafo, encabezados 1-3, cita, separador, callout, viñetas, numerada, todo, toggle | Hecho | | |
| 3 | Código con resaltado | Hecho | 32 lenguajes | |
| 3 | Imagen (local, URL) | Hecho | | |
| 3 | Archivo adjunto | Hecho | | |
| 3 | Tabla | Hecho | | |
| 3 | Base de datos | Hecho | Seis vistas; relaciones solo dentro de la misma base | |
| 3 | Kanban | Hecho | Pendientes menores en `CLAUDE.md` | |
| 3 | Drive | Hecho | | |
| 3 | Ecuación y Mermaid | Hecho | | |
| 3 | Botón de plantilla y columnas | Hecho | | |
| 3 | Lienzo | Hecho | | |
| 3 | Nota de reunión | Hecho | Ver Reuniones | |
| 3 | Página hija (`child_page`) | A medias | Se dibuja y abre la página; no se puede crear desde el menú `/` | AA |
| 3 | Índice (`toc`) y migas (`breadcrumb`) | A medias | Se dibujan; no se pueden crear desde el menú `/` | AA |
| 3 | Marcador con título y favicon | A medias | Título y dominio; no descarga título, descripción ni imagen | Beta |
| 3 | Vídeo (local o URL) y audio | A medias | Tarjeta que abre el reproductor del sistema | Beta |
| 3 | Embed (YouTube, web) | A medias | Tarjeta que abre el navegador | Beta |
| 3 | Kanban: tarjetas bloqueadas en rojo y tachadas, sin arrastre | Sin comprobar | | AA |
| 3 | Kanban: tiempo invertido, prioridad, subtareas, fechas, recurrencia, recordatorio | Hecho | Recurrencia y recordatorio sin probar en la app | |
| 3 | Kanban: aviso si hay varios tableros en la página | Sin comprobar | | AA |
| 3 | Kanban: integración con Jira en la tarea | Falta | Va con Integraciones | 1.0 |
| 3 | Bloque `task` con todos sus campos | Hecho | Mismo JSON que la anterior | |
| 3 | Mover una tarea a otra página | Sin comprobar | | AA |
| 3 | Selector de tipo de bloque («Convertir en») | A medias | 8 destinos de texto; faltan toggle, callout, código y separador | AA |
| 4 | Negrita, cursiva, subrayado, tachado, código y enlace | Hecho | | |
| 5 | Barra de formato flotante sobre la selección | A medias | Barra fija y atajos; no flota | AA |
| 5 | En la barra: apariencia del bloque, mencionar página | Sin comprobar | Existen en otros sitios (menú del bloque, `@`) | AA |
| 5 | En la barra: mención de usuario, insertar fecha, matemáticas en línea | Falta | | Beta |
| 6 | Menú `/` con filtro y teclado | Hecho | | |
| 6 | Menú `/`: los tipos recientes primero | Sin comprobar | | AA |
| 6 | Menú `/`: insertar fecha, mencionar página, duplicar el anterior, convertir en | Sin comprobar | | AA |
| 7 | Menciones `@` de páginas | Hecho | | |
| 8 | Deshacer y rehacer, Enter, Shift+Enter, Retroceso que borra o fusiona | Hecho | Los atajos con modificadores los prueba el dueño | |
| 8 | Ctrl+D duplicar; Tab y Shift+Tab para sangrar | Sin comprobar | | AA |
| 8 | Ajuste «Enter crea un bloque nuevo» | Sin comprobar | | AA |
| 9 | Atajos Markdown: `- `, `[] `, `# `, `## `, `### `, cita, `1. ` | Hecho | | |
| 9 | Atajo ` ``` ` para bloque de código con lenguaje | Sin comprobar | | AA |
| 9 | Partir el párrafo al escribir `- ` en una línea nueva | Sin comprobar | | AA |
| 11 | Selección múltiple (clic, Ctrl+clic, Shift+clic, arrastre) | Hecho | | |
| 12 | Arrastrar y soltar bloques | A medias | Subir y bajar; no se arrastran con el ratón | AA |
| 13 | Duplicar bloques (menú, varios a la vez) | Hecho | | |
| 14 | Apariencia de bloque: color de texto, fondo y tamaño | Hecho | | |
| 15 | Historial de versiones por página, con diferencias y restaurar | Hecho | | |
| 15 | Ocultar o borrar una versión | Sin comprobar | | AA |
| 16 | Deshacer y rehacer por página | Hecho | | |
| 17 | Insertar imagen, vídeo, audio y archivo desde el disco | Hecho | Vídeo y audio quedan como tarjeta | |
| 17 | Un párrafo con una URL de imagen se convierte en imagen | Sin comprobar | Al pegar sí se ofrece | AA |
| 18 | Redimensionar imágenes con el asa | Hecho | | |
| 18 | Menú «Más pequeño / Más grande / 50 / 75 / 100 %» | Sin comprobar | | AA |
| 19 | Pegado inteligente de URL (enlace, imagen, marcador) | Hecho | | |
| 19 | Pegar URL como embed y obtener el título de la web | Falta | Folio no descarga nada al pegar | Beta |
| 19 | Pegar Markdown de varias líneas como bloques | Falta | Entra como texto | AA |
| 38 | Bloques sincronizados (crear grupo, insertar en otra página, desvincular, contador) | A medias | Se reconoce y se marca; no se crean ni se propagan cambios | Beta |
| 41 | Lienzo infinito | Hecho | | |
| 41 | Aviso si hay varios lienzos en la página | Sin comprobar | | AA |
| — | Buscar en la página (Ctrl+F) | Falta | Solo búsqueda global | AA |
| — | Propiedades de página, etiquetas y filtro por etiqueta en la barra lateral | Falta | | Beta |
| — | Comentarios y permisos de página | Falta | Va con la colaboración | Después |
| — | Bloques Spotify y multimedia del sistema | Falta | Spotify abre fuera; el otro es una tarjeta genérica | 1.0 |
| — | Visor de PDF | Falta | Encargado (PR #16) | Beta |

### Navegación, atajos y estructura (§10, §30, §37, §39, §44)

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 10 | Atajos de la app: buscar, nueva página, captura rápida, ajustes, bloquear, cerrar página | Hecho | Fijos; los prueba el dueño | |
| 10 | Página siguiente y anterior (`Alt+]`, `Alt+[`) | Sin comprobar | | AA |
| 10 | Remapear los atajos | Falta | «Atajos» en Ajustes es un «Próximamente» | Beta |
| 10 | Historial de navegación y botones 4/5 del ratón | Falta | | AA |
| 30 | Búsqueda global en títulos y contenido, con teclado | Hecho | Falta comprobar que lo cubre todo (PR #10) | AA |
| 37 | Modo zen y pantalla completa (F11) | Falta | | AA |
| 39 | Vista de grafo (enlaces y jerarquía, color por carpeta, abrir página) | Hecho | Faltan estados de error, vacío y bloqueo | AA |
| 39 | Grafo: arrastrar nodos, filtro «páginas sin enlaces», leyenda | Sin comprobar | | AA |
| 44 | Papelera de páginas (30 días, restaurar, borrar, vaciar) | Hecho | | |
| 44 | Papelera: contador en la barra lateral, siempre queda una página activa | Sin comprobar | | AA |
| 44 | Menú de la página en la barra lateral: emoji, mover, renombrar, plantilla, borrar | A medias | Sin emoji ni plantilla; el resto, sin comprobar | AA |
| — | Paleta de comandos | A medias | Un solo comando | AA |
| — | Enlaces `folio://` abiertos por el sistema | A medias | Solo dentro del texto (PR #15) | Beta |
| — | Atajos globales del sistema | Falta | PR #15 | Beta |
| — | Idiomas (la anterior tenía 6) | Falta | Solo español | Beta |

### Apariencia y personalización (§32, §33, §46, §47)

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 32 | Tema sistema, claro y oscuro | Hecho | Tema claro sin repasar en lo nuevo | |
| 32 | Tema OLED | Falta | | Beta |
| 32 | Acento: seguir al sistema o color personalizado | A medias | Cuatro acentos fijos | Beta |
| 32 | Escala de la interfaz, con `Ctrl +`, `Ctrl -`, `Ctrl 0` | Falta | | AA |
| 32 | Tokens de diseño (radios, espacios, movimiento) | Hecho | Sistema de diseño propio | |
| 33 | Selector de icono de página: emojis, quitar | Falta | El emoji se muestra pero no se puede cambiar | AA |
| 33 | Iconos importados (SVG, PNG) | Falta | | Después |
| 33 | Explorador de Iconify en Ajustes | Falta | | Después |
| 46 | Editor visual en vivo e inspector de propiedades | Por decidir | | |
| 46 | Motor de paneles (ancho de la barra lateral, puntos de corte) | Por decidir | La barra lateral y los paneles son propios | |
| 46 | Editor de temas en Ajustes | Por decidir | | |
| 47 | Paquetes visuales: 11 integrados, `.foliopack`, importar y exportar | Por decidir | | |

### Inicio y tareas (§31, §42, §43, §48)

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 31 | Captura rápida de tarea (Ctrl+Shift+T) | Hecho | Con fechas en lenguaje natural | |
| 31 | Elegir la página destino si hay varios tableros | Sin comprobar | | AA |
| 31 | Recordatorios y avisos del sistema para tareas | Hecho | Sin ver el aviso en pantalla en Windows y macOS | |
| 31 | Ajuste para apagar las notificaciones | Sin comprobar | | AA |
| 31 | Pasar una tarea recurrente a la fecha siguiente al completarla | Sin comprobar | La recurrencia se guarda; no se encontró el avance | AA |
| 42 | Inicio con saludo, tareas, recientes, estadísticas | Hecho | Fijo | |
| 42 | «Abrir en Inicio» tras desbloquear | Falta | | AA |
| 42 | Reloj: 12/24 h, segundos, zona horaria | Falta | | Beta |
| 42 | Una o dos columnas, a elegir | Falta | | Beta |
| 42 | Módulos que se ordenan, se muestran y se ocultan | Falta | | Beta |
| 42 | Módulos: estado de la libreta, novedades, buscar, páginas raíz, accesos rápidos, consejo del día, crear página | Sin comprobar | Hay tareas, recientes, estadísticas, actividad, minicalendario, captura y próximos eventos | Beta |
| 43 | Tareas de la libreta: 7 filtros, búsqueda, incluir «todo» | Hecho | | |
| 43 | Abrir la tarea en su página; moverla a otra página | Sin comprobar | | AA |
| 48 | Catálogo de widgets y rejilla que se reordena arrastrando | Por decidir | Va con §46 | |
| 48 | Widgets: agenda, calendario, actividad, recientes, tareas, estadísticas | A medias | Existen como partes fijas de Inicio | Beta |
| 48 | Widgets: IA, marcadores, libros, reloj, notas diarias, vista de base de datos, página favorita, Folio Cloud, GitHub, hábitos, música, RSS, tiempo, novedades, consejo, estado de la libreta, páginas raíz, accesos rápidos, buscar, crear página | Falta | «Notas diarias» se quitó por decisión del dueño; libros y RSS eran maquetas | Por decidir |

### Reuniones (§20, §50)

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 20 | Transcripción local con Whisper, en un proceso aparte | Hecho | | |
| 20 | Micrófono y audio del sistema mezclados | Hecho | | |
| 20 | Separación de hablantes | Hecho | | |
| 20 | Idiomas y detección automática | Hecho | | |
| 20 | La sesión sigue al cambiar de página; indicador siempre visible | Hecho | En la tira de pestañas, no en el pie de la barra lateral | |
| 20 | Transcripción en la nube (Quill Cloud) | Falta | | 1.0 |
| 20 | Perfil de hardware | A medias | Elige por la memoria de la GPU; no mira RAM ni CPU | Beta |
| 20, 50 | Historial global de reuniones | Hecho | | |
| 20, 50 | Marcadores durante la grabación | Hecho | | |
| 20, 50 | Métricas (tiempo de palabra por hablante) | Falta | | Beta |
| 20, 50 | Preparación previa y aviso para empezar | Hecho | Desde el calendario y con «Llamada detectada»; la agenda escrita por IA depende de Quill | |
| 20, 50 | Asistente en vivo: sugerencias, compromisos a tareas, listas de comprobación | Falta | Depende de Quill | 1.0 |
| — | Volver a transcribir una reunión guardada | Falta | | Beta |

### Seguridad y almacenamiento (§26, §56)

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 26 | Cifrado opcional y contraseña maestra | Hecho | | |
| 26 | Windows Hello | Hecho | Solo compila; lo prueba el dueño. Además Touch ID y llavero | |
| 26 | Passkeys | Falta | | Después |
| 26 | Diálogo para verificar la identidad antes de acciones sensibles | Sin comprobar | | AA |
| 26 | Bloqueo automático y pantalla de bloqueo | Hecho | Con límite de intentos | |
| 26 | Elegir cifrado y contraseña en el primer uso | Hecho | | |
| 26 | Perfil de Argon2id y mejora posterior | A medias | El almacén lo hace; la app no lo ofrece | Beta |
| 26, 56 | Protecciones contra el vaciado de una libreta y la contaminación entre libretas | Sin comprobar | El almacén es otro; hay que confirmar que cada lección de la anterior tiene su prueba | AA |
| 15, 56 | Pantalla de recuperación (copia previa a migración, `.bak`, copia de emergencia) | A medias | Solo ofrece restaurar una copia | AA |
| 56 | Escritura atómica y un solo escritor | Sin comprobar | | AA |
| 56 | Comprobación de integridad al abrir | Sin comprobar | | AA |

### Copias, sincronización, importar y exportar (§22, §24.1, §27, §28, §40)

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 24.1 | Copia programada a una carpeta, con retención | Hecho | Guarda 10 | |
| 24.1 | Exportación manual de una copia | Hecho | | |
| 24.1 | Restaurar como libreta nueva | Hecho | | |
| 24.1 | Restaurar sobrescribiendo la libreta activa | No se migra | Decisión: siempre como libreta nueva | |
| 24.1 | Destino SMB/UNC con credenciales | Falta | | Beta |
| 24.1 | Destino WebDAV | Falta | | Beta |
| 24.1 | Copia incremental (solo lo que cambia) | Falta | Las copias son completas | Beta |
| 24.1 | Intervalo «en cada cambio» | Sin comprobar | | Beta |
| 24.1 | Listar y restaurar copias desde el NAS o servidor | Falta | | Beta |
| 22 | Sincronización P2P: descubrimiento en la red local y emparejamiento | Falta | | Beta |
| 22 | Fusión a tres vías por página y bloque | Falta | | Beta |
| 22 | Resolver conflictos (tu versión, la otra, ambas) y cola de conflictos | Falta | | Beta |
| 22 | Relay para salir de la red local | Por decidir | En la anterior era un ajuste sin función | |
| 27 | Importar Notion (ZIP) | Hecho | Sin probar con una exportación real | |
| 27 | Importar Markdown | Hecho | Como ficheros y carpetas; pegado, no | |
| 27 | Importar HTML | Falta | | Beta |
| 40 | Importar PDF (solo anotaciones o texto completo) | Falta | | 1.0 |
| 28 | Exportar Markdown, HTML y PDF | Hecho | | |
| 28 | Exportar texto plano | Falta | | Beta |

### Primer uso, actualizaciones, diagnóstico y licencias (§34, §35, §36, §51)

| § | Función | Estado | Nota | Etapa |
|---|---|---|---|---|
| 34 | Primer uso guiado y flujo corto para otra libreta | Hecho | | |
| 34 | Perfil de uso (hasta 3 usos) | Sin comprobar | | AA |
| 34 | Páginas iniciales según el perfil (4 a 6) | A medias | Una página y la lista «Primera semana» | AA |
| 34 | Importar una copia desde un archivo; importar Notion | Hecho | | |
| 34 | Importar una copia desde Folio Cloud | Falta | Va con Cloud | 1.0 |
| 34 | Presentación de Folio Cloud y de Quill | Falta | Quill sale como «Próximamente»; Cloud, fuera por ahora | |
| 35 | Actualizador con canales y notas antes de actualizar | Hecho | Tres canales | |
| 35 | Aviso de actualización al arrancar | Sin comprobar | Hay indicador en la barra de estado | AA |
| 36 | Registro local sin datos privados | Hecho | | |
| 36 | Informe de fallo | Hecho | Distinto: no se envía a un servidor; abre un aviso en GitHub | |
| 36 | Seguir el informe desde Ajustes › Privacidad | Falta | Va con Cloud | Después |
| 36 | Banner «BETA» según la compilación | Sin comprobar | | AA |
| 36 | Telemetría opcional | No se migra | Decisión: sin estadísticas de uso | |
| 51 | Licencias de terceros en la app | Hecho | | |

### Quill e inteligencia artificial (§23, §24, §45, §49)

Todo falta. En la app es un «Próximamente»; la primera entrega está encargada (PR #11). Para Quill la
app anterior es un suelo, no la especificación (ver `CLAUDE.md`).

| § | Función | Estado | Etapa |
|---|---|---|---|
| 23 | Ajustes de IA: activar con consentimiento, proveedor, modelo, instrucciones propias, avanzado | Falta | Beta |
| 23 | Proveedores: Ollama, LM Studio, OpenAI y Gemini con clave propia | Falta | Beta |
| 23 | Proveedor Quill Cloud | Falta | 1.0 |
| 23 | Modos: chat, resumir, añadir, reemplazar y editar la página, crear página | Falta | Beta |
| 23 | Uso de herramientas (crear, editar, mover, buscar…) | Falta | Beta |
| 23 | Marca «generado por IA» en los bloques | Falta | Beta |
| 23 | Generación de imágenes | Falta | 1.0 |
| 23 | Modo Plan: propuesta editable, aprobar, ajustar, rechazar | Falta | Beta |
| 23 | Panel de chat: hilos con búsqueda, renombrar, título automático, tokens, adjuntos, razonamiento | Falta | Beta |
| 23 | Tareas y listas desde la respuesta; traducción bilingüe de la página | Falta | Beta |
| 23 | Comandos de IA en el menú `/` | Falta | Beta |
| 23 | Inspector de herramientas y explorador de capacidades | Falta | Después |
| 23, 49 | Workflows guardados que se lanzan con un clic | Falta | 1.0 |
| 23, 49 | Memoria de la libreta, con pantalla para revisarla | Falta | Beta |
| 24 | Contexto con `@`: página actual, otras páginas, nota de reunión, archivo | Falta | Beta |
| 45 | Servidor MCP local: activar, token, copiar la configuración para Cursor y Claude Desktop | Falta | 1.0 |
| 45 | MCP: catálogo de acciones y lectura de páginas | Falta | 1.0 |
| 45 | MCP: lista de páginas legibles por libreta y aprobación por cliente, revocable | Falta | 1.0 |

### Integraciones (§29)

Todo falta salvo las cuentas de calendario, que la anterior no tenía. Etapa: 1.0.

| § | Función | Estado |
|---|---|---|
| 29 | Jira Cloud: OAuth y sincronización de tareas en los dos sentidos | Falta |
| 29 | GitHub: repositorios, issues, pull requests | Falta |
| 29 | GitLab: proyectos, issues, merge requests | Falta |
| 29 | Trello: tableros y tarjetas como tareas | Falta |
| 29 | YouTrack: sincronización de tareas | Falta |
| 29 | Slack: avisos y comandos `/folio` | Falta |
| 29 | Microsoft Teams: avisos con tarjetas | Falta |
| 29 | Discord: avisos | Por decidir |
| 29 | Spotify: reproductor, buscador y listas | Falta |
| 29 | YouTube Music | Por decidir |
| 29 | Controles multimedia del sistema | Falta |
| 29 | Puente HTTP local: comandos entrantes y avisos salientes | Falta |
| 29 | Gestión de aplicaciones aprobadas | Falta |

### Colaboración y Folio Cloud (§21, §25, §53)

Todo falta. Etapa: 1.0 (Cloud opcional) o después (colaboración).

| § | Función | Estado |
|---|---|---|
| 21 | Salas de colaboración cifradas de extremo a extremo | Falta |
| 21 | Chat de sala | Falta |
| 21 | Medios cifrados en la sala | Falta |
| 25 | Cuenta: iniciar sesión, nombre visible, descargar mis datos, eliminar la cuenta con 30 días de gracia | Falta |
| 25 | Planes: gratuito y de pago, con sus cuotas | Falta |
| 25 | Sincronización entre dispositivos por la nube, también con la libreta bloqueada | Falta |
| 25 | Indicador único de guardado y sincronización, con su hoja de estado | A medias: hay indicador de guardado |
| 25 | Perfil de ajustes en la nube (de la app y de cada libreta) | Falta |
| 25 | Copia cifrada en la nube: subir, listar, importar, borrar, cuota | Falta |
| 25 | Importar todas las libretas al iniciar sesión | Falta |
| 25 | IA en la nube con tinta; transcripción en la nube | Falta |
| 25 | Publicar una página en la web con su dirección | Falta |
| 25 | Compartir la libreta: enlace público de solo lectura | Falta |
| 25 | Compartir la libreta: invitar a un editor; «Compartidas conmigo» | Falta |
| 25 | Facturación: Stripe, tarifa de estudiante, familia, Microsoft Store | Por decidir |
| 25 | Cliente web y aplicación instalable desde el navegador | Por decidir |
| 25 | Telemetría con sesión | No se migra |
| 53 | Organizaciones y equipos: dominios, roles, políticas | Falta |

### No se migra

- §52 Consola de administración Staff y §55 panel de telemetría Staff.
- §54 Tienda de extensiones `.folioapp`: en la anterior no había código detrás. Por decidir si se hace.
- El backend Spring Boot (repositorio aparte).

### Resumen

- **Lo que más pesa para el acceso anticipado:** arrastrar bloques, buscar en la página, barra de
  formato flotante, pegar Markdown, selector de emoji, historial de navegación, pantalla completa y
  zoom, y revisar todo lo marcado «Sin comprobar».
- **Bloques enteros que faltan:** Quill (§23, §24, §45, §49), integraciones (§29), sincronización
  (§22), colaboración (§21) y Folio Cloud (§25).
- **Por decidir por el dueño:** editor visual y paquetes visuales (§46, §47), rejilla de widgets (§48),
  cliente web, facturación.
