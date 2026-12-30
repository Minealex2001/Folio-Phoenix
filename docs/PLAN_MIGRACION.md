# Plan de migración de Folio a Rust

Fecha: 2026-12-09.

Este documento es el plan para reescribir la app Folio (hoy en Flutter) en Rust. Está pensado para quien la desarrolla en solitario: se lee en cinco minutos y después se usa como lista de comprobación.

Nombres: el producto sigue llamándose **Folio**. **Octavo** es solo el nombre de la carpeta (`E:\Repositories\Folio\Octavo`) y el nombre en clave de la reescritura. La app Flutter vive en `E:\Repositories\Folio\FolioApp` y no se toca mientras tanto.

Qué hay detrás de este plan: el inventario completo de funciones de la app actual (sacado de `FolioApp\docs\FEATURES.md`, el README, `ARCHITECTURE.md`, `performance_baseline.md`, el `pubspec.yaml` y los listados de `lib\features`, `lib\services` y el editor). Todas las funciones del inventario están asignadas a una fase (sección 5). Lo que no se hace pronto no se olvida: se pospone con motivo.

---

## 2. Dónde estamos

Estado a 2026-12-09, noche. Commits: `735864a` (prototipo y núcleo) y `bb8bd2e` (almacén SQLite, edición real, gestión de páginas). Tests del workspace: 132 pasan.

### Fase 0. Prototipo de validación

| Elemento | Estado |
|---|---|
| Workspace de Cargo | Hecho. Crates: `folio-core`, `folio-store`, `folio-app`; `folio-audio` en `crates/audio`, todavía fuera del workspace |
| Ventana GPUI con una libreta real y una página enorme | Hecho y verificado con la libreta de estrés (página de 10.000 bloques) |
| Edición básica de párrafo | Hecho. Sin probar en ventana real: IME (japonés, chino) y atajos con Ctrl |
| Sonda de transcripción Whisper en vivo | Hecha (2026-12-10). `crates/audio` (`folio-audio`), fuera del workspace. Funciona en CPU y en GPU con Vulkan; resultados abajo y en `crates/audio/ESTADO.md` |

Para cerrar la fase 0 falta: una pasada manual del autor por la app. El primer fotograma de la página de 10.000 bloques mejoró (de 48 ms a unos 19 ms en desarrollo) sin llegar al objetivo de 12 ms; en compilación de publicación el subagente midió menos de 1 ms.

Respuesta a la pregunta de la fase 0: para editor y almacenamiento, GPUI y Rust sirven. La página de 10.000 bloques se abre y se edita, y guardar un bloque cuesta en torno a 1 ms.

### Trabajo adelantado de otras fases

| Fase | Hecho | Falta |
|---|---|---|
| 1. Núcleo | Lectura y escritura del formato v1 con fidelidad byte a byte; reparación de `tree.json`; almacén SQLite nativo con importación y exportación v1; búsqueda FTS5; registro de operaciones | Historial de versiones sobre el registro, cifrado, adjuntos |
| 2. Sistema de diseño | Nada: el tema actual es provisional. Referencias visuales recogidas (ver fase 2) | Todo |
| 3. Estructura de la app | Barra lateral virtualizada con crear, renombrar y mandar a la papelera; búsqueda con Ctrl+K; carpeta de datos propia; arranque con la última libreta | Pestañas, paleta de comandos, ajustes, bandeja, atajos globales, bloqueo, i18n, Inicio |
| 4. Editor, tanda 1 | Cursor donde se hace clic, selección, partir y unir bloques, formato en vivo con marcadores atenuados, atajos Markdown, sangrado, deshacer y rehacer, guardado por bloque en segundo plano | Menú `/`, menciones de página, arrastrar bloques, selección múltiple entre bloques, apariencia de bloque, bloques de código editables |
| 4. Editor, tandas 2 y 3 | Los bloques especiales se muestran como tarjeta con el nombre del tipo | Todo, incluidas las tablas en formato antiguo de texto con barras |
| 5. Notas de reunión | Solo la sonda de la fase 0 | Todo |
| 6 y 7 | Sin empezar | Todo |

### Cifras verificadas

- Fidelidad v1: las 10.766 líneas de bloques y los 1.162 `meta.json` de las libretas reales se leen y se reescriben idénticos byte a byte. Importar a SQLite y exportar de vuelta también es idéntico en las libretas reales pequeñas.
- Libreta de estrés (generada con `tools/gen_stress_vault.py`: 1.200 páginas, 51.454 bloques, 33 tipos de bloque): importación a SQLite en 667 ms; árbol en 3,9 ms; página de 10.000 bloques cargada en 37 ms.
- Cifras del subagente, sin verificar aparte: escritura de una edición con mediana de 1,1 ms; coste por fotograma al hacer scroll de 1,4 a 1,6 ms de CPU; en una libreta sintética de 200.000 bloques, abrir 20 ms (338 ms en v1) y buscar ~0,4 ms (~300 ms en v1), con 2,3 veces más tamaño en disco.

### Resultados de la sonda de transcripción (2026-12-10)

Medido en este PC (Ryzen 7 9700X, RTX 5080) con voz sintética limpia, una ejecución por fila; en reuniones reales el error será mayor. Cifras del subagente, leídas de sus ficheros de resultados.

| Configuración | Error es | Error en | Retraso del texto |
|---|---|---|---|
| GPU (Vulkan), `large-v3-turbo` | 1,9 % | 1,3 % | 0,6 s |
| CPU, `small` cuantizado (q5_1) | 2,8 % | 1,0 % | 2,7 s |
| CPU, `base` | 4,1 % | sin dato | 1,1 s |

- **Decisión:** GPU con `large-v3-turbo` por defecto, y `small` cuantizado en CPU como alternativa automática (ya implementada). `medium` y `large-v3-turbo` no siguen el tiempo real en CPU.
- **El método de corte importa tanto como el modelo:** corte por silencios (VAD) con solape y contexto frente a trozos fijos de 10 s baja el error en inglés del 13-16 % al 1 %, y en español del 7-13 % al 3 %.
- **Interfaz:** en CPU con 7 hilos el hilo de interfaz simulado se retrasa 25-62 ms; con 4 hilos, 3,5 ms; en GPU, 1 ms. Hay que limitar hilos y prioridad en CPU.
- **Pendiente:** captura del audio del sistema con sonido real, Metal en macOS, Vulkan en gráficas AMD e Intel, vocabulario propio para nombres y términos, diarización, sustituir el VAD basado en ONNX Runtime (arrastra DirectML), y la compilación con Vulkan dentro del repo (hoy necesita una carpeta corta, `E:/fvk`, por el límite de longitud de rutas).


### Bugs y pendientes abiertos

En arreglo ahora mismo:

- Primer fotograma lento en páginas enormes.
- Barra de scroll imprecisa hasta que se miden las filas, y anclaje de la vista al redimensionar.
- Salto de scroll de unos 60 px al escribir, visto una vez y no reproducido.
- Renumeración de la página entera tras muchas inserciones en el mismo punto.
- Identificadores de bloque duplicados o vacíos heredados del formato v1.

Hallados en la app Flutter, fuera del alcance de la reescritura salvo tolerarlos: `tree.json` inflado (cada página listada bajo muchos padres, crecimiento cuadrático; presente en las tres libretas reales) y `FEATURES.md` con marcadores de conflicto de Git sin resolver.

### Cómo ejecutar

Desde PowerShell en la raíz del repositorio, siempre con `./x.ps1` en lugar de `cargo`:

- Compilar: `./x.ps1 build -p folio-app`
- Tests: `./x.ps1 test --workspace`
- Abrir la última libreta en su página más grande: `target/debug/folio.exe --open-largest`
- Importar una libreta antigua por nombre: `target/debug/folio.exe --import-name "<nombre>"`
- Regenerar la libreta de estrés: `python tools/gen_stress_vault.py`

La app nueva guarda sus libretas en `%LOCALAPPDATA%/FolioDev/notebooks` y nunca escribe en la carpeta de la app Flutter.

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

- **Libretas v0 (`vault.bin`) fuera de alcance (decidido el 2026-12-09).** La app nueva solo importa el formato v1. Quien tenga una libreta v0 la migra primero a v1 abriéndola con la app Flutter. Al encontrar una libreta v0, la app nueva debe decirlo con claridad en lugar de fallar o ignorarla.

- **Integración nativa con cada sistema operativo (decidido el 2026-12-09).** La app nueva debe usar las capacidades propias de cada sistema en lugar de reimplementarlas o conformarse con el mínimo común. Se organiza en un crate `folio-platform` con una interfaz por capacidad y una implementación por sistema (Windows primero), de modo que el resto de la app no contenga código específico de plataforma. Detalle en la sección "Integración nativa por sistema" de la fase 3.

---

- **Cifrado opcional por libreta (2026-12-10).** Decisión del autor: se cifra la base entera, pero solo si el usuario quiere, igual que en el Folio anterior, donde cada libreta podía llevar contraseña o no. Una libreta sin contraseña sigue siendo un SQLite normal, sin coste. Una libreta con contraseña se cifra completa en reposo, adjuntos incluidos. La contraseña no cifra los datos directamente: protege una clave de datos, para poder cambiar la contraseña sin recifrar y para que Windows Hello o el Secure Enclave puedan desbloquear la misma clave más adelante.

- **Decisiones del autor del 2026-12-10** (referencia de comportamiento del Folio anterior en `docs/referencia/`):
  1. Con contraseña se cifra todo: base y adjuntos.
  2. Al crear una libreta el valor por defecto es cifrada; el usuario lo elige en el onboarding de creación.
  3. Se puede quitar la contraseña después, avisando con claridad de la consecuencia (todo queda legible en disco).
  4. Bloqueo por inactividad de 1 a 60 minutos, 15 por defecto, y se añade «Nunca».
  5. Clave de recuperación imprimible como PDF con buen diseño.
  6. Inicio es sección de la navegación, con ajuste «Abrir al inicio».
  7. Captura rápida a «Bandeja de entrada» con reconocimiento de fechas y `Ctrl+Shift+T`; el Kanban hay que recuperarlo.
  8. «Tareas de hoy» usa la ventana de 14 días del Folio anterior.
  9. Rejilla de widgets configurable: fase posterior.
  10. Versiones cada 10 minutos de edición y al cerrar.
  11. Comparación de versiones contra la página actual y contra la versión anterior.
  12. Borrar una versión es borrado real con confirmación.
  13. Papelera de libretas a 30 días: se añade al plan.
  14. Se mantiene pegar y soltar imágenes en el editor.
  15. Se mantienen los adjuntos identificados por contenido.
  16. Modelo de Whisper elegido automáticamente (turbo con GPU, small sin ella), con opción de cambiarlo.
  17. Barra de reunión activa en la barra de pestañas, y además un popup (ventana flotante) de reunión.
  18. Pestañas con «+», menú contextual y reordenar.
  19. Tienda de extensiones (`.folioapp`): fuera del plan por ahora; volverá en el futuro. Preparado desde el 2026-12-14 (issue #23): registro de puntos de extensión en `folio_core::extensions`, ver `docs/EXTENSIONES.md`.
  20. Panel de telemetría de staff: fuera del plan.
  21. Atajo de marcador en reuniones (`Ctrl+Shift+B`): se implementa de verdad en la fase de reuniones.
  22. Relé de sincronización: fuera hasta decidir la sincronización.
  23. Widgets de RSS y libros, y calendario externo: se mantienen en el plan como funciones a construir (en el Folio anterior eran maquetas).
  24. Memoria de Quill con extracción automática de hechos. La visión del autor: Quill es un agente 24/7 al que se le puede preguntar cualquier cosa de la libreta y lo sabe.
  25. Pantallas de recuperación ante corrupción: más adelante, rediseñadas para el almacenamiento nuevo.
  26. Chat de sala y lo descrito con Firebase: fuera hasta la fase de colaboración.
  27. Imágenes por URL: el usuario elige (ajuste para descargarlas automáticamente o no; sin descarga se muestra el marcador con opción de cargar esa imagen).
  28. Arrastrar un bloque mueve también lo que cuelga de él.
  29. Siguiente tanda del editor: edición de bloques de código, `Ctrl+D`, pegado inteligente de URLs y menciones con `@`.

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

**Estado (2026-12-10).** Mockup de la interfaz validado por el autor (`crates/ui/mockup/Main.dc.html`). Crate `folio-ui` creado: tokens para oscuro y claro con acento configurable, 115 iconos de Lucide, y cinco módulos de componentes (primitivos, navegación, superficies, paneles y capas, datos y multimedia) con galería. En curso: unificación, ventana completa de ejemplo y sistema de movimiento.

**Requisito del autor: las animaciones son importantes.** No son un pulido final: cada componente y pantalla se entrega con su movimiento (entrada y salida, cambios de estado, selección), con duraciones y curvas definidas en los tokens y respetando la preferencia de reducir movimiento.

**Sitio fijo en la ventana para lo que está siempre en marcha:** reproductor (pie de la barra lateral), reunión en curso (barra de pestañas), presencia y compartir, cuenta y tinta, sincronización y avisos (barra de estado), integraciones (pestaña «Apps» del panel derecho).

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

#### Integración nativa por sistema

Principio: cada capacidad usa la API propia del sistema. Lo marcado "sin verificar" depende de lo que GPUI 0.3 exponga o de bindings que hay que comprobar.

| Capacidad | Windows | macOS | Linux |
|---|---|---|---|
| Ventana y aspecto | Barra de título integrada, fondo Mica/acrílico, Snap Layouts, color de acento y modo claro/oscuro del sistema | Barra de título unificada, vibrancy, pantalla completa nativa | Decoraciones del compositor, tema claro/oscuro por portal |
| Menús | Menús contextuales propios | Barra de menús del sistema y menú del Dock | Menú de aplicación si el escritorio lo ofrece |
| Notificaciones | Toasts con acciones y centro de actividades | Centro de notificaciones con acciones | Notificaciones por D-Bus |
| Barra de tareas / Dock | Jump Lists (páginas recientes, nueva nota), progreso y distintivo en el icono | Distintivo y menú del Dock | Acciones en el `.desktop` |
| Bandeja y arranque | Icono de bandeja, iniciar con Windows | Icono en la barra de menús, ítem de inicio de sesión | StatusNotifierItem, autostart XDG |
| Atajos globales | RegisterHotKey | Atajos globales del sistema | Portal de atajos globales |
| Desbloqueo y secretos | Windows Hello; claves en el Administrador de credenciales / DPAPI | Touch ID; claves en el Llavero | Secret Service (libsecret) |
| Passkeys | API WebAuthn de Windows | AuthenticationServices | Sin verificar |
| Búsqueda del sistema | Indexador de Windows Search (sin verificar) | Core Spotlight | Sin verificar |
| Compartir y abrir | Contrato de compartir, asociación de archivos, protocolo `folio://`, "Abrir con" | Menú Compartir, Servicios, Quick Look, protocolo `folio://` | Portales de archivos, manejador de `folio://` |
| Audio (notas de reunión) | WASAPI con captura de bucle del sistema | ScreenCaptureKit / Core Audio para audio del sistema | PipeWire |
| Controles multimedia | System Media Transport Controls | Now Playing | MPRIS |
| Texto | IME y corrector del sistema | Servicios de texto, dictado y corrector del sistema | IBus/Fcitx |
| Accesibilidad | UI Automation | VoiceOver | AT-SPI |
| Automatización | Sin verificar | Atajos (App Intents) | Sin verificar |
| Distribución | MSIX / Microsoft Store e instalador | `.app` firmada y notarizada | Flatpak / AppImage |

Orden: Windows completo antes de empezar macOS y Linux. Dentro de Windows, primero lo que cambia el uso diario (ventana y aspecto, notificaciones, Jump Lists, Windows Hello, protocolo `folio://`, bandeja y atajos globales).

#### Funciones del sistema poco usadas por apps de notas (decidido el 2026-12-09)

El autor ha aceptado todas las de Windows y macOS de la investigación (`docs/INVESTIGACION_FUNCIONES_SO.md`). Linux queda fuera por ahora. Reparto por fases:

| Función | Sistema | Fase | Notas |
|---|---|---|---|
| Reinicio y recuperación gestionados por el sistema (Restart Manager) | Windows | 3 | Restaurar pestañas y borradores tras cuelgue o actualización |
| Modo eficiencia (EcoQoS) para trabajo en segundo plano | Windows | 3 | Infraestructura en `folio-platform`; la usan indexado (fase 1) y transcripción (fase 5) |
| Windows Hello con passkey que deriva la clave de la libreta (PRF) | Windows | 3 | Depende del cifrado de la fase 1. Requiere Windows 11 24H2 actualizado; mantener contraseña como alternativa |
| Claves en el Secure Enclave con Touch ID | macOS | 3 | Equivalente al anterior |
| Corrector ortográfico del sistema | Windows | 4, tanda 1 | Subrayado y sugerencias en el editor |
| Excluir lo copiado del historial y del portapapeles en la nube | Windows | 4, tanda 1 | Activado por defecto en libretas cifradas |
| OCR del sistema en imágenes pegadas | Windows | 4, tanda 2 | Motor clásico en cualquier PC; el acelerado por NPU como mejora opcional. El texto reconocido se guarda en la libreta y entra en la búsqueda |
| OCR con Vision | macOS | 4, tanda 2 | Equivalente al anterior |
| Captura de audio por proceso | Windows | 5 | Grabar solo la app de la reunión |
| Captura de audio por proceso (Core Audio taps / ScreenCaptureKit) | macOS | 5 | Equivalente al anterior |
| Transcripción del sistema (SpeechAnalyzer) | macOS | 5 | Motor alternativo a Whisper en macOS; necesita módulo en Swift |
| Identidad de paquete (paquete disperso firmado) | Windows | 6 | Habilitador de las tres filas siguientes. Exige certificado de firma de confianza, que tiene coste |
| Modelo de lenguaje local de Windows | Windows | 6 | Motor opcional del asistente, con detección de capacidad. Solo equipos con NPU; el modelo cambia en enero de 2027 |
| Acciones de app | Windows | 6 | "Crear nota", "añadir tarea" |
| Widgets del tablero | Windows | 6 | Tareas de hoy y próxima reunión; junto con la pantalla de Inicio |
| Modelo de lenguaje de Apple (Foundation Models) | macOS | 6 | Motor opcional del asistente; módulo en Swift |
| Calendario del sistema (EventKit, almacén de citas, Evolution Data Server) | macOS, Windows, Linux | 6 | Hecho en solo lectura (2026-12-14, `cloud/calendario-sistema`, `docs/CALENDARIO_SISTEMA.md`); recordatorios y escritura, no |
| Spotlight y Quick Look | macOS | 6 | Opción por libreta; desactivado en libretas cifradas |
| Acciones para Atajos y Siri (App Intents) | macOS | 6 | Módulo en Swift |

Reglas comunes:

- Todo lo que saque contenido en claro fuera de la libreta (índices del sistema, vistas previas, widgets con texto, portapapeles en la nube) es una opción explícita por libreta y está desactivado en las cifradas.
- Windows se completa antes de empezar macOS. Dentro de cada fase, las filas de macOS se hacen en una ronda posterior, cuando haya un Mac para compilar y probar; hasta entonces quedan sin verificar.
- Las funciones que dependen de hardware o de versión del sistema se detectan en tiempo de ejecución y la app funciona igual sin ellas.
- Antes de implementar cada fila hay que reconfirmar la API en la documentación oficial: buena parte de la investigación, sobre todo macOS y las API clásicas de Windows, no se contrastó en esa sesión.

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

**Worker en Linux: sherpa-onnx compartido (2026-12-16).** En Linux el worker abortaba al transcribir (`free(): invalid
pointer` dentro de `whisper_tokenize`, también con los hablantes apagados y desde antes de la diarización). Causa: las
bibliotecas estáticas precompiladas de sherpa-onnx están hechas con GCC 11 y el ABI antiguo de `std::string`
(`_GLIBCXX_USE_CXX11_ABI=0`); enlazadas en el worker, sus copias de `std::__detail::_Scanner<char>` (mismo nombre en los
dos ABI) sustituían a las de whisper.cpp (GCC del sistema, ABI nuevo). Arreglo: en Linux sherpa-onnx va como bibliotecas
compartidas (`libsherpa-onnx-c-api.so`, `libonnxruntime.so`, junto al worker con run path `$ORIGIN`; solo exportan la API C).
El AppImage y `tools/linux/install.sh` las copian; la CI (`worker-linux`) falla si vuelve a entrar código del ABI antiguo.
Prueba de principio a fin con voces sintéticas (Piper): `tools/linux/worker-e2e.sh`. macOS sigue estático: libc++ tiene un
solo ABI de cadenas, así que este choque no se da allí (las copias repetidas de plantillas se funden igual, pero con la misma
disposición); sin probar en un Mac.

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

**Repaso del 2026-12-14 (bloque 1, pedido por el dueño: «está bastante simple»).**
- Silenciar el micrófono y el audio del sistema por separado mientras se graba, desde la tira de la página, la
  barra de la tira de pestañas y la ventana flotante (también plegada). El reloj sigue y lo silenciado se graba
  como silencio, así que la línea de tiempo no se descoloca. En el motor: `Command::Mute`, protocolo 4
  (`crates/meeting/src/{proto,session,worker}.rs`); un motor con protocolo anterior avisa de que no puede y
  sigue grabando. «Silenciar altavoces» se interpretó como dejar de grabar el audio del sistema: Folio no
  toca el volumen del equipo.
- «En pausa» visible en la tira, la barra, la cabecera de la transcripción, la lista y la ventana flotante.
- Al marcar, un aviso con el tipo para cambiarlo durante unos segundos (aviso con fila extra:
  `Toast::below`, `toasts::toast_with`); en la ventana flotante, un selector en su sitio.
- Reunión terminada: cambiar el nombre (cabecera y menú «⋯» de la lista; se sincroniza con el título de la
  página en los dos sentidos cuando se llamaban igual), añadir marcadores en la posición del reproductor o
  de la línea elegida, cambiarles el tipo, escribirles una nota y quitarlos.
- Borrar la reunión o solo su audio, con confirmación: si la reunión es toda la página, la página va a la
  papelera; si la página tiene más contenido, se guarda antes una versión en su historial y solo se quita
  el bloque.
- Sin probar: silenciar con dispositivos reales y el motor real (solo con fuentes de fichero en las
  pruebas del motor), borrar solo el audio en la app, macOS y Linux (solo compila), el atajo Ctrl+Shift+B.
  El diario del motor guardaba el tipo original del marcador; se arregló en el bloque 2.

**Repaso del 2026-12-14 (bloques 2 y 3: «Hazlos todos»).**
- Durante la reunión (`meeting_live.rs`, avisos en la página, la barra y la ventana flotante):
  - «Estás hablando con el micrófono silenciado», con «Activar micrófono». El motor manda `Level.muted_mic`
    (protocolo 5).
  - «No llega audio del sistema» tras 30 s de grabación sin señal. Se mide en tiempo de grabación, no
    contando eventos de nivel.
  - Notas con la hora: en la página y en la ventana flotante. Son marcadores de tipo nota con texto
    (`Bookmark.label`).
  - Disco casi lleno y «más de 2 horas grabando»: ya existían (tarjeta del motor en la página y aviso
    emergente), pero no se veían en la barra ni en la ventana flotante, que es donde mira quien está en la
    llamada. Ahora son avisos de la grabación como los demás; plegada, la ventana flotante enseña su icono
    y al pulsarlo se despliega. Los iconos de la píldora plegada salieron de la zona de arrastre, que se
    quedaba con el clic.
- Después:
  - Corregir la transcripción: lápiz al pasar por una línea; editar el texto, cambiar quién lo dijo
    (hablantes propios, asistentes del evento o «Nuevo: Hablante N») o borrar la línea
    (`meeting::edit_segment`).
  - Saltar silencios al reproducir (`meeting::speech_spans`, `skip_silence`; preferencia `skipSilence`).
  - Las coincidencias de la búsqueda se marcan sobre la barra de la transcripción.
  - Recortar el audio: «⋯ › Recortar el audio…» abre una franja sobre el reproductor con «Desde» y
    «Hasta» («Aquí» toma la posición de reproducción), sombrea lo que se quita y avisa de que no se puede
    deshacer. La parte que queda es un adjunto nuevo; las frases, los marcadores y la duración se desplazan
    (`meeting::trim_recording`) y el adjunto anterior se suelta. `meeting_audio.rs` lo copia por trozos,
    sin cargarlo entero en memoria.
  - Exportar › «Guardar el audio (WAV)…»: copia el audio a donde elija el usuario. En una libreta cifrada
    sale descifrado, porque es lo que se pide.
  - Asistentes del evento como nombres de hablante: `ItemData.attendees` desde ICS (`ATTENDEE` con CN o
    correo; sin salas ni recursos), Microsoft Graph y el calendario del sistema (Windows `Invitees`, macOS
    `EKParticipant`, Linux por ICS); `cal_meet::attendees`.
- Arreglos:
  - El audio de una libreta cifrada se reproduce con un lector que descifra por trozos y permite saltar
    (`crypto::SeekDecryptReader`, `Store::open_attachment_seekable`); ya no se descifra entero en memoria.
  - El diario del motor guarda los cambios de tipo y las notas de los marcadores (`Command::Marks`).
  - «Ver» de la píldora de procesado desde Inicio: comprobado que abre la reunión.
  - Tema claro y «Reducir movimiento» repasados en lo nuevo.
- Campos de texto de varias líneas (petición del dueño): `TextField::wrap()` reparte el texto en líneas
  y crece; `multiline()` además hace que Intro abra una línea nueva y Ctrl+Intro (Cmd en macOS) guarde.
  Se usan en reuniones (título, frase, marcador, nota), la ficha de evento (título y ubicación reparten;
  notas multilínea), el compositor del calendario, la hoja de tarea, la base de datos y el botón de
  plantilla.
- Sin probar:
  - Todo con el motor real y dispositivos reales.
  - Recortar y exportar el audio de una libreta cifrada desde la app (solo pruebas del almacén).
  - Asistentes de una cuenta de Microsoft real y del calendario de Windows real.
  - macOS: asistentes de EventKit «solo compila» (CI).
  - El selector de fichero nativo de la exportación (probado con `FOLIO_DEBUG_SAVE_DIR`).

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
  - Hecho (2026-12-10, rama `backups`): copia completa `.foliobackup` (ZIP sin comprimir: `notebook.db` hecha con `sqlcipher_export` en una transacción de lectura, `notebook.keys` y adjuntos tal cual, `manifest.json` con SHA-256), comprobada al escribirla; automáticas por libreta (por defecto cada día si hubo cambios y al cerrar o bloquear; se guardan 10; `Documentos/Folio/Copias de seguridad`); restaurar siempre como libreta nueva; papelera de libretas de 30 días; `.foliobackup` asociado a Folio en Windows (HKCU). Falta: incremental, WebDAV, exportación de emergencia; asociación en macOS (Info.plist) y Linux (.desktop + shared-mime-info), que van en el paquete.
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
| Vault | Migración desde formato v0 (`vault.bin`) | Descartada: se migra antes a v1 con la app Flutter |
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
| Importar/Exportar | Importar OneNote (nuevo, no estaba en la app antigua) | Hecho el 2026-12-19 |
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
- **Editor visual en vivo, paquetes visuales y widgets de Home:** si se mantienen tal cual, se rediseñan o se descartan una vez exista el sistema de diseño propio.
- **Cliente web:** si habrá algún día un cliente web de Folio.
- **Web, Android e iOS** (2026-12-20): maquetas (`crates/ui/mockup/web/`, `crates/ui/mockup/movil/`) y plan en
  `docs/PLAN_WEB_MOVIL.md`, pendientes de que el dueño decida. Propuesta: sincronización primero; web con GPUI en el
  navegador si la prueba sale bien; móvil con interfaz nativa sobre el núcleo de Rust.
- **Folio Cloud** (2026-12-20): plan en `docs/PLAN_FOLIO_CLOUD.md` e investigación de pagos en `docs/INVESTIGACION_PAGOS.md`.
  Decidido por el dueño el mismo día (lista al principio del plan): servidor nuevo en Rust en `api.folio.com.es`, CRDT
  también para la estructura, correo + passkey sin QR, todo de extremo a extremo (también sin contraseña), planes Personal/Estudiante/Familiar/Teams, sin pagos en el móvil,
  autoalojable (empresas con licencia). Fases C0–C10, con la base de la issue #59 primero; preguntas abiertas al final.

## Decisiones del 2026-12-10 (tarde): Kanban y vista de grafo

Mockup aprobado: `crates/ui/mockup/kanban/index.html`.

- **Kanban**: es un bloque dentro de la página, con botón «Pantalla completa» (no sustituye a la página como en la app antigua).
  - **«Ocupar toda la página»** (dueño, 2026-12-19): en el menú del bloque de Kanban, Lienzo, Drive y Base de datos, un
    interruptor que lo guarda en el bloque (`fullPage: true`) y hace que, al abrir la página, el bloque la ocupe entera,
    como en la app antigua (`full_page.rs`). Usa la misma vista que «Pantalla completa»: «Volver a la página» enseña la
    página hasta que se vuelva a abrir. Apagado por defecto, también en lo importado de la app antigua.
- **Columnas**: un tablero nace con las tres habituales (por hacer, en progreso, hecho) y el usuario puede añadir, quitar, renombrar y personalizar columnas. Vale también para el tablero de la pantalla de Tareas.
- **Límite de trabajo en curso**: solo avisa, no impide soltar la tarjeta.
- **Agrupar por etiqueta**: una tarjeta con varias etiquetas aparece en la columna de cada una.
- **Grafo general**: muestra todo por defecto, carpetas y páginas (jerarquía encendida). El grafo local de una página empieza sin jerarquía.
- **Clic en un nodo**: abre la página en vista previa, con opción de pasarla a pantalla completa.
- Enlaces en el editor: mientras se escribe se ven como enlace; su Markdown solo se abre con el cursor dentro. Igual para las menciones de página.

## Decisiones del 2026-12-10 (noche): calendario y reuniones

- Mockups aprobados: `crates/ui/mockup/calendario/` y `crates/ui/mockup/reuniones/`, con las recomendaciones propuestas (lista de calendarios dentro de la pantalla; eventos propios en un almacén dedicado exportable a .ics; arrastrar una reunión mueve la fecha de su página; libreta bloqueada muestra "Ocupado" sin títulos; semana en lunes; la reunión es una página propia con bloque para incrustarla; aviso de consentimiento como línea; sin aprender voces; audio conservado siempre por defecto; ventana flotante automática y plegada, con ajuste).
- Primera versión del calendario: suscripciones ICS por URL, solo lectura.
- **Requisito de futuro del dueño**: calendario y reuniones tendrán conexiones a Outlook, Jira y similares. Por eso las fuentes externas se construyen detrás de una interfaz de proveedor (ICS es el primero): cada proveedor aporta eventos o tareas con su identificador externo, si son editables y su estado de sincronización, y nada en la pantalla ni en el almacén puede dar por hecho que la fuente es ICS. Las reuniones guardan el identificador del evento externo del que nacen.
- Entregado hoy en master: tipos de bloque nuevos, vista de grafo, enlaces plegados al editar, captura rápida con fechas en lenguaje natural y Ctrl+Shift+T.

## Estado al 2026-12-10 (cierre del día)

- Entregado en master además de lo anterior: Kanban (bloque con pantalla completa, hoja de tarea con descripción y subtareas; las tareas ya no se ven debajo del tablero), calendario con suscripciones ICS detrás de la interfaz de proveedor, y reuniones con motor de audio real (captura de micrófono y sistema, transcripción local con Whisper en un proceso aparte).
- Arreglos de calidad de Reuniones tras la revisión del dueño: selector real de micrófono, salida e idioma (en la hoja y en Ajustes), Ajustes con scroll, la hoja de nueva reunión bloquea el fondo, ventana flotante rehecha.
- Pendiente inmediato: pasada de calidad completa a Reuniones, control por control, antes de abrir nada nuevo.
- La memoria de trabajo del proyecto (reglas, forma de trabajar, trampas de GPUI, pendientes detallados) vive en `CLAUDE.md`, en la raíz de `Octavo`. Los guiones de prueba de la app están en `tools/ui-test/`.

## Entrega del 2026-12-11: libretas del Folio anterior, también cifradas (rama `cloud/folio-anterior`, PR #4)

- `folio-store::oldvault` lee las libretas de la app Flutter sin tocarlas: formato 0 (`vault.bin`) y 1 (`repo/`),
  cifradas o no, con los tres perfiles de Argon2id. Contraseña incorrecta = fallo de autenticación de AES-GCM.
- La migración guiada está en el diálogo de importar (lista, contraseña, progreso, resumen). El primer uso
  («Traer lo que ya tengo» › «Folio anterior») ya no importa por su cuenta: abre ese mismo diálogo con la
  libreta elegida, así que pide la contraseña de las cifradas y acepta el formato antiguo.
- Carpetas del Folio anterior: Windows `%APPDATA%\Folio`; macOS el contenedor de `com.minealexgames.folio.macos`;
  Linux `~/.local/share/com.example.folio` (comprobado en el código de la app antigua). macOS y Linux: solo compila
  hasta que la CI lo confirme; nadie lo ha visto con una libreta real. En macOS los nombres de las libretas salen
  de `Library/Preferences/com.minealexgames.folio.macos.plist` (preferencias de la app antigua, solo lectura).

## Entrega del 2026-12-11: macOS y Linux sin huecos, y campos de texto (rama `cloud/plataformas`, PR #3)

- Bandeja: ocultar de verdad en macOS (`orderOut:`) y Linux/X11 (retirada ICCCM §4.1.4); Wayland minimiza
  (xdg-shell no permite ocultar). `--background` ya no deja ventana en Linux (GPUI ignoraba `show: false`).
- Textos por sistema en `crates/app/src/wording.rs`, con prueba que lee los literales de la app.
- Worker: GPU de Metal desde el registro de dispositivos de ggml.
- `.foliobackup`: en Linux la entrada de escritorio y el tipo MIME se registran al arrancar (AppImage); los
  ficheros abiertos por el sistema o una segunda instancia van a la cola de restauración.
- `folio --autostart on|off|status`; `tools/ci/smoke.sh` en macOS y Linux.
- Licencias: línea de copyright real para los 47 crates sin fichero (`licenses/crate-texts.json`).
- Pedido por el dueño en el mismo PR: `TextField` con cursor y selección (ratón y teclado, Ctrl+A, copiar,
  cortar), arrastre de texto que pasa a seleccionar bloques al salir del bloque, y resaltado de los términos
  en el buscador.

## Entrega del 2026-12-11: actualizador con canales y firma propia (rama `cloud/actualizador`, PR #1)

- `crates/update` (`folio-update`, sin interfaz): índice por canal firmado con Ed25519 (clave propia; la real
  la pone el dueño, mientras sea el marcador la app no se actualiza), reglas de canal (nunca retrocede; Beta
  toma Estable), descarga solo HTTPS a los hosts de GitHub con reanudación, tamaño y SHA-256, estado en
  `<datos>/updates/state.json`, copia de todas las libretas antes de un formato nuevo (las cifradas cerradas,
  selladas), y aplicar: Inno Setup en silencio (Windows), cambio atómico de `Folio.app` (macOS) y del AppImage.
- Nightly aparte: identidad de compilación (`FOLIO_CHANNEL=nightly`) con nombre, bundle id, carpeta de datos,
  arranque y asociación propios.
- `tools/folio-sign` y la publicación del índice en la versión `update-index` (secreto
  `FOLIO_UPDATE_SIGNING_KEY`). Ajustes › Actualizaciones e indicador en la barra de estado.
- Detalle y pasos del dueño: `docs/ACTUALIZACIONES.md`.

## Entrega del 2026-12-11: distribución, instaladores completos y comprobados (PR #2)

- `release.yml`: el instalador de Windows lleva el trabajador de reuniones (Vulkan; el SDK de LunarG solo se
  instala en el ejecutor para compilar) y las dos DLL de sherpa-onnx. Cada instalador se comprueba en su
  ejecutor: Windows instala en silencio, Folio arranca y sigue vivo 20 s, el trabajador responde
  `--status` con Vulkan y la desinstalación no deja carpeta, accesos, entrada de Aplicaciones, tipo
  `.foliobackup` ni autoarranque (las libretas se quedan, a propósito); el dmg se monta y la app de dentro
  arranca, trabajador con Metal; el AppImage arranca bajo xvfb, trabajador con Vulkan. LICENSE y
  THIRD-PARTY-NOTICES.md van en los tres.
- Icono provisional desde una sola fuente, `assets/icon/folio.svg`, con `tools/folio-icons` (Rust, resvg):
  `.ico` dentro de `folio.exe` (`crates/app/build.rs`, recurso 1: también el de la ventana y el de los
  `.foliobackup`), del instalador, `folio.icns` en `Folio.app` (iconutil) y PNG del AppImage.
- Icono en macOS y en la bandeja (2026-12-14, `claude/great-galileo-94asyq`). El dueño vio el icono de
  `Folio Nightly.app` como una baldosa gris vacía en el Dock y el Finder (macOS 27.2.1, DMG de la Nightly
  del 13-12). El paquete sí llevaba un `folio.icns` correcto. Cambios:
  - `tools/macos/icons.sh` (lo llama `bundle.sh`): además del `.icns`, un `Assets.car` compilado por
    `actool` de Xcode 26+ a partir de un documento de Icon Composer (`AppIcon.icon`) que escribe
    `folio-icons` desde el mismo `folio.svg` (el grupo `id="glyph"` como capa PNG sobre el color del
    cuadrado; la capa SVG salía recortada con actool 26.6), con `CFBundleIconName`. Es lo que leen
    macOS 26 y posteriores, y así el icono llena la forma del sistema. Sin Xcode 26 es un aviso;
    `REQUIRE_ICON_CAR=1` (CI y versiones) lo convierte en error.
  - Cada Nightly lleva su propio `CFBundleVersion` (año.mesdía.horaminuto del commit, `BUILD=` en
    `bundle.sh`); antes todas decían `0.1.0` y macOS podía quedarse con datos de la instalada antes.
  - CI: el trabajo `macos-icon` pide a macOS el icono de un paquete de prueba (`tools/macos/icon-check.swift`,
    `NSWorkspace.icon(forFile:)`, busca el verde de la hoja) en `macos-latest` (macOS 26.7) y en
    `xcode-27` (macOS 27.0.1); la versión lo comprueba en el DMG. Resultado: en los dos sistemas macOS
    daba bien el icono **también con solo el `.icns`** y en cuarentena, así que la CI no reproduce lo
    que vio el dueño. Hipótesis sin confirmar: caché de iconos de su Mac (misma versión de compilación en
    todas las Nightly y alguna compilación anterior sin icono). Pendiente: que el dueño lo vea en su Mac
    con la próxima Nightly (o tras `lsregister -f` y `killall Dock`).
  - La bandeja (Windows) y la barra de menús / StatusNotifierItem (macOS, Linux) usan el mismo icono de la
    app (`folio_icons::rgba`), con el punto rojo al grabar; antes era una «F» dibujada en `tray.rs`.
    Pruebas unitarias en Linux; sin verlo en pantalla en ningún sistema.
- Versión desde el `Cargo.toml` del espacio de trabajo: nombres de los instaladores
  (`Folio[-Nightly]-<versión>-…`), Info.plist, recurso de versión de `folio.exe` y de Setup, título de la
  versión. `SHA256SUMS` en cada versión publicada y notas con los commits desde la versión anterior del canal.
- Firma de código preparada y sin hacer: `docs/FIRMA.md`, `tools/windows/sign.ps1` (certificado .pfx o
  Azure Artifact Signing), `tools/macos/entitlements.plist`, firma y notarización en `bundle.sh` y en el
  flujo; sin secretos se salta con un aviso.
- Caché: rust-cache por trabajo con los dos destinos (app y trabajador) y el instalador del SDK de Vulkan.
- Pedido por el dueño en el mismo PR: «Actualizaciones» deja de ser una categoría de Ajustes y pasa a
  «Acerca de», debajo de «Acerca de Folio» (la fila «Versión» enseña la versión real, también la de
  Nightly). La barra de estado abre «Acerca de» y el buscador de Ajustes la encuentra por «actualizar»,
  «canal», «nightly»… Probado en la app (Linux, pantalla virtual): canal, interruptor, scroll, licencias y
  buscador.

## Calendario: revisión y fase 1 (2026-12-11, `cloud/calendario`)

El dueño pidió revisar el calendario («muy básico»). Diagnóstico: el núcleo (ICS, repeticiones, zonas)
era sólido; la pantalla cubría solo parte del mockup aprobado y faltaba lo básico de cualquier calendario.
Plan acordado con el dueño, por fases:

- **Fase 0, mockup (para validar):** secciones 7–10 en `crates/ui/mockup/calendario/index.html`: ficha de
  evento completa (fin, todo el día, repetición con selector amable y «Personalizada…» sin RRULE a la
  vista, varios avisos, ubicación, notas, calendario, «Crear reunión desde este evento»), series («Solo
  este / Este y los siguientes / Todos»), calendarios propios (crear, renombrar, color, eliminar moviendo
  o borrando sus eventos; primer día de la semana lunes/domingo/sábado) y eventos de varios días como
  barra continua. Pendiente del visto bueno del dueño.
- **Fase 1, hecha:** deshacer en todos los cambios (`CalUndo`, lo aplica la app aunque el calendario ya
  esté cerrado); recarga cuando la escritura de tareas es firme (sin temporizadores); transición al cambiar
  de vista o periodo y asentado del elemento movido; franja «Tareas» en la semana y tareas con hora con
  borde discontinuo; agenda con «Reprogramar a hoy», todas las vencidas y el día elegido en cuadrícula al
  lado (desde 1180 px); por debajo de 900 px el mes enseña menos en cada día (antes se plegaba en agenda; cambiado el 2026-12-24); esqueleto de carga y barra de
  primera sincronización; ↑/↓ por días y Esc por capas; la línea de ahora y las suscripciones se
  actualizan con la pantalla abierta; la semana abre a las 07:00 o un poco antes de ahora (arregla la
  apertura a la 01:00); exportar usa `dirs` (antes `USERPROFILE`, solo Windows); diálogo «Calendarios»
  nuevo (`cal_connect.rs`): comprobar antes de guardar, nombre, color, frecuencia, renombrar, ocultar,
  quitar con confirmación, errores con copia conservada. Los avisos (toasts) ya no dejan pasar el clic.
  Probado en Linux (pantalla virtual) usando cada control; Windows y macOS: solo compila hasta la CI.
- **Fase 2 (hecha salvo las cuentas de Google, 2026-12-13; empezada el 2026-12-11):** el dueño dio luz verde («abre el PR y empieza la fase 2»), así que se
  sigue el mockup (secciones 7–10) sin más validación.
  - Hecho y probado en Linux usando cada control:
    - Ficha de evento (`cal_sheet.rs`, integrada con `cal_edit.rs`): se abre con «Editar», doble clic o
      «Más opciones» del cuadro rápido. Tiene título, todo el día, inicio y fin con minicalendario y
      lista de horas (el fin conserva la duración), repetición con los preajustes y «Personalizada…» sin
      RRULE a la vista, avisos, ubicación, notas y calendario. Pregunta «¿Descartar los cambios?».
    - Series (`folio-core::calendar::repeat` y `series`): «Solo este / Este y los siguientes / Todos» al
      guardar o eliminar una vez de una serie. Si cambió la regla no ofrece «Solo este». Todo con
      «Deshacer».
    - Calendarios propios (`cal_own.rs`): crear con nombre y color, renombrar, color, «Mostrar solo
      este» y eliminar moviendo sus eventos a otro o borrándolos. Siempre queda uno. Todo con «Deshacer».
    - Avisos de eventos (`cal_alarms.rs`): notificación del sistema `n` minutos antes, comprobada cada
      30 s. Con la libreta bloqueada no lee el disco: avisa desde la instantánea en memoria, sin contenido
      (ver «Libreta bloqueada» más abajo). Los de todo el día cuentan desde las 09:00. Los que
      cayeron con Folio cerrado no salen, salvo en los 5 minutos de margen. El `.ics` exportado lleva
      `VALARM`.
  - Varios días e inicio de semana, probados en la app:
    - En el mes, barras que cruzan días y se parten por semanas.
    - En la semana van a la franja «Todo el día».
    - En la agenda salen como «Día 2 de 5».
    - El clic abre la tarjeta.
    - «La semana empieza en» (Lunes, Sábado o Domingo) está en Ajustes › General y se aplica en vivo al
      mes, la semana, los minicalendarios, Inicio y la ficha.
    - Arrastrar una barra a otros días y estirar su borde izquierdo o derecho (mes y franja «Todo el día»
      de la semana y el día), con previsualización, «Deshacer» y envío al servidor si es de una cuenta
      editable. Las suscripciones y los eventos de cuenta sin permiso no se arrastran. Probado con ratón
      (xdotool) en Linux: mover, estirar el borde derecho e izquierdo y deshacer en el mes; mover y
      estirar en la franja de la semana; un clic sin mover sigue abriendo la tarjeta. Lógica de fechas en
      `cal_model::bar_drag` (con pruebas).
  - «Crear reunión desde este evento» quedó oculto hasta la fase 3; ya está (ver abajo).
  - Diferencias con el mockup:
    - Notas de una línea, porque `TextField` no tiene varias líneas.
    - Sin «×» en la cabecera de la ficha.
    - La pregunta de alcance es un diálogo, no un globo junto al puntero.
    - Arrastrar o estirar una vez de una serie pregunta «Solo este / Este y los siguientes / Todos»
      (`cal_edit::commit_drag`, la misma pregunta y la misma aplicación que al guardar desde la ficha);
      Cancelar deja todo como estaba y el elemento vuelve con su animación. Probado con ratón en Linux
      con una serie propia (mover en el mes con las tres opciones, estirar en la semana con «Todos»,
      cancelar, «Deshacer») y con una serie de una cuenta CalDAV («Solo este», que saca la vez de la serie).
      Una repetición de Microsoft se cambia sola, sin pregunta, como en la ficha: sin probar (no hay cuenta
      real). Mover un evento de cuenta que no es serie y estirar uno, probados; las barras de series de
      varios días, sin probar a mano.
  - Avisos fuera de Linux: Windows y macOS «solo compila». En Linux, el aviso se lanzó a su hora y llegó
    a `notify-rust`, pero el contenedor no tiene bus de sesión y no se pudo ver en pantalla.
- **Cuentas (Google, Microsoft/Exchange, iCloud/CalDAV):** el dueño lo pidió el 2026-12-11. Investigación
  con fuentes en `docs/INVESTIGACION_CALENDARIOS_CUENTAS.md`.
  - Orden recomendado: CalDAV/iCloud, que no necesita registro; después Microsoft Graph, con cliente
    público gratis, sin secreto y sin administrador para `Calendars.ReadWrite`; y Google al final, que
    exige dominio, política de privacidad y verificación. Sin verificar, Google limita a 100 usuarios y,
    en pruebas, los tokens duran 7 días.
  - EWS se bloquea en Exchange Online desde el 1-oct-2026. Exchange local queda como «sin hacer», con
    ICS mientras tanto.
  - Decidido por el dueño (2026-12-12): cualquier cuenta, también la de su empresa (Microsoft 365 con
    dominio propio: aplicación multiinquilino de Graph; el administrador de la empresa puede tener que
    aprobarla); orden recomendado aceptado; lectura y escritura; compatibilidad con Teams, Zoom, Meet y
    similares; claves en el llavero del sistema y, si no hay, cifradas en la libreta. Pendiente: quién
    registra las aplicaciones en Microsoft Entra y Google Cloud.
  - Decidido después (2026-12-12): el dueño registra Microsoft con la guía `docs/REGISTRO_MICROSOFT.md` y pasa el
    ID; tiene dominio propio de Folio y de Minealex Games; Nightly usa el mismo registro; Exchange local sin
    soporte por ahora; ocultar calendarios de una cuenta; si un evento cambia a la vez aquí y en el servidor,
    gana el servidor y Folio avisa con «Recuperar» mi versión; casilla «Crear reunión de Teams/Meet»
    apagada por defecto. Pidió una sección **Ajustes › Integraciones** como la de Flutter (conectar,
    desconectar y configurar cuentas); mockup en `crates/ui/mockup/integraciones/`.
  - Hecho (2026-12-12), iCloud y CalDAV:
    - Llavero en los tres sistemas (`crates/secrets`). Si no hay llavero, el acceso va cifrado en la libreta
      solo si la libreta está cifrada; si no, se guarda solo para la sesión. Migración 7 (`cal_accounts`,
      `cal_outbox`, `secrets`).
    - Cliente CalDAV/iCloud (`folio-core::calendar::caldav`) y capa de la app (`cal_accounts.rs`).
      Sincroniza primero lo cambiado aquí; cuando el acceso deja de valer, pide volver a iniciar sesión.
    - **Ajustes › Integraciones** (`integrations_view.rs`, `cal_account_dialog.rs`): conectar, elegir
      calendarios, configurar (mostrar u ocultar, color, nombre, calendario para lo nuevo, cada cuánto
      sincronizar) y desconectar con «Deshacer». Volver a iniciar sesión.
      El calendario tiene el selector «Conectar calendarios».
    - Eventos de cuenta: crear, editar, mover, cambiar de duración y borrar desde Folio, con «Deshacer», y
      se envían al momento. En series, las tres opciones: «Solo este» saca esa vez de la serie y crea un
      evento aparte, porque CalDAV solo cambia la serie entera.
    - Conflicto (`cal_conflict.rs`): gana el servidor; el aviso ofrece «Ver mi versión», «Recuperarla» o
      cerrar.
    - La lista lateral agrupa los calendarios bajo su cuenta.
    - Probado en Linux contra Radicale usando cada control en la app. También hay una prueba automática de
      principio a fin, ignorada por defecto (`FOLIO_TEST_CALDAV_*`).
    - Sin probar: iCloud con una cuenta real. Windows y macOS: solo compila.
    - Pendientes resueltos (2026-12-13): una cuenta guardada solo para la sesión ya no sale «Al día» tras
      reiniciar (la sincronización al abrir la marca enseguida «Volver a iniciar sesión»); cambiar de libreta
      durante el «Deshacer» de una desconexión la termina antes de cerrar, con el escritor de esa libreta;
      las horas se escriben en la zona del equipo (`iana-time-zone` + la tabla de `tz.rs`; si la zona no
      está en la tabla, en UTC como antes).
  - Hecho (2026-12-12), Microsoft (Outlook.com, Microsoft 365, Exchange Online):
    - Inicio de sesión en el navegador (`cal_oauth.rs`): OAuth 2.0 con PKCE, respuesta en `localhost` con un
      puerto libre, ID de cliente del dueño (`docs/REGISTRO_MICROSOFT.md`), sin secreto. El token de
      renovación va donde las contraseñas de CalDAV (llavero o libreta cifrada) y se sustituye cada vez que
      Microsoft da otro; el de acceso solo vive en memoria.
    - Proveedor Graph (`folio-core::calendar::graph`): calendarios con su color y si se pueden escribir;
      eventos de 180 días atrás a 365 adelante (`calendarView`; con delta si el servidor la acepta por
      calendario, si no, listado entero); crear, cambiar y borrar con `If-Match` (412 → conflicto). Las
      series llegan como ocurrencias sueltas: cada una se cambia por separado y la ficha lo dice en lugar del
      selector de repetición. Una repetición nueva se convierte a patrón de Outlook o se rechaza con aviso.
      Al cambiar un evento no se reenvían notas ni ubicación si no se tocaron (no se pierde el HTML de Outlook).
    - Diálogo según el mockup (marco 4): «Continúa en el navegador» con «Abrir de nuevo» y «Cancelar»; «Tu
      organización tiene que aprobar Folio» con «Copiar enlace para tu administrador» y «Probar otra vez»;
      volver a iniciar sesión comprueba que es la misma cuenta. «Crear reunión de Teams en los eventos
      nuevos» en Configurar, apagado por defecto.
    - Probado en Linux en la app, usando cada control, contra un servidor falso local (variables de debug
      `FOLIO_MS_TEST_AUTHORITY` y `FOLIO_MS_TEST_GRAPH`). Pruebas unitarias del proveedor y de OAuth.
    - **Sin probar con una cuenta real de Microsoft** (lo prueba el dueño): que `/me/calendars/{id}/
      calendarView/delta` exista en v1.0 (si no, se usa el listado), el cuerpo real de un 410, que PATCH
      devuelva `@odata.etag`, los días completos con la zona UTC, Teams en un inquilino real. Windows y
      macOS: solo compila.
    - Outlook guarda un solo aviso por evento: la ficha lo dice y no ofrece «Añadir otro aviso» en sus
      calendarios. Las horas se escriben en la zona del equipo con su nombre de Windows (lo que documenta
      Graph para `timeZone`, mapeado según CLDR `windowsZones`) y la serie lleva `recurrenceTimeZone`.
  - Sincronización en segundo plano (`cal_sync.rs`, 2026-12-12, a petición del dueño): antes solo corría con
    la pantalla del calendario abierta y al abrir Folio esperaba a que venciera el intervalo. Ahora la
    lleva la app: al abrir o desbloquear la libreta trae todas las cuentas y suscripciones visibles (las
    «solo a mano» ya leídas no), después mira cada minuto lo que toca, y se para al cerrar o bloquear. Los
    cambios hechos aquí y «Deshacer» se envían al momento aunque el calendario esté cerrado. Botón
    «Sincronizar» en la cabecera del calendario (gira mientras trabaja; un aviso al final con lo que
    falló). Un calendario no se sincroniza dos veces a la vez y una cuenta renueva su acceso de una en una
    (cerrojos en `cal_accounts`). Probado en Linux en la app contra el servidor falso de Microsoft,
    Radicale y una suscripción ICS: sincroniza al abrir estando en una página, el botón gira y avisa
    del fallo y del éxito. Windows y macOS: solo compila.
  - Hecho y probado en Linux: «Unirse a Teams» (o Zoom, Meet, Webex, Jitsi) en la tarjeta del evento
    cuando su enlace, lugar o notas llevan la dirección de la reunión (`folio-core::calendar::join`).
- **Fase 3 (hecha; 11.4 «Llamada detectada» en `cloud/deteccion-llamadas`):** reuniones en
  el calendario, búsqueda, Inicio.
  - Reuniones desde el calendario (dueño, 2026-12-12, «las 5 me parecen bien»): «Unirse y grabar» en la
    tarjeta del evento; aviso al empezar con «Unirse» y «Unirse y grabar»; al pasar la hora de fin,
    preguntar si detener (nunca se detiene sola); nota de reunión preparada unos minutos antes con la
    descripción del evento; y, al detectar una llamada, nombrarla con
    el evento en curso. Regla: **nunca graba sin preguntar**, salvo que el dueño active «Grabar sin
    preguntar» para un calendario. Mockup en la sección 11 del mockup del calendario. «Notas diarias» se quita (dueño, 2026-12-12: «lo veo redundante»).
  - **Hecho (2026-12-13)**; 11.4, aparte (abajo). Código en `cal_meet.rs` (nuevo), `meetings_glue.rs` (`meet_begin`, destino `Existing`),
    `meeting_popup.rs`, `meeting_prefs.rs`, `meeting_settings.rs`, `meeting_card.rs`, `calendar_view.rs`,
    `cal_edit.rs`, `tray.rs` (`notify_open`).
    - Tarjeta del evento: «Unirse y grabar» (con enlace) o «Grabar reunión» (sin él). Un gesto abre el
      enlace, crea la nota (página con el título, línea de fecha · hora · servicio · enlace · calendario,
      «Orden del día» con la descripción y «Notas»; la reunión guarda proveedor, id, calendario y hora de la
      vez) y graba como «Nueva reunión». Si falta el modelo o los dispositivos abre la hoja normal con el
      título y la nota ya puestos. Con notas, «Abrir notas de la reunión». Con una grabación en marcha el
      botón se desactiva («Ya hay una grabación en curso»). Folio se queda en el calendario: avisa
      «Grabando «X»» con «Ver».
    - Ficha del evento: «Crear reunión desde este evento» crea la nota y la abre; si ya existe, «Abrir
      notas de la reunión». La tarjeta de reunión de una nota sin grabar lleva «● Grabar reunión».
    - Aviso al empezar (o 1, 5, 10 min antes): tarjeta abajo a la derecha, encima de los avisos (Unirse, Unirse y grabar,
      Descartar, ×) y aviso del sistema a la vez (sin repetirlo si el aviso propio del evento cae en el
      mismo minuto). Una vez por evento y vez; también si el evento se crea con el aviso ya pasado. Se va
      sola al terminar el evento.
    - Nota preparada 5, 10, 15 o 30 min antes, sin duplicados (índice por evento y vez, y se vuelve a
      mirar en disco antes de crearla). Grabar después la usa en lugar de crear otra página.
    - Al pasar la hora de fin de una grabación empezada desde un evento: la píldora se tiñe de aviso y la
      pregunta sale en la ventana principal y en la flotante a la vez; responder en una cierra la otra.
      «Detener», «Seguir 15 min» (vuelve a preguntar) y «Seguir». Nunca se detiene sola. Si la flotante
      crecida no cabe en su pantalla, se reabre más arriba (GPUI no puede mover una ventana).
    - Ajustes › Reuniones › «Desde el calendario»: avisar (y cuándo), preparar las notas (y cuándo),
      preguntar al terminar, y «Grabar sin preguntar» (apagado por defecto) con la lista de calendarios y
      el recordatorio de pedir permiso. Se guarda en `meetings.json`. Grabar sin preguntar solo empieza si
      no hay otra grabación y el motor está listo; si no, la tarjeta lo dice.
    - Solo eventos con hora y con enlace de reunión para los avisos, la nota previa y grabar sin preguntar;
      solo calendarios visibles. Cualquier proveedor (propios, ICS, CalDAV, Microsoft).
    - Probado en Linux (Xvfb, motor simulado) usando cada control: los dos botones de la tarjeta y
      «Abrir notas», el botón desactivado, «Crear reunión» y «Abrir notas» en la ficha, «● Grabar reunión»
      en la nota, el aviso (Unirse, Unirse y grabar, Descartar, ×), la nota previa, grabar sin preguntar
      en un calendario marcado, la pregunta de fin en las dos ventanas (Seguir 15 min en la principal,
      Seguir y Detener en la flotante, ya dentro de la pantalla) y todos los ajustes con su guardado.
    - Sin probar: abrir el enlace de verdad (en el contenedor no hay navegador: se ve la llamada a
      `xdg-open`/`gio` con la dirección correcta); el aviso del sistema en pantalla (sin bus de sesión en el
      contenedor; Windows, clic en el globo abre Folio: solo compila; macOS: solo compila y sin acción al
      pulsar); el camino de la hoja cuando falta el modelo (el motor simulado siempre está listo); el
      texto emergente del botón desactivado; «Reducir movimiento» en lo nuevo (visto solo en tema claro);
      Windows y macOS en general: solo compila.
    - Arreglado después de la revisión (2026-12-13), probado en Linux en la app:
      - Las tarjetas (y la pregunta de fin) salen abajo a la derecha, encima de los avisos: arriba tapaban
        el «+» y el selector de vista del calendario. Mockup: arriba a la derecha.
      - Lo ya avisado se recuerda al reiniciar (`notified.rs`, `notified.json` en la carpeta de datos, solo
        un SHA-256 de cada clave, dos días): ni el aviso, ni la nota previa, ni «Grabar sin preguntar» se
        repiten al reabrir Folio, y tampoco los avisos de eventos y tareas de `cal_alarms.rs`, que tenían
        el mismo fallo. Probado: reiniciar a los 30 s del inicio no repite la tarjeta.
      - La nota previa que una vez no se creó: la prueba fue anterior al arreglo de la hora ya pasada (un
        evento creado a 3 min con la nota a 5 min no se preparaba nunca). Además, la nota cuenta como hecha
        solo al crearse (o al fallar con aviso); antes se daba por hecha aunque no hubiera libreta lista.
      - Una vez de una serie movida o cambiada con «Solo este» conserva su nota: al leer, si la vez enlazada
        ya no está en la serie, la nota pasa al evento suelto que la sustituyó (mismo título, mismo
        calendario o cuenta, el más cercano en ±60 días; `cal_meet::replacement`). Sin escribir nada:
        vale para eventos propios y de cuentas. La línea de fecha de la nota sigue con la hora antigua.
        Probado arrastrando una vez a otro día.
      - Las notas abiertas desde el calendario o sus avisos van a una pestaña nueva; Ajustes › Reuniones ›
        «Abrir las notas en una pestaña» (Nueva / La actual) lo cambia (dueño, 2026-12-13: «que lo pueda
        elegir el usuario»). Antes sustituían a la página abierta. Probado las dos opciones en la app.
      - La ficha de un evento nuevo dice dónde se guarda según el calendario elegido en ese momento
        («Evento nuevo · se guarda en Outlook / iCloud / CalDAV»); uno ya guardado de una cuenta,
        «Calendario · Outlook · fecha».
    - Diferencias con el mockup: selectores segmentados en lugar de desplegables en Ajustes; la tarjeta de
      reunión va bajo la línea de información, no un botón al final de la nota; icono de micrófono en lugar
      del punto rojo en los botones (no hay icono de punto); las respuestas a la pregunta de fin se
      confirman con un aviso solo en la ventana principal; las tarjetas van abajo a la derecha.
  - **11.4 «Llamada detectada» (2026-12-13, `cloud/deteccion-llamadas`)**. El dueño pidió hacerla («SI hazlo
    ya de paso en una nueva rama y PR»), con la detección encendida por defecto y «No preguntar más por esta
    app». Es una función de Reuniones, no de Quill.
    - Sistema (`crates/meeting/src/calls.rs`, `mic_users()`): qué programas capturan del micrófono ahora. No
      abre audio ni mira títulos de ventanas.
      - Windows: sesiones WASAPI activas de cada micrófono (`IAudioSessionManager2`). Solo compila.
      - macOS 14+: objetos de proceso de Core Audio con entrada en marcha. En versiones anteriores solo se
        sabe que el micrófono está en uso, sin saber por quién. Solo compila.
      - Linux: flujos de captura de PipeWire en marcha enlazados a un micrófono (no al monitor de una
        salida). Probado con PipeWire de verdad (`pw-record`, `parecord`, micrófono virtual).
      - Folio y su trabajador no cuentan. `examples/mic_users.rs` imprime la lista cada 2 s, para que el
        dueño vea en Windows y en su Mac qué sale durante una llamada real.
      - `FOLIO_FAKE_MIC_USERS=<fichero>` (solo debug) sustituye al sistema: una línea `exe pid nombre` por
        programa.
    - App (`call_detect.rs`): mira cada 3 s, fuera del hilo de la interfaz, con una libreta abierta y
      desbloqueada.
      - Una aplicación de reuniones (Teams, Zoom, Webex, Slack, Discord, Skype, FaceTime, WhatsApp, GoTo)
        cuenta como llamada a los 5 s.
      - Un navegador cuenta a los 45 s, o a los 5 s si hay en curso un evento con enlace.
      - Un programa sin nombre (macOS antiguo) solo cuenta si hay en curso un evento con enlace.
      - Se pregunta una vez por llamada. La llamada termina tras 60 s sin usar el micrófono.
      - Mientras Folio graba no pregunta, y lo que ya estaba en marcha cuenta como respondido.
    - Tarjeta abajo a la derecha, con los avisos del calendario, y aviso del sistema a la vez.
      - Muestra «Folio detecta una llamada en …» con el servicio del enlace del evento (Google Meet en
        Chrome) o el programa.
      - Muestra el evento en curso o «No hay ningún evento en curso».
      - Dice con qué nombre se guardará.
      - Botones:
        - «Grabar»: con evento, usa su nota y su nombre (`cal_meet_record`). Sin evento, graba «Llamada de
          …» en una página nueva. Si falta el modelo, abre la hoja con el título puesto.
        - «Ahora no» y ×.
        - «No preguntar más por …», con «Deshacer».
      - Se va sola cuando el programa suelta el micrófono.
    - Ajustes › Reuniones › «Detección de llamadas»:
      - interruptor (encendido por defecto);
      - aviso si el sistema no deja saberlo;
      - fichas de los programas silenciados, con × para quitarlas.
      - Se guarda en `meetings.json` (`callDetect`, `callMuted`).
    - Probado en Linux en la app (Xvfb, motor simulado, fichero falso), usando cada control:
      - Teams sin evento: «Grabar», que crea «Llamada de Microsoft Teams» en Reuniones, y «Ver».
      - Detener sin que vuelva a preguntar por la misma llamada.
      - Zoom: «Ahora no», que no repite.
      - Slack: «No preguntar más» y «Deshacer», con el guardado comprobado en el fichero.
      - Chrome durante un evento con enlace de Meet: pregunta a los 5 s, dice «Google Meet» y «Grabar» usa el
        nombre del evento.
      - Los ajustes: interruptor y quitar un programa.
      - De principio a fin con PipeWire real, sin fichero falso: un programa llamado `zoom` grabando de un
        micrófono virtual (a `/dev/null`) hace salir la tarjeta; al terminar el programa, la tarjeta se va.
    - Arreglado al probar: faltaban en `icon_bytes` el icono del teléfono y `volume-x` (el botón de silenciar
      de la reproducción salía vacío). Una prueba comprueba ahora que todos los iconos están.
    - Sin probar:
      - llamadas reales en Windows y macOS (el dueño: `cargo run -p folio-meeting --example mic_users`
        durante una llamada de Teams, Zoom y Meet);
      - si una llamada con el micrófono silenciado sigue contando;
      - el aviso del sistema en pantalla;
      - «Reducir movimiento» y el tema claro en la tarjeta.
      - Apagar y encender el interruptor olvida las llamadas en curso, así que vuelve a preguntar por ellas.
  - **Búsqueda e Inicio (hecho y probado en Linux):**
    - Inicio: tarjeta «Próximos eventos» (`cal_home.rs`, datos con el resto de Inicio en `overview.rs`):
      hoy y mañana; si no hay nada, los primeros 3 días con algo en los próximos 14. Eventos de los
      calendarios visibles (propios, suscripciones y cuentas, series ya expandidas) y tareas abiertas con
      hora. Fila: hora (o «Todo el día»), barra del color del calendario, título, lugar; los de hoy ya
      terminados se atenúan; «Unirse» con el color del servicio (`FOLIO_DEBUG_EXTERNAL=1` lo registra en
      vez de abrir). Clic: abre el calendario en ese día con su tarjeta de detalle (`CalendarScreen::show_item`).
      Entrada escalonada; estado vacío con «Crear un evento».
    - Minicalendario de Inicio: dos marcas, punto de acento = días con eventos (nuevo) y punto gris
      = días con notas editadas (lo que había); leyenda debajo. Decisión: así el clic en un día sigue
      filtrando las notas de ese día y los eventos no la sustituyen.
    - Captura rápida «Evento» habilitada: línea con fecha y hora en lenguaje natural (`dateparse`,
      «cena mañana 21:00»; sin hora, de todo el día), se crea en el primer calendario propio visible, con
      aviso y «Deshacer». Una línea de eventos solo muestra marcas de fecha y hora.
    - Búsqueda (Ctrl+K): sección «Eventos» (hasta 6) con los eventos de calendarios visibles cuyo título o
      lugar contiene todas las palabras (sin acentos ni mayúsculas); muestra la próxima ocurrencia (la última
      si la serie acabó), con fecha y hora; Enter o clic abre el calendario en su día con la tarjeta. Se lee
      fuera del hilo de la interfaz junto a la búsqueda de páginas (`search_events`, lee la caché entera).
    - Pruebas unitarias: `cal_home` (agenda, ventanas, ocultos, series, tareas, días del mes, búsqueda),
      `capture` (línea de evento), `overview`. En la app (Xvfb, xdotool): tarjeta, «Unirse» (no abre el
      evento), clic en evento, crear evento y «Deshacer», búsqueda y abrir un evento.
    - Sin probar: tema claro y «Reducir movimiento» en lo nuevo, Windows y macOS (solo compila), una
      cuenta real, que la búsqueda recorra miles de eventos suscritos (se lee todo en cada búsqueda), «ñ»
      al escribir (xdotool no la teclea), la tarjeta con ventana estrecha.
- **Fase 4** (hecha y probada en Linux): avisos del sistema para eventos y tareas con hora, también con la
  libreta bloqueada.
  - Tareas (`cal_alarms.rs`): una tarea abierta con fecha y hora avisa a su hora con su título («Vence
    ahora · 16:00 · página»); una con solo fecha avisa a las 09:00 solo si tiene «Recordarme en la fecha
    límite» (como `TaskReminderService` de Flutter, que avisaba por fecha). Mismas reglas de margen que
    los eventos (5 min), una vez cada aviso; la clave es la misma bloqueada y desbloqueada, así que al
    bloquear o desbloquear no se repite nada.
  - **Libreta bloqueada** (`cal_snapshot.rs`, `cal_locked.rs`): `lock_now` toma, justo antes de olvidar la
    clave, una instantánea **solo en memoria** de −7 a +60 días: inicio, fin, regla de repetición y
    minutos de aviso de cada evento, y hora de vencimiento y recordatorio de cada tarea; ningún título,
    lugar, nota, página ni dato de la fuente (los calendarios ocultos no pintan hueco, pero sus avisos
    siguen). Se borra al desbloquear, al abrir otra libreta y al cerrar Folio.
  - Vista: la pantalla de bloqueo ofrece «Ver calendario (solo ocupado)» (solo si hay instantánea de esa
    libreta). Abre el calendario encima de la pantalla de bloqueo con el aviso del mockup y «Desbloquear»,
    que vuelve a pedir la contraseña. Sin crear, editar ni abrir detalle; sin escritor (`WriterHandle::detached`).
    Fuera de la ventana de la instantánea no se pinta nada y el aviso dice qué días cubre.
  - Avisos bloqueados: «Evento a las 16:00» / «Tienes un evento dentro de 10 min»; tareas: «Tarea a las
    16:00» / «Tienes una tarea que vence ahora».

## Entrega del 2026-12-11: avisos de fallo, registro local e informe con permiso (rama `cloud/avisos-de-fallo`, PR #6)

- Diferencia con la app anterior (`docs/referencia/plataforma-y-distribucion.md`, D3): allí la telemetría y los
  informes automáticos venían activados y «Reportar un error» enviaba a YouTrack por su servidor. Aquí no hay
  estadísticas de uso, Folio no envía nada (no hay servidor ni llamada de red nueva) e «Informes de fallo»
  viene apagado. La maqueta del primer uso ofrecía «Enviar automáticamente»: sin servidor, el interruptor
  significa «prepararme el informe al volver a abrir» (lo que pide el encargo).
- `diag.rs`: registro en `<datos>/logs/folio.log` (nunca en una libreta), niveles, tres ficheros de 512 KB
  como máximo. Privado por construcción: solo se registran eventos fijos con números, palabras fijas y
  rutas; todo pasa por `scrub` (carpeta personal → `~`, nombre de usuario, nombres de libretas y títulos
  de páginas registrados, y cualquier valor entre comillas).
- `crash.rs`: marca de sesión (`logs/sesion.json`, se borra al salir bien), gancho de pánico que escribe
  `informes/fallo-<fecha>.txt` (versión, edición, canal que sigue, sistema con su versión, GPU, hilo,
  mensaje, lugar, traza y últimas 40 líneas del registro, todo limpio), informe del motor de reuniones
  cuando se cierra solo y de un cierre sin pánico (este no se ofrece: un apagado o cerrar sesión parecería
  un fallo). Se guardan los 20 últimos.
- Escritor: comprobado que hoy, si el hilo de la interfaz entra en pánico, el escritor **no** llega a
  cerrarse (no se ejecuta su `Drop`) y lo que esperaba su pausa de escritura (hasta 2 s de texto) se
  perdía. Ahora el gancho llama a `writer::emergency_flush` antes de nada (prueba unitaria y prueba de humo).
- `crash_ui.rs`: el diálogo al arrancar tras un pánico (con el interruptor encendido) con el informe tal
  cual, «Copiar», «Guardar como…», «Abrir un aviso en GitHub» (solo versión y sistema en la URL; el
  formulario `fallo.yml` toma los `id` de sus campos) y «Cerrar»; se marca como visto al ofrecerse, así
  que nunca se repite. Ajustes › General › «Registro e informes de fallo» y el interruptor también en la
  pantalla de privacidad del primer uso.
- Pedido por el dueño en el mismo PR: también los errores que **no** cierran Folio (un pánico en otro hilo o
  capturado, un cambio que el escritor no pudo guardar, el motor de reuniones que se cae) dejan informe y,
  con el interruptor encendido, se avisan al momento con un aviso abajo («Folio ha tenido un error, pero
  sigue abierto» · «Ver informe», que abre el mismo diálogo). El mismo error se escribe una vez por
  ejecución y como mucho 10 informes por ejecución; lo que se avisó no se vuelve a ofrecer al arrancar.
  No entran los fallos de las copias de seguridad (ya tienen su aviso en la barra de estado) ni del
  mantenimiento automático. Prueba: `FOLIO_DEBUG_ERROR=<ms>` y paso 7 de `smoke.sh`.
- `.github/ISSUE_TEMPLATE/`: «Avisar de un fallo» y «Pedir algo», en español.
- `FOLIO_DEBUG_PANIC=<ms>` (solo debug) y paso 6 de `tools/ci/smoke.sh`: provoca el fallo, comprueba el
  informe (sin rutas bajo `$HOME`), que se ofrece en el siguiente arranque y no en el otro.
- Sin verificar: Windows y macOS solo en CI (pruebas unitarias en los tres; la prueba de humo del fallo
  corre en macOS y Linux); el diálogo con «Reducir movimiento» (usa los componentes de `folio-ui`, que lo
  respetan, pero no se miró); «Guardar como…» con el selector nativo; un pánico con una libreta cifrada; un
  fallo nativo (no pánico) en el equipo del dueño.

## Entrega del 2026-12-11: desbloqueo rápido de libretas cifradas (rama `cloud/desbloqueo-rapido`, PR #12)

- Diseño, amenazas por sistema, fuentes y pasos para el dueño en `docs/DESBLOQUEO_RAPIDO.md`. Cubre las filas
  «Desbloqueo rápido (DEK en almacén seguro)» y «Windows Hello» del inventario; passkeys (PRF) siguen fuera.
- La DEK no se guarda en el sistema: una clave que solo entrega el sistema tras comprobar que eres tú envuelve la
  DEK en una ranura externa del `.keys`. Windows: firma de una credencial de Hello (nada secreto fuera del TPM);
  macOS: llavero de inicio de sesión + LocalAuthentication (Touch ID o contraseña del Mac); Linux: Secret Service,
  sin huella y dicho así en la interfaz. Identidad de compilación en la etiqueta: Nightly y Estable/Beta no comparten.
- Ajustes › Libreta y seguridad › «Desbloqueo rápido» (pide contraseña y el aviso del sistema), botón en la
  pantalla de bloqueo, contraseña siempre disponible, dentro del limitador de intentos.
- Decidido: cambiar o restablecer la contraseña lo apaga (Ajustes lo vuelve a ofrecer); papelera, borrado y
  quitar la contraseña borran la entrada del sistema; las ranuras no viajan en las copias; una copia en otra
  carpeta pide la contraseña.
- Linux: probado en CI (gnome-keyring real; la app bajo Xvfb abre una libreta con «Abrir con el llavero») y a
  mano con todas las revocaciones. macOS: el llavero probado en CI; Touch ID solo compila. Windows Hello: solo
  compila. Pendiente: pasar en macOS al llavero de protección de datos con control de acceso cuando Folio esté
  firmado (TN3137); no se lanza el aviso solo al abrir (la app antigua lo hacía una vez por instalación).

## Entrega del 2026-12-13: todos los bloques pendientes (rama `cloud/ecuaciones-y-diagramas`, PR #13)

El dueño pidió terminar de una vez todos los bloques que salían como tarjeta genérica y decidió saltarse esta
vez el mockup. Cada bloque guarda el mismo JSON que la app antigua (las libretas antiguas se importan tal cual)
y conserva los campos desconocidos. Todo se usó en la app bajo Xvfb en Linux, en tema claro y oscuro; Windows
y macOS solo en CI. Capturas en `docs/capturas/bloques/`.

- **Ecuación y Mermaid** (`crates/formula`, `formula_view.rs`): RaTeX (MIT, compatible con KaTeX) y
  mermaid-rs-renderer (MIT) a SVG, rasterizado con resvg en un hilo con límite de tiempo y tamaño; si no se
  puede dibujar, la fuente con el error señalado. Edición con vista previa en vivo, pantalla completa con zoom
  para Mermaid, copiar como imagen, menú `/`, atajos y pegado de `$$` y ```mermaid, importar y exportar (HTML
  con SVG, PDF con imagen nítida). Cobertura del corpus: 196/199 fórmulas, 70/72 diagramas. Sin ecuaciones en
  línea ni numeración (la antigua no las tenía). También dibujadas dentro de columnas y plantillas.
- **Columnas y botón de plantilla** (`composite_view.rs`, `composite_slash.rs`, `composite_group.rs`,
  `folio-interop::composite`): columnas editables con el editor de la página, menú `/` dentro, 2↔3 columnas,
  «Agrupar en 2/3 columnas» y «Desagrupar»; el botón inserta copias con ids nuevos y se edita en su sitio.
  En el PDF las columnas van una debajo de otra.
- **Base de datos** (`folio-core::database`, `crates/app/src/database/`): esquema v6, 14 tipos de propiedad,
  filtros y/o, órdenes, rollups, fórmulas; vistas tabla, lista, tablero, galería, calendario y línea de tiempo
  (barras arrastrables); enlaces y archivos en celdas; galería con imágenes remotas según el ajuste; CSV de
  Notion. Relaciones solo dentro de la misma base (como la antigua). La propiedad de IA es texto hasta Quill.
- **Lienzo infinito** (`folio-core::canvas`, `canvas_*.rs`): notas, formas, imágenes, marcos, conectores,
  trazos y borrador, grupos, giro (dibujado girado de verdad con resvg), bloqueo, plantillas, copiar y pegar
  (también entre lienzos), búsqueda, exportar a PNG/SVG. Entre dos procesos de Folio en X11 lo copiado llega
  como texto.
- **Drive** (`drive_*.rs`, `folio-interop::drive`): carpetas de adjuntos, cuadrícula/lista, arrastrar desde el
  sistema (XDND probado), visor de imágenes, «Desde la libreta», pegar imagen o rutas, lazo, ordenar,
  propiedades, adjuntos que faltan, ajuste «Eliminar los originales al subir».
- La búsqueda indexa el texto de lienzos y bases de datos (no su JSON); el historial muestra cada bloque nuevo
  de forma legible.
- Arreglo de paso: en Linux sin carpetas XDG la copia automática fallaba siempre; ahora usa `~/Documents`.
- Pruebas: `FOLIO_SEED_DIR` + `FOLIO_SEED_BLOCKS=<jsonl>` siembra una página con los bloques que se quieran.
- Sin verificar: Windows y macOS fuera de CI; escala de pantalla mayor que 1; atajos con modificadores a mano;
  pegar archivos del portapapeles en Windows/macOS; copiar imagen en Wayland. Quedan fuera Spotify y la pista
  del sistema (integraciones, fase 7) y el visor de PDF (PR #16).

## Entrega del 2026-12-14: preparar Folio para extensiones (issue #23, rama `claude/epic-brown-y2mdph`)

Solo arquitectura, sin cambios visibles salvo uno: un bloque de un tipo que nada registrado conoce dice
«no está disponible; sus datos se conservan» en lugar de «se abrirá en una versión posterior».

- `folio_core::extensions` (sin GPUI): descriptores de tipos de bloque, comandos `/`, importadores y
  exportadores; `Registry` con ids con espacio de nombres, registro todo o nada, desregistro por extensión
  (lo de Folio no se puede quitar) y `API_VERSION`. Folio registra lo suyo por el mismo camino
  (`builtin.rs`). Contrato en `docs/EXTENSIONES.md`.
- La app lo consume: el menú `/` (página y columnas) se construye desde los comandos registrados y guarda
  los recientes por id; los nombres de bloques, `needs_ui` y el menú de columnas salen de las capacidades;
  Importar/Exportar lista formatos, textos e iconos desde los descriptores y elige el escritor de
  `folio-interop` por id.
- Probado: pruebas unitarias (registro, duplicados, espacios ajenos, lote rechazado sin restos,
  desregistro, bloque desconocido que se guarda igual, un comando de prueba que aparece en el menú sin
  tocarlo); `cargo test --workspace` en verde en Linux. Probado en la app bajo Xvfb (Linux): menú `/`
  (filtro, flechas + Enter, recientes primero, fecha de hoy, Tablero, Columnas), menú `/` dentro de una
  columna (solo tipos que caben, ecuación insertada), diálogo de Exportar (formatos y textos desde el
  registro, exportación HTML real) y un bloque `com.ejemplo.github.issue` que se ve como tarjeta de reserva
  y sigue intacto en la base de datos tras editar y guardar la página. Windows y macOS: solo compila en CI.
  Sin probar: Importar (la lista de fuentes es la misma, leída del registro).

## Calendario del sistema (2026-12-14, `cloud/calendario-sistema`)

Pedido por el dueño: su empresa no deja conectar Outlook a Folio pero sí al Calendario del Mac; leer el
calendario del sistema en los tres sistemas. Solo lectura, sin secreto, como una cuenta más de Ajustes ›
Integraciones (`syscal.rs`, `syscal/{macos,windows,linux}.rs`). Detalle y estado en
`docs/CALENDARIO_SISTEMA.md`: macOS (EventKit) y Windows (almacén de citas) solo compilan, con sondas en CI;
Linux (Evolution Data Server) probado en CI; la pantalla, con el motor simulado bajo Xvfb. KDE sin hacer.

## Quill, primera entrega: preguntar a la libreta (2026-12-14, `cloud/quill-preguntar`, PR #11)

Solo lectura: se pregunta y responde con citas. Arquitectura y reparto en `docs/QUILL_ARQUITECTURA.md`.

- **Proveedores** (`crates/llm`, `folio-llm`): motor de Folio, Ollama, LM Studio, OpenAI, Claude, Gemini y
  Mistral (añadido a petición del dueño; «Recomendada» para Mistral y los locales), con streaming, cancelar
  (cierra la conexión) y errores en español sin la clave. Probados contra dobles HTTP locales escritos según
  la documentación oficial de cada uno (citada en cada módulo); **sin probar contra las API reales**.
- **Motor integrado** (`crates/llm-worker`, `folio-llm-worker` + `llama-server` oficial b12977, Vulkan en
  Windows y Linux, Metal en macOS): carga al usar, descarga tras 5 min sin uso, muere con Folio, catálogo con
  SHA-256 fijos, descarga reanudable, regla «este equipo puede / no puede». Probado de verdad en Windows
  (RTX 5080): Qwen3.5 0.8B y 4B, EmbeddingGemma 2. macOS y Linux: los instaladores lo llevan y su prueba
  arranca `folio-llm-worker --status` en CI; sin GPU real.
- **Índice** (migración 8 `quill`, `crates/store/src/quill.rs`, `crates/quill`): dentro de cada libreta y
  cifrado con ella; disparadores en páginas, bloques y eventos; FTS5 siempre y vectores locales si el equipo
  puede; RRF; la página abierta como contexto; «No lo sé»; prueba de inyección. Conversaciones guardadas en
  la libreta (los chats temporales no).
- **Copia antes de cambiar de formato**: abrir una libreta de formato anterior hace antes una copia completa
  (`Copias de seguridad/Antes del formato N`); sin copia no se migra. Antes solo la hacía el actualizador.
- **Interfaz** (`crates/app/src/quill/`): «Quill» en el menú (pantalla completa con conversaciones), pestaña
  del panel derecho, chat temporal, configuración (motor / servidor local / clave), Ajustes › Quill e IA,
  aviso antes del primer envío a cada proveedor en la nube y línea «Todo se quedó en este equipo» / «Salió del
  equipo: …» bajo cada respuesta. Probado en la app en Windows con el proveedor falso y con el motor real.
  El primer uso ya no dice «Próximamente».
- **Sin verificar**: claves reales de OpenAI, Claude, Gemini y Mistral; Ollama y LM Studio reales; la app en
  macOS y Linux; el motor con Metal; la convivencia cuando el modelo no cabe junto a la transcripción (solo
  prueba unitaria); el conjunto `eval/` del estudio en el flujo manual `llm-real`. La cita abre el bloque pero
  no lo resalta. El modelo de 4B falló una paráfrasis de nueve.
- **Siguiente** (decidido por el dueño el 2026-12-14): memoria automática, acciones con permiso y servidor MCP
  local, en esta misma rama.

### Mejoras propuestas para Quill (2026-12-14, apuntadas a petición del dueño, sin empezar)

Por orden de prioridad propuesta. Cada una empieza con su mockup.

1. **Quill dentro del editor.** Hoy solo vive en su chat (pantalla, panel, esquina) y hay que salir de lo que
   se escribe. Al seleccionar texto, «Pregúntale a Quill» con mejorar, resumir, traducir y «convertir en
   tareas»; `/quill` (o espacio en una línea vacía) para que escriba ahí. Lo que escribe llega como propuesta
   con «Aceptar / Descartar / Reintentar», usando los permisos y el deshacer por cambio que ya existen.
   *Hecho el 2026-12-14 en `cloud/quill-preguntar` (maqueta `crates/ui/mockup/quill/editor.html`, detalle en
   `docs/QUILL_ARQUITECTURA.md`). Probado en la app con el proveedor falso; Ctrl+J y Ctrl+Z, para el dueño.*
2. **Reuniones con Quill.** Al detener, resumen con decisiones y tareas propuestas; preguntar sobre una
   reunión concreta citando el momento del audio; las peticiones dichas en la reunión, acumuladas como se
   decidió (preguntan, no bloquean, «No» descarta solo esa).
3. **Quill en segundo plano.** Resumen del día en Inicio y avisos útiles («mañana tienes la reunión X y la
   nota de preparación está vacía», tareas con fecha que se pasan). Todo local y con interruptor.
4. **Medir la calidad.** Un conjunto de preguntas sobre una libreta de prueba con respuestas esperadas, pasado
   con cada modelo del catálogo: para saber cuál recomendar y detectar si un cambio en troceado o prompt
   empeora las respuestas (amplía el `eval/` del estudio).
5. **Velocidad percibida.** Precargar el modelo local al abrir Quill o al empezar a escribir, y enseñar las
   fuentes encontradas mientras el modelo piensa.

## Panel derecho: barra de iconos (2026-12-14)

- El dueño rechazó las pestañas de texto del panel derecho («no me gusta nada»): con cinco secciones en 340 px
  no cabían y «Grafo» se cortaba. Mockup con cuatro opciones en `crates/ui/mockup/panel-derecho/`; eligió la
  **A**: una barra de iconos siempre visible en el borde derecho, en espejo de la barra lateral.
- Hecho: `PanelRail` / `RailItem` y `PanelHeader` en `folio-ui` (sustituyen a `PanelTabs`), token
  `panel_rail_width` (44). En la app (`chrome.rs`): Quill arriba y separado; Esquema, Historial, Enlaces
  (punto si hay enlaces) y Grafo. Pulsar una sección abre el panel en ella; pulsar la abierta lo cierra. La
  cabecera lleva el nombre de la sección y la ✕; Quill usa su propia barra (modelo, memoria, conversaciones)
  como cabecera. La barra solo aparece donde aparece el panel (página y vista previa).
- Probado en Windows con `kdrive.ps1`: abrir cada sección, cambiar, cerrar pulsando la abierta, abrir desde
  cerrado y cerrar con la ✕. Sin probar: tema claro, «Reducir movimiento», teclado (Tab/Intro) y macOS y Linux
  («solo compila» en CI). «Apps» sigue sin existir: no se añade un icono hasta que tenga contenido.

## Modelos sin Hugging Face: importar y réplica (2026-12-15)

- Motivo: la red del trabajo del dueño bloquea Hugging Face, de donde salen los modelos de Quill y Whisper. No se
  ayuda a saltarse el bloqueo; se añaden dos vías legítimas, compartidas por Quill y Reuniones.
- **Importar desde un fichero** (`model_import.rs`; `folio_llm::download::import`,
  `folio_meeting::models::import`): Folio reconoce el modelo por su tamaño entre todos los catálogos (una prueba
  garantiza que no se repite), lo copia calculando el SHA-256 y solo lo deja si coincide con el oficial. El
  original no se toca; cancelar no deja nada; un archivo de hablantes (`.tar.bz2`) se descomprime como al
  descargar. Prueba con `FOLIO_TEST_PICK_MODEL=<fichero>` (debug).
- **Réplica de la organización** (`model_source.rs`, `<carpeta de modelos>/origen.json`): «Hugging Face | Réplica»
  y la dirección, con las mismas rutas que huggingface.co (`<réplica>/<repo>/resolve/<revisión>/<fichero>`, como un
  repositorio remoto de Artifactory o Nexus). «Probar» pide el primer byte de Whisper Tiny. Si la réplica está
  elegida y la dirección no vale, la descarga falla diciéndolo (nunca vuelve sola a Hugging Face). Los modelos de
  hablantes siguen saliendo de GitHub. No envía credenciales.
- Interfaz (`model_source_ui.rs`): sección «Origen de los modelos» en Ajustes › Reuniones y en Ajustes › Quill e IA
  › Índice y motor; en el asistente de Quill, una línea plegable bajo la descarga. Un fallo de red al descargar
  dice dónde ir. La carpeta de modelos se conoce desde el arranque (antes solo si estaba el motor de reuniones).
- Mensaje de «Este equipo puede» sin «no cabe Gemma 4 12B, sí uno ligero»: solo el dato (dueño: «no necesita
  explicación»). Y «hacen falta 16 GB (hay 16 GB)» ya no redondea hacia arriba.
- Probado en Linux (Xvfb, a mano con xdotool): elegir Réplica y volver, dirección vacía (aviso en «Probar» y en la
  descarga), «Probar» contra una réplica local, descarga por la réplica (rutas correctas, 404 explicado), importar
  un fichero que no es modelo, uno del tamaño de Whisper Tiny con otra huella, el Whisper Tiny oficial (copiado
  idéntico) y cancelar una copia de 7,2 GB a medias; la dirección se conserva al reiniciar. Sin ver: la línea
  plegable del asistente (aquí no hay gráfica y Quill dice «no puede»), una réplica real con certificado de empresa
  (ureq usa las raíces de webpki, no las del sistema: una CA interna fallaría; pendiente), Windows y macOS («solo
  compila» hasta la CI).
- Catálogo revisado el mismo día (pedido por el dueño): Gemma 4 12B, Qwen3.5 4B/0.8B y embeddinggemma-2 siguen
  siendo lo último en su tamaño. Ha salido **Qwen4-35B-A3B** (2026-12-03, Apache-2.0), solo en ese tamaño: 33 GB en
  Q4_K_M y en 3 ficheros, necesita `qwen4_moe` en llama.cpp (PR 33626, fusionado el 2026-12-03; b12977 es del día
  4, sin comprobar que lo incluya) y repartir expertos entre gráfica y memoria. Candidato a sustituir a gpt-oss 20B
  como «Grande»; pide descargas de varios ficheros y reglas de hardware nuevas. Sin empezar.


## Quill: Copilot, importador único, chat guardado al enviar (2026-12-15)

- **GitHub Copilot como proveedor** (ACP con el Copilot CLI del usuario y su licencia; detalle en
  `docs/QUILL_ARQUITECTURA.md`, última sección). build.nvidia.com no se añade como proveedor: el dueño solo lo
  quería para descargar modelos, y sus condiciones de prueba no permiten datos confidenciales (2.6(a)) y dejan
  usarlos para entrenar (3.3(iv)). En NGC no hay GGUF de los modelos de Folio.
- **MCP**: órdenes para Claude Code y GitHub Copilot en «Conectar otras apps». Probado en la app que se copian.
- **Un solo importador de Markdown**:
  - Quill y el MCP (`add_blocks`, `create_page`) usan el de `folio-interop` (`markdown_to_blocks`), el mismo
    de «Importar Markdown». El analizador propio de `folio-quill` se ha borrado.
  - Arreglos para lo que llega de Confluence:
    - fuera «[anchor macro]» y las líneas que son solo una macro;
    - tablas como tabla;
    - ```mermaid (o código que parece Mermaid con una etiqueta simple) como diagrama;
    - el lenguaje del código con los ids de la app.
- **El chat se guarda al enviar**:
  - La conversación y la pregunta se guardan en cuanto se envía, con la respuesta «en curso», y la respuesta se
    completa en el mismo mensaje.
  - Se puede salir de Quill o abrir otra conversación mientras contesta: sigue en segundo plano y la lista dice
    «Contestando…».
  - Si Folio se cierra a medias, la conversación muestra «La respuesta no terminó» y «Preguntar otra vez».
  - Sin probar: parar una respuesta en segundo plano y borrar esa conversación mientras contesta.
- Tarjeta de «Salió del equipo»: el texto largo ya no se sale.

## Quill en las reuniones (2026-12-15)

- Hecho: la reunión abierta es contexto de Quill; «Pregunta a Quill sobre esta reunión»; resumen, decisiones,
  acciones y nombres de hablantes escritos por Quill (automático solo con modelo local, a la nube solo con botón);
  «Al resumir» borra el audio de verdad. Detalle y pruebas en `docs/QUILL_ARQUITECTURA.md`.
- Siguiente (dueño): modelo por función en Ajustes › Quill (memoria solo local; también en la nube desde el 2026-12-29, si se elige y se permite). Propuesto y pendiente de su
  decisión: mejorar la separación de hablantes (banco de pruebas con voces sintéticas, agrupar toda la reunión a la
  vez, regla de hablantes pequeños, pista de asistentes, «Unir con…») y que Quill use servidores MCP de fuera.

## Separación de hablantes: banco de pruebas y agrupación de toda la reunión (2026-12-15)

- Pedido por el dueño («a veces junta a varios en uno y a veces parte a uno en dos»). Detalle, método y
  tablas en `docs/INVESTIGACION_DIARIZACION.md`, sección «Banco de pruebas y agrupación de toda la reunión».
- Banco: `crates/meeting/examples/diarbench.rs` + `diar_voices.py` (voces Piper, llamadas de 5/25/50 min
  con Opus, solapes, interjecciones, participantes callados y voz cambiada; DER, particiones y fusiones por
  separado; llamadas reservadas que no se usaron para elegir).
- `speakers.rs`: las huellas de todos los bloques se agrupan juntas (enlace medio), con un margen para
  grupos que ya separó la segmentación dentro de un bloque; regla nueva de hablantes pequeños (se unen solo
  si se parecen; con ≥ 15 s se quedan con nombre); pista opcional del número de personas.
- Resultado en TTS (14 llamadas): fusiones de 10 a 2, mal contados de 7 a 3, DER medio de 7,4 % a 6,0 %;
  con la pista de asistentes bien puesta, 1 mal contada. Coste de CPU igual.
- Protocolo del worker 6: `meta.expected_speakers` (asistentes del evento menos el dueño) en `start` o en
  un `meta` posterior; el diario lo guarda, así que también vale al recuperar. **Falta en la app**: mandarlo
  desde el evento del calendario (no toqué `crates/app`). Recompilar el worker (`./x.ps1 worker`).
- Sin verificar: llamadas reales (las juzga el dueño; el worker deja en su registro solo números para
  valorarlas), Windows y macOS (sin compilar aquí).
## Voces conocidas (2026-12-16, rama `wip/voces`)

Aprobado por el dueño con la maqueta `crates/ui/mockup/reuniones/voces/` (secciones 1–5). Cambia la decisión antigua
«sin perfiles de voz entre reuniones» (`docs/referencia/reuniones-motor.md` §4).

- **Qué hace:** al terminar una reunión, las voces del audio del sistema que se parecen a una voz guardada de la libreta
  salen con su nombre (seguro) o con «¿Es Ana?» y Sí/No (dudoso); las demás, «Hablante N» como siempre. Al nombrar a un
  hablante, «Recordar esta voz» (marcado por defecto, con el texto de privacidad) guarda su huella; aceptar los nombres de
  Quill también la recuerda. «⋯ › No es Ana» deshace un reconocimiento y la reunión deja de contar en esa voz. Todo con
  «Deshacer». La tarjeta «Voces» se pliega cuando todas tienen nombre. Paso nuevo del procesado: «Reconocer voces
  conocidas» (lo hace la app tras `Finished`, con detalle honrado: apagado, sin voces que comparar, quién salió).
- **Ajustes › Reuniones › Voces conocidas** (`voices_settings.rs`): tres interruptores (reconocer, ofrecer recordar,
  buscar primero entre los asistentes; todos encendidos por defecto; atenuados si «Separar hablantes» o el reconocimiento
  están apagados), lista con renombrar en línea (doble clic; solo cambia las reuniones futuras), «Aprendiendo» (menos de
  3 reuniones), fusionar dos, olvidar una (con confirmación y Deshacer), olvidar todas (confirmación, sin deshacer),
  «Escuchar» unos segundos del audio de su última reunión (desactivado si ese audio se borró; no se guarda audio aparte),
  estados vacío, libreta bloqueada y sin libreta, y el recuadro «Qué se guarda y dónde».
- **Dónde se guarda:** tablas `voices` y `voice_meeting` (migración «voices», `crates/store/src/voices.rs`) dentro de la
  base de la libreta: cifradas con ella, dentro de sus copias de seguridad, nunca en las exportaciones (prueba
  `voices_never_go_into_an_export` en `folio-interop`) ni entre libretas. Una huella es un vector normalizado del modelo
  que la hizo; las de modelos distintos no se comparan nunca.
- **Umbrales** (`crates/meeting/src/voices.rs`, comparación por coseno y asignación voraz, sin porcentajes en pantalla):
  `SURE` 0,70 con `SURE_MARGIN` 0,08 sobre la segunda, `MAYBE` 0,50, `ATTENDEE_BONUS` 0,06, `MIN_SPEECH_MS` 6 s.
  **Elegidos con datos sintéticos**: hay que comprobarlos con voces reales antes de fiarse.
- **Protocolo del worker 7:** `Event::Voices { voices }` justo antes de `Finished` (contrato en
  `crates/meeting/src/proto.rs`; lo emite el worker, `speakers.rs`). Recompilar con `./x.ps1 worker`. Con un worker
  anterior no llegan huellas y la reunión sale como antes.
- **Registro:** en inglés, solo recuentos e ids (`voices: recognised speakers=… known=… to_confirm=…`); nunca nombres.
- Pruebas: `cargo test -p folio-store -p folio-meeting -p folio-core -p folio-interop`, `cargo test -p folio-app`
  (927, verdes). En la app, bajo Xvfb con `FOLIO_FAKE_MEETING=1` y `FOLIO_FAKE_MEETING_VOICES=a,b~,c` (la letra es la
  persona; `~` la hace dudosa, `!` con poca voz, `-` sin huellas): tema claro y oscuro, «Reducir movimiento», cada control
  de la tarjeta y de Ajustes.
- Sin verificar: voces reales y el worker de verdad (umbrales), el sonido de «Escuchar» (Xvfb no tiene salida de audio:
  se comprobó el aviso de error), el estado de libreta bloqueada en pantalla, una libreta cifrada por la interfaz.
  Windows y macOS: sin compilar aquí (no hay código propio de sistema; lo compilará la CI). La voz propia por el audio del sistema queda fuera, por decisión del
  dueño. Los menús de la página de reunión no se cierran al pulsar fuera (pasa igual con los que ya había).

## Separación de hablantes: pyannote community-1 en grabaciones reales (2026-12-16)

- Decisión del dueño: cambiar a pyannote speaker-diarization-community-1 (con speakrs, Rust en CPU) solo si gana
  en grabaciones **reales**. Detalle y tablas en `docs/INVESTIGACION_DIARIZACION.md`, sección «Grabaciones
  reales…»; cifras en `crates/meeting/eval/2026-12-16/`.
- Medido en AMI (4 reuniones) y VoxConverse (4 ficheros con 4–9 hablantes), en limpio y en Opus 16 kb/s. **No
  gana**: DER exclusivo sin collar, todo junto, 17,9 → 18,1 en limpio y 18,4 → 19,3 en Opus. En AMI gana por poco
  y cuenta mejor a las personas; en VoxConverse pierde. Además va unas 5× más lento. GitLab en YouTube no se
  pudo: YouTube bloquea la descarga.
- **Sigue el motor actual.** community-1 queda en el código detrás de la feature `community1` del worker, apagada
  (`crates/meeting/src/community1.rs`, `COMMUNITY1_MODELS` con SHA-256); el worker distribuido no lo lleva.
- Entra igualmente: protocolo 8 (`SpeakerModels.community1`, opcional; un worker sin la feature lo ignora y lo
  registra), respaldo automático si un motor falla (`Diarizer::fallback`) y el evento `voices` (protocolo 7)
  con una huella por hablante (`campp`, media de CAM++ por hablante, normalizada) y una muestra limpia de 2–5 s.
- Worker probado de principio a fin en Linux con un tramo real de AMI (con el arreglo de 14beb82). Windows y
  macOS: sin hacer.

## Notas: árbol y cabecera de página (2026-12-15, rama `claude/cool-rubin-rh9yde`)

Pedido por el dueño: las notas iban muy por detrás (sin reordenar, sin carpetas, sin icono, sin descripción,
nada parecido a Notion). Entregado:

- Almacén (`crates/store/src/pagemeta.rs`): `description`, `cover`, `isFolder`, `properties`, `tags`,
  `fullWidth` en el `extra` de la página, con las claves y formas del Folio anterior (las libretas importadas
  ya las traían y no se mostraban); `create_folder`, `dissolve_folder`, `page_meta`.
- Barra lateral (`tree_dnd.rs`, `tree_ui.rs`, `move_dialog.rs`, `chrome.rs`): arrastrar y soltar (dentro,
  entre filas con nivel, a la raíz; ciclos rechazados; abrir al pasar 600 ms; desplazamiento en los bordes;
  Esc cancela), «Mover a…» con búsqueda, carpetas (nueva, convertir, el clic despliega, borrar con o sin su
  contenido), emoji en filas y pestañas, renombrar con doble clic.
- Cabecera (`page_header.rs`, `page_header_pop.rs`, `page_props.rs`, `crates/ui/src/emoji.rs`): acciones al
  pasar el ratón, selector de emojis (búsqueda en español e inglés, recientes, categorías, teclado), portada de
  color o imagen (por el almacén de adjuntos), descripción, propiedades de los 7 tipos del Folio anterior,
  «Editada …» y etiquetas. Dependencia nueva: `emojis` 0.9.1 (MIT o Apache-2.0, Unicode-3.0).

Probado en Linux bajo Xvfb con xdotool. Sin probar: Windows y macOS, ratón real, una portada en libreta
cifrada, el selector de ficheros nativo, refresco de la cabecera al restaurar del historial. Pendiente:
icono de carpetas (no tienen cabecera), recordar qué filas están desplegadas, «Ancho completo», carpetas con
su icono en Ctrl+K. En Linux algunos emojis salen en blanco y negro (fuente de emoji de GPUI). El Markdown
que escribe el MCP/Quill (tablas como texto) lo lleva otra sesión: el fallo es `markdown_blocks` en
`crates/quill/src/actions.rs`, que no usa el lector de `crates/interop/src/mdin.rs`.

Segunda pasada (mismo día, pedida por el dueño): icono de carpetas desde el árbol (el selector es su propia
vista, `emoji_pop.rs`, compartida con la cabecera), filas desplegadas recordadas por libreta
(`tree_state.rs`, en el `kv` de la libreta), «Ancho completo» en el menú «…» de la cabecera, Ctrl+K con
icono de carpeta y búsqueda por comienzo de palabra («Vac» encuentra «Vacía»), pestañas del selector con
emojis en vez de iconos, y emojis en color en Linux: copia de `cosmic-text` 0.19.0 en `vendor/` con
`[patch]` que prueba las fuentes de emoji en color antes que «DejaVu Sans» (ver `vendor/cosmic-text/FOLIO.md`;
la herramienta de licencias cuenta lo que hay en `vendor/` como de terceros). Probado en Linux bajo Xvfb.

Tercera pasada (mismo día, acordada con el dueño: «que se parezca a Notion»): una página normal no muestra
metadatos; «Última edición» va al final del menú «…»; las etiquetas son la propiedad «Etiquetas» (selección
múltiple; las `tags` antiguas se migran sin perder nada); una fila por propiedad como en Notion; visibilidad
por propiedad («Mostrar siempre», «Ocultar si está vacía», «Ocultar siempre») con «N propiedades más»;
«Plegar propiedades» en el menú «…». Importar de Notion: las líneas «Nombre: valor» de las filas de una base
de datos pasan a propiedades con su tipo (`crates/interop/src/notion_props.rs`; formato tomado de
exportaciones reales de los activos de prueba de AppFlowy-Collab; el formato en español es supuesto, sin
exportación real) y las etiquetas del front matter van a las de la página. Sin probar en la app: una
importación de Notion real de punta a punta.

## Quill usa servidores MCP de fuera y Copilot con herramientas (2026-12-15)

- Hecho: cliente MCP propio (`crates/mcp/src/client/`: stdio, Streamable HTTP, cabecera u OAuth), Ajustes › Quill ›
  «Herramientas externas» (añadir, pegar la configuración de Claude Desktop/Cursor/VS Code, probar, reglas por
  herramienta), tarjeta de permiso en cada uso y lo que devuelven tratado como datos de fuera. Copilot puede usar
  esos servidores y el de Folio si se enciende «Dejar que GitHub Copilot use herramientas» (apagado por defecto),
  con sus herramientas propias apagadas (`--available-tools=` y `--disable-builtin-mcps`: antes no se apagaban).
- Sin probar: OAuth desde la interfaz en un navegador real, servidores reales (Jira) y una cuenta real de Copilot.
  Windows y macOS: solo compila.

## Registro útil en toda la app (2026-12-15, rama `claude/registros-utiles`)

- Pedido por el dueño: el registro no servía para encontrar fallos (`quill: fallo tipo=context` sin el porqué) y la
  mayoría de áreas no registraban nada; unos 150 `eprintln!` se perdían en Windows.
- Crate nuevo `crates/log` (`folio-log`; la app lo reexporta como `crate::diag`), usado por llm, quill, mcp,
  meeting, store, interop, update y secrets. Texto técnico (`text`, `err`, `err_chain`) limpiado: carpeta
  personal, usuario, nombres registrados, comillas, claves y tokens (`sk-`, `AIza`, `Bearer`, `key=`…) y
  correos. Siempre detallado, Debug incluido, sin opción de apagarlo (dueño, 2026-12-15); líneas repetidas
  agrupadas; 5 ficheros de 4 MB (20 MB); puente del crate `log` (gpui, wgpu, reqwest…); informe de fallo con 150 líneas.
- El registro va en inglés (eventos, campos y palabras fijas), decidido por el dueño para seguir el estándar; la
  interfaz sigue en español.
- `LlmError::detail`: estado HTTP y texto del servidor, solo para el registro. Todas las peticiones a modelos
  pasan por `folio_llm::logged` (inicio, fin, fallo).
- Procesos hijos con su stderr en el registro: worker de reuniones (y el log de carga de whisper.cpp), worker
  de Quill y llama-server (solo líneas seguras, con prueba), Copilot CLI (filtrado) y servidores MCP externos.
- Instrumentado por áreas: Quill (pregunta, prompt, recuperación, herramientas, memoria, índice), MCP,
  reuniones (worker, dispositivos, ciclo, modelos, llamadas), libreta (apertura, migraciones, escritura,
  copias, importar/exportar, llavero, desbloqueo), calendario y cuentas (HTTP, OAuth, sincronización),
  actualizador y sistema (arranque, bandeja, instancia). Cada aviso de error en pantalla deja una línea con su
  origen (fichero:línea).
- Probado: pruebas del espacio de trabajo en verde; Folio abierto con libreta temporal y Quill simulado, registro
  revisado (arranque, copia, pregunta de principio a fin). Sin probar: proveedores reales, una reunión real,
  calendario con cuenta real; el stderr real de Copilot y de servidores MCP. macOS y Linux: solo compila.

## Contexto de los modelos en la nube y consumo (2026-12-15)

- El dueño vio que con GitHub Copilot en «auto» Quill marcaba 32K, igual que su nivel local: todos los modelos en la
  nube usaban 32K fijos. Decidido: leer el máximo real y elegir nivel (Ahorro, Normal por defecto, Amplio, Máximo)
  en la tarjeta de cada conexión, calculados sobre el máximo de cada modelo (1/8, 1/4, 1/2, todo), sin cifras fijas. Detalle en `docs/QUILL_ARQUITECTURA.md` (Contexto).
- Probado en la app (Windows, conexión OpenAI sin clave): la tarjeta, los cuatro niveles y que se guardan. Pruebas
  de la lectura con Claude, Gemini y Mistral contra servidores de imitación. Sin probar: con claves reales, y si
  Copilot CLI envía `usage_update` (lo dirá el registro tras una respuesta).
- Consumo: maqueta `crates/ui/mockup/quill/consumo.html` para que el dueño la valide antes de hacer nada. Primera
  revisión del dueño: nada de consumo por mensaje, solo el total de la conversación en una esquina. Segunda: el total abre Ajustes › Quill › Consumo; «Compactar ahora» en la tarjeta del medidor; consumo por conexión (dos claves de OpenAI, dos filas) y sin «Poner a cero». Aprobada salvo esos cambios, ya hechos en la maqueta.
- Probado contra las API reales con claves de un proyecto de prueba del dueño (`crates/llm/tests/live_context.rs`, solo corre con `FOLIO_TEST_GEMINI_KEY`/`_ANTHROPIC_KEY`/`_MISTRAL_KEY`): Claude dice 1M en todos sus modelos; Gemini 1.048.576 en los de texto (8K los de voz, 32K el de imágenes).
- Más proveedores (dueño: «lee documentación»): DeepSeek dice `context_window` en `/models`; OpenAI y Meta no lo dan
  por la API, pero lo publican en sus páginas oficiales en Markdown (`developers.openai.com/api/docs/models/<id>.md`,
  «Maximum input tokens»; `dev.meta.ai/docs/models.md`, columna «Context window»), que Folio lee sin clave
  (`folio_llm::model_docs`). Probado contra las páginas reales (OpenAI 922.000, Meta 1.048.576). GitHub Copilot: Folio
  pregunta con su orden `/context`, que no usa el modelo. Si un proveedor responde «no cabe» y dice su cifra (Meta lo
  documenta), se usa esa cifra; si no, 3/4 de lo enviado.
- Consumo hecho (`settings_usage.rs`, `usage.rs`): total de la conversación en la cabecera, línea en el medidor y
  Ajustes › Quill › Consumo por conexión, con límite blando opcional. Probado en la app con el proveedor falso.
- Gasto estimado (dueño, 2026-12-15: «el uso de Copilot 100 %» y «la estimación en euros y dólares de las propias
  claves»): `prices.rs` + `folio_llm::pricing` leen el precio de cada modelo de la página oficial de precios del
  proveedor (OpenAI, Anthropic, Google, Mistral, DeepSeek; una vez al día, mientras llega la respuesta) y el cambio
  del día del BCE. Se muestra «≈ 0,45 US$ · 0,42 €», marcado como estimado, sin descuentos de caché. Si la página no
  se lee, no hay cifra. De Meta no se encontró una página de precios legible: sin estimación. Lectores probados contra
  las páginas reales (`FOLIO_TEST_DOCS=1`, `live_prices.rs`); la pantalla, en la app con un precio de prueba. En la
  cabecera del chat solo euros; en la tarjeta y en Consumo, las dos monedas.
- Copilot: tras cada respuesta, Folio lanza `/usage` en la misma sesión (no usa el modelo) y suma los créditos de IA
  de esa pregunta. La cuota del mes que queda (desde el 1 de junio de 2026, créditos de IA: Pro 1.500, Pro+ 7.000,
  Max 20.000) no la da ni el CLI ni ACP; la API REST de facturación necesita un token del usuario con permisos de
  facturación y solo da lo gastado. Queda el enlace a GitHub. `/context` y `/usage` están sin probar con el Copilot
  CLI real (su formato no está documentado): si no se entiende la respuesta, no se muestra cifra y el registro lo dice
  (`acp: context asked`, `acp: session usage`).
- Pendiente (dueño, para otra tarea): elegir el esfuerzo de razonamiento en los modelos en la nube.

## Ventana más limpia: navegación, Quill e Inicio (2026-12-15, rama `ui/ventana`)

- Pedido por el dueño: «Notas» no tenía sentido en el menú, la lista era larga, Quill estaba en muchos sitios y
  faltaban animaciones. Maqueta `crates/ui/mockup/ventana/index.html`, aprobada entera.
- Barra lateral (`folio_ui::sidebar_nav`): Inicio, Tareas, Calendario y Reuniones, en **iconos** (por defecto) o en
  **lista**; se elige en Ajustes › Apariencia y en «Hazlo tuyo» del primer uso. Papelera y Ajustes, al pie. La marca
  del árbol y la de la navegación se deslizan; plegar el árbol está animado.
- Quill tiene un solo sitio (`quill/corner.rs`): un botón que **flota** abajo a la derecha en todas las pantallas y
  se aparta del panel derecho; si el usuario lo prefiere, en las páginas se queda **al pie de la barra de iconos**
  (Ajustes › Quill › General, o clic derecho sobre él). De ahí sale el chat pequeño, al lado o a pantalla completa, siempre
  la misma conversación. Ya no está en el menú, ni en las pestañas, ni como icono de la barra derecha. Ctrl+J lo abre
  y lo cierra; Esc va de completa a pequeño y a cerrado; Ctrl+K ofrece «Preguntar a Quill».
- Página: ruta y «⋯» arriba; la barra de formato aparece al seleccionar texto (la fija sigue en Ajustes › Editor). Las
  pantallas ya no abren pestañas: las pestañas son solo páginas (y el grafo).
- El foco del teclado se dibuja por dentro del control: por fuera, tapaba con un bloque los iconos sin fondo.

- Inicio: paisaje dinámico (hora real, cuatro escenas, seis colores, movimiento) e imagen propia. Sin compilar ni probar en
  macOS y Linux fuera de la CI.
- Controles: hover, pulsado, selección, deslizador, interruptor y menús animados en `folio-ui` y en los controles hechos a
  mano. Quedan instantáneas a propósito las filas de listas largas.
- Arreglado: un cambio hecho desde Inicio o Tareas en una página abierta en pestaña no se veía en ella y podía perderse al
  editarla (`reread_page`).

### Primer uso con Quill de guía (2026-12-15)

- Maqueta `crates/ui/mockup/onboarding/quill.html`, aprobada por el dueño en su segunda versión; detalle en `NOTAS.md`.
- Dos mitades: la escena (`onb_scene.rs`: paisaje, Quill, objeto de la derecha y despedida) y los pasos (`onboarding.rs` y
  `onboarding/`: estado, ajustes reales, descargas).
- Probado en la app en Windows, tema oscuro: recorrido sin cifrar entero; cifrado por tramos; reanudar desde la clave y
  desde «Hazlo tuyo»; los ajustes de esos pasos y sus ficheros; descarga real de Whisper Tiny; Quill con clave inventada
  contra un servidor de imitación; despedida.
- Sin probar: cifrado de una sola vez, saltarlo todo, saltar la clave con su aviso, «Nueva libreta», «Volver a ver la
  bienvenida», «Traer lo que ya tengo» con una importación, 960×600 con los pasos reales, tema claro en casi todas las
  tarjetas, desbloqueo rápido, elegir otro dispositivo de audio, cancelar la descarga desde la píldora, Ollama, LM Studio y
  Copilot conectados, llavero y proveedor reales, «Reducir movimiento» en la despedida, macOS y Linux.
- Pendiente: el Folio pequeño no enseña la imagen propia de Inicio.

## Tareas: qué es una tarea, hoja de detalle y fechas (2026-12-16, rama `arreglo/tareas`)

Fallos que encontró el dueño usando Tareas y el Kanban:

- **Qué cuenta como tarea.** Una casilla suelta (`todo`) ya no es una tarea: no sale en Tareas, ni en Inicio, ni en el
  contador. Lo son los bloques `task` (los del tablero incluidos) y las casillas a las que se les puso fecha o
  prioridad. El bloque `todo` se llama «Casilla» en los menús. La captura rápida crea siempre un bloque `task`;
  lo capturado antes sin fecha era un `todo` y se queda solo en su página.
- **Estado** no hacía nada porque su menú se pintaba debajo de la hoja: la hoja es ahora la capa más baja.
- **Barra espaciadora:** las teclas de la tarjeta solo valen con el foco en el tablero y la hoja cerrada.
- **Fechas:** selector de día y hora (`task_when.rs`) para fecha límite e inicio, también en las subtareas y en el
  menú de detalles de la tarea en la página. Sigue admitiendo texto («mañana 9:30»).
- **Descripción:** editor de bloques dentro de la tarea (`CompositeView`, `Mode::Document`), crece con el contenido.
  Se guarda como Markdown en `description` (lo que leen la app antigua, Quill y la búsqueda) y, si eso no basta
  para recuperar los bloques, también en `descriptionBlocks`. Manda el texto si los dos no coinciden.
- **Prioridad:** se pueden elegir los cinco niveles que ya guardaba el formato.

Probado en Windows con libretas temporales. Sin probar: Ctrl+Z dentro de la descripción, tema claro, «Reducir
movimiento», macOS y Linux. Sin hacer: prioridades propias (pedido por el dueño como deseo).

## Propuesta: Quill y la web, y guardar una web como página (2026-12-16; decidido y hecho, ver «Hecho» al final)

Pedido del dueño: valorar un navegador integrado y que Quill pueda usar la web. Maqueta:
`crates/ui/mockup/quill/web.html` (cuatro marcos), pendiente de que el dueño la valide.

**Qué hacía la app anterior.** No tenía navegador ni web para la IA. Solo un WebView (`webview_windows`)
dentro del bloque `embed`, para YouTube y webs incrustadas (`FolioApp/docs/FEATURES.md`, tipos de bloque).

**Navegador integrado: se propone no hacerlo.**
- GPUI 0.3.0 no tiene WebView. Habría que usar `wry` (WebView2 / WKWebView / WebKitGTK), que pone una
  ventana nativa encima de la de Folio: los menús y popovers de GPUI quedan debajo, el foco y el teclado se
  pelean con los de Folio, y en cada sistema se comporta distinto. Con la regla de los tres sistemas es mucho
  mantenimiento.
- Un navegador lleva cookies, sesiones, descargas y riesgo de páginas que imitan inicios de sesión, y nadie lo
  usaría en lugar del suyo.
- Si hace falta más adelante, `wry` solo para el bloque `embed` (vídeo), como la app anterior.

**1. Guardar una web como página (sin Quill), marco 4.**
- Entradas: «Nueva página › Desde una web» en el árbol, «Guardar como página» en una cita de Quill y pegar
  una dirección en una página vacía.
- Folio descarga la página, se queda con el artículo (sin menús, pies ni anuncios) y lo convierte en bloques
  con el importador de Markdown de `folio-interop` (`mdin.rs`), el mismo de Quill y el MCP. **No escribir
  otro.**
- La página guarda «Fuente» (dirección) y «Guardada» (fecha) como propiedades. Las imágenes se descargan a
  los adjuntos de la libreta, cifrados si lo está. No se ejecuta JavaScript ni se guardan cookies.
- Vista previa antes de guardar, con lo que se quitó, y elección de la página padre.

**2. Quill con la web, marcos 1 a 3.**
- Dos herramientas nuevas en `folio-quill::tools`, de leer (no preguntan):
  - `leer_web(url)`: descarga y limpia como en el punto 1; devuelve el texto por trozos, envuelto como datos.
  - `buscar_web(consulta)`: devuelve títulos, direcciones y fragmentos.
- Ajustes › Quill › Web: «Dejar que Quill use la web», **apagado por defecto**. Buscador: «Solo leer
  enlaces» (sin buscar), Brave Search o Tavily con la clave del usuario (en el llavero, `quill/web/<id>`),
  SearXNG propio, o la búsqueda que ya traen OpenAI, Claude y Gemini (no sirve con modelos de este equipo).
  Además, un servidor MCP de búsqueda conectado como herramienta externa ya funciona hoy.
- Las webs se citan como las páginas (ficha con el dominio; abrir en el navegador del sistema o «Guardar como
  página»). La línea de lo que salió del equipo dice la búsqueda y las descargas, aunque el modelo sea local.
- **Texto ajeno**: leer una web marca el turno como `tools::Taint`, igual que una reunión. Los cambios
  preguntan aunque la regla sea «Siempre», con el aviso «Has pedido esto después de que Quill leyera una
  web» y «No» como tercer botón. Lo que pide la propia web se muestra citado como dato y sin «Permitir
  siempre». La prueba de inyección de `crates/quill` se amplía con una web que pide borrar páginas.
- **Direcciones locales**: `read_web` y el punto 1 no abren `localhost`, direcciones de este equipo ni de la
  red local (IPv4 e IPv6 privadas, enlace local), tampoco tras una redirección ni por un nombre que resuelva
  a ellas. Sin esto, una web podría hacer que Quill llame al servidor MCP de Folio (`127.0.0.1:45831`). Es el
  «bloqueo de redirecciones locales» que ya estaba pendiente, y vale también para las imágenes remotas.
- Límites: tamaño máximo de descarga, tiempo de espera, solo `http`/`https`, y un número máximo de webs por
  turno.

**Orden propuesto.** Después de la ronda de cierre del acceso anticipado. Primero el punto 1, que es útil sin
Quill y le da contenido; después las dos herramientas, que reutilizan el registro, los permisos y el `Taint`
que ya existen. Todo en los tres sistemas desde el principio (no hay nada propio de un sistema).

**Por decidir el dueño:** si se hace; qué buscadores se ofrecen (y cuál «Recomendado»); si «Guardar como
página» descarga las imágenes siempre o lo pregunta.

### Hecho (2026-12-16, rama `claude/editor-zen-historial`)

Decisiones del dueño: sin navegador integrado; «Guardar como página» es una opción del menú al pegar un enlace (no un
diálogo); buscadores europeos, privados y normales; nada preseleccionado (tampoco Google): se elige en el primer uso,
como en los navegadores; listas largas no, desplegables.

- `crates/web` (`folio-web`): descarga segura (`guard.rs`: sin direcciones locales ni privadas, también tras DNS y
  redirecciones; `fetch.rs`: límites de tamaño y tiempo, sin cookies ni JS), artículo a Markdown (`article.rs`,
  dom_smoothie + htmd), búsqueda (`search.rs`) y catálogos (`engines.rs`). En debug, `FOLIO_WEB_TEST_ALLOW_LOCAL=1`
  deja leer de 127.0.0.1 para probar.
- Buscadores de Quill (API oficial con la clave del usuario, `quill/web/<id>` en el llavero): Staan (Qwant + Ecosia),
  Mojeek, Brave, Kagi, SearXNG, Tavily, Exa, Perplexity, You.com, Linkup. Sin API para terceros: Google (cerrada a
  clientes nuevos), Bing (retirada en 2025), DuckDuckGo, Startpage; leer sus páginas de resultados va contra sus
  condiciones y no se hace. Staan, sin documentación pública legible: petición copiada de Open WebUI, sin probar con
  clave real.
- «La búsqueda de tu proveedor de Quill» (`folio_llm`, `native_web_search`): Gemini (Google, en una petición aparte
  porque no admite herramientas a la vez) y Claude. OpenAI (Folio usa Chat Completions) y Mistral (solo en su API de
  agentes): no. Condiciones de Google: lo de Gemini no pasa a la memoria ni se guarda como página; sus «sugerencias de
  búsqueda» se muestran como botones con sus enlaces (aproximación: Folio no pinta su HTML).
- Quill: `web_search` y `read_web` (`crates/quill/src/web.rs`, `app/src/quill/web_tools.rs`), solo con el interruptor
  de Ajustes › Quill › Web encendido (apagado por defecto); fuentes web citadas; lo leído en la web cuenta como
  contaminación (los cambios después preguntan siempre, sin «Permitir siempre»); nunca por MCP ni Copilot.
- «Buscar en …»: abre la búsqueda en el navegador del usuario (Folio no lee esa página). 26 buscadores
  (`BrowserEngine`, secciones Recomendados, Privacidad y, en «Más buscadores», Europa, Regionales y Con IA; etiquetas
  «Índice propio», «Usa Bing»…). Desplegable en Ajustes › General (`settings_browser_search.rs`) y pestaña «Buscador»
  en «En tu equipo» del primer uso (cuadrícula en orden al azar). Logos en `crates/ui/assets/search-engines/`
  (fuentes en `SOURCES.md`; el de Phind, dibujado).
- «Guardar como página» (`web_save.rs`): al pegar un enlace y en las fuentes web de Quill; subpágina con «Fuente» y
  «Guardada», imágenes en los adjuntos (cifradas si la libreta lo está).

Sin verificar: buscadores y Gemini/Claude con claves reales; libreta cifrada con imágenes; «Reducir movimiento»;
cancelar un guardado (no se puede todavía); macOS y Linux solo compilan.

**Gemini y la búsqueda de Google (2026-12-20).** El dueño vio que con Gemini la búsqueda fallaba siempre y que Quill buscaba antes de
cada pregunta. Causa: la búsqueda de Google por Gemini no está en el plan gratuito de la API («Not available» en
<https://aistudio.google.com/docs/pricing>; 2.5 Flash-Lite tendría 500 al día, sin confirmar); una clave gratuita recibe al instante un 429 «You
exceeded your current quota». Cambios: la búsqueda de Gemini es ahora `web_search` (una petición aparte, solo cuando el modelo la
pide; antes se lanzaba en cada pregunta), con `read_web` después como con cualquier buscador; un 429 de cuota se explica al usuario y
marca esa conexión (en memoria, hasta cerrar Folio) para no ofrecer la búsqueda; Ajustes › Quill › Web lo dice y tiene «Comprobar de
nuevo» (`web_tools::is_no_grounding`, `recheck_search`). Las reglas del modelo piden decidir antes si hace falta buscar. La API no
permite preguntar el plan de una clave: solo se sabe cuando Google contesta. Sin probar en la app con una clave real.

**Búsqueda básica, sin clave (2026-12-20).** El dueño quiere que se pueda buscar sin clave ni servidor propio. Investigado: no hay
opción buena, gratis y sin clave (SearXNG lee buscadores por detrás y no se puede incluir en Folio; las instancias públicas suelen
cerrar el JSON). Elegido por el dueño: «Búsqueda básica» (grupo «Sin clave», `Engine::Basic`, `Needs::Nothing`) = Wikipedia en el
idioma de Folio (API de MediaWiki, User-Agent con la dirección del repositorio, peticiones en serie) + Marginalia (`api2`, cabecera
`API-Key: public`). Se avisó al dueño de que la clave `public` es «para probar», comparte límite con todo el mundo y sus resultados
son CC-BY-NC-SA 4.0 (no comercial); la quiso igualmente. Si una de las dos falla, valen los resultados de la otra; si fallan las
dos, Quill dice por qué. Probado en la app (Windows): una pregunta con el proveedor falso busca y cita es.wikipedia.org; «Probar» en
Ajustes da resultados; el 2026-12-20 Marginalia contestaba 429 «Daily Limit Exceeded» con la clave pública. Siguiente paso
propuesto: pedir a Marginalia una clave para Folio y, con Folio Cloud, una búsqueda con cuota por cuenta (permiso escrito del
proveedor antes: Brave no lo permite sin plan a medida).


## Editor y ventana: zen, historial, pegar Markdown, embeds, bloquear página y matemáticas en línea (2026-12-16, rama `claude/editor-zen-historial`)

- **Modo zen** (F11 o menú «…» › «Modo zen»): solo la página, a 740 px y centrada, con pantalla completa del sistema
  (se restaura al salir); botón «Salir del modo zen» que aparece al mover el ratón. Al cambiar de pantalla se sale.
- **Historial atrás/adelante** (`nav_history.rs`): páginas y pantallas, tope 100. Botones ← → junto a las pestañas,
  botones laterales del ratón, Alt+←/→ (Cmd+[ / Cmd+] en macOS). No guarda la vista previa de una versión ni la página
  de una reunión. `kdrive.ps1` tiene `xback:x,y` / `xfwd:x,y` (botones laterales por PostMessage).
- **Pegar Markdown de varias líneas**: crea bloques con `folio_interop::markdown_to_blocks` (página y columnas); la
  prosa de varias líneas sigue siendo texto (`paste::looks_like_markdown`). Prueba: escribir `<<pastemd>>` con
  `FOLIO_TEST_CLIPBOARD=memory` y `FOLIO_TEST_PASTE_TEXT`.
- **Embeds con vista previa** (`embed_preview.rs`): YouTube, Vimeo y Spotify por oEmbed, Open Graph para el resto.
  GPUI no tiene vista web: es una tarjeta rica que abre en el navegador, no un reproductor. Con «imágenes remotas»
  apagado no descarga nada hasta pulsar «Cargar vista previa». Pegar una URL ofrece «Insertar con vista previa».
- **Bloquear página** (`locked` en los metadatos, sin migración): no se edita nada de la página; aviso con
  «Desbloquear»; candado en la cabecera. Quill y MCP rechazan cambiarla (`actions::plan`/`apply`).
- **Matemáticas en línea** `\( … \)` (`inline_math.rs`): se dibuja con `folio_formula` cuando el cursor está fuera,
  sobre un hueco invisible del mismo largo en bytes (GPUI no admite objetos dentro de una línea). Botón ∑ y `/`
  «Ecuación en línea». La app antigua solo insertaba los marcadores.
- Probado en Windows con los guiones. Para el dueño: Ctrl+V real, Alt+flechas, botones 4/5 de un ratón real, «Reducir
  movimiento». macOS y Linux: solo compila. Pendiente: las fracciones en línea salen pequeñas (se encogen a la
  altura de la línea); el primer clic en una fórmula de un bloque no editado deja el cursor al lado; con imágenes
  remotas encendidas cargan todos los embeds de la página a la vez; F11 muy seguido puede dejar la pantalla completa;
  Quill puede deshacer un cambio suyo en una página que se bloqueó después.

## Ajustes por libreta (2026-12-19)

Decidido por el dueño tras repasar qué era global: es de la libreta lo que decide qué datos suyos salen, se aprenden o
se protegen; lo visual y lo del equipo sigue siendo global.

- **Por libreta** (`crates/app/src/notebook_prefs.rs`, kv `settings.notebook`, cifrado con la libreta): bloquear tras
  inactividad y al minimizar, «Grabar sin preguntar» y sus calendarios, proveedores en la nube aceptados por Quill,
  «Aprender de» (con sus permisos de nube) y qué servidores MCP externos se usan. La configuración y las claves de los
  servidores siguen siendo globales; el servidor MCP propio ya tenía su lista de lectura por libreta.
- Los ficheros globales (`settings.json`, `meetings.json`, `quill.json`) guardan el valor de partida: una libreta sin
  ajustes propios toma esos al abrirse y se los queda. Todo guardado de esos ficheros pasa por `notebook_prefs::for_file`.
- En Ajustes, esas filas llevan la marca «Solo esta libreta».
- Probado en la app (Windows, `kdrive.ps1`): «Aprender de › Notas» y «Grabar sin preguntar» se guardan en la libreta y
  no en el fichero; al reabrir y al cambiar de libreta cada una conserva lo suyo. Sin probar en la app: las filas de
  bloqueo (solo salen con la libreta cifrada), retirar un proveedor y los servidores externos. macOS y Linux: solo
  compila (nada propio de sistema).

## Secciones por libreta e importar teamspaces de Notion (2026-12-19, PR #57)

Pedido por el dueño: algo parecido a los teamspaces de Notion. Maqueta aprobada en `crates/ui/mockup/secciones/`.

- Almacén (`crates/store/src/sections.rs`): una sección es una página de primer nivel con `isSection: true` en su
  `extra`, sin tabla nueva ni migración. Con secciones, ninguna otra página queda en la raíz: `create_page(None)` va a
  la primera sección y `move_page` se niega. Crear la primera mete lo que había en «Páginas» (`ensure_sections`).
  `delete_section` mueve las páginas a otra sección o las manda a la papelera.
- Barra lateral (`chrome.rs`, `tree.rs`, `tree_ui.rs`, `tree_dnd.rs`, `move_dialog.rs`, `search.rs`; componente
  `TreeSectionRow` en `crates/ui/src/navigation.rs`): cabecera con plegar (se recuerda por libreta: en
  `ui.tree_expanded` el id de una sección quiere decir plegada), «…» y «+», «Nueva sección» en el menú «+» de «Notas» y
  al final de la lista, menú (renombrar, icono, plegar las demás, subir/bajar, exportar, pasar a una libreta nueva,
  borrar: a otra sección, a la papelera o, si es la última, dejarlas sueltas), arrastrar páginas entre secciones y
  secciones entre sí, «Mover a…» sin la raíz, la sección en Ctrl+K y en la ruta de la página.
- Notion (`crates/interop/src/notion_spaces.rs`, `import.rs`): un teamspace es una carpeta sin id justo debajo de
  `Export-<uuid>/` sin página emparejada. Cada uno pasa a sección o, si se elige, a su propia libreta
  (`ImportOptions::teamspaces`, `teamspaces_flat`; `notion_teamspaces` los lista sin importar). Arreglado con una
  exportación real: las carpetas nombradas solo con un id son transparentes, la carpeta de subpáginas (sin id) se
  empareja por título, las carpetas llevan `isFolder`, y los enlaces a páginas que no venían van en su propia línea.
  Importar a una libreta con secciones sin teamspaces crea una sección «Importado · …».
- «Pasar a una libreta nueva…» (`notion_spaces::copy_children`, `Job::SectionOut`): copia por Markdown a una libreta
  nueva y, solo si sale bien, manda la sección a la papelera.
- Probado: `x.ps1 test --workspace`; los controles en la app en Windows con `kdrive.ps1` (lo hicieron los agentes).
  Sin probar: atajos con Ctrl/Alt, «Reducir movimiento», «Pasar a una libreta nueva…» en la app (la nueva sale sin
  cifrar aunque la de origen lo esté; se avisa), macOS y Linux (solo compila). Pendiente: restaurar una sección cuando
  la libreta ya no tiene secciones deja las páginas sueltas encima de ellas (se ven y se arrastran, pero no se pueden
  volver a la raíz).

## Importar OneNote (2026-12-19, rama `claude/onenote`)

Pedido por el dueño; la app antigua no lo tenía. Decidido con él: **desde los archivos**, sin internet (la API de
Microsoft Graph queda para más adelante, para las libretas de trabajo que solo están en la nube: no trae la tinta y
limita a unas 400 peticiones por hora).

- Lee con `onenote_parser` 2.1 (MPL-2.0, sin modificar; función `onepkg` para los `.onepkg`): `.one` (una sección),
  `.onetoc2` o la carpeta de la libreta, `.onepkg` (exportación del OneNote de escritorio de Windows) y el ZIP que da
  «Exportar libreta» en OneNote para la web. Funciona con los archivos del OneNote de escritorio y los de OneDrive.
- `crates/interop/src/onenote.rs` escribe la libreta como una carpeta de Markdown con marcadores `folio-block` (cada
  bloque llega tal cual lo escribiría Folio) y el importador común la lee: mismas comprobaciones, misma transacción,
  y hereda lo que haga el importador con las secciones de Folio (rama `claude/secciones`). El enganche en `import.rs`
  son cuatro líneas, para no chocar con esa rama.
- Equivalencias: grupos de secciones y secciones de OneNote → carpetas de Folio (`isFolder`); páginas y subpáginas
  (niveles) → páginas y subpáginas, en su orden, con sus fechas; títulos h1–h3, cita y código por el estilo del
  párrafo; listas con viñetas y numeradas con su sangría; casillas → `todo` (marcadas o no); demás etiquetas
  (Importante, Pregunta…) → etiquetas de la página; negrita, cursiva, subrayado, tachado y enlaces web; tablas;
  imágenes y archivos adjuntos; **tinta → lienzo** con los mismos trazos (los trazos seguidos de una página van
  juntos; la escritura a mano dentro de un párrafo, en un lienzo debajo).
- Aproximado y contado en el resumen: la disposición libre de la página (contenedores en columnas quedan uno debajo
  de otro), colores del texto (letra y resaltado pasan al más parecido de los de Folio), ecuaciones (como texto), enlaces a otras páginas de OneNote (como texto), imágenes
  o archivos dentro de celdas, vídeos incrustados (queda su imagen). La papelera de OneNote no se importa.
- Pruebas: `onenote_section_as_file_folder_and_zip` con una muestra MIT de Microsoft (`crates/interop/testdata/onenote`,
  con su licencia) y `FOLIO_TEST_ONENOTE_DIR=<carpeta>` para pasar todas las muestras públicas de onenote.rs (las de
  Joplin son AGPL: solo en local, nunca en el repositorio). Probado en la app en Windows (diálogo Importar, árbol,
  página con tinta, listas, casillas, tablas e imágenes). macOS y Linux: «solo compila» hasta que pase la CI.
- Sin hacer: Graph para libretas solo en la nube; elegir una carpeta que tiene dentro varias libretas (hay que elegir
  cada una); si el dueño quiere, cada libreta de OneNote como sección de Folio (hablarlo antes, como con Notion);
  una libreta real grande (las muestras de más de 50 MB no se probaron en la app).

## Marco propio de la ventana y menú único (2026-12-19, rama `claude/onenote`)

Pedido por el dueño: la misma ventana en los tres sistemas y usar la barra de menús de macOS. Maqueta aprobada:
`crates/ui/mockup/marco/index.html` (su cajón «Notas» resume lo decidido).

- **Barra de título propia** (`titlebar.rs`): la tira de pestañas es la barra. Fila de arriba a todo el ancho: celda sobre
  la barra lateral («≡» en Windows y Linux, sitio para los semáforos en macOS, ← →), pestañas con un hueco que mueve la
  ventana, y botones de ventana. Debajo, barra lateral | principal | panel. Zen (F11) pliega la fila entera.
  - Windows: `appears_transparent`; huecos `WindowControlArea::Drag` y botones `Min/Max/Close` (Windows hace Snap,
    doble clic y menú del sistema). Un área Drag nunca envuelve nada que se pulse: gpui la elige aunque haya algo encima.
  - macOS: semáforos del sistema dentro de la fila (`traffic_light_position`), `app_owns_titlebar_drag` y
    `start_window_move`; doble clic con `titlebar_double_click`.
  - Linux: pide decoraciones propias; con marco del sistema no pinta botones; con las suyas, botones redondos (Adwaita),
    sombra, esquinas y bordes para estirar (`window_frame.rs`).
- **Menú único** (`app_menu.rs`, `app_menu_ui.rs`): una sola definición. macOS: barra de menús (Folio, Archivo, Edición,
  Ver, Ir, Reunión, Ventana, Ayuda) y menú del Dock. Windows y Linux: botón «≡» (también F10) con los mismos menús;
  lo del menú «Folio» va abajo. Cada entrada llama a una función que ya existía; atajos solo del keymap (nuevos: F10 fuera
  de macOS; ⌘Q, ⌘H, ⌥⌘H, ⌘M, ⌃⌘F solo en macOS). «Reunión» sigue el estado de la grabación.
- Fuera por no existir la función: «Barra lateral» (no se puede ocultar), «Atajos de teclado» (no hay pantalla),
  «Grabar desde el próximo evento». La lista de salto de Windows (`set_dock_menu` también la hace) no se usa: lo cubre
  la bandeja.
- Estado: compila y pasan las pruebas de `folio-app` y `folio-ui`. En Windows se vio en la app maximizar/restaurar, el
  «+», ← y F11. **Sin probar** (el dueño pidió parar las pruebas; las hará otro agente): arrastrar, doble clic, clic
  derecho, el menú de «Ajustar», Aero Snap, botones atenuados sin foco, el «≡» con ratón y teclado (F10, que no se cuelen
  teclas al editor), Edición › Copiar sobre el editor. macOS y Linux: «solo compila» (alto de los semáforos estimado).

## Idiomas: español e inglés (2026-12-20, rama `claude/jolly-curie-h3qnhv`)

Pedido por el dueño: «traducir la app al inglés». Decidido con él: selector (español, inglés y «Sistema»; por defecto
el del sistema), formato Fluent, todo de una vez, y que sigan el idioma también Quill, el contenido que Folio crea y
las exportaciones. Cierra la decisión abierta «Formato de internacionalización en Rust» (la app Flutter tenía 6
idiomas con ARB; con Fluent añadir otro es añadir una carpeta `locales/<código>` y su variante en `Lang`).

- Crate `crates/i18n` (`folio-i18n`): `tr!`, `tr_static!`, `lang()`/`set_lang`, `pick`, `decimal`, `resolve`.
  Ficheros por área en `locales/{es,en}/`, incrustados por `build.rs`. Unos 6.800 mensajes por idioma en 100 ficheros.
- Ajuste «Idioma» en Ajustes › Apariencia y selector en la bienvenida del primer uso; `App::language_changed`
  rehace menús, bandeja y ventanas. `FOLIO_LANG` para pruebas.
- Quill: contesta en el idioma de la pregunta; resúmenes de reuniones, recuerdos, títulos propuestos y nombres de
  hablantes, en el idioma de la interfaz (se le dice al modelo «Write … in Spanish/English»); el editor, en el del texto.
  Cambio: el resumen de una reunión sale en el idioma de la interfaz (antes, en el de la reunión).
  Corrección (2026-12-20): lo que solo lee el modelo va siempre en inglés, escrito en el código y no en `.ftl`:
  instrucciones, nombres y argumentos de herramientas (`search`, `read_page`, `add_blocks`…), descripciones,
  resultados, errores y etiquetas (`<source>`, `<data>`, `<profile>`…). Los nombres en español de antes se siguen
  aceptando (`tools::canonical_name`, `tools::normalize_call`). Los permisos (`Action::id`) no cambian. Los trozos
  del índice siguen en español (son datos guardados).
- Reconocimiento en los dos idiomas: «Sin título», «Hablante N»/«Tú», «Reuniones», columnas de Kanban, estados,
  fechas de texto natural («tomorrow», «Friday at 17:00»), valores de bases de datos.
- Nombres fuera de la libreta (dueño, mismo día): carpeta de copias («Copias de seguridad» / «Backups»), «Antes de
  actualizar a …», «Antes del formato …», `informes/` / `reports/` (con `fallo-…` / `crash-…`), `sesion.json`,
  `vistos.json` y las entradas de desbloqueo rápido siguen el idioma de la **instalación** (`folio_i18n::names_lang`,
  `namesLanguage` en `settings.json`): una instalación existente se queda en español; una nueva, el del sistema. La
  carpeta `adjuntos/` / `attachments/` de una exportación sigue el idioma de la interfaz. Probado bajo Xvfb: instalación
  nueva con el sistema en inglés (`Documents/Folio/Backups`, `reports/crash-….txt`) y existente (`Copias de seguridad`,
  `informes/fallo-….txt`). El desbloqueo rápido en macOS y Windows, «solo compila».
- Lo que solo lee el modelo de Quill (prompts, herramientas, sus resultados y errores) pasa a inglés siempre (dueño, mismo día).
- Se quedan en español a propósito: el cuerpo del informe de fallo, la galería de `folio-ui` y los datos de prueba
  (`demo_seed`, motor y proveedor falsos).
- Los marcadores de los campos de texto cambian también en caliente desde el 2026-12-26 (`folio_i18n::Kept`); los
  mensajes ya mostrados, no.
- Probado: `cargo test --workspace` en Linux (2.052 pruebas), Folio abierto en inglés bajo Xvfb (bienvenida,
  Inicio, Tareas, Reuniones, Ajustes, menú ≡) y cambio de idioma en caliente desde la bienvenida y desde Ajustes.
  Sin probar: Windows y macOS (solo CI), el resto de pantallas en inglés con datos reales, longitudes de texto en
  inglés en todos los diálogos, el trabajador de reuniones (no se compiló aquí).

## Instalador propio en Windows y DMG con diseño en macOS (2026-12-20, maqueta aprobada e implementada)

- Decidido por el dueño: en Windows, fuera Inno Setup; un instalador propio con la interfaz de Folio (`folio-setup`,
  GPUI y `folio-ui`) que instala, actualiza en silencio para el actualizador y desinstala. En macOS, nada de instalador
  propio: DMG con fondo y colocación propios, y «Mover a Aplicaciones» dentro de Folio en el primer arranque. Linux, igual.
- Maqueta y detalle: `crates/ui/mockup/instalador/` (`index.html`, `NOTAS.md`). No se escribe código hasta que el dueño
  la valide.

**Implementado (2026-12-20, rama `claude/exciting-faraday-3mzfo2`; contrato en `docs/INSTALADOR.md`).** El dueño aprobó
las tres maquetas («Me gustan todos»).

- Escena compartida `folio_ui::guide`: paisaje, Quill en la colina, bocadillo y tarjeta. La mascota pasa a `folio_ui::mascot`.
  El sol y la luna van entre el bocadillo y la tarjeta (`Landscape::sky_lane`). Probado en Linux bajo Xvfb.
- Windows: `crates/setup` (`folio-setup`), que instala, actualiza, desinstala y retira la instalación de Inno.
  - Acepta las opciones de Inno, así que se actualiza desde versiones ya instaladas.
  - Lleva Folio pegado al final del `.exe` y lo encuentra aunque esté firmado.
  - Flujo y pruebas con el sistema simulado (`FOLIO_SETUP_FAKE`) en Linux. La parte de Windows es «solo compila»
    (enlaza con mingw). Lo prueba de verdad el paso «Check the installer» de `release.yml`.
- macOS: DMG con dmgbuild y fondo dibujado por `folio-icons dmg-background` («sin probar»: lo hace la CI de macOS con
  `[instalador-mac]`). «Mover a Aplicaciones» dentro de Folio: «solo compila».
- Linux: «Añadir a las aplicaciones», probado bajo Xvfb en español. Inglés, «Ahora no» y «Ya hay uno» sin probar en la app.
- Pendiente: pedir que se cierre una copia antigua abierta en Aplicaciones antes de cambiarla, y refrescar
  `X-Folio-Version` del `.desktop` cuando el actualizador cambia el AppImage en su sitio.

## Tamaño de la interfaz, nombres y barras que se ensanchan (2026-12-24)

De una crítica de fuera sobre la web: densidad alta, títulos cortados e iconos sin nombre. Decidido por el dueño:

- «Compacto» (lo de antes), «Normal» y «Grande» en Ajustes › Apariencia › Tamaño. Se empieza en «Normal» en todas partes.
- Títulos del árbol con toda la fila (los botones salen encima al pasar el ratón), el nombre entero en un aviso si no cabe, y
  barra lateral y panel derecho que se ensanchan por el borde (doble clic: el ancho de Folio).
- Menú con nombres y nombres bajo los iconos del panel derecho: opcionales; de serie solo en la web, para quien empieza.
- Probado en Linux bajo Xvfb a 1280, 1100 y 412 px. Sin probar en Windows ni macOS.

## Terminar la migración (dueño, 2026-12-25)

El dueño pidió «terminar de migrar Folio Flutter a Folio Rust, al 100%» y aprobó este plan. El inventario fila a fila es la
parte 3 de `docs/ROADMAP.md`.

**Fuera:** el editor visual, los 11 paquetes de temas (en su lugar, más colores de acento), la tienda de extensiones (de
momento) y iOS (de momento). La sincronización por red local se dejó fuera como propuesta: el dueño no la comentó.
**Dentro:** el chat, para hablar mientras se comparte una libreta, «como Google Drive», y las integraciones completas, «como
estaba ya antes», no solo por MCP.

| Bloque | Qué | Estado |
|---|---|---|
| 1 | Editor y tareas | Hecho (2026-12-25) |
| 2 | Solidez: búsqueda completa, libreta grande, integridad al abrir, pantalla de recuperación, imágenes remotas | Hecho (2026-12-25) |
| 3 | Notas: plantillas, bloques sincronizados, importar HTML, exportar TXT, enlaces `folio://`, atajos globales y a medida | Hecho (2026-12-26) |
| 4 | Medios: visor de PDF, vídeo y audio en la página, marcadores con título e icono | Hecho (2026-12-26) |
| 5 | Inicio y aspecto: módulos que se ordenan y se ocultan, OLED, más acentos, iconos importados, ca, eu, gl y pt | Hecho (2026-12-26) |
| 6 | Copias: WebDAV, carpeta de red, incrementales | Hecho (2026-12-25) |
| 7 | Quill y reuniones: modo Plan, flujos, instrucciones propias, asistente en directo, métricas por hablante | Hecho (2026-12-26) |
| 8 | Integraciones: Google Calendar, Jira, GitHub, GitLab, Trello, YouTrack, Slack, Teams, Discord | Hecho (2026-12-26), sin probar con cuentas de verdad (Google Calendar espera al registro del dueño) |
| Música | Spotify y Spotify Soloist, con buscador, letra y cola; control de medios | Hecho (2026-12-26), sin probar con una cuenta de verdad |
| 9 | Comentarios y chat al compartir, y repaso pantalla por pantalla | Hecho (2026-12-26); el repaso, en Linux |

**Decidido por el dueño el 2026-12-26:** aprobadas las tres maquetas (`terminar/`, `quill-plan/` y `conectar/`). La música no se queda
en los controles del sistema: conexión con **Spotify y Spotify Soloist**, con pantalla para elegir música, letra, etc., «como estaba
en Folio, mínimo Spotify» (`docs/INVESTIGACION_MUSICA.md`; lleva su maqueta antes). Las órdenes `/folio` desde Slack y Teams, fuera
de momento. «Hacerlo» en un plan de Quill da permiso para todos sus pasos; borrar para siempre sigue preguntando.

### Música (hecho, 2026-12-26)

Maqueta `crates/ui/mockup/musica/`, aprobada. Reglas de Spotify y fuentes, en `docs/INVESTIGACION_MUSICA.md`.

- **Conectar**, en Ajustes › Integraciones › Spotify, en tres pasos: cada persona crea su aplicación en Spotify y pega su Client ID. El
  permiso, en el llavero. «Desconectar» borra todo lo de la cuenta. Todo es de cada equipo, no viaja con «Ajustes».
- **Pestaña «Música»** (Ctrl+K, o la portada del reproductor): Inicio, Buscar y Biblioteca; listas, álbumes y artistas por dentro; y el
  reproductor grande, con letra que sigue la canción o la cola. El pequeño va al pie de la barra lateral, solo mientras hay algo.
- **Sonar en este ordenador**: Spotify Soloist, que el usuario descarga y elige. Va con Folio y se cierra con él.
- **En una página**: «Poner en la página» crea un bloque `spotify`, y esos bloques tienen «Reproducir» con la cuenta conectada.
- **Modo zen**: pone la lista elegida al entrar y para al salir. **Otras aplicaciones**: ver y controlar lo que suene en el equipo.
- **Quill no ve ni toca nada de esto**: Spotify prohíbe usar sus datos con una IA y mandarle por voz.
- **La letra, de LRCLIB, viene encendida** (dueño, 2026-12-26) y se puede apagar. Ojo: desde el 7 de enero de 2027 las normas de Spotify no dejan enseñar sus canciones junto a contenido de otro
  servicio, y nombra las letras.
- **Dónde está:** `crates/music` (sin interfaz) y `crates/app/src/music/`; en la web, `music/none.rs`: no hay música. En Android, sin hacer.
- **Probado** en Linux, en la app, contra un Spotify y un Soloist de mentira (claro, oscuro, «Grande» y 960×600). Sin probar: una cuenta y un
  Soloist de verdad; Windows y macOS, con lo que diga la CI.

### Bloque 1: editor y tareas (hecho)

- **Tareas que se repiten**: al completarlas pasan a la fecha siguiente (`folio_interop::task_block::rolled`), en el escritorio, en
  Android y con Quill. El selector es el del calendario (`task_repeat.rs`); ya no se escribe una RRULE a mano.
- **Mover una tarea a otra página** (`task_move.rs`), desde el menú del bloque y desde su hoja, con «Deshacer».
- El estado de una tarea, en una página con tablero, son las columnas del tablero. Las tarjetas bloqueadas no se mueven.
- **Menú `/`**: Subpágina, Índice, Migas, Mencionar página y Convertir en. **Al escribir**: ` ``` ` con lenguaje, `- ` en una línea
  nueva, y Enter tras la dirección de una imagen. Icono del aviso y, en cualquier icono, una o dos letras.
- **Barra flotante**: enlazar con una página, fecha de hoy y apariencia. **Tablas**: pegar varias celdas (`folio_core::table::grid_of`).
- **Ajustes**: «Enter crea un bloque nuevo» y «Avisar de las tareas que vencen». Ctrl +, Ctrl − y Ctrl 0 cambian el tamaño. El tema
  cambia con un fundido (`Tokens::arriving`), salvo con «Reducir movimiento».
- Un clic debajo del último bloque deja un párrafo donde seguir escribiendo.
- **Fallos encontrados al recorrerlo**: sin páginas abiertas, el primer clic en el árbol abría la pestaña pero seguía en Inicio;
  con el cursor en un bloque, Ctrl+N creaba la página sin dejar escribir el título y las teclas dejaban de responder.
- Probado en Linux bajo Xvfb con `tools/ui-test/drive.sh` (nuevo: también prueba los atajos con Ctrl). Windows y macOS, solo en CI.
  En Android, solo las pruebas del núcleo.

### Bloque 2: solidez (hecho)

- **La búsqueda lo encuentra todo**: celdas, notas y personas de las tareas, pies, enlaces, etiquetas, propiedades y resúmenes de
  reuniones, además del texto (migración 21, índices que mantiene SQLite con disparadores: `schema.rs`, `SEARCH_EXTRAS`).
- **Una libreta dañada se puede salvar** (`folio_store::rescue`, `crates/app/src/rescue.rs`): se copia a una libreta nueva lo que aún se
  lee, tabla a tabla y saltando los huecos; la dañada no se toca. Una cifrada sigue cifrada con su contraseña. La nueva no
  sigue unida a Folio Cloud. Si no se abre, la pantalla ofrece primero la última copia.
- **Comprobación del archivo** una vez por semana, en segundo plano (`watch_health`); con daños, aviso con «Rescatar». El índice de
  búsqueda se rehace solo. En la web no se hace.
- **Exportar una libreta cifrada** pide antes su contraseña.
- **Imágenes de internet**: nunca de este equipo ni de la red local, tampoco por una redirección (`folio_web::fetch::picture`); las
  guardadas ocupan 256 MB como mucho y 90 días, y se vacían en Ajustes › Seguridad. Las de una libreta cifrada no se guardan.
- **Libreta grande**: `docs/RENDIMIENTO.md`.
- **Fallo encontrado en Android** (lo vio la CI a las 22:14): un evento creado de noche se guardaba, pero quedaba tapado por la barra
  de abajo.
- **Fallo encontrado al sincronizar** (2026-12-26, lo vio una prueba al azar de la CI; ya estaba en `master`): si un equipo borraba una
  página para siempre y otro la conservaba, al volver podían faltarle cambios antiguos del primero, que numeraba los nuevos igual; la
  página dejaba de fusionarse. Ahora sigue con otra identidad de escritura (`crdt/io.rs`, `write_as`).
- **Un aviso que se podía perder al conectar** (2026-12-26, también de la CI): si Folio conectaba antes de que la ventana escuchara, no
  se enteraba de las invitaciones pendientes. El motor guarda lo que pasa desde que arranca (`Engine::first_events`).
- Para probarlo: `FOLIO_TEST_HEALTH=1` (debug) comprueba el archivo al segundo de abrir. Recorrido en Linux bajo Xvfb; Windows y macOS,
  solo en CI.

### Bloque 3: notas (hecho)

- **Maqueta** de los bloques 3, 4 y 5, aprobada: `crates/ui/mockup/terminar/`.
- **Importar HTML**: `crates/interop/src/htmlin.rs` (htmd, que ya usaba `folio-web`) lo pasa a Markdown y sigue el importador de
  siempre. Título de la página, enlaces entre páginas, imágenes de al lado y de dentro del fichero, casillas y páginas antiguas que
  no están en UTF-8. En una carpeta con notas, una página web es un archivo al que enlazan, no una nota.
- **Exportar texto**: `txt.rs`, a partir del Markdown que ya se exporta. De imágenes y archivos, solo el nombre.
- **Enlaces `folio://` desde fuera** (`crates/app/src/deep_link.rs`): entran como una copia de seguridad (argumento, segunda
  instancia o aviso del sistema). Solo llevan a una página o a un bloque: nunca hacen nada más. «Copiar enlace», en el menú de una
  página, añade la libreta (`?n=`), que se abre si está en el equipo; al pegarlo dentro de Folio se quita. El esquema se registra
  en Windows (registro, y el desinstalador lo borra), macOS (`Info.plist`) y Linux (`.desktop`); si hay varias ediciones, con la
  misma regla que las copias.
- Probado en Linux bajo Xvfb (enlace desde fuera, página que no existe, importar y exportar). El registro en Windows y macOS, sin probar.
- **Plantillas** (2026-12-26, `crates/app/src/templates/`, `crates/store/src/templates.rs`, migración 22): viven en la libreta y se
  sincronizan (documento `tpl`). Ocho de Folio, guardar una página con sus subpáginas, exportar e importar `.folio-template`. Se usan en
  la columna derecha. En Android todavía no salen.
- **Bloques sincronizados** (`crates/store/src/synced.rs`, `page_synced.rs`): lo que se escribe en uno pasa a los demás en la misma
  escritura del almacén, también si viene de Quill o de Android (allí se propaga, pero no hay menú para crearlos). El grupo es
  `syncGroupId`, el mismo dato que en la app antigua. Un pegado normal no lo copia; «Copiar» de su barra, sí.
- **Atajos a medida** (`keymap.rs`, `keys_view.rs`): 19 órdenes; se guardan con `mod` (Ctrl o ⌘) y van a los demás equipos. **En cualquier
  aplicación** (`global_keys.rs`): apagados de serie y solo de este equipo; `global-hotkey` en Windows, macOS y X11, y en Wayland el
  portal del escritorio, que puede dar otras teclas (se dice en la fila) o no tenerlo.
- Recorrido en Linux bajo Xvfb (X11). Windows y macOS, solo compila. Wayland, sin probar.

### Bloque 4: medios (hecho, 2026-12-26)

- **PDF en la página** (`crates/pdf`, sobre `hayro`, sin procesos aparte; `pdf_view.rs`): al soltar o elegir un PDF pregunta si se
  ve en la página o como archivo (campo `inPage`). Páginas seguidas, zoom del 50 al 400 %, buscar, seleccionar y copiar, pantalla
  completa. «Traer» lleva a la página lo subrayado y las notas del PDF, como citas; «Traer todo el texto», en su menú.
- **Vídeo y audio en la página** (`crates/media`, `movie_view.rs`): con el reproductor del sistema y sin empaquetar ninguno: GStreamer
  en Linux, Media Foundation en Windows, AVFoundation en macOS y el navegador en la web. Suena uno a la vez. Si falta (Linux sin
  GStreamer, Windows «N») o el formato no se entiende, lo dice y ofrece abrirlo con otra aplicación. El reproductor necesita un
  fichero suyo: se copia (descifrado) en la caché y se borra al cerrar la página, al salir o, si Folio se cerró mal, al abrir la libreta.
  Un vídeo se ve como mucho a 1920×1080.
- **Marcadores**: al crearlos se pregunta una vez a la web por su título, descripción, imagen e icono, que se quedan en la libreta.
- Las vistas viven en `media_host.rs` (`SeenEvent`), uno por bloque.
- Probado en la app en Linux bajo Xvfb (con libretas sin contraseña y sin oír el sonido). Windows, macOS y web: solo compila; la CI
  reproduce un vídeo de dos segundos en los tres sistemas (`crates/media/tests/play.rs`). En Android siguen como archivos.

### Bloque 5: Inicio y aspecto (hecho, 2026-12-26)

- **Más colores de acento** en lugar de los 11 temas, uno a medida, el del sistema (`sys_accent.rs`) y fondo negro puro (OLED).
- **Inicio** (`home/parts.rs`): módulos que se encienden, se apagan y se ordenan, con las novedades de cada versión
  (`shell-home-news-1..4`, que se cambian en cada una). Cada uno puede ir en cualquiera de las dos columnas
  (2026-12-28): arrastrándolo, también desde «Añadir», o con su flecha; `HomeParts` guarda los que no están en la suya. Se entra desde el botón del final de Inicio, siempre a la vista.
- **Iconos propios** (`folio_core::icon`, `icon_pic.rs`): una imagen como icono de una página; también las que traía el Folio anterior.
- En Android, los mismos acentos y el fondo negro. El color del sistema en Windows y macOS, solo compila.
- Quedan catalán, gallego, euskera y portugués: al final, cuando los textos ya no cambien.

### Bloque 6: copias en un servidor o NAS (hecho)

- **Motor**: `crates/store/src/backup_far.rs`, sobre `Place` (listar, crear carpeta, enviar, traer, borrar). En el destino,
  `Folio/<libreta>/<equipo>/files/<sha256>` y `copies/<ms>.json`: el manifiesto se escribe el último, así una copia a medias no existe.
  Un adjunto se envía una sola vez; lo que ninguna copia usa se borra al podar. Al traerla se rehace un `.foliobackup` normal, que se
  comprueba y se restaura por el camino de siempre.
- **Destinos**: WebDAV (`crates/app/src/far/dav.rs`, direcciones y listado en `folio_core::webdav`) o una carpeta. Uno por equipo
  (`backup-server.json`, sin la contraseña, que va al llavero: `backups/server`); cada libreta puede quedarse fuera. `http` solo en
  la red de casa; no se siguen redirecciones. Sin llavero, la contraseña vale hasta cerrar Folio.
- **Cuándo**: con la frecuencia y el número de las demás copias, y al cerrar o bloquear. Si el servidor no contesta, se reintenta cada
  media hora y solo se avisa cuando lleva tres días así; una contraseña mala o un disco lleno, al momento.
- **Interfaz**: Ajustes › Copias de seguridad › «Servidor o NAS», en su propia fila (`far/ui.rs`). No sale en la web.
- Una libreta sin contraseña se copia sin cifrar, y su fila lo dice.
- Probado en Linux bajo Xvfb contra un servidor WebDAV de prueba y una carpeta: contraseña mala, dirección sin https, enviar,
  restaurar, servidor apagado y dejar de usarlo. Sin probar: un NAS de verdad, el llavero (allí no había) y una libreta con contraseña
  en la app.

### Bloque 7: Quill y reuniones (hecho, 2026-12-26)

- **«Quién habló»** (`meeting_page_talk.rs`, `folio_core::meeting::talk`): tiempo, porcentaje, intervenciones, la más larga, preguntas y
  palabras por minuto de cada voz, en la página de la reunión a partir de dos voces. Todos los porcentajes de Reuniones salen ahora de esa cuenta
  (tiempo hablado, no palabras).
- **Instrucciones propias** (Ajustes › Quill › General; `QuillPrefs::instructions`, `folio_quill::prompt::own_block`): hasta 2.000
  caracteres, solo para el chat, en todos los equipos y también en Android (allí se siguen, no se escriben). No cambian las reglas de seguridad ni
  los permisos.
- **Plan** (2026-12-26, maqueta aprobada `crates/ui/mockup/quill-plan/`; `folio_quill::plan`, `quill/plan_view.rs`): con «Plan» en el
  chat, Quill contesta con los pasos y no toca nada. Cada paso se edita o se quita, se pide un cambio, y «Hacerlo» da permiso para
  todos (dueño, 2026-12-26); un borrado permanente pregunta igual. Los pasos se marcan solos (`plan_step_done`). Solo está hecho si se
  dieron todos por hechos: si no, queda «a medias», con «Seguir». Un modelo que no puede actuar lo dice y no finge.
- **Flujos** (`folio_quill::flows`, `quill/flows_view.rs`): preguntas guardadas, con palabras `{{así}}` que se piden al lanzarlas. Se
  hacen a mano, de un ejemplo o de una pregunta ya hecha. Son de cada persona y de cada libreta (`settings.notebook`, un campo
  `flow.<id>` por flujo) y llegan cifrados a los demás equipos.
- **Ayuda en la reunión** (`folio_quill::meeting_ai::live`, `quill/live_help.rs`, `meeting_page_help.rs`, `page_agenda.rs`): al grabar,
  «Transcripción | Ayuda» con sugerencias (solo al pedirlas), compromisos que pasan a tareas y el orden del día de la página. Usa el
  modelo de «Preguntas de reunión»; si es de fuera, pide permiso antes.
- Recorrido en Linux bajo Xvfb con el modelo falso y la reunión simulada. Sin probar con un modelo de verdad. En Android no están.

### Bloque 8: integraciones (hecho, 2026-12-26)

- **Tareas de Jira, GitHub, GitLab, Trello y YouTrack** (`crates/connect`, `crates/app/src/links/`): se conectan en Ajustes › Integraciones con la clave de
  cada uno, en su propia tarjeta. En un tablero de una página, «Traer tareas de…» elige el sitio y qué es allí cada columna; desde entonces va en los
  dos sentidos: al cambiar algo, cada pocos minutos y al pulsar la píldora de la cabecera. Título, texto, columna, prioridad y fecha se comparan campo a campo con lo
  último que se vio (`folio_connect::linked`): si los dos lados cambian el mismo, la tarjeta dice «En conflicto» y se elige. Lo que se borra allí se queda
  aquí suelto, nunca se borra. Solo sincroniza quien puso la clave: en una libreta compartida, los demás ven las tareas.
- **La conexión** (`link.<id>`, ajustes de la libreta) viaja a los equipos de la persona; **la clave, nunca**: va al llavero, y cada equipo la pide.
- **Avisos a Slack, Teams y Discord** (`folio_connect::notice`, `links/notices.rs`): una tarea vence, es nueva o está hecha, y si falla una copia o la
  sincronización; de toda la libreta o de una página y sus subpáginas. Los manda un solo equipo, el que se conectó. Llevan el título de la tarea y de su página,
  nada más. Teams, con Workflows (los conectores antiguos ya no existen).
- **Google Calendar** (2026-12-26, `folio-core::calendar::google`, `cal_oauth.rs`): se conecta como Microsoft, en el navegador; lee y escribe, con Meet en los
  eventos nuevos si se enciende. Cada vez de una serie se cambia por separado. Recorrido en la app (Linux) contra un Google de mentira: conectar, elegir
  calendarios, mover, crear y un borrado hecho allí. **Sin probar con una cuenta real: falta que el dueño registre Folio** (`docs/REGISTRO_GOOGLE.md`);
  hasta entonces sale «Próximamente».
- **Apps de este equipo** (`folio_mcp::bridge`, `links/apps.rs`): «Dejar que otras apps envíen páginas», apagado de serie, con el contrato del Folio
  anterior (`LOCAL_HTTP_API.md`: versiones 1 y 2, la segunda con el contenido cifrado) en `127.0.0.1:45831`, el mismo puerto que `/mcp`. Cada app pide permiso
  la primera vez, solo cambia las páginas que creó y, si quiere tocar otra, se pregunta siempre y se guarda antes una versión. Frente al anterior: no se dice
  el título de la página abierta, una página web no puede llamar y un `folio://import` no abre sesión por sí solo (se pide en `/session/start`). Sin hacer: el
  catálogo de emojis por app (`/app/custom-emojis`).
- Recorrido en Linux bajo Xvfb con un GitHub de mentira (conectar, traer, cambiar en los dos lados, conflicto, tarjeta nueva, servidor caído) y con una app
  de mentira. **Sin probar con una cuenta de verdad de ningún servicio, ni un canal de verdad.** Windows y macOS, solo compila. En la web no están; en
  Android las tareas se ven, pero no se sincronizan desde allí.
- Fuera de momento: las órdenes `/folio` (dueño), el estado de los commits y las subtareas de Jira como subtareas (llegan como tarjetas; las listas de Trello sí son subtareas).

### Bloque 9: comentarios y chat (hecho, 2026-12-26)

- **Dónde:** panel derecho, «Comentarios y chat», solo en una libreta con más de una persona. Comentarios de la página abierta (de unas palabras,
  con la barra que sale al seleccionar, o de la página entera), con respuestas, «Resuelto», volver a abrir y ver los resueltos; chat de la
  libreta entera. Lo propio se edita y se borra, con «Deshacer». Las palabras comentadas se marcan en la página y, al poner el cursor en
  ellas, se señala su comentario. Un punto en el icono dice que hay algo sin leer; también se avisa, sin decir qué se ha escrito.
- **Quien solo lee también comenta y escribe en el chat**, y nada más: lo comprueban el almacén, el servidor y quien lo recibe
  (`docs/FOLIO_CLOUD_CRIPTO.md`, «Comentarios y chat»).
- **Dónde está:** `store/src/talk.rs` (migración 23), `Kind::Talk`, `sync/src/engine.rs`, `crates/app/src/cloud/talk.rs` y `remarks.rs`; en Android,
  `crates/mobile/src/talk.rs`, `Talks.kt` y `ui/Talk.kt`. El aviso de comentarios a Slack, Teams y Discord (bloque 8) funciona desde ahora.
- **Probado** en la app con dos cuentas contra un servidor de desarrollo (Linux, tema claro y oscuro, «Normal» y «Grande»). En el teléfono, sin probar: ahí las
  palabras comentadas no se marcan en el texto (se ven en su comentario) y con Folio cerrado no hay aviso.
- **De paso:** en Linux y en la web la negrita y los demás grosores no se veían (el motor de texto no mueve el eje de una fuente variable). Folio
  lleva ahora los grosores de Inter como fuentes aparte (`tools/fonts/weights.py`), solo en esos sistemas.

Maqueta `crates/ui/mockup/conectar/`, aprobada (2026-12-26). En sus notas está lo que ha cambiado fuera (Spotify, Jira y Teams, con las fuentes).
Decidido por el dueño: Spotify y Spotify Soloist con pantalla propia (maqueta `crates/ui/mockup/musica/`, aprobada y hecha el 2026-12-26; `docs/INVESTIGACION_MUSICA.md`); las órdenes desde Slack
o Teams, fuera de momento.

### Repaso de pantallas y los cuatro idiomas que faltaban (hecho, 2026-12-26)

**Repaso** (Linux, bajo Xvfb, también a 390×760): base de datos, lienzo, plantillas, libretas, menús, páginas, Inicio, «+» y árbol
del teléfono, grafo. Dos arreglos: la última semana del calendario de una base de datos salía cortada (ahora se desliza) y las tarjetas de
su tablero no llevan sombra en reposo.

**Idiomas:** catalán, euskera, gallego y portugués (de Brasil, como en la app anterior). Folio, el instalador y Android.

- `folio_i18n::Lang` tiene los seis; cada idioma se lee la primera vez que se usa. Lo que no es texto (coma decimal, comillas) se elige con
  `pick(resto, inglés)`.
- Se elige en una lista (`folio_ui::Dropdown`) en Ajustes › Apariencia, en la bienvenida, en el instalador y en «Mover a Aplicaciones»; en
  Android, `PickOne`. También el idioma de la transcripción.
- Las fechas escritas («demà», «etzi», «o venres», «sexta-feira às 17h») se entienden en los seis, siempre todos a la vez
  (`dateparse::canon`). Los nombres que Folio escribe y vuelve a reconocer («Parlant 1», «Tu»…) se buscan en todos los idiomas.
- Las traducciones las han hecho modelos, no personas: pasan las comprobaciones (mismos textos y variables, sin nombres de sistema a mano) y se han
  mirado en la app Inicio, Tareas, Calendario, Reuniones, Ajustes y, en euskera, todo el primer uso. **No las ha leído un hablante nativo.**
- Siguen solo en español e inglés: los correos y páginas del servidor (quien usa catalán, euskera o gallego los recibe en español;
  en portugués, los correos van en los dos), las órdenes de voz del asistente del teléfono y las palabras de las fórmulas.

### Los huecos del inventario (hecho, 2026-12-26)

Repaso de todas las filas que quedaban «A medias» o «Falta» en `docs/ROADMAP.md`, parte 3: cada una está ahora hecha, o dice por qué no se migra, o espera una
decisión. Lo añadido:

- **Editor y páginas:** el ancho de la página se estira por el borde, vídeo desde una dirección, enlaces con título, tarjeta del bloque `systemMedia`
  (`core/src/heard.rs`; se añade desde la barra de Música) y «Duplicar» en el árbol (`Store::duplicate_page`).
- **Inicio:** nueve módulos más (el último, «Conexiones»), y «Libreta» cuenta también carpetas y tareas hechas.
- **Quill:** pensamiento visible y plegado (`AgentEvent::Thinking`), interruptor general de herramientas, crear carpetas y duplicar páginas, panel de hasta
  900 px y «Preparar con Quill» en la ficha de un evento.
- **Folio Cloud:** nombre de la cuenta (`PUT /account/name`; lo ven quienes comparten contigo, siempre con el correo debajo), «Añadir todas», conflictos en Ajustes,
  lo que falta por subir con su tiempo (`status_ui::Climb`) y los planes en el primer uso.
- **Otros:** «Beta» en la barra de estado de una versión candidata, «Avisos que has enviado» y el modelo de reuniones según los núcleos del equipo.
- **Android:** plantillas (las de Folio viven ahora en `folio_interop::builtin`), guardar una página como plantilla y duplicarla. Sin probar en un teléfono.
- **Fallo encontrado por la CI:** quien se conectaba justo cuando cambiaba la lista de personas de una libreta podía quedarse con la anterior
  (`cloud-server/src/hub.rs`).

Decidido después (dueño, 2026-12-26): **el tiempo en Inicio** (hecho, abajo), **la letra encendida**, YouTube Music más adelante, el paquete de Microsoft Store
(`docs/MICROSOFT_STORE.md`) y **Android igual que el escritorio** (`docs/PLAN_ANDROID.md`). Por decidir: Iconify. Sigue sin haber en Android: música, Plan, flujos, integraciones y reproducir
vídeo o PDF dentro de la página. Después del lanzamiento: plan Familiar, permisos por página y verificación de dominios.

### El tiempo en Inicio (hecho, 2026-12-26)

Módulo «El tiempo» (`crates/app/src/home/weather.rs`): se escribe una ciudad y salen el tiempo de ahora, el de hoy y el de los cuatro días siguientes, en
°C o °F. `crates/weather` lleva una lista propia de 64.814 ciudades (GeoNames, 1,2 MB, `tools/weather/cities.py`): lo que se escribe no sale del equipo. El
tiempo lo da **MET Norway**, sin cuenta ni clave; solo recibe las coordenadas de la ciudad elegida, solo se le pregunta con Inicio a la vista y cuando lo que
hay ya caducó (lo dice su respuesta), y se guarda en `weather.json`. Ciudad y grados van en `settings.json` (`homeWeather`) y a los demás equipos.
Normas de MET Norway: nombrarlo (al pie del módulo) y menos de 20 peticiones por segundo entre todos los Folio; si algún día se acerca, un servidor en medio.
Prueba con un servidor propio: `FOLIO_TEST_WEATHER=http://127.0.0.1:<puerto>` (debug).

### TinyASR: el texto en vivo y los equipos sin tarjeta gráfica (2026-12-30)

El dueño pidió revisar el modelo de voz de Telegram y, con las medidas delante, decidió «en vivo y sin gráfica» (`crates/meeting/eval/2026-12-30/tinyasr.md`).

- **Con tarjeta gráfica**, TinyASR escribe el texto mientras se habla (`live_model`) y Whisper Turbo el definitivo. Lo que aún no es definitivo sigue en pantalla
  mientras empieza la frase siguiente.
- **Sin tarjeta**, TinyASR lo escribe todo. Quien ya tenía Whisper Small sigue con él hasta que descarga TinyASR: no se descarga nada solo.
- **Catalán, euskera y gallego** siguen con Whisper, también si se eligió TinyASR a mano. Con el idioma en «Automático», si oye otro, esa frase la escribe Whisper.
- Se descarga con el modelo principal en el primer uso y en la hoja de nueva reunión; en Ajustes › Reuniones, fila «Texto en vivo».
- Arreglado de paso: tras una pausa corta, la frase nueva no se veía hasta que era más larga que la anterior.

Pendiente: Android (falta medirlo en un teléfono) y el corte de frases con ruido, que pierde frases con cualquier modelo.
