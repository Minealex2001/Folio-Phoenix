# Catálogo de ajustes

Claves en `lib\app\app_settings.dart` (prefijo `folio_` en SharedPreferences). Ámbito: **G** = global de la app (SharedPreferences), **L** = por libreta (clave por `vaultId`, también en preferencias, no dentro de la libreta), **D** = dentro de la libreta (payload), **N** = incluido en el perfil de ajustes de la nube. Orden de secciones de Ajustes: Cuenta Folio Cloud (por defecto), Libreta, Apariencia, Escritorio (no Android), Quill, Sincronización, Integraciones, Acerca de, Admin (staff), Equipos (con organización), Personalización (beta). Valores no leídos: «no documentado».

## Apariencia

| Clave | Controla | Tipo | Defecto | Ámbito | Dónde |
|---|---|---|---|---|---|
| themeMode | Sistema/Claro/Oscuro/OLED | enum | system | G,N | Apariencia, onboarding |
| accentColorMode | seguir sistema/Folio/personalizado | enum | followSystem | G,N | Apariencia |
| customAccentArgb | color propio | int | color de marca | G,N | Apariencia |
| uiScale | zoom 0,85-1,60 (paso 0,05) | double | 1,0 | G,N | Apariencia, Ctrl+=/-/0 |
| uiScaleMode | manual / seguir Windows | enum | manual | G,N | Apariencia |
| localeCode | idioma (null = sistema) | string | null | G,N | Apariencia |
| editorContentWidth | ancho del contenido 840-1400 | double | 1080 | G,N | Apariencia |
| enterCreatesNewBlock | Enter crea bloque | bool | true | G,N | Apariencia |
| workspaceSidebarWidth | ancho sidebar 300-480 | double | 320 | G | arrastre / Ctrl+Alt+flechas |
| workspaceSidebarCollapsed | sidebar plegado | bool | false | G | barra |
| workspaceSidebarAutoReveal | revelar al borde | bool | false | G | Apariencia |
| workspaceSidebarShowRecentPages | sección Recientes | bool | true | G | menú ⋯ de Folios |
| recentPagesCollapsed | Recientes plegada | bool | true | G | sidebar |
| workspaceOpenToHome | abrir en Inicio | bool | false | G | Apariencia |
| spotifyExpanded / spotifyFullPlayer | reproductor expandido / completo | bool | false / false | G (full player no se sincroniza) | sidebar / Apariencia |
| pageOutlineVisible / backlinksVisible / commentsVisible | paneles laterales | bool | true / false / false | G | barra |
| customIcons, integrationCustomIconsByApp | iconos importados | lista/mapa | vacío | G,N | Apariencia |
| visualPackId, layoutEngineConfig, dashboardGridConfig | paquetes y motores | varios | no documentado | G | Personalización |
| Motor de tema: esquinas 0-2, espaciado 0,6-1,6, movimiento 0,4-2,5, opacidad 0,5-1 | `ConfigStore` | double | no documentado | G | Personalización |

## Inicio

`workspaceHomeShowFolioCloudCard, RootPages, MiniStats, TasksSection, QuickActions, Tip, VaultStatus, Onboarding, WhatsNew` (9 bool, todos true); `workspaceHomeColumnLayout` auto/single/dual (auto); `workspaceHomeClockShowSeconds` false; `workspaceHomeClock24Hour` false; `workspaceHomeClockShowTimezone` false; `workspaceHomeWhatsNewDismissedVersion` ''; `calendarWeekStartsMonday` y `weatherCity` (defectos no documentados). Orden de módulos de Inicio en la plantilla de dashboard. Ámbito G (N). Dónde: hoja de personalización de Inicio.

## Seguridad y bloqueo

| Clave | Controla | Defecto | Ámbito |
|---|---|---|---|
| vaultIdleLockMinutes | 1/5/10/15/30/60 min (sin «Nunca») | 15 | G,N |
| vaultLockOnMinimize | bloquear al minimizar | false | G,N |
| lockScreenAutoQuickUnlockDone | desbloqueo rápido automático ya hecho | false | G (no N) |
| Desbloqueo rápido (bandera + DEK en almacén seguro) | Hello/biometría | desactivado | L (no N) |
| Passkeys (`webauthn_rp.json`) | desbloqueo WebAuthn | ninguna | L (no N) |
| Contadores del limitador | retardos | 0 | L |
| Cifrado de libreta (`vault.mode`) | cifrada / sin cifrar | cifrada | por libreta |
| Perfil KDF | Balanceado / Reforzado | Reforzado | por libreta (`vault.keys`) |

## Escritorio

| Clave | Defecto | Ámbito |
|---|---|---|
| enableGlobalSearchHotkey | true | G,N |
| globalSearchHotkey | Ctrl+Shift+K | G,N |
| enableMeetingBookmarkHotkey / hotkey | true / Ctrl+Shift+B (sin implementar) | G,N |
| minimizeToTray | false | G,N |
| closeToTray | true | G,N |
| windowsNotificationsEnabled | false | G,N |
| launchAtStartupEnabled | false (solo Windows) | G,N |
| Atajos de la app (`folio_in_app_shortcuts_json`) | 8 acciones (ver `formato-y-atajos.md`) | G,N |

## Quill

| Clave | Defecto |
|---|---|
| aiEnabled | false |
| aiProvider | none |
| aiBaseUrl | por proveedor (Ollama 127.0.0.1:11434; LM Studio 127.0.0.1:1234; OpenAI; Gemini compatible) |
| modelo | por proveedor: `llama3.1:8b`, `local-model`, `quill-cloud`, `gpt-5.4-mini-2026-03-17`, `gemini-1.5-flash`, `gemini-nano` |
| aiApiKey | vacío (texto plano en preferencias según el código; no reproducir) |
| aiTimeoutMs | 30000 (3000-120000) |
| aiEndpointMode / aiRemoteEndpointConfirmed | localhostOnly / false |
| aiContextWindowTokens | 131072 (1024-2000000) |
| aiAlwaysShowThought | false |
| aiChatSplitView | false |
| aiQuillCopilotExperimental | false |
| proactiveSuggestionsEnabled | true (no se sincroniza) |
| quillToolCallingEnabled | true (sin interruptor visible) |
| mcpServerEnabled / mcpServerAuthToken | false / '' (token generado) |
| aiLaunchProviderWithApp | false |
| aiPersona / aiCustomSystemPrompt | 'quill' / '' (sin interfaz) |
| activeQuillPromptId | quill_default |
| aiChatPanelCollapsed / width / height | false / 380 / 560 |
| hasSeenQuillIntro, hasSeenQuillWorkspaceTour, hasAcceptedQuillGlobalScope, hasCompletedQuillSetup | false |
| quillWorkflows, quillSystemPrompts | listas con predefinidos |
| vaultMemoryFacts | por libreta (L) |
| Allowlist MCP `mcpReadablePageIds`, hilos `aiChatThreads` | D |

Ámbito G,N salvo indicación; el perfil de nube cifra los secretos.

## Reuniones

`meetingNoteMicDeviceId` '', `meetingNoteSystemDeviceId` '', `meetingNoteModelId` `base`, `meetingNoteAutoWhisperModel` false, `meetingNoteForceLocalTranscription` false; por bloque: transcripción activada, motor, tipo, idioma. Ámbito G,N.

## Sincronización y nube

`syncEnabled` true; `syncRelayEnabled` true (sin lógica); `syncDeviceId` (autogenerado, no N); `syncDeviceName` ''; `syncPendingConflicts` 0 (no N); `syncLastSuccessMs` 0 (no N); `folioCloudDisabled` false (irreversible); `cloudDeviceSyncEnabled` true; `cloudAppProfileSyncEnabled` true; `cloudAppProfileAck*` ''/0.

## Copias (por libreta, `VaultBackupPrefs`, 14 campos, L)

`enabled` false; `folderEnabled` false; `intervalMinutes` 1440 (0 = tras cada cambio, 30, 60-1440 de 60 en 60); `directory` ''; `alsoCloud` false; WebDAV (activo false, URL, carpeta remota `/folio-backups`, usuario); `retentionCount` 10 (0-999); contraseñas en almacén seguro. Más `driveDeleteOriginalsOnUpload` false (G). Prefs de libreta con tareas: bandeja de tareas y alias (L).

## Privacidad y avisos

`telemetryEnabled` true; `autoCrashReports` true; `betaBannerDismissed` false; `lastSeenReleaseNotesVersion` ''; `updateReleaseChannel` stable; `checkUpdatesOnStartup` true; `usageIntents` [notes]; `approvedIntegrationApps` {}; `jiraOAuthClientId` ''; `recentSearchQueries` (máx. 10).

## Persistencia de pestañas (config del workspace)

openTabs, activeTabId, pinnedPageIds, focusMode, zoom, aiPanelOpen, collabPanelOpen (debounce 400 ms), por libreta.

## Búsqueda de ajustes

La búsqueda filtra secciones por título y `searchExtra`, y un contenido de solo 8 accesos rápidos (el de idioma ofrece solo sistema/es/en).
