# Instalar Folio en un Mac

Estado: Folio compila, pasa sus tests y arranca en macOS en los servidores de GitHub. **Nadie lo ha
usado todavía en un Mac de verdad**: esta guía sirve también para apuntar lo que falle.

Requisitos: Mac con Apple Silicon (M1 o posterior). Para grabar el audio del sistema en Reuniones,
macOS 14.6 o posterior.

## 1. Descargar

En <https://github.com/Minealex2001/Folio-Phoenix/releases>, abre la versión más reciente (la
**Nightly** es la de cada día) y descarga el `.dmg` (`Folio-<versión>-macos-arm64.dmg`, o
`Folio-Nightly-<versión>-macos-arm64.dmg`). `SHA256SUMS`, en la misma página, sirve para comprobar la descarga.

## 2. Instalar

1. Abre el `.dmg`.
2. Arrastra **Folio** a **Aplicaciones**.
3. Expulsa la imagen.

## 3. Primer arranque: quitar el bloqueo de macOS

Folio aún no está firmado con un certificado de Apple, así que macOS dirá que «no se puede abrir» o que
«está dañado». No lo está. Abre **Terminal** y ejecuta:

```sh
xattr -dr com.apple.quarantine /Applications/Folio.app
```

Después ábrelo desde Aplicaciones. Si lo prefieres sin Terminal: intenta abrirlo, ve a
**Ajustes del Sistema › Privacidad y seguridad**, baja hasta el aviso sobre Folio y pulsa
**Abrir igualmente**.

Esto dejará de hacer falta cuando Folio esté firmado y notarizado.

## 4. Permisos que pedirá

- **Micrófono** y **grabación de audio del sistema**: al grabar la primera reunión.
- **Notificaciones**: con el primer aviso.

## 5. Dónde guarda las cosas

- Libretas y ajustes: `~/Library/Application Support/Folio`
- Copias de seguridad: `~/Documents/Folio/Copias de seguridad` (`~/Documents/Folio/Backups` si el Mac estaba en inglés al instalar Folio por primera vez)
- Arranque al iniciar sesión (si lo activas): `~/Library/LaunchAgents/app.folio.*.plist`

## 6. Qué probar

| Qué | Cómo | Qué deberías ver |
|---|---|---|
| Arranque | Abrir Folio | La ventana, con los títulos en serifa |
| Atajos | Cmd+N, Cmd+K, Cmd+L, Cmd+Shift+T | Página nueva, buscador, bloqueo, captura rápida |
| Barra de menús | Mirar arriba a la derecha | El icono de Folio con su menú |
| Segundo plano | Cerrar la ventana | Folio sigue en la barra de menús; el icono del Dock lo devuelve |
| Abrir al iniciar sesión | Activarlo en Ajustes, cerrar sesión y volver | Folio arranca solo |
| Una sola instancia | Abrir Folio otra vez | Viene al frente la ventana abierta, sin segunda copia |
| Copias | Doble clic en un `.foliobackup` en el Finder | Folio ofrece restaurarla |
| Reuniones | Grabar una llamada corta | Pide permisos, transcribe y separa hablantes |

En GitHub se comprueba en cada envío (Folio.app de depuración, sin ventana visible): el arranque, que una
segunda copia encuentra la primera y se cierra, que un `.foliobackup` pasado a esa segunda copia llega al
flujo de restaurar de la primera, y que la entrada de «Abrir al iniciar sesión» se escribe (es un `plist`
válido) y se borra. Lo demás (barra de menús, Dock, Finder, Reuniones) solo compila.

## 7. Lo que se sabe que falta en macOS

- Firma y notarización (por eso el paso 3).
- Icono de la aplicación.

Hechos en el PR #3, sin probar todavía en un Mac de verdad: minimizar a la barra de menús (y cerrar la
ventana ya no oculta la ventana flotante de una reunión), la tarjeta gráfica en el motor de transcripción
(«automático» elige el modelo grande con 3 GB o más para la GPU) y los textos con «barra de menús» y ⌘.

## 8. Desinstalar

Arrastra Folio a la Papelera. Tus libretas siguen en `~/Library/Application Support/Folio`; bórralas
solo si ya no las quieres.

## Compilarlo en el propio Mac (opcional)

Con las herramientas de línea de comandos de Xcode, [Rust](https://rustup.rs) y CMake
(`brew install cmake`):

```sh
git clone https://github.com/Minealex2001/Folio-Phoenix.git
cd Folio-Phoenix
tools/macos/bundle.sh
open target/release/Folio.app
```
