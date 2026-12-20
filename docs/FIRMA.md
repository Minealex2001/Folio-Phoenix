# Firma de código de Folio

Estado (2026-12-11): **todo preparado, nada firmado.** Los instaladores salen sin firma hasta que pongas
los certificados. Mientras falten los secretos, la compilación «Release» lo dice con un aviso («No Windows
signing secret…», «No macOS signing secret…») y sigue: no falla ni se salta nada más.

Esta firma es la de Windows y Apple, para que el sistema no avise de «editor desconocido» o «no se puede
abrir». Es independiente de la firma de las actualizaciones (`FOLIO_UPDATE_SIGNING_KEY`,
`docs/ACTUALIZACIONES.md`), que ya funciona por su cuenta.

Dónde van los secretos: GitHub › el repositorio › Settings › Secrets and variables › Actions
(<https://docs.github.com/en/actions/security-for-github-actions/security-guides/using-secrets-in-github-actions>).
Los secretos no se ven en los registros aunque el repositorio sea público, y las compilaciones de ramas
de forks no los reciben.

## Windows

Qué se firma: `folio.exe`, `folio-meeting-worker.exe`, `sherpa-onnx-c-api.dll` y `onnxruntime.dll` antes
de empaquetarlos; luego `folio-setup.exe` (el programa del instalador, también antes de empaquetar) y el
instalador ya empaquetado (`folio-setup.exe` + carga útil, que es lo que se publica). `uninstall.exe` es el
mismo programa que `folio-setup.exe` (lo copia el instalador), así que no se firma aparte. Todo con
`tools/windows/sign.ps1`, SHA-256 y sello de tiempo, y al final `signtool verify /pa`. Desde 2026-12-20 ya no
hay Inno Setup ni «sign tool» propio (`docs/INSTALADOR.md`). Sin firma, SmartScreen y los antivirus miran
peor un ejecutable que se autoextrae que uno de Inno: es el riesgo principal de este instalador hasta que
haya certificado.

Hay dos caminos; elige uno. `tools/windows/sign.ps1` usa el que tenga sus secretos.

### A. Azure Artifact Signing (antes «Trusted Signing»)

Suele ser lo más barato para una persona y no hay fichero de certificado que guardar. Requisitos y
validación de identidad: <https://learn.microsoft.com/en-us/azure/artifact-signing/>.

1. En Azure: crea una cuenta de Artifact Signing, pasa la validación de identidad y crea un perfil de
   certificado «Public Trust».
2. Crea un registro de aplicación (Microsoft Entra ID › App registrations), con un secreto de cliente, y
   dale el rol «Artifact Signing Certificate Profile Signer» sobre el perfil.
3. En GitHub, **secretos**: `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`.
4. En GitHub, **variables** (no son secretas): `ARTIFACT_SIGNING_ENDPOINT` (la URL de la región de la
   cuenta, por ejemplo `https://weu.codesigning.azure.net` para West Europe; si no coincide, da 403),
   `ARTIFACT_SIGNING_ACCOUNT` y `ARTIFACT_SIGNING_PROFILE`.

Lo que hace el guion (de la página oficial
<https://learn.microsoft.com/en-us/azure/artifact-signing/how-to-signing-integrations>): descarga el
cliente `Microsoft.ArtifactSigning.Client` de NuGet, escribe `metadata.json` con la cuenta y el perfil y
firma con
`signtool sign /fd SHA256 /tr http://timestamp.acs.microsoft.com /td SHA256 /dlib Azure.CodeSigning.Dlib.dll /dmdf metadata.json <ficheros>`.

### B. Certificado propio (.pfx)

Para un certificado de firma de código comprado a una autoridad que lo entregue como fichero. Ojo: desde
2023 las autoridades entregan los certificados nuevos en un token o un HSM, no como `.pfx`; en ese caso
usa el camino A o pregunta a la autoridad por su firma en la nube.

1. Exporta el certificado con su clave privada a `folio.pfx` con contraseña.
2. Pásalo a base64 (PowerShell: `[Convert]::ToBase64String([IO.File]::ReadAllBytes("folio.pfx"))`).
3. En GitHub, secretos `WINDOWS_CERT_PFX` (el texto en base64) y `WINDOWS_CERT_PASSWORD`.

El guion firma con `signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /f cert.pfx /p …`
(<https://learn.microsoft.com/en-us/windows/win32/seccrypto/signtool>) y borra el fichero al acabar.

### Probarlo

Lanza Actions › Release › Run workflow (nightly). En los pasos «Sign the programs», «Sign folio-setup.exe» y «Sign the installer» debe salir la firma y
`Successfully verified`. En tu PC: clic derecho en el instalador › Propiedades › Firmas digitales.
SmartScreen puede seguir avisando unos días con un certificado nuevo, hasta que gana reputación.

## macOS

Qué se firma: `Folio.app` (primero el trabajador de reuniones, luego la app) con el «hardened runtime»,
sello de tiempo y `tools/macos/entitlements.plist` (permiso de micrófono), después el `.dmg`. Se notarizan
la app (y se le «grapa» el ticket antes de hacer el ZIP del actualizador) y el `.dmg`. Guía de Apple:
<https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution> y
<https://developer.apple.com/documentation/security/customizing-the-notarization-workflow>.

1. Hazte miembro del Apple Developer Program (de pago, anual).
2. En developer.apple.com › Certificates, crea un certificado **Developer ID Application** (desde un Mac:
   Acceso a Llaveros › Asistente para certificados › Solicitar un certificado…).
3. En Acceso a Llaveros, exporta ese certificado con su clave como `folio.p12` con contraseña y pásalo a
   base64: `base64 -i folio.p12 | pbcopy`.
4. En appleid.apple.com › Inicio de sesión y seguridad › Contraseñas de apps, crea una contraseña para
   «Folio notarización».
5. En GitHub, secretos:
   - `MACOS_CERT_P12`: el base64 del paso 3; `MACOS_CERT_PASSWORD`: su contraseña.
   - `MACOS_SIGN_IDENTITY`: el nombre del certificado tal cual, por ejemplo
     `Developer ID Application: Alejandro Sánchez Pinto (ABCDE12345)` (`security find-identity -v -p codesigning`).
   - `APPLE_ID` (tu correo de Apple), `APPLE_TEAM_ID` (los 10 caracteres entre paréntesis) y
     `APPLE_APP_PASSWORD` (la del paso 4).

El certificado se importa en un llavero temporal del ejecutor, como indica GitHub
(<https://docs.github.com/en/actions/use-cases-and-examples/deploying/installing-an-apple-certificate-on-macos-runners-for-xcode-development>),
y en local `MACOS_SIGN_IDENTITY="Developer ID Application: …" tools/macos/bundle.sh` firma igual.
Sin `APPLE_APP_PASSWORD` se firma pero no se notariza (Gatekeeper seguirá avisando).

Probarlo: en un Mac, descarga el `.dmg` del navegador (para que lleve la marca de cuarentena) y ábrelo; no
debe salir el aviso de desarrollador no identificado. En Terminal:
`spctl -a -vv -t install Folio-….dmg` y `spctl -a -vv "/Applications/Folio.app"` deben decir
`source=Notarized Developer ID`. Con la firma puesta, `docs/INSTALAR_EN_MAC.md` deja de hacer falta.

## Linux

El AppImage no se firma: no hay un sistema de firma que los escritorios comprueben. La integridad se
comprueba con `SHA256SUMS`, que se publica con cada versión, y las actualizaciones dentro de la app van
firmadas con la clave propia de Folio.

## Qué no está probado

Ningún camino de firma se ha ejecutado de verdad: no hay certificados. Lo único probado en CI es que, sin
secretos, todo se salta limpiamente y los instaladores salen igual que antes. La primera compilación con
secretos hay que mirarla de cerca.
