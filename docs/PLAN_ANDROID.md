# Android igual que el escritorio

Dueño, 2026-12-26: «necesito que quede igual… que tengan las mismas funcionalidades». Inventario hecho leyendo el código de los dos.
Se hace por bloques; cada uno se entrega probado y se marca aquí. Una pantalla que no exista en ningún sitio lleva antes su maqueta.

## A. Seguridad y lo que ya sabe el núcleo

- [x] Versiones automáticas de las páginas, su poda y la papelera que caduca (`crates/app/src/maintenance.rs`, a un crate común).
- [x] Conflictos de sincronización.
- [x] Tareas: repetición, recordatorio, inicio, estimación, hora y puntos; subtareas con nombre, orden, prioridad y fecha; prioridades
      más alta y más baja; mover de página; descripción con formato.
- [x] Bloquear una página, plegar un desplegable, subrayado y enlace en la barra de formato.
- [x] Instrucciones propias de Quill, menú de los bloques sincronizados, palabras comentadas marcadas.
- [x] Enlaces `folio://` y `#bloque`. Filtros del tablero.

## B. El día a día

- [x] Árbol: mover y ordenar, secciones, carpetas, recordar lo desplegado. (Renombrar una libreta no se puede tampoco en el ordenador.)
- [x] Propiedades de la página y descripción. Color, fondo y tamaño de un bloque; color de letra y resaltado en nueve colores.
- [x] Insertar: marcador, vídeo o web incrustada, página incrustada, subpágina, sincronizado, índice, ruta, fecha, ecuación en línea.
- [x] Bloque de Drive.
- [x] Menú `/` y `@` al escribir. Código con lenguaje y colores. Tamaño de la imagen e imagen desde una dirección.
- [x] Pegar y copiar Markdown. Convertir en tabla. Icono de un aviso, iconos propios y todos los emojis.
- [x] Marcadores con título, icono e imagen.
- [x] Guardar una web como página.
- [x] Exportar (Markdown, HTML, texto, PDF) e importar.
- [x] Copias automáticas, a mano y restaurar; WebDAV; copias en la nube; rescate de una libreta dañada.
- [x] Contraseña: poner, cambiar y quitar; clave de recuperación; minutos del bloqueo.
- [x] Buscar y agrupar en Tareas.

## C. El núcleo existe, falta la pantalla

- [x] Bases de datos: vistas, filtros, orden, propiedades, calendario, galería, cronología, relaciones, ficheros y fórmulas.
- [x] Quill: memoria, Plan, flujos, web, adjuntos y `@`, dentro del editor, modelo por tarea y consumo.
- [x] Quill: varias conexiones, herramientas externas (solo servidores remotos: un programa de ordenador no funciona en el teléfono) y niveles de contexto.
- [x] Historial: ver, comparar, nombrar y borrar. Enlaces: salientes, sin enlazar y rotos. Grafo: buscar y filtrar.
- [x] Folio Cloud: espacio, tus datos, dispositivos, cambiar la contraseña y el correo, clave de recuperación, ayudar a otro equipo y entrar con su ayuda, buzón
  con la libreta bloqueada y sincronizar ahora (`crates/mobile/src/cloud.rs`, `ui/Cloud.kt`; probado contra un servidor real en `two_phones.rs`, sin un teléfono).
- [x] Calendario: repetición a medida (también en las tareas), agenda, buscar eventos, exportar `.ics` y los calendarios del propio teléfono, solo para leer
  (`Diary.kt`, `ui/CalendarMore.kt`; lo común con el escritorio, en `folio_interop::cal`). Sin un teléfono: probado con un calendario de Android simulado.
- [x] Lienzo: tarjetas de enlace y fichero, portapapeles, exportar SVG y PNG. Columnas.
- [x] Reuniones: marcadores después, notas con hora, quién habló, exportar, preguntar, ayuda en directo, buscar, saltar silencios, cuánto se guarda.
- [x] Equipos: crear, cambiar el nombre y el icono, pasar y dar libretas, quién entra en cada una, actividad y deshacerlo (probado contra un servidor de pruebas).
- [x] Cursores de los demás.
- [x] Ajustes: color a medida y el del sistema, tamaño, acerca de, licencias, informes de fallo.

## D. Código que hoy solo está en `crates/app`

- [x] Inicio: módulos a elegir, los cuatro paisajes con su color y su movimiento, imagen propia y el tiempo (`ui/{Home,HomeParts,Landscape}.kt`; lo común, en
  `folio_interop::home`).
- [x] Música: Spotify y letra (`crates/mobile/src/music.rs`, `Music.kt`, `ui/Music.kt`). Probado contra un Spotify de imitación;
  sin una cuenta de verdad. Sin lo que suena en otras aplicaciones (Play Protect bloquea la APK, 2026-12-27) ni Soloist: suena en la aplicación de Spotify o en otro equipo.
- [x] Cuentas de calendario: ICS, iCloud, CalDAV, Google y Microsoft (`crates/accounts`, común con el escritorio; `crates/mobile/src/accounts.rs`, `Linked.kt`,
  `ui/CalendarLinks.kt`). CalDAV, probado contra Radicale; Microsoft y Google, sin probar en el teléfono (Google, además, espera al registro del dueño).
- [x] Integraciones: Jira, GitHub, GitLab, Trello, YouTrack, y avisos a un canal (`folio_connect::desk`, común con el escritorio; `crates/mobile/src/links.rs`,
  `Desk.kt`, `ui/Links.kt`). Probado contra un GitHub y un canal de imitación; con cuentas de verdad, sin probar.

## E. Piezas propias de Android

- [x] Vídeo, audio y PDF dentro de la página (2026-12-27). Falta oír y ver un vídeo de verdad en un teléfono.
- [x] Separar hablantes y voces conocidas (2026-12-27). Con voces de verdad en un teléfono, sin probar.

## F. Tableta, plegables y ventanas (Samsung DeX, ChromeOS, pantalla dividida)

Preguntado por el dueño el 2026-12-26; maqueta `crates/ui/mockup/tableta/` aprobada el 2026-12-27 (también plegable y DeX, con una sola ventana de Folio,
como en el PC). Decide el **ancho de la ventana**, no el aparato: menos de 600, el teléfono; de 600 a 840, el riel de iconos; desde 840, la barra lateral.
Detalle en `FOLIO_MOVIL.md`, «Tableta, plegables y ventanas». Todo probado solo con pantallas simuladas: **sin una tableta, un plegable ni DeX de verdad**.

- [x] Tableta en horizontal (barra lateral, pestañas, panel derecho) y en vertical (riel de iconos), 2026-12-27 (`Pictures.wide`).
- [x] DeX y ventanas libres: cambiar de tamaño, de densidad o de pantalla sin que Android reinicie Folio (manifiesto, 2026-12-27). Solo compila: sin probar en DeX.
- [x] Que un plegable pase de una vista a otra al abrirse, con la página, el texto y el cursor en su sitio (2026-12-27).
- [x] Atajos del escritorio (`Keys.kt`) y botón derecho en bloques, árbol, reuniones y Drive (`rightClick`), 2026-12-27. Probado con pantallas simuladas (`Pictures.keyboard`).
- [x] Arrastrar texto, ficheros y páginas entre aplicaciones (`ui/Drag.kt`, 2026-12-27). Soltar, probado; sacarlo a otra aplicación, solo compila.
- [ ] Bloque «Dibujo» con lápiz (lazo, paleta, escritura a mano): va antes en el escritorio y tiene preguntas abiertas (`PLAN_WEB_MOVIL.md`, 12 a 14).

## No tiene sentido en un teléfono

Bandeja, abrir al iniciar, barra de título y menú de la aplicación, atajos de teclado, barras que se ensanchan, instalador, servidor MCP
local, Copilot CLI, Spotify Soloist, audio del sistema, ventana flotante, detección de llamadas y «Ordenador ajeno» (en DeX, los atajos de teclado sí: bloque F). Los planes no se
compran en el móvil (decidido antes).
