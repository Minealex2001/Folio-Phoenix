# Interfaz permanente (marco de la ventana)

Todo lo que está siempre visible o aparece solo según estado. Fuente: código `lib\features\workspace\shell\`, `sidebar.dart`, `workspace_tab_strip.dart`, `lib\desktop\`; FEATURES.md §10, §37, §44. Los atajos están en `formato-y-atajos.md`.

## Estructura general

- Barra de título nativa del SO (sin barra personalizada); mínimo 1280x720.
- Escritorio (ancho >=900): sidebar a toda la altura a la izquierda; a su derecha una AppBar de 64 px con la tira de pestañas como título y las acciones; debajo, el editor.
- Compacto (<900): AppBar de 60 px, sidebar en cajón (Drawer), sin pestañas.
- Banner beta bajo la barra: «Estás usando una versión beta…» + «Entendido» (descarte persistente).

## AppBar: acciones, en orden

`toggle_sidebar`, «Editar inicio (beta)», consola admin (solo staff), referencias, comentarios, índice, añadir bloque, importar Markdown, modo zen, vista de grafo, historial de reuniones, exportar, publicar en la web, «Colaboración en vivo» (solo con sesión Cloud y página sin sala), guardar como plantilla, historial, cerrar página, deshacer y rehacer de edición de página. Las que no caben pasan al menú «Más acciones» (⋯): presupuesto de 7 acciones primarias con ancho >=1660, 5 con >=1420, 3 en el resto. **El último elemento es siempre el botón unificado guardado+sync.**

## Pestañas de páginas

Ver `busqueda-navegacion-estructura.md` B3. Alto 44 px; sin «+»; sin menú contextual.

## Sidebar (ancho 320, mín. 300, máx. 480)

Asa de redimensión de 6 px; `Ctrl+Alt+←/→` ±24; plegable; franja de revelado automático de 14 px (defecto desactivado). De arriba abajo:
1. Selector de libreta («Libreta activa») con menú (ver `seguridad-libreta.md` S7).
2. Campo falso «Buscar» (abre la búsqueda), botón «Forzar sincronización», botón «Bloquear».
3. «Tarea rápida» (solo si existe una página con Kanban) y «Todas las tareas».
4. «Recientes»: muestra 4, guarda 12 por libreta; plegable (visible por defecto, plegada por defecto).
5. Cabecera «Folios»: «Crear folio» y menú ⋯ («Expandir»/«Colapsar», «Desde plantilla…», «Nueva carpeta», casilla «Recientes»).
6. Chips de filtro por etiqueta.
7. Árbol de páginas (ver `paginas-historial-papelera.md` P5). Acciones al pasar el ratón: «+», «Subfolio» (carpetas) y ⋯ (icono, mover, renombrar, guardar como plantilla, eliminar). No hay favoritas ni fijadas.
8. Pie: selector de cuenta/contexto (solo si hay varias cuentas/organizaciones); en web «Instalar Folio» / «Descargar app de escritorio»; banner de estado de Folio Cloud; botón «Papelera» con contador, punto de estado de la nube y «Ajustes»; barra de reunión activa (solo durante una sesión: «Reunión en curso», «Grabando mm:ss», «Añadir marcador», «Ir a la reunión», «Detener»); barra Now Playing (Spotify, YouTube Music o medios del sistema; mini o expandida; reproductor completo opcional).

## Paneles laterales del editor (izquierda a derecha)

Editor | Índice (248, visible por defecto) | Referencias entrantes (248, oculto) | Comentarios (280, oculto). Anchos fijos.

## Paneles flotantes

- Quill: abajo a la derecha, ancho 380 (280-720), alto 560; plegado = botón de 56 px «Mostrar panel de Quill»; solo con IA activada y no compacto; modo dividido opcional; `Ctrl+Alt+Shift+flechas` redimensiona. Sin atajo ni botón de barra.
- Colaboración: a la izquierda del de Quill, 360x480, empieza plegado.
- Inspector de herramientas: lista dentro del chat (no ventana).

## Indicadores de estado

- Botón guardado+sync (prioridad: error de guardado, error de sync, guardando/sincronizando, pendiente, conflictos, libretas que requieren atención, correcto); al pulsar abre la hoja «Guardado y sincronización» («Este dispositivo», «Sincronización entre dispositivos», «Sincronizar ahora», «Resolver conflictos (N)»).
- Banner de conflicto en la página: «Revisar conflictos» / «Ver historial».
- Punto/banner de estado de Folio Cloud (sondeo cada 5 min; «Ver detalle», «Más info»).
- Diálogo de actualización al arrancar (ver `plataforma-y-distribucion.md`).
- Sin banner de «sin conexión».

## Modo zen

Oculta barra, sidebar, paneles y docks; contenido 740 px; botones circulares flotantes arriba a la derecha («Pantalla completa», «Salir del modo zen»); pantalla completa del SO en escritorio.

## Bandeja del sistema y ventana

Menú «Abrir», «Buscar», «Bloquear», «Cerrar aplicación». Mientras una reunión graba o procesa, la barra de reunión del sidebar es el indicador. Ratón: botones 4/5 = atrás/adelante.

## Pantallas de estado a pantalla completa

Bloqueo (libretas cifradas), onboarding, «Problema al abrir la libreta» (recuperación): ver `seguridad-libreta.md`.
