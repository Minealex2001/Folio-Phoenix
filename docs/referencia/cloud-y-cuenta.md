# Folio Cloud, cuenta, planes y administración

Fuente: FEATURES.md §25 (l. 997-1229), §52 (2351-2371), §53 (2372-2382), fases del backend Spring (2671-3100); `docs\cloud\README.md`, `INTEGRATIONS_AND_PAYMENTS.md`. Código: `lib\services\folio_cloud\`, `cloud_account\`, `lib\config\folio_backend_config.dart`, `settings_page_folio_cloud.dart`, `lib\features\admin\`, `lib\services\admin\`.

**Estado de la fuente**: la §25 de FEATURES.md (y otros docs) describe Firebase (Auth, Firestore, Cloud Functions, Storage). `docs\cloud\README.md` y el código dicen que Firebase **ya no existe**: el cliente solo habla con el backend Spring Boot (`https://api.folio.com.es`, REST `/api/v1` y STOMP `/ws/collab`; repo aparte `Folio-Backend`). Toda referencia a Firebase/Firestore/Cloud Functions de la §25 es histórica. No se reproduce aquí.

## K1. Folio Cloud como capa opcional

- **Qué hace**: capa de servicios en la nube **opcional**; el núcleo (libreta, editor, sync local, IA local) funciona sin ella.
- **Opciones y valores por defecto**: «Desactivar Folio Cloud» (`folioCloudDisabled`, false): irreversible salvo reinstalación (diálogo «Desactivar para siempre»); oculta todo el panel. Dentro: pestañas «Cuenta», «Plan y sync», «Estado».
- **Dónde aparece**: Ajustes > «Cuenta Folio Cloud» (sección por defecto de Ajustes); tarjeta en Inicio; punto de estado y banner en el pie del sidebar.
- **Reglas y casos límite**: el cliente falla con error si no hay URL del backend configurada; con caída del backend las funciones locales no se afectan. Estado público del servicio (`/api/folio/status`): punto de 10 px en el sidebar («Todo operativo», «Servicio degradado», «Caída parcial», «Servicio no disponible»), banner solo para servicios críticos (login, copias), sondeo cada 5 min.
- **Dependencias**: backend Spring.
- **Fuente**: §25 l. 997-1016; `README.md` cloud.
- **En la reescritura**: F7 («Cuenta, planes y tinta»; «el backend no se migra»).

## K2. Cuenta

- **Qué hace**: cuenta con correo y contraseña; **no hay inicio de sesión con Google/Apple/passkey**.
- **Opciones y valores por defecto**: «Iniciar sesión», «Crear cuenta», «¿Olvidaste la contraseña?» (contraseña mínima 8); verificación de correo («Reenviar correo de verificación», «Ya verifiqué»); varias cuentas («Añadir cuenta», «Quitar esta cuenta»); cierre de sesión (la libreta local sigue en el dispositivo); nombre visible editable (máx. 80); acciones sensibles piden reautenticación; chip de cambio de cuenta/equipo en el sidebar solo con más de una cuenta u organización.
- **Dónde aparece**: Ajustes > Cuenta Folio Cloud > «Cuenta»; páginas web de verificación y restablecimiento.
- **Reglas y casos límite**: tokens en almacén seguro (JWT HS256 de acceso de 15 min y refresh opaco de 30 días con rotación, según el backend).
- **Dependencias**: backend.
- **Fuente**: §25 l. 1017-1034; código.
- **En la reescritura**: F7. El plan lista «Passkeys / WebAuthn» en F7 para Cloud: la app no usa passkeys para la cuenta (solo para desbloquear libretas).

## K3. Planes, derechos (entitlements) y tinta

- **Qué hace**: el servidor decide qué incluye cada cuenta.
- **Opciones y valores por defecto**

| Plan | Copias | Funciones | Tinta mensual |
|---|---|---|---|
| Gratuito (toda cuenta) | 500 MiB | `backup` y sync multidispositivo; sin `cloudAi`, `publishWeb`, `realtimeCollab` | 0 |
| Folio Cloud de pago (mensual; en la UI «Plan Premium mensual») | 5 GiB + ampliaciones «Biblioteca» pequeña/mediana/grande | según precio (`cloudAi`, `publishWeb`, `realtimeCollab`) | 500 |
| Estudiante | 15 GiB | igual | 1000 |
| Familiar (propietario / miembro) | 5 GiB | igual | 500 |

  Al suscribirse la cuota de 500 MiB se sustituye (no se suma). Estudiante: verificación de correo institucional por dominio (lista SWOT + dominios regionales de España; enlace de 24 h; validez 4 años; aviso a ≤30 días; «Volver a verificar»). Familia: invitar por correo, quitar, «Salir de la familia». Tinta: «Saldo de tinta» (Mes / Compradas / Total), packs «Tintero pequeño/mediano/grande» (300/1000/2500 gotas; etiquetas POPULAR / MEJOR VALOR), «Ver tabla de consumo»; recarga mensual el día 1; las gotas compradas no caducan; si falla el proveedor se reembolsa. Costes base por operación (gotas): rewrite_block 3, summarize_selection 3, extract_tasks 6, summarize_page 6, generate_insert 9, generate_page 15, chat_turn 6, agent_main 16, agent_followup 9, edit_page_panel 9, transcribe_cloud 2, generate_image 15 (plano), por defecto 6; suplementos por tamaño de prompt y tokens.
- **Dónde aparece**: Ajustes > Cuenta Folio Cloud > «Plan y sync»; chips de tinta en el chat de Quill.
- **Reglas y casos límite**: `canUseCloudAi` = staff, o plan activo con `cloudAi`, o saldo de tinta comprada >0. Los precios salen del catálogo del servidor (no hay euros en las cadenas). Staff se salta todas las comprobaciones.
- **Dependencias**: Stripe (escritorio, web) y Microsoft Store (build MSIX; validación `POST /billing/microsoft-store/validate`).
- **Fuente**: §25 l. 1035-1054, 1177-1194; `INTEGRATIONS_AND_PAYMENTS.md`.
- **En la reescritura**: «Cuenta, planes y tinta», «Facturación (Stripe, Microsoft Store)», «Tarifa de estudiante y familia» F7.

## K4. Copias en la nube y exportación/borrado de cuenta

- **Qué hace**: copias cifradas en la nube (pack incremental; también ZIP legacy), gestión de copias y datos de cuenta.
- **Opciones y valores por defecto**: lista «Copias en la nube» (importar, importar todas al iniciar sesión, descargar legacy, borrar pack o legacy; si no queda ninguna copia se elimina la presencia de la libreta); barra «Uso de almacenamiento»; «Ampliar almacenamiento de copias». «Importar todas» al iniciar sesión conserva el `vaultId` remoto; la contraseña de la cuenta solo sirve de `restorePassword` del envoltorio. Centro de privacidad («Tu privacidad»): «Descargar mis datos» (JSON de metadatos de cuenta, sin contenido de libretas), «Eliminar cuenta Folio Cloud» (agenda el borrado a **30 días**; se puede «Cancelar borrado»; durante la gracia sigue activo; checkouts bloqueados).
- **Dónde aparece**: Ajustes > Cuenta Folio Cloud y Acerca de > «Tu privacidad».
- **Reglas y casos límite**: el borrado purga Stripe, almacenamiento, colaboración e índices; las libretas locales no se tocan.
- **Dependencias**: backend.
- **Fuente**: §25 l. 1017-1034, 1102-1118.
- **En la reescritura**: «Exportar y borrar cuenta» F7.

## K5. Organizaciones/equipos y consola de administración

- **Qué hace**: organizaciones con roles Propietario / Admin / Miembro / Invitado, invitaciones por correo, dominios verificados, Stripe; y consola de Staff.
- **Opciones y valores por defecto**: Ajustes > «Equipos» (solo con contexto de organización): crear equipo, renombrar, salir, invitar, quitar, aceptar invitación por token, checkout y portal. Consola de administración (solo `folioStaff`; sección «Admin» de Ajustes y botón de barra): métricas, usuarios, facturación, catálogo, salas, diagnósticos, organizaciones, moderación de plantillas, páginas publicadas, libretas compartidas, explorador de objetos MinIO/S3, registro de auditoría.
- **Dónde aparece**: solo para staff; invisible para usuarios normales.
- **Reglas y casos límite**: «cuotas compartidas y políticas centralizadas» de FEATURES.md §53: no verificado.
- **Dependencias**: backend.
- **Fuente**: §52-§53.
- **En la reescritura**: «Organizaciones y equipos», «Consola de administración Staff» F7 (candidatas a no migrar: ver preguntas en `diferencias-con-el-plan.md`).

## K6. Backend Spring Boot (resumen de FEATURES.md l. 2671-3100)

Solo informativo (el backend no se reescribe): API REST `/api/v1` (Auth, Account, Billing, Family, Vault, Storage con proxy `X-Folio-Storage-Path`, Collab, Publish, Templates, AI, Integraciones, Diagnostics, Admin, STOMP), PostgreSQL + MinIO/S3, Java 21; fases 1-30 completadas; la fase 28 (telemetría) se descartó; Fase 30 (retirada de Firebase) ejecutada el 2026-07-29; pendientes operativos: webhook de Stripe y apagado de proyectos GCP. Fallback de host: `api.folio.com.es` con `backendfolio.minealexgames.com` (el de beta, `backendfoliobeta...`). Secretos y claves de administración: no se reproducen.
