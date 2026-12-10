# Diferencias con el plan y contradicciones

Lista de comprobación para el autor. Plan = `docs\PLAN_MIGRACION.md` (sección 5 «Inventario»). Cada punto remite al archivo del área.

## (a) Funciones que faltan en el inventario del plan

- [ ] Política de contraseña (fortaleza, mínimo 10 en onboarding) y perfiles Argon2id Balanceado/Reforzado con mejora posterior (`seguridad-libreta.md`).
- [ ] Papelera de libretas (30 días) y libretas compartidas conmigo.
- [ ] Botón unificado guardado+sync con hoja «Guardado y sincronización» y banner de conflictos de página.
- [ ] Banner/estado de Folio Cloud (punto en el sidebar, sondeo 5 min) y banner beta.
- [ ] «Desactivar Folio Cloud» (irreversible).
- [ ] Propiedades de página tipadas, etiquetas y filtro por etiquetas en el sidebar.
- [ ] Plantillas inteligentes del menú `/` («Reunión», «Sprint», «Roadmap»), comandos de Quill en `/`, `/ai palabra`.
- [ ] Atajos fijos (`Ctrl+F`, `F11`, zoom, `Ctrl+Alt+flechas`) y botones 4/5 del ratón.
- [ ] Exportación JSON de página (`folio.page.v1`) y `.ics` de tareas; elección «nueva/anexar/reemplazar» al importar.
- [ ] Copilot Quill experimental, sugerencias proactivas, workflows predefinidos, memoria con «Guardar como hecho», instrucciones de Quill propias.
- [ ] Allowlist de lectura MCP por libreta y aprobación por cliente.
- [ ] Emparejamiento por emojis (2 min) y TOFU de claves en P2P.
- [ ] Página Drive y su opción «Eliminar originales».
- [ ] Reloj y módulos configurables de Inicio; 29 widgets.
- [ ] Enlace público de libreta y editores invitados.
- [ ] Hotkey global de búsqueda con cascada de reserva; instancia única que maximiza; `--meeting-worker`.
- [ ] Hub de tareas con 7 filtros; panel de detalle de tarea.
- [ ] Recuperación: copia previa a migración, copia de emergencia (`folio_emergency_<ms>.zip`).

## (b) Redacción o decisiones del plan que contradicen el comportamiento antiguo

- [ ] Cifrado en reposo: el plan cifra la base entera, adjuntos incluidos; en la app antigua `repo/` y `versions/` van **sin cifrar**; la contraseña protege el acceso, la DEK cifra packs/sync/copias. Confirmar con la app en marcha (la lectura del código podría estar incompleta).
- [ ] «Hay que confirmar Argon2id o PBKDF2»: el código usa Argon2id (3 perfiles) y AES-256-GCM; PBKDF2 solo aparece en docs antiguos.
- [ ] Cifrado **opcional**: la app lo ofrece como interruptor «Crear sin cifrado» (defecto cifrado). No existe vía de cifrada a sin cifrar. Comprobar que el plan no lo dé como obligatorio.
- [ ] Adjuntos «direccionados por contenido»: localmente son nombres aleatorios (uuid) sin deduplicación; solo los packs de sync/copias usan contenido.
- [ ] Desbloqueo rápido y passkeys: por libreta y opcionales; el plan trae passkeys a F3 y a F7 (doble mención). Las passkeys no se usan para la cuenta Cloud.
- [ ] Pegado de imágenes/ficheros en el editor: la app antigua solo lee texto plano; no hay arrastrar ficheros salvo en Drive.
- [ ] «Favoritas»: no existen; el modelo de página no tiene portada, ancho completo ni bloqueo (vienen de maquetas).
- [ ] Tiempo mínimo de modelo Whisper: el plan fija `large-v3-turbo` en GPU y `small` en CPU; la app usaba `base` por defecto y selección automática por RAM/CPU.
- [ ] Indicador de reunión en la barra de pestañas (plan F2) vs pie del sidebar (código).
- [ ] Chat de colaboración: el plan lo lista, pero no funciona con el backend Spring actual.
- [ ] Jump Lists: la app no los tiene.
- [ ] Calendario/RSS/Libros: el plan hereda promesas; la app solo exporta `.ics` y RSS/Libros son stubs.
- [ ] Pestañas: sin pin, límite ni menú contextual en la app antigua.

## (c) FEATURES.md frente al código y diferencias entre secciones duplicadas

Contradicciones (gana el código):
- [ ] §23/§49 «Quill extrae y persiste hechos»: solo se guardan con «Guardar como hecho».
- [ ] §25 describe Firebase; el cliente solo usa Spring (`docs\cloud\README.md`, Fase 30).
- [ ] «31 tipos de bloque» no cuenta `spotify` ni `systemMedia`.
- [ ] Escalas de fuente de bloque: 0,85/1,00/1,15/1,30 (doc) vs 0,9/1,0/1,15/1,3 (código, rango 0,85-1,45).
- [ ] Idle lock: FEATURES lo da como opciones; el código ofrece 1-60 min sin «Nunca».
- [ ] Atajo de marcador `Ctrl+Shift+B`: solo ajuste, sin consumidor.
- [ ] `syncRelayEnabled`: ajuste sin lógica.
- [ ] `TaskQuickCaptureParser` documentado como disponible: sin llamadas.
- [ ] §54 (tienda `.folioapp`) y §55 (panel de telemetría): sin código.
- [ ] Modelos Whisper: FEATURES cita 2, el código 5.
- [ ] Widgets RSS y Libros descritos como reales: stubs.
- [ ] Puerto MCP: FEATURES §45 dice 45831; comentarios del código aún citan 45833/45832.
- [ ] Imagen: ruta en `text` (código) vs `url` (BLOCK_TYPES_AUDIT).
- [ ] Retención de copias 0: «ilimitado» en el diálogo, «conservar 1» en el runner.
- [ ] Clave de API de IA: texto plano en preferencias (código) frente a almacén seguro (informe de ajustes).
- [ ] Apéndice AppSettings incompleto (faltan `visualPackId`, `layoutEngineConfig`, `dashboardGridConfig`, `quillWorkflows`, `vaultMemoryFacts` en la copia antigua).
- [ ] Idioma no soportado del sistema cae en catalán (sin `localeResolutionCallback`).
- [ ] Sin cifrado de `repo/` (ver b).

Diferencias reales entre las copias duplicadas (102 bloques de conflicto; se usó la nueva, 2026-08-09):
- [ ] Fecha de revisión; título «Notas de reunión (beta)» vs sin beta.
- [ ] §29: «Integración con Jira» (antigua) vs «servicios externos y puente local» (11 plataformas).
- [ ] Índice sin §45-56 en la copia antigua.
- [ ] Notas de reunión: asistente en vivo, historial, preparación, marcadores/métricas y mezclador dual solo en la nueva.
- [ ] Instalador: `installer.iss` vs `installer\folio_setup.iss.template` + `build_installer.ps1`.
- [ ] Tabla Spring/Fase 30 con línea «Estado actual» duplicada.
- [ ] Apéndice AppSettings con 5 claves más en la nueva.

## (d) Abandonado, experimental o solo backend: preguntas para el autor

- [ ] ¿Se migran §52-§53 (consola de administración, organizaciones)? Solo staff/equipos.
- [ ] ¿Se descartan §54 (tienda de apps) y §55 (panel de telemetría), que no existen en el código?
- [ ] ¿Editor visual, paquetes visuales y motores de layout: mantener, rediseñar o descartar?
- [ ] ¿RSS y Libros: implementar o quitar?
- [ ] YouTube Music (experimental, exclusivo con Spotify) y Discord (mínimo): ¿se migran?
- [ ] ¿Relay de sync (`syncRelayEnabled`) se implementa?
- [ ] ¿Atajo de marcador de reunión: implementarlo?
- [ ] ¿Parser de captura rápida: se usa o se descarta?
- [ ] ¿Bonificación de Notion, tarifa de estudiante/familia, Microsoft Store: ¿siguen vigentes?
- [ ] ¿Cliente web/PWA y libreta v0 de IndexedDB: se mantienen?
- [ ] ¿Run2Doc y puerto 45832: se retiraron del todo?
- [ ] ¿Migración v0 (`vault.bin`) a v1: se necesita en Rust?
- [ ] ¿Copilot Quill experimental, `aiPersona`/`aiCustomSystemPrompt` sin interfaz, `quillToolCallingEnabled` sin interruptor?
- [ ] ¿Jira OAuth fuera del backend actual?
- [ ] ¿La papelera de libretas y su texto «no se puede deshacer» (es borrado blando)?

## Sin determinar

Edición de Mermaid y detalles del bloque «sentinel»; orden exacto de `Alt+[`/`Alt+]`; abandono de libreta compartida; poda de snapshots; duración máxima de reunión; ámbito de búsqueda en transcripciones; campos exactos por integración; valores por defecto de varios widgets de Inicio; archivos no leídos: `APP_STORE_GUIDE.md`, `DEPLOYMENT_AND_ENV.md`, `SECRETS.md`, spikes.
