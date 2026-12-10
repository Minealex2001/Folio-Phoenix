# Seguridad de la libreta, bloqueo y recuperación

Fuente: FEATURES.md §26 (l. 1230-1507), §56 (2403-2414), auditoría de seguridad (2622-2670), §15 (formato v1). Código: `lib\crypto\vault_crypto.dart`, `lib\data\vault_*.dart`, `lib\session\vault_session.dart`, `lib\features\lock\`, `lib\features\vault\recovery_screen.dart`, `lib\services\unlock_attempt_throttle.dart`, `quick_unlock_storage.dart`, `lib\git\`.

## S1. Cifrado de libreta: opcional y elegido por el usuario

- **Qué hace**: cada libreta puede ser **cifrada** (contraseña maestra) o **sin cifrar**. El usuario decide al crearla; una libreta sin cifrar se abre directamente sin pantalla de bloqueo.
- **Opciones y valores por defecto**
  - Onboarding, primera tarjeta: interruptor «Crear sin cifrado», **defecto desactivado** (es decir, por defecto se cifra). Las libretas sin cifrar muestran un paso de aviso «Crear libreta sin cifrado» (`plainVaultSecurityNotice`).
  - «Nivel de seguridad del cifrado»: Balanceado / **Reforzado (defecto)**.
  - Añadir cifrado después: Ajustes > Libreta > botón «Cifrar libreta» (solo si la libreta es sin cifrar; contraseña + confirmación, fortaleza «Buena» o mejor; `enableVaultEncryption` genera DEK nueva).
  - **Quitar el cifrado: no existe** en el código (de cifrada a sin cifrar no hay vía).
  - Cambiar contraseña maestra: Ajustes > Libreta > Seguridad > «Cambiar contraseña maestra» (actual, nueva, confirmación; nueva ≠ actual; fortaleza «Buena»); solo reenvuelve la DEK (`rewrapDek`), no recifra datos; si hay desbloqueo rápido se vuelve a guardar la DEK.
  - Política de contraseña: puntúa +1 por longitud ≥10, ≥14, mayúsculas y minúsculas, dígito, símbolo; ≤1 «Muy débil», 2 «Débil», 3-4 «Buena», 5 «Fuerte»; se exige «Buena» y, en onboarding, mínimo 10 caracteres.
  - «Actualizar a cifrado reforzado»: solo si el perfil es Balanceado; pide la contraseña actual.
- **Dónde aparece**: onboarding (paso «Tu contraseña maestra»); Ajustes > Libreta > Seguridad (la subsección «Seguridad» solo se ve si la libreta está cifrada; si no, solo «Cifrar libreta»).
- **Reglas y casos límite**
  - KDF y cifrado (código): Argon2id (paralelismo 1, salida 32 bytes), sal 16 B, nonce 12 B, DEK 32 B, AES-256-GCM (MAC 16 B). Perfiles: v0 legado (19.456 KiB, 2 iteraciones, solo lectura, 76 bytes); v1 «Balanceado» (47.104 KiB, 3); v2 «Reforzado» (65.536 KiB, 4; defecto para envolturas nuevas). `vault.keys` = `[versión 1B][sal 16][nonce 12][AES-GCM(DEK)+mac 16]` (77 bytes; la versión se detecta por longitud). Un `vault.keys` legado se reenvuelve a Balanceado en segundo plano en cada desbloqueo correcto. `vault.keys` y `vault.mode` tienen copias `.bak`. `vault.mode` contiene `encrypted` o `plain`. ARCHITECTURE.md y FEATURES.md citan PBKDF2: el código actual usa Argon2id (el plan dice «hay que confirmar»; la respuesta es: Argon2id, ver `diferencias-con-el-plan.md`).
  - **Cifrado en reposo en formato v1**: según el código y `lib\git\VAULT_GIT_FORMAT.md`, el árbol `repo/` y `versions/` se escribe **sin cifrar** en disco; la DEK cifra los packs de transporte (nube, WebDAV, P2P, copias) y la contraseña protege el acceso por la interfaz. Esto debe confirmarse con la app en marcha antes de especificar el cifrado en reposo en Rust (el plan decide cifrar toda la base). Confirmado por el código (2026-12-10, al hacer la migración guiada): `VaultSession._ensureV1AndLoad` migra también las cifradas al abrirlas y `VaultLocalStorage.decomposeAndStoreAt` escribe el árbol en claro; `vault.bin` queda como copia cifrada desfasada. Los adjuntos nunca se cifraban. El importador (`crates/store/src/oldvault.rs`) lee ambos formatos y pide igualmente la contraseña.
  - Índice de búsqueda en libretas cifradas: solo en memoria, nunca en disco.
  - Disposición: `<datos>/folio_vaults/<vaultId>/` con `vault.mode`, `vault.keys` (cifradas), `vault.bin` (v0), `repo/`, `versions/`, `attachments/`, `webauthn_rp.json`.
- **Dependencias**: ninguna (local).
- **Fuente**: §26 l. 1230-1248; código.
- **En la reescritura**: «Cifrado de libreta y contraseña maestra» F1. El plan decide (2026-12-10) cifrado opcional, base entera, DEK protegida por contraseña; coincide en lo opcional. Plan: «AES-GCM; Argon2id y PBKDF2 aparecen en los documentos, hay que confirmar» — ver arriba.

## S2. Pantalla de bloqueo

- **Qué hace**: solo para libretas cifradas con estado bloqueado.
- **Opciones y valores por defecto**: controles de arriba abajo: selector de libreta (solo si hay más de una; cambia sin confirmación), icono, «Folio», «Libreta cifrada», campo «Contraseña» con mostrar/ocultar (Enter envía), botón «Desbloquear», botón «Hello / biometría» (si el desbloqueo rápido está activo y no es web), botón «Passkey» (si hay una registrada), caja de error con «Reintentar». En ancho ≥960 un panel izquierdo muestra chips de los métodos activos. Desbloqueo rápido o passkey se lanza **automáticamente solo una vez por instalación** (`lockScreenAutoQuickUnlockDone`); en Windows con solo passkey no se lanza solo (WebAuthn colgaba el proceso).
- **Dónde aparece**: al abrir una libreta cifrada, tras bloqueo manual o por inactividad, o al cambiar de libreta.
- **Reglas y casos límite**: errores: «Contraseña incorrecta o libreta dañada.», «Demasiados intentos. Prueba más tarde. (Ns)»; un payload corrupto lleva a la pantalla de recuperación. Hay un minidiálogo de desbloqueo para búsqueda global desde bandeja con la libreta bloqueada.
- **Dependencias**: Windows Hello/biometría del SO, WebAuthn.
- **Fuente**: §26 l. 1237-1243; código `lock_screen.dart`.
- **En la reescritura**: «Bloqueo automático y pantalla de bloqueo» F3.

## S3. Limitador de intentos

- **Qué hace**: retardo creciente tras contraseñas erróneas, por libreta.
- **Opciones y valores por defecto**: fallos 1-3 sin espera; 4.º 1 s; 5.º 2 s; 6.º 5 s; 7.º 10 s; 8.º y siguientes 30 s (máximo). Sin bloqueo permanente. Éxito reinicia el contador. Hello y passkey no lo usan; los errores de corrupción no cuentan. La verificación de contraseña de la sesión (cambiar contraseña, borrar libreta) usa el mismo límite.
- **Dónde aparece**: mensaje en la pantalla de bloqueo.
- **Reglas y casos límite**: contadores persistidos en preferencias por libreta.
- **Dependencias**: ninguna.
- **Fuente**: código `unlock_attempt_throttle.dart` (FEATURES.md no lo detalla).
- **En la reescritura**: «Limitador de intentos de desbloqueo» F3.

## S4. Desbloqueo rápido (Hello/biometría) y passkeys

- **Qué hace**: guarda la DEK en el almacén seguro del SO (DPAPI/Keychain/Keystore) para desbloquear con Hello/biometría; las passkeys (WebAuthn local) desbloquean sin contraseña.
- **Opciones y valores por defecto**: Ajustes > Libreta > Seguridad: «Desbloqueo rápido (Hello / biometría)» botón «Activar»/«Quitar» (por libreta; pide autenticación local); «Passkey» «Registrar»/«Revocar» (registrar activa también el desbloqueo rápido; revocar lo desactiva y borra la DEK). Se revoca además al borrar o enviar a la papelera la libreta. Cambiar contraseña no lo revoca. No existe para libretas sin cifrar. En onboarding **no** hay paso de desbloqueo rápido.
- **Dónde aparece**: Ajustes > Libreta > Seguridad; botones en la pantalla de bloqueo.
- **Reglas y casos límite**: DEK en `flutter_secure_storage` bajo `folio_quick_unlock_dek_b64_<id>`; bandera por libreta; migración de copias antiguas en preferencias. Passkey: servidor RP local (`webauthn_rp.json` por libreta) que valida tipo, challenge, origen y credentialID. Texto del aviso del SO: «Desbloquea Folio para acceder a tus notas cifradas».
- **Dependencias**: Windows Hello / biometría / WebAuthn del SO.
- **Fuente**: §26 l. 1237-1243; l. 2018-2026; código.
- **En la reescritura**: «Desbloqueo rápido (DEK en almacén seguro)» y «Windows Hello» F3; «Passkeys» F7 en el inventario, pero **el plan también las trae a F3** (Hello con passkey PRF): incoherencia interna del plan.

## S5. Bloqueo automático

- **Qué hace**: bloquea tras inactividad o al minimizar.
- **Opciones y valores por defecto** (globales, no por libreta): «Bloqueo automático por inactividad» desplegable 1, 5, 10, **15 (defecto)**, 30, 60 min; **no hay «Nunca»**; valores ≤0 se fuerzan a 15. «Bloquear al minimizar» (defecto desactivado; se dispara al pasar a segundo plano). Botón «Bloquear» y atajo `Ctrl+L`.
- **Dónde aparece**: Ajustes > Libreta > Seguridad; onboarding (paso «Hazlo tuyo», solo si cifrada).
- **Reglas y casos límite**: `lock()` siempre vuelca los guardados pendientes primero (incluso en libretas sin cifrar, que luego no se bloquean); luego guarda la grabación de reunión activa (hasta 12 s), cancela transcripciones posteriores, memoriza la última página y limpia memoria. La sync entre dispositivos puede continuar bloqueada (caché de clave en almacén seguro).
- **Dependencias**: ninguna.
- **Fuente**: §26 l. 1244-1248; código.
- **En la reescritura**: F3.

## S6. Recuperación y protecciones anti-pérdida

- **Qué hace**: pantalla «Problema al abrir la libreta» cuando el árbol v1 no carga, hay corrupción o falla la migración.
- **Opciones y valores por defecto**: botones: «Restaurar copia previa a la migración» (si existe `vault.bin.pre-migration`), «Restaurar copia local (.bak)», «Restaurar desde archivo de copia» (zip/tar/gz/tgz; no web), «Exportar copia de emergencia» (`folio_emergency_<ms>.zip`), «Abrir carpeta de datos», «Reintentar».
- **Dónde aparece**: sustituye al workspace en estado de recuperación.
- **Reglas y casos límite** (aprendidas de incidentes reales 2026-07-23): no sustituir un árbol con páginas por un payload vacío (en v0, v1, import, restauración, copias programadas y packs de nube); un árbol de 0 páginas se compara con el último snapshot y, si tenía páginas, se trata como corrupción; remoto vacío nunca pisa local no vacío (headless, sync con sesión, P2P); escritura atómica por carpeta temporal (`repo.tmp`, `.importing`, `repo.restore-tmp`) y renombrado; mutex en `persistNow` (`_v1ActiveWrite`) para evitar escrituras concurrentes y contaminación cruzada entre libretas al cambiar de libreta; una línea malformada en `blocks.jsonl` aborta la carga (no se omiten bloques); importar un backup invalida `repo/` (se renombra a `.pre-import`, no se borra); restaurar snapshot por staging y swap; `vault.format`/`vault.v1-verified` con huella; si falta el marcador se infiere v1 por `repo/tree.json`.
- **Dependencias**: ninguna.
- **Fuente**: §26 l. 1253-1507, §56 l. 2403-2414.
- **En la reescritura**: «Protecciones anti-pérdida», «Pantalla de recuperación», «Escritura atómica y mutex» F1 (listados); el plan pide portar las lecciones y los casos de prueba (§6).

## S7. Varias libretas

- **Qué hace**: el usuario crea, cambia, renombra y elimina libretas; cada una es independiente.
- **Opciones y valores por defecto**: selector en el sidebar («Libreta activa»; menú «Mis libretas», «Compartidas conmigo», «Añadir libreta», «Renombrar libreta activa», «Compartir libreta»). Cambiar de libreta pide confirmación («Cambiar de libreta»; cierra la sesión y hay que desbloquear la otra). «Añadir libreta» crea «Libreta N» y abre el onboarding corto. Renombrar solo la activa (el nombre viaja en sync). Eliminar otra libreta: Ajustes > Libreta > «Eliminar otra libreta…» (confirmación y verificación de identidad si cifrada); «Borrar libreta y empezar de cero» (requiere contraseña, Hello o passkey). Ambas envían a la **papelera de libretas** (30 días; «Restaurar», «Eliminar definitivamente», «Vaciar papelera»). Las libretas compartidas conmigo no se pueden eliminar, solo abandonar (flujo de abandono: no documentado).
- **Dónde aparece**: sidebar y Ajustes > Libreta.
- **Reglas y casos límite**: el registro de libretas se guarda en preferencias (`folio_vault_registry_v1`, ámbito por cuenta u organización) con id, displayName, ownership, etc. Por libreta (no dentro de ella): prefs de copia programada, claves de inicio, contadores del limitador, hechos de memoria de Quill, bandeja de tareas y alias, última página seleccionada. Globales: tiempos de bloqueo, tema, idioma, telemetría.
- **Dependencias**: ninguna.
- **Fuente**: no figura en FEATURES.md; código `vault_registry.dart`, `vault_session.dart`.
- **En la reescritura**: «Varias libretas y cambio de libreta» F1; selector en prototipo. La papelera de libretas **no figura**.

## S8. Onboarding

- **Qué hace**: primer arranque: crea la primera libreta o importa datos.
- **Opciones y valores por defecto**: pasos (crear, primera instalación): bienvenida («Crear libreta nueva» con «Crear sin cifrado»; «Tengo datos para importar»: copia, Folio Cloud o Notion) → «Tu contraseña maestra» (nombre, «Crear folios iniciales de ayuda» **activado**, contraseña con barra de fortaleza, confirmación, nivel de cifrado) → «¿Cómo vas a usar Folio?» (hasta 3 de: Notas personales, Tareas, Proyectos, Base de conocimiento, Diario, Estudio; mínimo 1; defecto notas) → «Hazlo tuyo» (tema, acento, bloqueo) → «Copias y escritorio» (copia cifrada programada, intervalo, carpeta, subir a nube; Windows: «Minimizar a bandeja» defecto no, «Cerrar a bandeja» defecto sí, «Notificaciones de Windows» defecto no) → «Privacidad y confianza» («Estadísticas de uso anónimas» **activadas por defecto**) → «Folio Cloud» (solo si disponible; «Continuar sin nube») → «Conoce a Quill» (si no visto) → «Todo listo». Libreta adicional: bienvenida, configuración, perfil de uso, listo. La libreta se crea solo al final («Crear libreta»). 4-6 páginas iniciales según el perfil. Importar Notion fuerza libreta cifrada (contraseña ≥10 y «Buena»).
- **Dónde aparece**: pantalla completa en primera ejecución o «Añadir libreta»; la flecha de atrás en «Nueva libreta» cancela y vuelve a la anterior.
- **Reglas y casos límite**: no hay selección de idioma en el onboarding.
- **Dependencias**: Folio Cloud opcional.
- **Fuente**: §34 l. 1697-1718; código `onboarding_flow.dart`.
- **En la reescritura**: «Onboarding» F3 (libreta nueva, adicional, perfil de uso, páginas iniciales, importar).
