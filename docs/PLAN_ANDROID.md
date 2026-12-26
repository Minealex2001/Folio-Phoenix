# Android igual que el escritorio

Dueño, 2026-12-26: «necesito que quede igual… que tengan las mismas funcionalidades». Inventario hecho leyendo el código de los dos.
Se hace por bloques; cada uno se entrega probado y se marca aquí. Una pantalla que no exista en ningún sitio lleva antes su maqueta.

`folio-mobile` no depende todavía de `folio-connect`, `folio-music`, `folio-web`, `folio-pdf` ni `folio-weather`.

## A. Seguridad y lo que ya sabe el núcleo

- [x] Versiones automáticas de las páginas, su poda y la papelera que caduca (`crates/app/src/maintenance.rs`, a un crate común).
- [x] Conflictos de sincronización.
- [ ] Tareas: repetición, recordatorio, inicio, estimación, hora y puntos; subtareas con nombre, orden, prioridad y fecha; prioridades
      más alta y más baja; mover de página. Falta: descripción con formato.
- [x] Bloquear una página, plegar un desplegable, subrayado y enlace en la barra de formato.
- [x] Instrucciones propias de Quill, menú de los bloques sincronizados, palabras comentadas marcadas.
- [x] Enlaces `folio://` y `#bloque`. Filtros del tablero.

## B. El día a día

- [x] Árbol: mover y ordenar, secciones, carpetas, recordar lo desplegado. (Renombrar una libreta no se puede tampoco en el ordenador.)
- [x] Propiedades de la página y descripción. Color, fondo y tamaño de un bloque; resaltado en cinco colores.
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
- [ ] Quill: varias conexiones, herramientas externas y niveles de contexto.
- [x] Historial: ver, comparar, nombrar y borrar. Enlaces: salientes, sin enlazar y rotos. Grafo: buscar y filtrar.
- [x] Folio Cloud: espacio, tus datos, dispositivos, cambiar la contraseña y el correo, clave de recuperación, ayudar a otro equipo y entrar con su ayuda, buzón
  con la libreta bloqueada y sincronizar ahora (`crates/mobile/src/cloud.rs`, `ui/Cloud.kt`; probado contra un servidor real en `two_phones.rs`, sin un teléfono).
- [x] Calendario: repetición a medida (también en las tareas), agenda, buscar eventos, exportar `.ics` y los calendarios del propio teléfono, solo para leer
  (`Diary.kt`, `ui/CalendarMore.kt`; lo común con el escritorio, en `folio_interop::cal`). Sin un teléfono: probado con un calendario de Android simulado.
- [ ] Lienzo: tarjetas de enlace y fichero, portapapeles, exportar SVG y PNG. Columnas.
- [ ] Reuniones: marcadores después, notas con hora, quién habló, exportar, preguntar, ayuda en directo, buscar, saltar silencios, cuánto se guarda.
- [ ] Equipos: crear y pasar libretas. Cursores de los demás.
- [ ] Ajustes: color a medida y el del sistema, tamaño, acerca de, licencias, informes de fallo.

## D. Código que hoy solo está en `crates/app`

- [ ] Inicio: módulos a elegir, paisaje, imagen propia y **el tiempo** (`folio-weather` ya es común).
- [ ] Música: Spotify, lo que suena en otras aplicaciones, letra.
- [ ] Cuentas de calendario: ICS, CalDAV, Google y Microsoft.
- [ ] Integraciones: Jira, GitHub, GitLab, Trello, YouTrack, y avisos a un canal.

## E. Piezas propias de Android

- [ ] Vídeo, audio y PDF dentro de la página.
- [ ] Separar hablantes y voces conocidas (sherpa no se compila todavía para Android).

## F. Tableta, plegables y ventanas (Samsung DeX, ChromeOS, pantalla dividida)

Preguntado por el dueño el 2026-12-26. Hoy la pantalla es la del teléfono a cualquier ancho. La base está escrita en `PLAN_WEB_MOVIL.md`, § 6: decide el
**ancho de la ventana**, no el aparato (menos de unos 700 px, el teléfono; por encima, la tableta). La maqueta `crates/ui/mockup/tableta/` está sin validar
y no enseña una ventana de escritorio: antes de escribir, se completa con DeX y la aprueba el dueño.

- [ ] Tableta en horizontal (barra lateral, pestañas, panel derecho) y en vertical (riel de iconos).
- [ ] DeX y ventanas libres: cambiar de tamaño sin perder nada, varias ventanas, y que un plegable pase de una vista a otra al abrirse.
- [ ] Ratón y teclado: botón derecho, pasar por encima, rueda, atajos del escritorio, y arrastrar texto, ficheros y páginas entre aplicaciones.

## No tiene sentido en un teléfono

Bandeja, abrir al iniciar, barra de título y menú de la aplicación, atajos de teclado, barras que se ensanchan, instalador, servidor MCP
local, Copilot CLI, Spotify Soloist, audio del sistema, ventana flotante, detección de llamadas y «Ordenador ajeno» (en DeX, los atajos de teclado sí: bloque F). Los planes no se
compran en el móvil (decidido antes).
