# Plan de migración de Folio a Rust

Fecha: 2026-12-09.

Este documento es el plan para reescribir la app Folio (hoy en Flutter) en Rust. Está pensado para quien la desarrolla en solitario: se lee en cinco minutos y después se usa como lista de comprobación.

Nombres: el producto sigue llamándose **Folio**. **Octavo** es solo el nombre de la carpeta (`E:\Repositories\Folio\Octavo`) y el nombre en clave de la reescritura. La app Flutter vive en `E:\Repositories\Folio\FolioApp` y no se toca mientras tanto.

Qué hay detrás de este plan: el inventario completo de funciones de la app actual (sacado de `FolioApp\docs\FEATURES.md`, el README, `ARCHITECTURE.md`, `performance_baseline.md`, el `pubspec.yaml` y los listados de `lib\features`, `lib\services` y el editor). Todas las funciones del inventario están asignadas a una fase (sección 5). Lo que no se hace pronto no se olvida: se pospone con motivo.

---

## 2. Dónde estamos

### Fase 0 (estado a 2026-12-09)

| Elemento | Estado |
|---|---|
| Workspace de Cargo (`crates/`) | Hecho |
| Lectura de libretas en `folio-core` | Hecho (8 tests) |
| Aplicación GPUI (`folio-app`) | Hecho: barra lateral virtualizada, página con bloques de texto y formato inline; los bloques especiales salen como tarjeta con el nombre del tipo |
| Edición básica de párrafo (cursor, selección, IME) | Hecho en memoria, sin guardar. Pendiente: colocar el cursor donde se hace clic, ocultar el Markdown en crudo al editar, probar IME real y portapapeles |
| Sonda de transcripción Whisper en vivo | No empezada. Necesita `cmake` instalado y aprobar la descarga de un modelo |
| Crate `folio-audio` | No existe todavía |

Verificado hasta ahora:

- Las 10.766 líneas de bloques de las tres libretas locales reales se leen y se reescriben idénticas byte a byte con `folio-core`.
- Con la libreta de prueba de estrés (1.069 páginas, `tree.json` corrupto), la app abre la libreta y monta el árbol en 129 ms, carga la página de 8.101 bloques en 4 ms y pinta su primer fotograma en 7 ms (compilación de desarrollo, en el PC de desarrollo).
- El coste por fotograma al hacer scroll (~1 ms de CPU) está medido con eventos de rueda simulados; falta confirmarlo a mano con ratón real.

Lo que GPUI 0.3 no trae hecho y hubo que escribir o queda por escribir: campo de texto multilínea con ajuste de línea y selección (~700 líneas propias), barra de scroll para listas (la actual no se puede arrastrar) y selección de texto a través de varios bloques (exige un modelo de selección a nivel de página).

Cómo ejecutarlo: `./x.ps1 build -p folio-app` y después `target\debug\folio.exe --vault-name StressTest --open-largest`.

### Resto de fases

| Fase | Estado |
|---|---|
| 1. Núcleo | Sin empezar (la lectura de libretas ya existe en `folio-core`) |
| 2. Sistema de diseño | Sin empezar |
| 3. Estructura de la app | Sin empezar |
| 4. Editor de bloques | Sin empezar |
| 5. Notas de reunión | Sin empezar (depende de la sonda de la fase 0) |
| 6. Paridad tipo Notion/Obsidian/AppFlowy | Sin empezar |
| 7. Integraciones, colaboración y Cloud | Sin empezar |

---

## 3. Decisiones tomadas

No se reabren. Si algo cambia, se anota aquí con fecha.

- **Nombre.** El producto es Folio. Octavo es la carpeta y el nombre en clave de la reescritura.
- **Crates.** `folio-core` (núcleo sin dependencia de la interfaz), `folio-app` (aplicación de escritorio con GPUI, binario `folio`) y, más adelante, `folio-audio`.
- **Stack.** Rust y GPUI 0.3 (el framework de interfaz de Zed). Solo escritorio por ahora: Windows primero; macOS y Linux después, porque GPUI los soporta.
- **Móvil fuera de alcance por ahora.** La app Flutter se queda como está entretanto y no se modifica.
- **Por qué migrar.** La interfaz Flutter no tenía identidad (Material Design sin más), Flutter limitaba la integración nativa, y los módulos pesados, sobre todo notas de reunión y transcripción, bloqueaban la app o daban mala transcripción por mucho que se optimizaran.
- **Lo que NO se afirma.** No se justifica como "Rust es más rápido" en general. El propio `performance_baseline.md` muestra que los bloqueos medidos eran de arquitectura (reescritura completa de la libreta en el hilo de la interfaz en cada guardado; reconstrucciones demasiado amplias). Por eso la arquitectura nueva mantiene todo el I/O y el trabajo pesado fuera del hilo de la interfaz por construcción.
- **Compatibilidad de libretas.** La app nueva lee y escribe el formato de libreta v1 actual (`tree.json`, `pages/<id[0:2]>/<id>/meta.json` y `blocks.jsonl`; ver `FolioApp\lib\git\VAULT_GIT_FORMAT.md`). Las libretas existentes se abren sin migrar.
- **Formato del texto.** El texto de bloque es Markdown en línea (solo 32 de 1.433 bloques reales muestreados traían un Delta de Quill). Los datos de bloques especiales (tabla, kanban, lienzo, nota de reunión, tarea...) se guardan como campos tipados del bloque, y los campos desconocidos se conservan al guardar. Los bloques con `richTextDeltaJson` necesitan una vía de conversión.
- **Árbol de páginas.** La fuente de verdad es el `parentId` de cada `meta.json`; `tree.json` solo da el orden entre hermanos. Motivo: una libreta real de pruebas de estrés tiene un `tree.json` corrupto de 13 MB (331.390 entradas de hijos para 1.069 páginas). El núcleo nuevo lo tolera y debe repararlo al guardar.
- **Integraciones, colaboración en tiempo real y Folio Cloud no se olvidan, pero no son prioridad.** Van después de que el producto base funcione (fase 7).
- **Control de versiones del código de la reescritura.** Git, con Delta/DeltaDB de Zed por encima (elección del desarrollador, solo para el código). El historial de versiones dentro de las libretas sigue basado en Git y compatible con el formato actual; un historial por operaciones (CRDT) queda como pregunta abierta de la fase 1.
- **Compilación en esta máquina.** `cargo` se ejecuta siempre con `./x.ps1` (prepara el entorno MSVC). Rust estable 1.100.1.
- **Reparto del trabajo.** Los subagentes con modelos más baratos hacen la mayor parte de la implementación.
- **Backend.** El backend Spring Boot (`https://api.folio.com.es`, repo aparte) no se reescribe: la app nueva es un cliente más de esa API. Esto es una consecuencia de lo anterior (inferencia mía, no una decisión explícita).

- **Formato nativo v2 en SQLite (decidido el 2026-12-09).** Cada libreta es una base SQLite (crate `folio-store`): una fila por bloque, árbol transaccional, búsqueda FTS5 y registro de operaciones. El formato v1 se mantiene solo para importar y exportar; la importación crea una libreta nueva y no toca la original. Medido sobre una libreta sintética de 200.000 bloques: abrir 20 ms frente a 338 ms, buscar ~0,4 ms frente a ~300 ms, a cambio de ocupar 2,3 veces más en disco. Pendiente de afinar: guardar diferencias en vez de texto completo en el registro de operaciones, y evitar renumerar la página entera tras muchas inserciones en el mismo punto.
- **Datos de la app nueva fuera de la carpeta de la app antigua.** `%LOCALAPPDATA%\FolioDev` en compilaciones de desarrollo; nunca se escribe en `%APPDATA%\Folio`.

---

## 4. Fases

### Fase 0. Prototipo de validación

**Objetivo.** Comprobar que la apuesta funciona antes de invertir en el resto: GPUI aguanta una página enorme, se puede editar texto con cursor, selección e IME, y la transcripción en vivo es viable.

**Incluye.**
- Workspace de Cargo con `folio-core` y `folio-app` (hecho).
- Ventana GPUI que abre una libreta real.
- Página virtualizada, incluida la página de estrés de 8.101 bloques.
- Edición básica de párrafo: cursor, selección, IME.
- Sonda de transcripción Whisper en vivo (crate `folio-audio` nuevo; requiere `cmake` y aprobar la descarga de un modelo).

**Hecha cuando.** Funciona con fluidez en el PC del desarrollador con la libreta "StressTest".

**Riesgos.** Que el editor de texto propio en GPUI (IME incluido) sea más difícil de lo esperado; que la sonda de Whisper dé una calidad que no compense el cambio (el motivo central de migrar es justo la transcripción).

### Fase 1. Núcleo

**Objetivo.** Un `folio-core` que sustituya al almacenamiento actual con garantías de no perder datos.

**Incluye.**
- Lectura y escritura del formato v1 con guardado incremental por página, fuera del hilo de la interfaz (esto resuelve el bloqueo medido en Flutter).
- Reparación de `tree.json` al guardar; el `parentId` manda.
- Escritura atómica (carpeta temporal y renombrado), mutex de persistencia, y las protecciones anti-pérdida que hoy tiene Flutter: no sustituir una libreta con páginas por un payload vacío, detección de árbol vacío sospechoso, pantalla de recuperación, soporte de `.bak`.
- Varias libretas, y cambio de libreta sin contaminación cruzada.
- Historial de versiones por página (snapshots en `versions/`, restaurar, ocultar versión). Motor abierto: ver sección 7.
- Papelera con retención de 30 días.
- Cifrado compatible con la app actual (`vault.keys`, contraseña maestra, DEK; se usa AES-GCM; Argon2id y PBKDF2 aparecen en los documentos, hay que confirmar cuál se usa en cada versión de libreta).
- Índice de búsqueda real (no escaneo lineal); en libretas cifradas, solo en memoria como hace hoy Flutter.
- Adjuntos con almacenamiento direccionado por contenido.
- Deshacer/rehacer por página como modelo del núcleo (100 pasos con agrupación de escritura continua).
- Modelo de bloque tipado con conservación de campos desconocidos, y conversión de `richTextDeltaJson`.
- Retroenlaces y menciones como consultas del núcleo.
- Bloques sincronizados (`syncGroupId`) en el modelo.

**Hecha cuando.** Una libreta creada en Flutter se abre, se edita y se vuelve a abrir en Flutter sin diferencias.

**Riesgos.** Casos límite del formato real que las tres libretas locales no cubren; cifrado: un fallo aquí es pérdida de datos; decidir el motor de historial sin romper la compatibilidad.

### Fase 2. Sistema de diseño

**Objetivo.** Que Folio tenga identidad propia (era uno de los motivos de migrar).

**Incluye.**
- Tokens: color, tipografía, espaciado, movimiento (equivalentes a `FolioRadius`, `FolioSpace`, `FolioMotion`, pero nuevos).
- Tema claro y oscuro; modo de contraste alto/OLED como modo de primer nivel; color de acento (marca, personalizado; seguir al sistema si GPUI lo permite).
- Escala de interfaz (con atajos `Ctrl +`, `Ctrl -`, `Ctrl 0`).
- Componentes base: botones, campos, menús, diálogos, hojas, pestañas, listas virtualizadas, selector de emoji/iconos, selector de color, tooltips, toasts.
- Evaluar bibliotecas de componentes para GPUI (decisión abierta).
- Iconos: conjunto propio más iconos personalizados importados (SVG/PNG) y explorador Iconify.
- Base de personalización: paquetes visuales (`.foliopack`) y editor visual en vivo se valoran aquí y se construyen más tarde (ver inventario).

**Hecha cuando.** Existe una página de muestra con todos los componentes en claro y oscuro, y las fases siguientes construyen sobre ella sin inventar estilos sueltos.

**Riesgos.** Sin accesibilidad oficial en GPUI (ver sección 6); gastar demasiado tiempo en diseño antes de tener el editor.

**Referencias visuales del autor.** La interfaz actual del prototipo es provisional, solo para desarrollo. La dirección de diseño objetivo está en tres maquetas en la carpeta superior del repositorio (`E:/Repositories/Folio/`): `Folio 2.0_ productividad en modo oscuro.png`, `Folio 2.0_ productividad en armonía salvaje.png` y `Panel Folio 2.0 en modo oscuro.png` (más tres `.jpg` con capturas de otras apps que el autor toma como referencia: una nota diaria con calendario lateral, tipos de objeto en la barra lateral y encabezados de sección con fondo de color; un documento con tipografía serif, portada y panel de estilo por documento; y una barra lateral densa con menús flotantes limpios). Rasgos comunes: fondo casi negro, acento verde musgo/oliva, logotipo de hoja, tarjetas con radios amplios y bordes muy tenues, serif en títulos grandes y sans en el resto, cabecera de página con imagen de portada e icono, propiedades de página (estado, última edición, etiquetas), barra lateral con navegación fija (Inicio, Notas, Tareas, Calendario, Reuniones, Quill) y árbol de Espacios, panel derecho de Quill, pestañas y barra de formato sobre el editor, y una pantalla de Inicio con resumen del día, tareas, notas recientes, calendario y captura rápida.

### Fase 3. Estructura de la app

**Objetivo.** El esqueleto de la aplicación alrededor del editor.

**Incluye.**
- Barra lateral con árbol de páginas, carpetas, favoritas/recientes, selector de libretas, papelera, mover/renombrar/emoji, hover con menú.
- Pestañas y navegación (atrás/adelante con botones 4/5 del ratón, `Alt+[` y `Alt+]`, historial de navegación).
- Paleta de comandos y búsqueda global (`Ctrl+K`) con navegación por teclado.
- Ajustes con búsqueda (apariencia, libreta, copias, privacidad, atajos, IA, integraciones, acerca de).
- Atajos globales remapeables (8 atajos hoy) y atajos de escritorio (hotkeys globales del sistema).
- Bandeja del sistema, ventana (modo zen con F11, pantalla completa), iniciar con el sistema, notificaciones nativas, enlaces profundos `folio://`.
- Pantalla de bloqueo, desbloqueo rápido (Windows Hello, passkeys), bloqueo automático por inactividad, onboarding (libreta nueva, adicional, perfil de uso, páginas iniciales, importar backup o Notion).
- Pantalla de inicio (Home) simple: saludo, recientes, tareas próximas, accesos rápidos.
- Internacionalización: la app Flutter trae 6 idiomas con archivos ARB; hay que decidir formato en Rust (ver abierto) y migrar las cadenas.
- Licencias de terceros y avisos legales, notas de versión, diagnóstico y registro (`folio.log`), indicador de guardado.
- Esqueleto del panel lateral derecho (esquema/outline, retroenlaces, comentarios) y de paneles redimensionables.

**Hecha cuando.** Se puede abrir una libreta cifrada con contraseña, navegar el árbol y las pestañas, buscar y cambiar ajustes, sin editor completo todavía.

**Riesgos.** API de ventana, bandeja y hotkeys globales fuera de GPUI (hay que escoger crates y verificar que funcionan con GPUI); IME y teclados no latinos; coste de migrar las cadenas de 6 idiomas.

### Fase 4. Editor de bloques

**Objetivo.** El corazón del producto: un editor de bloques con texto enriquecido hecho a mano sobre GPUI, en tres tandas.

**Tanda 1: texto y estructura.**
- Párrafo, encabezados 1-3, listas con viñetas y numeradas (anidables), tareas con casilla, cita, callout con icono, separador, toggle, código con resaltado de sintaxis.
- Formato en línea: negrita, cursiva, subrayado, tachado, código, enlace; barra de formato flotante.
- Menú `/` (filtrado, recientes, acciones: fecha, mencionar página, duplicar anterior, convertir en).
- Atajos Markdown al escribir (`- `, `[] `, `#`, ` ``` `), pegado inteligente de URL y de Markdown multilínea.
- Menciones `@` de páginas (`folio://open/<id>`).
- Arrastrar y soltar bloques, selección múltiple (clic, Ctrl, Mayús, arrastre), duplicar, sangrar y desangrar, fusionar y dividir bloques.
- Deshacer/rehacer, apariencia de bloque (color de texto, fondo, tamaño), bloque centinela final, modo solo lectura.
- Esquema (TOC lateral) con salto a bloque; marcas de bloque sincronizado.

**Tanda 2: contenido incrustado.**
- Imagen (local, URL, redimensionable), archivo adjunto, tabla editable, columnas, página hija, vídeo y audio (local y URL), marcador (bookmark) con título y favicon.
- Pegado y arrastre de ficheros e imágenes desde el portapapeles.

**Tanda 3: bloques avanzados.**
- Base de datos (beta), kanban, tareas enriquecidas (estado, prioridad, fechas, recurrencia, subtareas, bloqueo), hub de tareas de la libreta, captura rápida de tarea, recordatorios y notificaciones.
- LaTeX (bloque y en línea), Mermaid, PDF (visor), embeds web (YouTube, Figma, etc.), lienzo infinito (canvas), TOC y breadcrumb, botones de plantilla, bloque Drive.
- Bloque `meeting_note` solo como contenedor de datos aquí; su captura va en la fase 5.

**Hecha cuando.** Se abren, editan y guardan en Rust todos los tipos de bloque de las libretas reales sin perder ni alterar datos, y el round-trip con Flutter sigue siendo idéntico.

**Riesgos.** Es la parte más cara del proyecto: texto enriquecido propio, IME, selección entre bloques, portapapeles. PDF, vídeo, embeds web, LaTeX y Mermaid no tienen equivalente conocido ya hecho para GPUI (sin verificar); puede hacer falta una vista web nativa incrustada o renderizado propio.

### Fase 5. Notas de reunión

**Objetivo.** Resolver el motivo principal de la migración: que grabar y transcribir no bloquee la app y dé buena calidad.

**Incluye.**
- Crate `folio-audio`: captura del micrófono y del audio del sistema en streaming, mezcla de ambas fuentes.
- Segmentación por detección de actividad de voz.
- Transcripción en el propio proceso, en su propio hilo (Whisper local con modelos `tiny`/`base`... y mayores; hoy Flutter descarga el binario `whisper.cpp` y modelos de HuggingFace; aquí se enlazaría la biblioteca, decisión por probar).
- Diarización (hablantes `Speaker N`).
- Perfil de hardware para ajustar parámetros según la máquina.
- Estados del bloque: reposo, preparación, grabando, procesando en la nube, completada; la sesión continúa al navegar a otra página (barra activa en la barra lateral).
- Asistente en vivo (sugerencias, captura de compromisos como tareas, listas de comprobación dinámicas), preparación previa y disparo inteligente.
- Marcadores en la línea de tiempo y métricas de tiempo de palabra por hablante.
- Transcripción posterior sobre un audio existente (post-hoc) con su gestor.
- Opción de STT en la nube (Quill Cloud, troceado en bloques).
- Historial global de reuniones.
- Cuidado con el cumplimiento: hoy solo hay transcripción y diarización, sin análisis de emociones.

**Hecha cuando.** Una reunión de duración real se graba y se transcribe en vivo sin que la interfaz se congele, y la calidad es aceptable en el PC del desarrollador.

**Riesgos.** La calidad de transcripción depende también del tamaño del modelo y del hardware, no solo del idioma; captura de audio del sistema por plataforma (Windows primero); compilar las dependencias nativas (cmake).

### Fase 6. Paridad tipo Notion/Obsidian/AppFlowy

**Objetivo.** Igualar funciones de "app de notas completa" que no son el núcleo del editor.

**Incluye.**
- Enlaces, retroenlaces y vista de grafo (diseño de fuerzas fuera del hilo de interfaz).
- Importación: Markdown, HTML, Notion (ZIP), PDF con anotaciones. Exportación: Markdown, HTML, texto, PDF.
- Notion: importador de ZIP y recorrido de onboarding.
- Interfaz de historial de página (lista, diff por versión, restaurar).
- Plantillas (galería, categorías, plantilla desde página, plantillas de comunidad).
- Asistente de IA (Quill): proveedores locales (Ollama, LM Studio) y en la nube/BYOK (OpenAI, Gemini, Quill Cloud), modos de chat y edición, tool calling con registro de herramientas, modo Plan con aprobación, contexto con `@`, hilos de conversación, imágenes generadas, inspector de herramientas, workflows, memoria de libreta, explorador de capacidades, servidor MCP local con allowlist y aprobación por cliente.
- Sincronización entre dispositivos (P2P en red local con cifrado; con Cloud como transporte), resolución de conflictos con fusión por fragmentos.
- Copias de seguridad: ZIP, copia programada incremental a carpeta de red o WebDAV, restaurar, y exportación de emergencia.
- Comentarios y permisos (ACL) por página, si se confirma que siguen en uso.
- Home personalizable: catálogo de widgets y rejilla con arrastrar y soltar.
- Instalador (Inno Setup / MSIX) y actualizador (GitHub Releases, canales estable/beta, verificación SHA-256).

**Hecha cuando.** Se puede dejar de usar Flutter para el uso diario de notas, importar y exportar sin pérdidas y usar la IA local.

**Riesgos.** El alcance: es casi una app entera; el cifrado de sincronización y copias es sensible; el servidor MCP y la IA con herramientas necesitan modelo de permisos cuidadoso.

### Fase 7. Integraciones, colaboración y Cloud

**Objetivo.** Todo lo que Flutter ya hace contra servicios externos y la nube; explícitamente no es prioridad.

**Incluye.**
- Integraciones de proyectos y mensajería: Jira, YouTrack, Trello, GitHub, GitLab, Slack, Teams, Discord; sincronización bidireccional de tareas.
- Música: Spotify, YouTube Music, controles multimedia del sistema.
- Calendario, tiempo (weather), RSS y otros widgets de Home que dependan de servicios.
- Puente local HTTP de integraciones (`127.0.0.1:45831`), Run2Doc, procesador de comandos, despachador de notificaciones.
- Colaboración en tiempo real (salas con cifrado extremo a extremo, chat, medios cifrados, STOMP/WebSocket) y compartir libreta (enlace público, invitar editor).
- Folio Cloud: cuenta (JWT contra Spring), planes, tinta, copias en la nube, sincronización multidispositivo, perfil de ajustes, publicación web, facturación (Stripe y Microsoft Store), tarifa de estudiante, familia, exportar y borrar cuenta.
- Passkeys / WebAuthn, telemetría opcional, diagnóstico en línea (YouTrack).
- Organizaciones y equipos, consola de administración Staff, panel de telemetría Staff, tienda de extensiones `.folioapp`.
- Re-evaluar móvil al final.

**Hecha cuando.** Cada integración se decide por separado (ver abiertas); no hay un único criterio global.

**Riesgos.** Es mucho código de red con poca ganancia para el uso individual; algunas piezas dependen de plugins que no existen en Rust (passkeys, Microsoft Store, SMB de Windows); mantener compatibilidad con el backend mientras evoluciona.

---

## 5. Inventario de funciones de Folio actual → fase

Esta tabla es la comprobación de que no se pierde nada. "F" = fase.

| Área | Función | F |
|---|---|---|
| Vault | Formato v1 (tree.json, meta.json, blocks.jsonl) | 1 |
| Vault | Reparación de tree.json corrupto | 1 |
| Vault | Escritura atómica y mutex de persistencia | 1 |
| Vault | Protecciones anti-pérdida (vaciado, árbol vacío, restore) | 1 |
| Vault | Pantalla de recuperación (.bak, pre-migración, ZIP) | 1 |
| Vault | Migración desde formato v0 (`vault.bin`) | Se decide más adelante: solo si existen libretas v0 |
| Vault | Varias libretas y cambio de libreta | 1 |
| Vault | Índice de búsqueda | 1 |
| Vault | Adjuntos direccionados por contenido | 1 |
| Vault | Papelera 30 días | 1 |
| Vault | Historial de versiones y snapshots | 1 |
| Vault | Deshacer/rehacer por página | 1 |
| Vault | Bloques sincronizados (syncGroupId) | 1 |
| Vault | Retroenlaces | 1 |
| Seguridad | Cifrado de libreta y contraseña maestra | 1 |
| Seguridad | Desbloqueo rápido (DEK en almacén seguro) | 3 |
| Seguridad | Windows Hello | 3 |
| Seguridad | Passkeys | 7 |
| Seguridad | Bloqueo automático y pantalla de bloqueo | 3 |
| Seguridad | Limitador de intentos de desbloqueo | 3 |
| Editor | Bloque centinela final | 4 |
| Editor | Modo solo lectura | 4 |
| Editor | Párrafo y encabezados 1-3 | 4 |
| Editor | Listas con viñetas y numeradas | 4 |
| Editor | Tareas con casilla (todo) | 4 |
| Editor | Cita, callout, separador | 4 |
| Editor | Toggle | 4 |
| Editor | Código con resaltado | 4 |
| Editor | Formato en línea y barra flotante | 4 |
| Editor | Conversión de bloques con Delta de Quill | 1 |
| Editor | Menú `/` y acciones | 4 |
| Editor | Menciones `@` de páginas | 4 |
| Editor | Atajos de teclado del editor | 4 |
| Editor | Atajos Markdown al escribir | 4 |
| Editor | Selección múltiple de bloques | 4 |
| Editor | Arrastrar y soltar bloques | 4 |
| Editor | Duplicar bloques | 4 |
| Editor | Apariencia de bloque | 4 |
| Editor | Pegado inteligente de URL y Markdown | 4 |
| Editor | Selector de tipo de bloque | 4 |
| Editor | Esquema lateral (TOC) | 4 |
| Editor | Bloques de columnas | 4 |
| Editor | Página hija | 4 |
| Editor | Imagen (local, URL, redimensionar) | 4 |
| Editor | Vídeo y audio | 4 |
| Editor | Archivo adjunto | 4 |
| Editor | Marcador (bookmark) | 4 |
| Editor | Tabla | 4 |
| Editor | Base de datos | 4 |
| Editor | Kanban | 4 |
| Editor | Tareas enriquecidas (bloque task) | 4 |
| Editor | Ecuaciones LaTeX | 4 |
| Editor | Mermaid | 4 |
| Editor | PDF (visor) | 4 |
| Editor | Embeds web y YouTube | 4 |
| Editor | Lienzo infinito (canvas) | 4 |
| Editor | TOC y breadcrumb | 4 |
| Editor | Botón de plantilla | 4 |
| Editor | Bloque Drive y página Drive | 4 |
| Editor | Bloque Spotify y bloque multimedia del sistema | 7 |
| Editor | Pegado de imágenes y ficheros (portapapeles, arrastrar) | 4 |
| Tareas | Hub de tareas de la libreta | 4 |
| Tareas | Captura rápida de tarea | 4 |
| Tareas | Recordatorios y recurrencia | 4 |
| Tareas | Notificaciones nativas de escritorio | 3 |
| Reuniones | Captura micrófono y audio del sistema | 5 |
| Reuniones | Segmentación por voz | 5 |
| Reuniones | Whisper local | 5 |
| Reuniones | Transcripción en la nube | 5 |
| Reuniones | Diarización | 5 |
| Reuniones | Perfil de hardware | 5 |
| Reuniones | Sesión en segundo plano y barra activa | 5 |
| Reuniones | Asistente en vivo | 5 |
| Reuniones | Transcripción posterior | 5 |
| Reuniones | Marcadores y métricas | 5 |
| Reuniones | Historial global de reuniones | 5 |
| Reuniones | Preparación previa y disparo inteligente | 5 |
| Estructura | Barra lateral y árbol de páginas | 3 |
| Estructura | Pestañas de páginas | 3 |
| Estructura | Historial de navegación (botones 4/5) | 3 |
| Estructura | Búsqueda global | 3 |
| Estructura | Paleta de comandos | 3 |
| Estructura | Ajustes con búsqueda | 3 |
| Estructura | Atajos remapeables | 3 |
| Estructura | Atajos globales del sistema | 3 |
| Estructura | Bandeja del sistema | 3 |
| Estructura | Iniciar con el sistema | 3 |
| Estructura | Enlaces profundos `folio://` | 3 |
| Estructura | Modo zen y pantalla completa | 3 |
| Estructura | Onboarding | 3 |
| Estructura | Páginas iniciales de ayuda | 3 |
| Estructura | Home (inicio) básica | 3 |
| Estructura | Iconos de página y emojis | 3 |
| Estructura | Notas de versión | 3 |
| Estructura | Diagnóstico y log local | 3 |
| Estructura | Licencias de terceros | 3 |
| Estructura | Internacionalización (6 idiomas) | 3 |
| Estructura | Indicador de guardado y estado | 3 |
| Diseño | Tokens, tema claro/oscuro/OLED | 2 |
| Diseño | Color de acento | 2 |
| Diseño | Escala de interfaz | 2 |
| Diseño | Iconos personalizados e Iconify | 2 |
| Diseño | Paquetes visuales (.foliopack) | 6 |
| Diseño | Editor visual en vivo y motor de layout | Se decide más adelante: no se sabe si tiene sentido con un sistema de diseño propio |
| Diseño | Catálogo de widgets y rejilla de Home | 6 |
| Importar/Exportar | Importar Markdown y HTML | 6 |
| Importar/Exportar | Importar Notion | 6 |
| Importar/Exportar | Importar PDF con anotaciones | 6 |
| Importar/Exportar | Exportar MD, HTML, TXT, PDF | 6 |
| Plantillas | Galería y plantillas de página | 6 |
| Plantillas | Plantillas de comunidad | 7 |
| Historial | Interfaz de historial y diff | 6 |
| Conocimiento | Vista de grafo | 6 |
| Conocimiento | Comentarios y ACL de página | 6 |
| IA | Chat Quill, modos y tool calling | 6 |
| IA | Proveedores locales y BYOK | 6 |
| IA | Modo Plan, hilos y contexto `@` | 6 |
| IA | Generación de imágenes | 6 |
| IA | Workflows y memoria de libreta | 6 |
| IA | Inspector y explorador de capacidades | 6 |
| IA | Servidor MCP local | 6 |
| IA | IA en la nube (tinta) | 7 |
| Sync y copias | Sync P2P por red local | 6 |
| Sync y copias | Resolución de conflictos de sync | 6 |
| Sync y copias | Copias ZIP y exportación manual | 6 |
| Sync y copias | Copia programada a carpeta, SMB y WebDAV | 6 |
| Sync y copias | Perfil de ajustes en la nube | 7 |
| Sync y copias | Copias y sync por Folio Cloud | 7 |
| Distribución | Instalador Windows y MSIX | 6 |
| Distribución | Actualizador integrado | 6 |
| Integraciones | Jira, YouTrack, Trello | 7 |
| Integraciones | GitHub, GitLab | 7 |
| Integraciones | Slack, Teams, Discord | 7 |
| Integraciones | Spotify, YouTube Music, media del sistema | 7 |
| Integraciones | Calendario, tiempo (weather), RSS | 7 |
| Integraciones | Puente HTTP local y Run2Doc | 7 |
| Integraciones | Gestión de aplicaciones aprobadas | 7 |
| Colaboración | Salas en tiempo real y chat | 7 |
| Colaboración | Medios cifrados de sala | 7 |
| Colaboración | Compartir libreta (enlace, editor) | 7 |
| Cloud | Cuenta, planes y tinta | 7 |
| Cloud | Facturación (Stripe, Microsoft Store) | 7 |
| Cloud | Tarifa de estudiante y familia | 7 |
| Cloud | Publicación web de páginas | 7 |
| Cloud | Exportar y borrar cuenta | 7 |
| Cloud | Telemetría opcional | 7 |
| Cloud | Diagnóstico en línea (YouTrack) | 7 |
| Plataforma | Organizaciones y equipos | 7 |
| Plataforma | Consola de administración Staff | 7 |
| Plataforma | Panel de telemetría Staff | 7 |
| Plataforma | Tienda de extensiones `.folioapp` | 7 |
| Plataforma | Cliente web (PWA) | Se decide más adelante: la web no entra en el alcance de escritorio |
| Plataforma | Móvil (Android, iOS) | 7 (re-evaluación) |
| Backend | Backend Spring Boot (repo aparte) | No se migra: la app nueva es cliente (decisión inferida) |

---

## 6. Riesgos principales

- **El editor de texto enriquecido hay que construirlo a mano en GPUI.** Cursor, selección entre bloques, IME, portapapeles y deshacer. Es lo más caro y lo que más puede torcer el plan (se prueba pronto, en la fase 0).
- **Accesibilidad.** No he encontrado una historia oficial de accesibilidad en GPUI. Hay que averiguarlo antes de dar la interfaz por buena.
- **Componentes sin equivalente conocido.** PDF, vídeo, embeds web, LaTeX y Mermaid: sin verificar que existan soluciones listas para GPUI. Puede acabar siendo trabajo propio o una vista web nativa incrustada.
- **Calidad de transcripción.** Depende también del tamaño del modelo y del hardware, no solo del idioma. La sonda de la fase 0 existe para medirlo antes de comprometerse.
- **Escala.** La app Flutter son unas 235.000 líneas de Dart escritas a mano en 810 ficheros, con 255 ficheros de tests. Reescribirlo todo es un proyecto largo; por eso el orden de las fases y el criterio "hecho cuando" de cada una.
- **Pérdida de datos.** Es el riesgo que más duele: el cifrado, el guardado atómico y las protecciones anti-vaciado se aprendieron en Flutter a base de incidentes reales (contaminación cruzada entre libretas, vaciados por sync). Hay que portar esas lecciones, no solo el formato, y reutilizar los casos de prueba equivalentes.
- **Dependencias de plataforma sin equivalente en Rust garantizado.** Passkeys, SMB, Microsoft Store, bandeja, hotkeys globales, notificaciones: hay que verificarlas una por una (sin verificar).
- **Mantener dos apps.** Mientras Flutter siga siendo la app de uso diario, cualquier cambio de formato en una obliga a tocar la otra.

---

## 7. Decisiones abiertas

- **Motor de historial de libretas:** Git (compatible con el formato actual) u operaciones/CRDT. Se decide en la fase 1; hasta entonces, Git y formato compatible.
- **Conversión de bloques con `richTextDeltaJson`:** cómo y cuándo se convierte a Markdown en línea, y qué se hace con el formato que Markdown no puede expresar (por ejemplo color de texto en línea).
- **Biblioteca de componentes de GPUI:** si se usa alguna o se hacen los componentes desde cero (fase 2).
- **Cuándo vuelve el móvil:** no antes de la fase 7.
- **Orden de las integraciones** de la fase 7.
- **Formato de internacionalización en Rust** para las cadenas de los ARB existentes (fase 3).
- **Libretas v0 (`vault.bin`):** si se soporta su migración o solo el formato v1.
- **Editor visual en vivo, paquetes visuales y widgets de Home:** si se mantienen tal cual, se rediseñan o se descartan una vez exista el sistema de diseño propio.
- **Cliente web:** si habrá algún día un cliente web de Folio.
