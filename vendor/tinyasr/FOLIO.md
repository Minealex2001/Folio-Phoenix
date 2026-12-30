# TinyASR, tal como está en su repositorio

Copia de `tinyasr` de Telegram (Apache-2.0, licencia en esta carpeta), commit
`c2e03f26442ab2e4b9e14c3919a85eede2f86d84` de <https://github.com/dkaraush/tinyasr>. La usa `crates/meeting`
(función `tinyasr`, `src/tiny.rs`) en el trabajador de reuniones.

Por qué una copia: el `tinyasr` 0.1.0 de crates.io es anterior al cambio de licencia (GPL-3.0) y tiene otra API, y el
repositorio pesa unos 2 GB por los modelos, que Cargo descargaría en cada compilación.

El código no tiene cambios. Del `Cargo.toml` se quitaron la salida `staticlib` y el perfil, y se calla un aviso.

`models/`: los dos ficheros pequeños que acompañan al modelo de voz y van dentro del trabajador, de
<https://huggingface.co/TelegramMessenger/TinyASR>, revisión `0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239`:

| Fichero | Qué es | Licencia | SHA-256 |
|---|---|---|---|
| `silero_vad.onnx.gz` | dónde hay voz (Silero VAD) | MIT | `4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13` |
| `tinylid.bin.gz` | en qué idioma se habla | Apache-2.0 | `40237963d6012b31ac8a62a3efe887f0a1a1a07ed6dd99bf0b3e48b739029876` |

El modelo de voz (`en-es-it-pt.tzf.gz`, 32 MB) no está aquí: lo descarga Folio (`folio_meeting::models`).

Al subir de versión: copiar `src`, `include`, `README.md` y `LICENSE`, comprobar que la licencia sigue siendo
Apache-2.0 y repetir la medida de `crates/meeting/eval/2026-12-30/tinyasr.md`.
