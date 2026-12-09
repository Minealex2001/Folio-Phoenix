# Funciones del sistema operativo poco usadas por apps de notas

2026-12-09

# Informe: capacidades del SO poco usadas por apps de notas, para Folio (Rust/GPUI) — diciembre 2026

## 0. Método y fiabilidad

- **Verificado en esta sesión contra documentación oficial (learn.microsoft.com / developer.apple.com / flatpak.github.io):**
  - Windows AI APIs (visión general, Phi Silica, OCR, reconocimiento de voz, App Content Search).
  - App Actions (resultados de búsqueda de learn.microsoft.com).
  - Click to Do.
  - Paquete disperso (sparse package) / identidad externa.
  - Widgets (resultado de búsqueda).
  - Portal GlobalShortcuts v2.
  - WWDC26 / macOS 27 (guía de macOS).
  - SpeechAnalyzer (sesión WWDC25 277).
  - WebAuthn PRF en Windows (fuentes secundarias).
- **Marcado "[conocimiento previo]":** APIs que conozco bien pero que NO he vuelto a abrir en la documentación oficial en esta sesión. Aplica a casi todo Linux, a las APIs Win32 clásicas y a los frameworks de Apple no citados arriba. Conviene una verificación rápida antes de comprometer trabajo.
- **"No confirmado"** indica que no he podido confirmarlo en documentación oficial.

### Hallazgos de última hora que cambian decisiones

1. **Phi Silica se retira.** Lo sustituye **Aion Instruct**: en Insider desde diciembre de 2026 y en dispositivos retail en enero de 2027, momento en que se elimina Phi Silica.
   - La API `Microsoft.Windows.AI.Text.LanguageModel` es la que usa el código de ejemplo. Que su superficie se mantenga con Aion es **no confirmado** (la página solo habla de cambio de modelo y de reentrenar LoRAs).
   - Desde Windows App SDK **2.6.4** ya no hace falta token LAF para LanguageModel.
   - Siguen siendo obligatorios: identidad de paquete, capacidad `systemAIModels`, hardware compatible y que el usuario no haya desactivado la IA.
   - No disponible en China.
   - Desde octubre de 2026 algunas salidas de texto incluyen una marca de agua invisible.
2. **Soporte GPU de LanguageModel (RTX 30+ / RX 9060+) todavía no es general.** Exige build Insider Experimental ≥ 26300.8553, Developer Mode y drivers del fabricante. Hoy solo es seguro contar con NPU de Copilot+.
3. **OCR nuevo (`TextRecognizer`) = solo NPU.** Windows.Media.Ocr (clásico) sigue existiendo y funciona en cualquier PC.
4. **La API de reconocimiento de voz de Windows AI es experimental y "no soportada en producción"**. No se puede publicar en la Store y requiere WinAppSDK experimental (2.2.2-experimental9 o posterior) y Windows 11 24H2 o posterior. Aun así, tiene fallback a CPU. No sirve como base para la transcripción de reuniones de Folio hoy; mantener el motor local propio.
5. **App Content Search (`AppContentIndexer`)** es estable desde WinAppSDK 2.5.1, pero como Limited Access Feature (hace falta token). Indexa texto e imágenes con búsqueda léxica y semántica.
   - **Conflicto con las libretas cifradas:** el índice se guarda en la carpeta local de la app y Microsoft aconseja no indexar contenido personal o sensible.
6. **WebAuthn PRF / hmac-secret en Windows Hello** solo existe tras la actualización acumulativa de febrero de 2026 (KB5077181) en 24H2/25H2, según una fuente secundaria (Corbado).
7. **macOS 27 (WWDC26):**
   - Foundation Models pasa a ser multimodal (imágenes + Vision integrado).
   - Puede llamar a modelos de servidor.
   - Ofrece Private Cloud Compute gratis para pequeños desarrolladores (App Store Small Business Program).
   - App Intents recibe un framework de testing y "View Annotations".
   - SpeechAnalyzer apareció en macOS 26; su estado en 27 es no confirmado, pero no hay indicios de retirada.

### Nota de packaging que condiciona todo Windows

Casi todo lo valioso en Windows moderno exige **identidad de paquete**:
- App Actions, Windows AI APIs, notificaciones robustas, share target, extensiones.
- Se puede conseguir sin MSIX completo con un **paquete disperso (packaging with external location)**: manifiesto MSIX mínimo, `AllowExternalContent`, `Add-AppxPackage -ExternalLocation` o `PackageManager.AddPackageByUriAsync`, y manifiesto de aplicación con el elemento `msix` (verificado, última actualización de la página: 2026-10-03).
- Requiere **firmar** el paquete de identidad con un certificado de confianza (p. ej. Azure Trusted Signing, que la propia doc cita).
- Esto es la **decisión previa nº 1** de Windows: sin ella, no se pueden usar las filas marcadas "identidad".

Sobre Rust: el crate `windows` cubre los namespaces `Windows.*` y Win32. Los namespaces `Microsoft.Windows.*` de Windows App SDK (AI, Search.AppContentIndex, Widgets) **no vienen en `windows`**.
- Habría que generar bindings con `windows-bindgen` desde los .winmd y arrancar el runtime con el bootstrapper de WinAppSDK. Esta ruta es **no confirmada** (no he visto doc oficial de Rust para ello).
- Alternativa realista: shim en C# o C++/WinRT.

---

## 1. Windows: ranking (top 12)

| # | Función | Valor | Esfuerzo |
|---|---|---|---|
| 1 | Captura de audio por proceso (process loopback) + categoría de comunicaciones para reuniones | Alto | M |
| 2 | Pasar clave de libreta por Windows Hello / passkey con PRF (hmac-secret) | Alto | M-L |
| 3 | Restart Manager / `RegisterApplicationRestart` + recuperación de sesión | Alto | S |
| 4 | OCR de imágenes pegadas: `Windows.Media.Ocr` (base) y `TextRecognizer` (NPU, mejora) | Alto | S (clásico) / M (NPU) |
| 5 | Verificador ortográfico del sistema (`ISpellChecker`) | Alto | S-M |
| 6 | Identidad por paquete disperso (habilitador) | Alto | M |
| 7 | LLM local de la plataforma (LanguageModel / Aion Instruct) como motor opcional de asistente | Medio-Alto | M-L |
| 8 | EcoQoS / modo eficiencia para indexado, embeddings y transcripción en segundo plano | Medio-Alto | S |
| 9 | Windows Search: indexar solo metadatos/títulos (opt-in) + protocol handler | Medio | M |
| 10 | Widgets del tablero (tareas de hoy, próxima reunión) | Medio | L |
| 11 | App Actions (acciones de Folio en Click to Do y otras superficies) | Medio | M |
| 12 | Handwriting / pen: lápiz y reconocimiento de tinta | Medio | M-L |

Justificaciones breves:
- **1.** Casi ninguna app de notas separa el audio de Teams/Zoom del propio; es el mayor diferenciador para reuniones.
- **2.** La libreta cifrada se desbloquea con un passkey sin contraseña maestra.
- **3.** El crash y la actualización dejan de perder trabajo.
- **4.** La imagen pegada o capturada se vuelve buscable sin nube.
- **5.** Corrector coherente con el resto del sistema y con el diccionario personal del usuario.
- **6.** Sin identidad no hay acceso a las funciones de plataforma modernas.
- **7.** Útil, pero depende de hardware y de la transición de modelo.
- **8.** Ahorro de batería casi gratis.
- **9.** Búsqueda desde el menú Inicio, pero compromete el cifrado.
- **10.** Visibilidad diaria, pero solo con paquete y formato Adaptive Cards.
- **11.** Integración de cara al usuario; ecosistema aún joven.
- **12.** Valor para quien usa lápiz, pero la API de reconocimiento es antigua.

---

## 2. macOS: ranking (top 10)

| # | Función | Valor | Esfuerzo |
|---|---|---|---|
| 1 | SpeechAnalyzer / SpeechTranscriber para transcripción local (sin Whisper en macOS) | Alto | M |
| 2 | Core Audio process taps / ScreenCaptureKit para capturar audio de la reunión | Alto | M |
| 3 | Foundation Models (resúmenes y extracción de tareas on-device) | Alto | M-L |
| 4 | Vision (OCR / Live Text) en imágenes pegadas | Alto | S |
| 5 | EventKit (calendario y recordatorios bidireccionales sin OAuth) | Alto | M |
| 6 | Core Spotlight + Quick Look / thumbnails de notas | Medio-Alto | M-L |
| 7 | App Intents / Shortcuts / acciones de Spotlight | Medio-Alto | L |
| 8 | Secure Enclave + LocalAuthentication para libretas cifradas | Medio-Alto | M |
| 9 | Services menu + Share/Action extension (captura rápida desde cualquier app) | Medio | M |
| 10 | App Nap / QoS / actividades con nombre | Medio | S |

Justificaciones breves:
- **1.** Modelo gestionado por el sistema, sin empaquetar pesos; Apple lo posiciona para reuniones y conferencias (sesión WWDC25 277) y ya lo usan sus propias apps.
- **2.** Permite capturar el audio de la otra parte de la reunión sin driver virtual.
- **3.** Con macOS 27 es multimodal; disponibilidad depende de Apple Intelligence (hardware compatible y activado).
- **4.** Gratis, rápido y sin red.
- **5.** Acceso local al calendario con permiso del usuario, sin tokens en nube.
- **6.** La búsqueda de Spotlight encuentra notas, pero choca con cifrado (ver temas transversales).
- **7.** Exposición de acciones del tipo "añadir tarea" a Siri y Atajos; mucho trabajo Swift.
- **8.** Claves protegidas por hardware.
- **9.** Capturar texto desde cualquier app.
- **10.** Evita que macOS ralentice la transcripción en segundo plano.

---

## 3. Linux: ranking (top 6)

| # | Función | Valor | Esfuerzo |
|---|---|---|---|
| 1 | Portal GlobalShortcuts (captura rápida global en Wayland) | Alto | S-M |
| 2 | Portal Secret / Secret Service (clave de libreta en el llavero) | Alto | S |
| 3 | Portal ScreenCast + PipeWire (audio de reunión y captura) | Alto | M-L |
| 4 | Portal Background + servicio systemd de usuario (autoarranque y trabajo en segundo plano) | Medio | S-M |
| 5 | MPRIS / org.freedesktop.Notifications con acciones | Medio | S |
| 6 | Proveedores de búsqueda GNOME Shell / complementos KRunner | Medio | M |

Justificaciones breves:
- **1.** Verificado: el portal está en versión 2 (CreateSession, BindShortcuts, ListShortcuts, ConfigureShortcuts, señales Activated/Deactivated/ShortcutsChanged). El soporte por compositor (GNOME, KDE, wlroots) NO lo cubre esa página: **no confirmado**, hay que comprobarlo por backend.
- **2.** Estándar para guardar secretos; en Flatpak es obligatorio usar el portal.
- **3.** Es la vía soportada en Wayland para audio del sistema.
- **4.** Permite sincronizar o transcribir con la ventana cerrada.
- **5.** Controles multimedia y recordatorios accionables.
- **6.** Búsqueda desde el lanzador del escritorio.

---

## 4. Tabla completa

Leyenda de rating: A = alto, M = medio, B = bajo. Doc: URL oficial (si no abrí la página, "[conocimiento previo]").

### 4.1 Windows

| Función | Qué es | Uso en Folio | Quién la usa / por qué no el resto | API y doc | Requisitos y restricciones | Rust | Esf. | Val. |
|---|---|---|---|---|---|---|---|---|
| Process loopback capture | Captura el audio de un proceso concreto (o excluyendo uno) vía WASAPI | Grabar solo Teams/Zoom/Meet, sin eco de tu propia salida | Pocas apps de notas; las Electron suelen usar loopback global | `ActivateAudioInterfaceAsync` con `AUDIOCLIENT_ACTIVATION_PARAMS` (modo PROCESS_LOOPBACK) — doc de loopback general verificada: learn.microsoft.com/windows/win32/coreaudio/loopback-recording; el modo por proceso [conocimiento previo], build mínima no reconfirmada (recuerdo Windows 10 build 20348 / Windows 11) | Sin identidad ni NPU | `windows` (COM de Win32) | M | A |
| Mic con categoría Communications / efectos | Flujo de micrófono con procesamiento de voz del SO (Voice Focus, Studio Effects) | Mejor audio para la transcripción | Casi nadie | `AudioCategory_Communications`, `AudioEffectsManager` [conocimiento previo]; no confirmado en esta sesión | Algunos efectos dependen del hardware | `windows` | S-M | M |
| Hello + passkey PRF | Derivar clave de cifrado con la extensión PRF/hmac-secret | Desbloquear libretas sin contraseña maestra, con un secreto ligado a hardware | Apps como gestores de contraseñas lo exploran; las notas casi no | `webauthn.h` (`WEBAUTHN_HMAC_SECRET_SALT`) — learn.microsoft.com/windows/win32/api/webauthn | PRF en Hello solo tras KB5077181 (feb 2026) en 24H2/25H2 (fuente secundaria, Corbado/Bitwarden); algunas llaves no lo soportan | `windows` (bindings de webauthn.h: **no confirmado** que existan; si no, FFI manual) | M-L | A |
| Restart Manager / app restart | Windows reinicia la app tras crash o actualización y le permite guardar | Restaurar pestañas y borradores | Pocas; Electron no suele registrarse | `RegisterApplicationRestart`, `RegisterApplicationRecoveryCallback` [conocimiento previo] | Ninguno | `windows` | S | A |
| OCR clásico | Reconoce texto en imágenes con idiomas del sistema | Buscar texto en capturas | OneNote, Snipping Tool | `Windows.Media.Ocr.OcrEngine` — referenciada como "legacy" en la doc de text-recognition | Cualquier Windows 10/11; calidad inferior | `windows` | S | A |
| OCR nuevo (TextRecognizer) | OCR acelerado por NPU con polígonos y confianza | Mejor OCR en Copilot+ | Pocas apps de terceros | `Microsoft.Windows.AI.Imaging.TextRecognizer` — learn.microsoft.com/windows/ai/apis/text-recognition | **Solo NPU**; identidad + `systemAIModels` + `MaxVersionTested` ≥ 10.0.26226.0 (la nota literal de la doc de voz lo indica; para OCR no lo reconfirmé) | Requiere bindings WinAppSDK (no confirmado en windows-rs) o shim | M | M |
| Descripción de imágenes | Genera texto describiendo la imagen | Alt-text y búsqueda de imágenes | Casi nadie | `Image Description` (Microsoft.Windows.AI.Imaging) — learn.microsoft.com/windows/ai/apis/imaging | NPU; no disponible en China | Idem | M | M |
| LanguageModel (Phi Silica → Aion Instruct) | SLM local con resumen, reescritura y texto-a-tabla | Resumir notas, extraer tareas, reescribir | Casi nadie fuera de Microsoft | `Microsoft.Windows.AI.Text.LanguageModel`, `TextSummarizer` — learn.microsoft.com/windows/ai/apis/phi-silica | NPU (o GPU solo en Insider Experimental); identidad; sin LAF desde SDK 2.6.4; transición a Aion (dic 2026/ene 2027); marca de agua desde oct 2026 | Shim/bindings | M-L | M-A |
| Speech Recognition (Windows AI) | STT local por lotes o en streaming | Alternativa del SO al motor propio | — | `SpeechRecognitionModel`, `BatchRecognition`, `StreamingRecognition` — learn.microsoft.com/windows/ai/apis/speech-recognition | **Experimental; prohibido en producción y en Store**; WinAppSDK experimental; 24H2+; NPU o CPU | Shim | M | B (hoy) |
| App Content Search | Índice semántico y léxico gestionado por Windows | RAG y búsqueda semántica sin mantener tu propio índice vectorial | Pocas | `Microsoft.Windows.Search.AppContentIndex.AppContentIndexer` — learn.microsoft.com/windows/ai/apis/app-content-search | LAF (token) en canal estable desde 2.5.1; el índice no se cifra y Microsoft desaconseja datos sensibles; requisitos de hardware no confirmados en la página abierta | Shim | M | B-M (choca con cifrado) |
| Windows Search (IFilter / property handler / protocol handler) | Indexación clásica en el menú Inicio y Explorador | Buscar notas desde el SO | Obsidian-like con carpetas planas sí; las apps con BD propia no | `IFilter`, `IPropertyStore`, `ISearchManager` [conocimiento previo] | Contenido en claro en el índice; opt-in solo para libretas no cifradas | `windows` (COM) | M | M |
| Cloud Files API | Archivos placeholder en Explorador | Mostrar libretas sincronizadas bajo demanda | OneDrive, Dropbox | `CfRegisterSyncRoot` y familia (cfapi.h) [conocimiento previo] | Desarrollo largo y delicado | `windows` | L | B |
| Handlers de vista previa y miniaturas | Previsualizar archivos de Folio en Explorador | Ver nota sin abrir | Pocas | `IPreviewHandler`, `IThumbnailProvider` [conocimiento previo] | Cargados en procesos del sistema; no encaja con cifrado | `windows` | M-L | B |
| Menú contextual de Explorador moderno | Entradas "Añadir a Folio" en menú de Windows 11 | Captura rápida desde archivos | Algunas (VS Code…) | `IExplorerCommand` con paquete disperso [conocimiento previo] | Requiere identidad | `windows` | M | M |
| Widgets del tablero | Widget con Adaptive Cards | Tareas de hoy y próxima reunión | Muy pocas apps de notas | Doc: learn.microsoft.com/windows/apps/develop/widgets/implement-widget-provider-win32 (vía búsqueda) | Solo apps empaquetadas con identidad; único host: tablero de Windows 11; contenido Adaptive Cards | Bindings WinAppSDK (no confirmado) o COM manual | L | M |
| App Actions | Acciones de la app que el SO recomienda en contexto | "Crear nota", "añadir tarea" desde Click to Do | Casi nadie aún | Manifiesto `uap3:AppExtension` `com.microsoft.windows.ai.actions`; learn.microsoft.com/windows/ai/app-actions | Identidad obligatoria; Windows SDK 10.0.26100.4188+; activación COM o URI | `windows` + manifiesto | M | M |
| Click to Do | Overlay de acciones sobre lo que hay en pantalla | Poca integración posible | — | `ms-clicktodo://` — learn.microsoft.com/windows/apps/develop/windows-integration/click-to-do | Solo lanzar; **sin parámetros**; solo Copilot+ / Cloud PC elegible; no hay forma documentada de que Folio reciba contenido de vuelta | `Launcher` vía `windows` | S | B |
| Windows Ink / manuscrito | Entrada de lápiz y reconocimiento | Notas a mano | OneNote | Eventos `WM_POINTER`; `Windows.UI.Input.Inking` [conocimiento previo]; el estado actual de reconocimiento no confirmado | Hardware de lápiz | `windows` | M-L | M |
| Spellchecking API | Corrector del sistema con diccionario del usuario | Subrayado ortográfico en el editor GPUI | Edge/Office; Electron incluye el suyo | `ISpellChecker` / `ISpellCheckerFactory` [conocimiento previo] | Ninguno | `windows` | S-M | A |
| EcoQoS | Marca hilos/procesos como de bajo consumo | Indexar y transcribir sin gastar batería | Casi nadie | `SetProcessInformation(ProcessPowerThrottling)` [conocimiento previo] | Win10 1709+ | `windows` | S | M-A |
| Inhibición de energía / reconocimiento de estado | Evitar suspensión en reuniones; saber si hay ahorro de batería | Seguir grabando | Algunas | `SetThreadExecutionState`, `PowerSettingRegisterNotification` [conocimiento previo] | Ninguno | `windows` | S | M |
| Focus / No molestar | Respetar modo Concentración | No molestar con avisos | Pocas | API pública no confirmada | — | — | — | B |
| Snap layouts API | Diseños de ajuste | — | — | Sin API pública para apps que verifique | — | — | — | — (ver rechazados) |
| Dev Drive | Volumen optimizado | Nada relevante para usuarios de notas | — | — | — | — | — | B |
| EFS / Personal Data Encryption | Cifrado de archivos ligado al inicio de sesión | Doble protección de la BD local | Casi nadie | EFS [conocimiento previo]; PDE requiere Windows 11 Enterprise/Education y Entra ID [conocimiento previo, no confirmado] | PDE limitado a ediciones/escenarios gestionados | `windows` | M | B |
| Credential Locker / DPAPI-NG | Almacenamiento de secretos | Clave de sesión | — | `PasswordVault`; `NCryptProtectSecret` [conocimiento previo] | — | `windows` | S | B-M (ya cubierto por su lista de llavero) |
| Paquete disperso (identidad) | Dar identidad MSIX a un .exe no empaquetado | Habilita AI APIs, share target, widgets, acciones | Algunas apps empresariales | learn.microsoft.com/windows/apps/desktop/modernize/grant-identity-to-nonpackaged-apps | Firma con certificado de confianza; Windows 10 19041+ | `windows` + herramientas MakeAppx/SignTool | M | A |
| Windows Backup / restauración de apps | Reinstalar y restaurar estado | Restaurar configuración | — | Sin API pública que verifique | — | — | — | B |
| Phone Link / cross-device resume | Continuar actividades entre dispositivos | — | — | No confirmado como disponible a terceros | — | — | — | B (ver rechazados) |
| Portapapeles: historial y formatos | Formatos registrados y exclusión del historial | Evitar que contenido cifrado quede en el historial de nube | Gestores de contraseñas | Formatos `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory`, `CanUploadToCloudClipboard` [conocimiento previo] | Ninguno | `windows` | S | M |
| Live captions | Subtítulos del SO | — | — | No expone API de terceros que haya verificado | — | — | — | B |
| UI Automation TextPattern | Accesibilidad del texto | Ya cubierto en su lista (accesibilidad) | — | — | — | — | — | — |

### 4.2 macOS

| Función | Qué es | Uso en Folio | Quién la usa | API y doc | Requisitos | Rust | Esf. | Val. |
|---|---|---|---|---|---|---|---|---|
| SpeechAnalyzer / SpeechTranscriber | STT en dispositivo con modelo gestionado por el sistema | Transcripción de reuniones larga y offline | Apple Notes; algunas apps nativas | developer.apple.com/documentation/speech/speechanalyzer (y WWDC25 sesión 277) | macOS 26+; idiomas instalados (`installedLocales`) | API Swift; probable shim Swift (ObjC no confirmado) | M | A |
| Core Audio process taps | Captura audio de un proceso | Audio de la reunión | Pocas (algunas grabadoras) | `CATapDescription`, `AudioHardwareCreateProcessTap` [conocimiento previo], macOS 14.2+ | Permiso de captura de audio | `objc2-core-audio` / FFI C | M | A |
| ScreenCaptureKit audio | Captura audio del sistema/aplicación | Alternativa a lo anterior (la forma en que ya lo usan en foros junto a SpeechAnalyzer) | — | ScreenCaptureKit [conocimiento previo] | Permiso de grabación de pantalla | `objc2-screen-capture-kit` | M | M-A |
| Foundation Models | LLM de Apple Intelligence con guided generation y tool calling | Resumir, extraer tareas, etiquetar | Pocas apps de terceros | developer.apple.com/documentation/foundationmodels | macOS 26+, hardware Apple Intelligence, activado y región; en macOS 27: multimodal y modelos de servidor/PCC (WWDC26) | API Swift (macros `@Generable`): **shim Swift** | M-L | A |
| Vision (OCR, Live Text) | Reconocimiento de texto y documentos | OCR de imágenes pegadas | Notas de Apple, otras nativas | `VNRecognizeTextRequest` [conocimiento previo] | macOS 10.15+ (mejor en recientes) | `objc2-vision` | S | A |
| EventKit | Calendario y recordatorios locales | Sincronización bidireccional con tareas, sin OAuth | Fantastical, Things | EventKit [conocimiento previo] | Permiso de privacidad; entitlements si sandbox | `objc2-event-kit` | M | A |
| Core Spotlight | Indexar elementos en Spotlight | Buscar notas desde Spotlight | Apps nativas | `CSSearchableIndex` [conocimiento previo] | Riesgo con cifrado: contenido indexado en claro | `objc2-core-spotlight` | M | M-A |
| App Intents | Acciones para Atajos, Siri y Spotlight | "Añadir tarea", "Abrir nota" | Things, Bear | App Intents; WWDC26 añade testing y View Annotations | Swift con metadatos en compilación; bundle de app | Shim Swift obligatorio | L | M-A |
| Quick Look / miniaturas | Extensiones de vista previa | Previsualizar archivos Folio | Pocas | `QLPreviewingController` [conocimiento previo] | Extensión appex embebida | Swift/ObjC | M-L | B-M |
| Share / Action extensions | Recibir contenido desde otras apps | Guardar desde Safari | Bear, Notion | [conocimiento previo] | appex + entitlements | Swift/ObjC | M | M |
| Services menu | Entrada en menú Servicios | "Añadir a Folio" con texto seleccionado | Pocas | `NSServices` en Info.plist [conocimiento previo] | Ninguno especial | `objc2-app-kit` | S-M | M |
| Handoff / NSUserActivity | Continuidad entre dispositivos | Solo con app iOS (no prevista) | — | `NSUserActivity` | — | `objc2-foundation` | S | B |
| Continuity Camera | Insertar desde iPhone | Foto o escaneo a nota | Notes, Pages | `NSServicesProvider`/menú Insertar [conocimiento previo, no confirmado] | Hardware | `objc2-app-kit` | M | M |
| Focus filters | Filtros de Concentración | Ocultar libretas según foco | Pocas | App Intents (SetFocusFilterIntent) [conocimiento previo] | Swift | Shim | M | B-M |
| WidgetKit / Control Center | Widgets de escritorio y controles | Tareas de hoy | Things, Fantastical | WidgetKit | Extensión Swift obligatoria | Shim Swift | L | M |
| Secure Enclave / LocalAuthentication | Claves en hardware y biometría | Proteger clave de libreta | Gestores de contraseñas | `kSecAttrTokenIDSecureEnclave`, `LAContext` [conocimiento previo] | Firma y entitlements de keychain | `objc2-local-authentication`, `security-framework` | M | M-A |
| Security-scoped bookmarks | Acceso persistente a ficheros en sandbox | Solo si se distribuye en App Store | — | [conocimiento previo] | App Sandbox | `objc2-foundation` | S | M (si sandbox) |
| File Provider / iCloud Drive | Integración con Finder y iCloud | Carpeta de sincronización | Dropbox, OneDrive | `NSFileProviderExtension` | appex, complejidad alta | Swift | L | B |
| Time Machine | Excluir caches o BD temporales | Evitar copiar índices | Pocas | `URLResourceKey.isExcludedFromBackupKey` / `CSBackupSetItemExcluded` [conocimiento previo] | Ninguno | `objc2-foundation` | S | M |
| App Nap / QoS | Gestión de energía | Trabajo en segundo plano responsable | Pocas | `NSProcessInfo.beginActivity` [conocimiento previo] | Ninguno | `objc2-foundation` | S | M |
| NSTextView features | Correcciones, detectores, traducción, dictado | GPUI no usa NSTextView: habría que replicar | — | — | — | — | L | B-M |
| Writing Tools | Reescritura del sistema | Solo en NSTextView; no disponible con editor propio | — | No confirmado para vistas personalizadas | — | — | — | B |
| NSDocument / Versions | Autoguardado y versiones | No encaja con BD SQLite | — | — | — | — | — | B |
| Contacts | Menciones de personas | Autocompletar asistentes de reuniones | Pocas | Contacts framework | Permiso | `objc2-contacts` | S-M | M |
| PencilKit vía Sidecar | Dibujo con iPad | Dependiente de iPad | — | PencilKit | — | — | — | B |
| Sparkle vs App Store | Actualizaciones | Ya una decisión de distribución, no una función | — | — | — | — | — | — |

### 4.3 Linux

| Función | Qué es | Uso en Folio | Quién | API y doc | Requisitos | Rust | Esf. | Val. |
|---|---|---|---|---|---|---|---|---|
| GlobalShortcuts portal | Atajos globales en Wayland | Captura rápida | Pocas | flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html (v2) | Depende del compositor (no confirmado) | `ashpd` | S-M | A |
| Secret portal | Secreto por app | Clave de libreta | Gestores de contraseñas | `org.freedesktop.portal.Secret` [conocimiento previo] | Flatpak o cualquiera | `ashpd` | S | A |
| ScreenCast + PipeWire | Captura de pantalla y audio | Audio de reunión | OBS | `org.freedesktop.portal.ScreenCast`; PipeWire [conocimiento previo] | Compositor con portal | `ashpd` + `pipewire` | M-L | A |
| Background portal | Autoarranque/ejecución en segundo plano | Sincronización con ventana cerrada | Pocas | `org.freedesktop.portal.Background` [conocimiento previo] | — | `ashpd` | S-M | M |
| Notification con acciones | Avisos con botones | Recordatorios accionables | Varias | `org.freedesktop.Notifications` / portal [conocimiento previo] | Capacidades según servidor | `zbus` / `ashpd` | S | M |
| MPRIS | Control multimedia | Control de reproducción de grabaciones | — | MPRIS | — | `zbus` | S | B-M |
| Inhibit | Evitar suspensión | Durante grabación | — | `org.freedesktop.portal.Inhibit` | — | `ashpd` | S | M |
| Settings (color-scheme) | Tema claro/oscuro del sistema | Seguir tema | Muchas | `org.freedesktop.portal.Settings` | — | `ashpd` | S | M |
| FileChooser / OpenURI / Print / Clipboard portals | Estándar en Flatpak | Necesarios si se empaqueta en Flatpak | — | Portales | — | `ashpd` | S | M (si Flatpak) |
| Search providers GNOME / KRunner | Búsqueda desde el lanzador | Buscar notas | Pocas | [conocimiento previo] | Contenido en claro | `zbus` | M | M |
| Tracker/Baloo | Indexadores | — | — | — | Choca con cifrado | — | M | B |
| systemd user services | Servicio en segundo plano | Sincronización | — | — | No disponible en Flatpak | — | S-M | B-M |

---

## 5. Mirado y rechazado

| Elemento | Razón |
|---|---|
| Phi Silica como dependencia a largo plazo | Se retira en enero de 2027 (reemplazo Aion Instruct). Usar la API de LanguageModel con detección de capacidad, nunca nombrar el modelo en la UI. |
| API de reconocimiento de voz de Windows AI como motor de producción | Experimental, sin soporte en producción, no publicable en la Store (doc oficial). |
| LanguageModel en GPU como base general | Solo en build Insider Experimental, requiere Developer Mode y drivers del fabricante. |
| Click to Do como integración profunda | Solo se puede lanzar el overlay; no admite parámetros ni devuelve contenido a la app. |
| Live Translation (Windows AI) | Documentada como "planificada, aún no disponible". |
| Snap layouts API | No he encontrado API pública para que una app los controle; no confirmado. |
| Focus Assist / No molestar | No confirmada API pública estable para consultarlo; no confirmado. |
| Phone Link / cross-device resume | No he confirmado API disponible para terceros. |
| Timeline (Windows) | Retirado por Microsoft en el pasado; no hay API vigente. [conocimiento previo] |
| Indexación del SO de contenido de libretas cifradas | Rompe el modelo de amenaza: índices en claro (Windows Search, Core Spotlight, Tracker/Baloo, AppContentIndexer). Solo opt-in para libretas no cifradas o solo títulos. |
| Writing Tools, NSDocument Versions, NSTextView automático (macOS) | Dependen de NSTextView/NSDocument; Folio usa editor GPUI propio. |
| Handoff, Sidecar/PencilKit | Sin app compañera iOS/iPad prevista. |
| Dev Drive, Storage Sense (Windows) | Sin función útil para la app. |
| PDE (Personal Data Encryption) | Limitado a escenarios empresariales; no confirmado en ediciones de consumo. |

---

## 6. Temas transversales (misma función, implementada nativa por SO)

| Función de usuario | Windows | macOS | Linux |
|---|---|---|---|
| **Captura rápida global** | Atajo global (ya tienen), `IExplorerCommand`, App Actions | Services menu, Share extension | GlobalShortcuts portal |
| **Búsqueda de notas desde el SO** | Windows Search (solo metadatos/títulos en libretas cifradas); App Content Search como búsqueda semántica privada de la app | Core Spotlight, App Intents | Search provider GNOME / KRunner |
| **OCR de imágenes pegadas** | `Windows.Media.Ocr` + `TextRecognizer` (NPU) | Vision | Sin API del SO (usar un motor propio: p. ej. Tesseract, no confirmado) |
| **Calendario sin OAuth** | Sin API nativa equivalente que haya verificado (ICS o Graph con OAuth) | EventKit | Evolution Data Server (no verificado) |
| **Audio de reuniones** | Process loopback + comunicaciones | Core Audio taps / ScreenCaptureKit | PipeWire vía ScreenCast |
| **Transcripción local** | Motor propio hoy (API del SO experimental) | SpeechAnalyzer | Motor propio |
| **IA local** | LanguageModel (NPU) opcional | Foundation Models | Motor propio (p. ej. llama.cpp) |
| **Desbloqueo de libretas** | Hello + passkey PRF | Secure Enclave + LocalAuthentication | Secret portal |
| **Recuperación tras fallo** | Restart Manager | Sin equivalente directo; guardado propio periódico | Guardado propio |
| **Ahorro de energía** | EcoQoS, inhibición | App Nap / QoS | Inhibit portal |
| **Tareas visibles fuera de la app** | Widgets | WidgetKit | Notificaciones, MPRIS |

Principio común: en Folio, cualquier función que escriba contenido en claro fuera de la BD cifrada (índices del SO, vistas previas, widgets con texto, portapapeles en nube) debe ser **opt-in explícito por libreta**.

---

## 7. Recomendación de orden

1. **Ya (S, alto valor):** Restart Manager, `ISpellChecker`, EcoQoS, Windows.Media.Ocr, portal Secret (Linux), Vision (macOS).
2. **Siguiente (M, diferenciador):** process loopback (Windows), Core Audio taps / SpeechAnalyzer (macOS), PipeWire (Linux), EventKit (macOS).
3. **Decisión de packaging:** paquete disperso en Windows (desbloquea IA, App Actions, widgets).
4. **Después:** LLM de plataforma opcional con detección de capacidad; Hello + PRF; Foundation Models con shim Swift.
5. **Posponer o descartar:** App Content Search, Cloud Files, vistas previas, Click to Do.

## Fuentes principales consultadas

- https://learn.microsoft.com/en-us/windows/ai/apis/
- https://learn.microsoft.com/en-us/windows/ai/apis/phi-silica
- https://learn.microsoft.com/en-us/windows/ai/apis/text-recognition
- https://learn.microsoft.com/en-us/windows/ai/apis/speech-recognition
- https://learn.microsoft.com/en-us/windows/ai/apis/app-content-search
- https://learn.microsoft.com/en-us/windows/apps/develop/windows-integration/click-to-do
- https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/grant-identity-to-nonpackaged-apps
- https://learn.microsoft.com/windows/ai/app-actions
- https://learn.microsoft.com/windows/apps/develop/widgets/implement-widget-provider-win32
- https://learn.microsoft.com/en-us/windows/win32/coreaudio/loopback-recording
- https://learn.microsoft.com/windows/win32/api/webauthn
- https://developer.apple.com/documentation/foundationmodels
- https://developer.apple.com/wwdc26/guides/macos/
- https://developer.apple.com/videos/play/wwdc2025/277/
- https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html
- https://www.corbado.com/blog/passkeys-prf-webauthn (secundaria, sobre PRF en Windows Hello)
