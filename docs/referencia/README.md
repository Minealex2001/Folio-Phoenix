# Referencia de comportamiento de Folio (app Flutter) para la reescritura

## Cómo usar esta referencia

Esta carpeta convierte `FolioApp\docs\FEATURES.md` (unas 3.100 líneas) en una referencia de trabajo para quien diseñe o implemente la versión Rust. El plan (`PLAN_MIGRACION.md`, sección 5) solo lista nombres de función; aquí está el comportamiento: qué hace cada cosa, qué opciones tiene y su valor por defecto, dónde vive en la interfaz, casos límite, dependencias y estado en el plan. Antes de diseñar una pantalla o un ajuste, busque su área en la tabla, lea la entrada y compruebe `ajustes.md` (catálogo de ajustes) e `interfaz-permanente.md` (lo que siempre está visible). Los textos de la interfaz se citan en español tal como están en `lib\l10n\app_es.arb`. Cuando FEATURES.md es vago, el dato sale del código Dart y se indica la ruta; cuando el código contradice a FEATURES.md, manda el código y la contradicción se anota en `diferencias-con-el-plan.md`. "No documentado" significa que ni la especificación ni el código lo fijan. Convención de la app antigua: la palabra «página» se muestra al usuario como «folio» y la «libreta» es el cofre (vault).

Aviso sobre la fuente: FEATURES.md contiene 102 bloques de conflicto de Git sin resolver (HEAD, de 2026-07-31, con el texto roto por codificación, frente a la otra rama, de 2026-08-09). El texto usado aquí es el de la rama más reciente; las diferencias reales entre ambas copias están en `diferencias-con-el-plan.md` (apartado c). Los números de línea citados son los del fichero tal como está en disco (con ambas ramas).

## Índice

| Área | Fichero | Secciones de FEATURES.md | Fase del plan |
|---|---|---|---|
| Editor y bloques | [editor-y-bloques.md](editor-y-bloques.md) | 2, 3, 11, 12, 13, 14, 16, 38, 41 | 4 (tandas 1-3), 1 (modelo) |
| Formato y atajos | [formato-y-atajos.md](formato-y-atajos.md) | 4, 5, 6, 7, 8, 9, 10 | 4 tanda 1, 3 (atajos globales) |
| Medios | [medios.md](medios.md) | 17, 18, 19 | 4 tanda 2, 1 (adjuntos) |
| Páginas, historial y papelera | [paginas-historial-papelera.md](paginas-historial-papelera.md) | 15, 16, 44, modelo de página, plantillas | 1, 3, 6 |
| Seguridad de la libreta | [seguridad-libreta.md](seguridad-libreta.md) | 26, 56, 34 (parte segura) | 1, 3 |
| Búsqueda, navegación y estructura | [busqueda-navegacion-estructura.md](busqueda-navegacion-estructura.md) | 10 (historial), 30, 37, 39 | 3, 6 |
| Inicio y tareas | [inicio-y-tareas.md](inicio-y-tareas.md) | 31, 42, 43, 48 | 3, 4 tanda 3, 6 |
| Apariencia y personalización | [apariencia-y-personalizacion.md](apariencia-y-personalizacion.md) | 32, 33, 46, 47 | 2, 6 |
| Reuniones | [reuniones.md](reuniones.md) | 20, 50 | 5 |
| Quill (IA), MCP, memoria | [quill-ia.md](quill-ia.md) | 23, 24, 45, 49 | 6 (IA en nube: 7) |
| Sincronización y copias | [sync-y-copias.md](sync-y-copias.md) | 22, 24.1 | 6 (nube: 7) |
| Colaboración | [colaboracion.md](colaboracion.md) | 21, compartir libreta (25) | 7 |
| Cloud y cuenta | [cloud-y-cuenta.md](cloud-y-cuenta.md) | 25, 52, 53, backend Spring | 7 |
| Integraciones | [integraciones.md](integraciones.md) | 29, `LOCAL_HTTP_API.md` | 7 |
| Importar y exportar | [importar-exportar.md](importar-exportar.md) | 27, 28, 40 | 6 |
| Plataforma y distribución | [plataforma-y-distribucion.md](plataforma-y-distribucion.md) | 1, 34, 35, 36, 51, 54, 55, apéndices de build | 3, 6, 7 |
| Interfaz permanente | [interfaz-permanente.md](interfaz-permanente.md) | transversal | 2 (sitios fijos), 3 |
| Catálogo de ajustes | [ajustes.md](ajustes.md) | apéndice AppSettings + código | 3 |
| Diferencias con el plan | [diferencias-con-el-plan.md](diferencias-con-el-plan.md) | transversal | todas |

Secciones de FEATURES.md sin entrada propia porque son solo backend o histórico de build: fases 1-30 del backend Spring Boot (líneas 2671-3100) y apéndices de compatibilidad/build (2459-2670); se resumen en `cloud-y-cuenta.md` y `plataforma-y-distribucion.md`.
