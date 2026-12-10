# Sincronización entre dispositivos y copias de seguridad

Fuente: FEATURES.md §22 (l. 697-732), §24.1 (940-996), partes de §25 (sync y copias en la nube, 1055-1135). Código: `lib\services\device_sync\`, `lib\services\sync\vault_sync_merge.dart`, `lib\services\vault_pack\`, `lib\services\backup_destinations\`, `vault_scheduled_local_export.dart`, `lib\data\vault_backup.dart`, `lib\features\sync\`, `settings_page_state_backup_flows.dart`, `remote_backup_*_dialog.dart`.

## Y1. Sincronización P2P por red local

- **Qué hace**: empareja dispositivos con Folio abierto en la misma red y sincroniza la libreta (instantánea completa con fusión a tres bandas).
- **Opciones y valores por defecto**: `syncEnabled` **true**; `syncRelayEnabled` true (**ajuste sin lógica: el controlador no contiene relay**; FEATURES.md ya lo admite: «el relay en sí no está implementado»); `syncDeviceName` (editable con «Editar»); `syncDeviceId` (generado). Emparejamiento: «Activar modo vinculación por emojis» en **ambos** dispositivos (activo 2 minutos); lista «Dispositivos detectados»; el receptor ve 3 emojis y «No coinciden» / «Vincular»; para aceptar debe escribir la contraseña de la libreta («Confirmar identidad»). «Dispositivos vinculados» con «Revocar». Filas: «Última sincronización», «Conflictos pendientes» con «Resolver».
- **Dónde aparece**: Ajustes > Sincronización; botón de guardado/sync en la barra superior; chip, banner de página, Inicio.
- **Reglas y casos límite**
  - Red: multicast UDP `239.255.42.99`, descubrimiento puerto 45839 (Hello cada 4 s, obsoleto a los 18 s), datos TCP 45840. Cifrado: par X25519 persistente, claves públicas fijadas en el primer uso (TOFU), AES-256-GCM con HKDF-SHA256 por transferencia; si cambia la clave de un par, la sync se pausa con aviso de seguridad. Pares emparejados persistidos; se conserva la última IP conocida.
  - Push con debounce de 1,5 s tras guardar; pull limitado a ≥20 s, conciliación cada 10 s.
  - Formato `folio.sync.pack.v1` (`VaultSyncPack`): payload lógico + adjuntos direccionados por contenido bajo `attachments/`; incluye hilos de Quill (fusión por id).
  - Fusión semántica página/bloque a tres bandas (`VaultSyncMergeEngine`): páginas/bloques distintos se conservan; el mismo bloque editado en ambos lados genera conflicto granular (se queda lo local y lo remoto va a historial/revisión `sync_remote_*`); tombstones evitan resucitar páginas borradas. Un remoto vacío nunca pisa un local no vacío.
  - Conflictos: hoja de fusión por trozos («Tu versión» / «La otra» / «Ambas», «Aplicar merge», «Abrir página»), cola persistente por libreta (`SyncConflictStore`; contador `syncPendingConflicts`); los conflictos antiguos de libreta completa solo ofrecen «Mantener local» / «Aceptar remota».
- **Dependencias**: red local con multicast (Android requiere multicast lock).
- **Fuente**: §22; código.
- **En la reescritura**: «Sync P2P por red local» y «Resolución de conflictos de sync» F6. El plan dice «fusión por fragmentos».

## Y2. Sincronización multidispositivo por Folio Cloud

- **Qué hace**: sync casi en tiempo real vía la nube; siempre fusiona (mismo motor que P2P); es distinta de la copia/restauración.
- **Opciones y valores por defecto**: `cloudDeviceSyncEnabled` **true** (requiere sesión y `canUseCloudBackup`, que incluye el plan gratuito); toggle en Ajustes > Cuenta Folio Cloud > «Sincronización entre dispositivos», con «Sincronizar ahora» y «Conflictos de sincronización».
- **Dónde aparece**: botón unificado de guardado+sync (siempre en la barra superior), hoja «Guardado y sincronización».
- **Reglas y casos límite**: push ~10 s tras la última edición (flush al cambiar de página y al cambiar de libreta); pull de la libreta activa cada ~30 s en primer plano, de todas las libretas cada ~15 min; en segundo plano o con la ventana sin foco se pausa; blobs direccionados por contenido + manifiesto cifrado (`syncFormatVersion: 2`); no exige libreta desbloqueada (sync «headless» con la DEK cacheada en el almacén seguro; en v1 lee el árbol `repo/`, nunca un `vault.bin` obsoleto); cifrado con la clave de perfil de cuenta (la DEK viaja envuelta). Conflictos como en P2P. El nombre visible de cada libreta viaja en el pack.
- **Dependencias**: Folio Cloud (backend Spring).
- **Fuente**: §25 l. 1055-1076.
- **En la reescritura**: «Copias y sync por Folio Cloud» F7.

## Y3. Copias manuales (exportar e importar libreta)

- **Qué hace**: exporta la libreta abierta a un `.zip` (contiene `manifest.json`, `vault.bin`, `vault.keys`, `vault.mode`, `attachments/...`) e importa un zip como libreta nueva.
- **Opciones y valores por defecto**: «Exportar copia (.zip)» (pide contraseña/Hello/passkey; si hay carpeta o WebDAV configurado, pregunta «¿Dónde guardar la copia?»: archivo local, carpeta/NAS, WebDAV); «Importar copia (.zip)» (nueva libreta; contraseña del zip; escribe antes un `pre_import_<ms>.zip` de seguridad); importación Notion (ver `importar-exportar.md`).
- **Dónde aparece**: Ajustes > Libreta > «Copia / importar»; onboarding; pantalla de recuperación.
- **Reglas y casos límite**: no hay extensión `.folio` propia. Las copias son de la libreta abierta ahora. Tamaño aproximado en disco mostrado.
- **Dependencias**: ninguna.
- **Fuente**: §24.1 l. 945-946; código.
- **En la reescritura**: «Copias ZIP y exportación manual» F6.

## Y4. Copia cifrada programada (carpeta de red, WebDAV, nube)

- **Qué hace**: copia incremental cifrada (pack: blobs direccionados por contenido + instantánea cifrada, bajo `folio-packs/<vaultId>/`) a una carpeta/NAS, a WebDAV y/o a Folio Cloud.
- **Opciones y valores por defecto** (por libreta, no dentro de ella: `VaultBackupPrefs`): `enabled` **false**; `folderEnabled` false; `intervalMinutes` **1440**; `directory` vacío; `alsoCloud` false (necesita plan con copia en nube); credenciales de carpeta (usuario, contraseña, dominio opcional; «El servidor requiere usuario y contraseña»; `WNetAddConnection2` en Windows) y WebDAV (URL, «Carpeta remota» defecto `/folio-backups`, usuario, contraseña; las contraseñas en el almacén seguro); `retentionCount` **10** (0-999; 0 = ilimitado según ajustes; el código del runner trata ≤0 como conservar 1: incoherencia). Intervalos: «En cada cambio» (0; debounce 45 s tras persistir), 30 min y de 60 a 1440 min en pasos de 60 (26 opciones). Controles: «Configurar carpeta de red», «Configurar WebDAV» (con «Probar conexión»), «Copias a conservar», «Restaurar desde NAS o servidor» (listar packs y ZIP legacy; «Descargar», «Importar como libreta nueva», «Sobrescribir libreta activa»), «Intervalo entre copias», «Copia en carpeta», «Copia en WebDAV», «Copia en Folio Cloud», «Copia programada ahora», «Última copia».
- **Dónde aparece**: Ajustes > Libreta > «Copia cifrada programada local»; el destino NAS es visible aunque la copia programada esté desactivada.
- **Reglas y casos límite**: un temporizador de 15 min comprueba los intervalos fijos; no se sube una libreta vacía sobre un destino con contenido; requiere libreta desbloqueada; los ZIP legacy no se generan en el ciclo automático; no se pide contraseña (la envoltura de recuperación sale de `vault.keys` o se genera en claro); WebDAV con tiempos de espera; Windows: SMB por canal nativo; no disponible en web. Los prefs de copia viajan en el «perfil por libreta» de la nube (con contraseñas cifradas).
- **Dependencias**: red/NAS, WebDAV, Folio Cloud opcional.
- **Fuente**: §24.1; código `vault_backup_prefs`.
- **En la reescritura**: «Copia programada a carpeta, SMB y WebDAV» F6 («incremental»); «copia en nube» F7.

## Y5. Perfil de ajustes en la nube

- **Qué hace**: copia cifrada de las preferencias (no del contenido): «perfil de app» y «perfil por libreta».
- **Opciones y valores por defecto**: `cloudAppProfileSyncEnabled` **true**; botones «Subir ajustes ahora», «Restaurar ajustes desde la nube», «Restaurar preferencias de esta libreta». Al detectar un perfil remoto tras iniciar sesión se ofrece restaurar o empezar de nuevo, solo si su huella difiere del último reconocido. Lista exacta de claves en `ajustes.md`. Excluye estado local del dispositivo (`syncDeviceId`, `syncLastSuccessMs`, `syncPendingConflicts`, `lockScreenAutoQuickUnlockDone`).
- **Dónde aparece**: Ajustes > Cuenta Folio Cloud > «Perfil de cuenta» y Ajustes > Libreta.
- **Reglas y casos límite**: clave canónica de cuenta (`restoreWrapB64` del servidor); si falla el MAC se corta el reintento y se ofrece restaurar/empezar de nuevo (`keepLocalAndPush`).
- **Dependencias**: Folio Cloud con `canUseCloudBackup`.
- **Fuente**: §25 l. 1077-1101.
- **En la reescritura**: «Perfil de ajustes en la nube» F7.
