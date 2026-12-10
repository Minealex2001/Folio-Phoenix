# Páginas, historial, papelera y plantillas

Fuente: FEATURES.md §15 (l. 503-531), §44 (1962-2004), formato v1 (§26/§56), y código (`folio_page.dart`, `vault_session.dart`, `page_properties_widget.dart`, `template_gallery_page.dart`). El término mostrado al usuario es «folio».

## P1. Modelo de página y propiedades

- **Qué hace**: una página tiene título, emoji/icono, bloques, etiquetas, propiedades tipadas y padre. Una carpeta es una página con `isFolder:true`.
- **Opciones y valores por defecto**
  - Campos: id, title, emoji, parentId (null = raíz), isFolder (false), lastImportInfo, collabRoomId, collabJoinCode, trashedAt, blocks (nunca vacío; por defecto un párrafo), properties, tags, sections (opcional). El orden entre hermanos va aparte.
  - Propiedades (`FolioPageProperty`): text, number, date, select, status, url, checkbox (en español: Texto, Número, Fecha, Selección, Estado, URL, Casilla). Estado por defecto: «No iniciado / En progreso / Hecho»; chips con 6 colores. Acciones: añadir, editar valor, renombrar, reordenar, añadir opción, eliminar.
  - Etiquetas: cadenas libres, recortadas, sin duplicados (sensible a mayúsculas).
  - **No existen**: portada, ancho completo, fuente por página, bloqueo, favoritos/fijados, comentarios dentro del modelo (sistema aparte).
- **Dónde aparece**: filas de propiedades (32 px) entre título y editor, solo lectura en modo lectura; etiquetas siempre visibles; filtro por etiquetas en el sidebar.
- **Reglas y casos límite**: lectura tolerante de `id` (string, numérico antiguo o nulo); siempre queda al menos una página activa; icono personalizado: ver `apariencia-y-personalizacion.md`.
- **Dependencias**: ninguna.
- **Fuente**: código (FEATURES.md no lo describe); §44 l. 1962-1972.
- **En la reescritura**: modelo F1; la maqueta del autor muestra «propiedades de página (estado, última edición, etiquetas)» y portada, que la app antigua **no tiene** (el plan las toma de las maquetas).

## P2. Historial de versiones por página

- **Qué hace**: lista las versiones de una página (como `git log -- path`), con vista de diferencias frente a la anterior y restauración.
- **Opciones y valores por defecto**: un snapshot por cambio real tras 2,5 s de inactividad de edición (guardado de árbol con debounce de 450 ms); sin límite de número ni poda automática. Restaurar (`restoreVersion`) recupera título, emoji, etiquetas, propiedades y bloques de esa página sin tocar el resto. «Borrar versión» en v1 solo la oculta (`repo/vault/hidden_versions.json`); en v0 sí la elimina.
- **Dónde aparece**: acción «Historial de el folio» de la barra superior (diálogo de 760x720 en escritorio, pantalla completa en móvil); «Historial de la libreta» (Ajustes > Libreta, solo formato v1) para instantáneas de toda la libreta.
- **Reglas y casos límite**: se omite el snapshot si los hashes de `meta.json`/`blocks.jsonl` no cambian; se crean snapshots `pre-restore` y `post-restore` alrededor de una restauración; los snapshots viven en `versions/<uuid>.json` + `.zip`, encadenados por `parentSnapshotId`. Conflictos de sync dejan revisiones `sync_remote_*` en el historial.
- **Dependencias**: ninguna.
- **Fuente**: §15 l. 503-531; código `vault_session.dart`, `page_history_sheet.dart`, `vault_history_screen.dart`.
- **En la reescritura**: F1 («Historial de versiones por página», motor abierto: Git u operaciones) y F6 (interfaz de historial y diff).

## P3. Papelera de páginas (soft delete, 30 días)

- **Qué hace**: borrar una página o carpeta desde el sidebar la mueve a la papelera con todo su subárbol activo; se puede restaurar durante 30 días.
- **Opciones y valores por defecto**: retención 30 días (fija, no configurable). Acciones: «Restaurar», «Eliminar definitivamente», «Vaciar papelera».
- **Dónde aparece**: botón «Papelera» en el pie del sidebar con insignia del número de elementos; menú ⋯ de cada fila: «Eliminar» (confirmación «Mover a la papelera… Podrás restaurarla durante 30 días»).
- **Reglas y casos límite**: debe quedar al menos una página activa (no se permite mover a la papelera la última). Restaurar: si el padre falta o está en papelera, la raíz del subárbol vuelve a la raíz de la libreta. `purgeExpiredTrash` elimina lo caducado al desbloquear/cargar. El borrado definitivo borra adjuntos no referenciados, revisiones, ACL y comentarios y deja un tombstone para evitar resurrecciones en sync. Una página en papelera no se puede seleccionar; árbol, Inicio, menciones, grafo, tareas y búsqueda solo usan páginas activas. Existe además una **papelera de libretas** (30 días): ver `seguridad-libreta.md`.
- **Dependencias**: ninguna.
- **Fuente**: §44; código.
- **En la reescritura**: «Papelera 30 días» F1; el prototipo ya manda a la papelera (plan §2, F3).

## P4. Plantillas de página

- **Qué hace**: galería de plantillas locales y de la comunidad; crear página desde plantilla; guardar página como plantilla.
- **Opciones y valores por defecto**: modelo `{id,name,description,emoji,category,createdAtMs,blocks}`. 14 categorías: Personal, Trabajo, Reuniones, Proyectos, Estudio, Hábitos, Diario, Finanzas, Salud, Viajes, Recetas, Escritura, Software, Otros. Fichero `.folio-template` (JSON, `folioTemplateVersion:1`, se reasigna uuid al importar). Galería «Plantillas de folio» con pestañas Locales y Comunidad. Locales: búsqueda (nombre, descripción, categoría, texto), filtro por categoría, orden «Más recientes»/«Nombre», vista previa, editar, eliminar, importar, exportar, «Usar plantilla». Comunidad: requiere sesión; búsqueda en servidor (debounce 350 ms, páginas de 40), orden recientes/populares, descargar, previsualizar, reportar, guardar, compartir y borrar. Guardar como plantilla: nombre (defecto el título), descripción y categoría opcionales; se limpian URLs no http(s) de medios.
- **Dónde aparece**: menú ⋯ de «Folios» en el sidebar («Desde plantilla…»), flujo de nueva página, acción «Guardar como plantilla» (siempre en «Más acciones»), módulo de acciones rápidas de Inicio, fila ⋯ de cada página.
- **Reglas y casos límite**: no hay plantillas de página incorporadas (solo plantillas de dashboard, de canvas, 3 inteligentes del menú `/` y el bloque `template_button`). Los bloques se clonan con ids nuevos.
- **Dependencias**: comunidad: Folio Cloud.
- **Fuente**: código (`template_gallery_page.dart`, `folio_page_template.dart`); FEATURES.md solo lo cita (Home).
- **En la reescritura**: «Galería y plantillas de página» F6; «Plantillas de comunidad» F7; botón de plantilla F4.

## P5. Árbol de páginas y operaciones de estructura

- **Qué hace**: árbol jerárquico con carpetas; crear, renombrar (doble clic, diálogo «Renombrar folio»; no hay renombrado en línea), mover (diálogo con destinos), cambiar icono, arrastrar y soltar.
- **Opciones y valores por defecto**: sangría 14 px por nivel, profundidad máxima 64; soltar en el centro de una fila anida (y despliega), entre filas reordena, en el contenedor mueve a la raíz; ciclos evitados; estado de plegado persistido por libreta. Iconos por defecto 📄 / 📁.
- **Dónde aparece**: sidebar, sección «Folios».
- **Reglas y casos límite**: tras un merge de sync el árbol tolera ciclos de `parentId`. No hay favoritos ni fijados.
- **Dependencias**: ninguna.
- **Fuente**: §44 (UI); código `sidebar.dart`.
- **En la reescritura**: «Barra lateral y árbol de páginas» F3 (hecho en parte: crear, renombrar, papelera). «Favoritas/recientes» figura en F3 pero **«favoritas» no existía**.
