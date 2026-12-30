# Licencias de terceros: inventario, revisión y decisiones pendientes

Revisión del 2026-12-10 (rama `licenses`). No es asesoramiento jurídico: recoge lo que dicen los textos de
las licencias y las fuentes citadas, marca lo dudoso y deja las decisiones al dueño. Lo generado (inventario
completo, avisos) no se edita a mano: ver «Cómo se mantiene».

## Cómo se mantiene

- `./x.ps1 licenses` (en cualquier sistema: `cargo run -p folio-licenses`) regenera:
  - `THIRD-PARTY-NOTICES.md`: todos los textos de licencia, agrupados por licencia, con los crates que usa
    cada texto, los ficheros NOTICE y de terceros de los crates, y secciones aparte para bibliotecas C/C++,
    bibliotecas precompiladas, tipografías, iconos y modelos. Va junto al ejecutable en los instaladores.
  - `crates/app/assets/third_party.json`: lo mismo, embebido en `folio` al compilar (Ajustes › Acerca de ›
    Licencias de terceros). La app muestra solo lo del sistema en el que corre. La de Android lee el mismo.
  - `licenses/INVENTARIO.md`: qué crate va en qué binario y en qué sistema, con versión, SPDX y fuente; y,
    aparte, lo que solo sirve para compilar o probar (no se distribuye).
- Herramientas: `cargo-about` 0.9.3 (MIT OR Apache-2.0, `cargo install --locked cargo-about --features cli`;
  ruta en `CARGO_ABOUT` si no está en el PATH) lee las licencias de cada crate y comprueba la lista admitida;
  `tools/licenses` (Rust puro, no se distribuye) decide qué se compila de verdad en cada binario y sistema con
  `cargo tree --target` (el resolutor real de funciones; `cargo metadata` y cargo-about incluyen dependencias
  opcionales que nunca se activan: se listan aparte en el inventario), exige que cargo-about haya visto todo
  lo compilado, añade lo que no es un crate desde `licenses/extra.json` y la línea de copyright de los crates
  cuyo paquete no trae fichero de licencia desde `licenses/crate-texts.json` (textos en `licenses/texts/crates/`).
- Política: `about.toml` `accepted` es la lista de licencias admitidas para crates; `licenses/extra.json`
  `accepted_assets` añade las que solo valen para recursos (OFL-1.1, la «bendición» de SQLite, Unicode-DFS).
  Añadir una licencia a la lista es decisión del dueño.
- Guardas:
  - `./x.ps1 licenses --check` (o `cargo run --locked -p folio-licenses -- --check`) sale con error si una
    licencia no está admitida o es desconocida, si un componente de `extra.json` está atado a una versión de
    crate que ya no se compila (`with_crate`), o si los ficheros generados no coinciden con lo que hay.
  - `./x.ps1 test --workspace` incluye `about_view::tests::the_embedded_notices_match_the_lock_files`: falla si
    `Cargo.lock` o `crates/meeting-worker/Cargo.lock` cambian sin regenerar los avisos, y otra prueba exige que
    cada modelo de `folio_meeting::models` tenga su entrada de licencia.
- Trabajo de CI (no se ha tocado `.github/workflows`): ver el final de este documento.

## Recuento

Crates de terceros compilados (dependencias normales con las funciones activas, macros incluidas):

| Binario | Windows | macOS | Linux |
|---|---|---|---|
| folio | 384 | 402 | 419 |
| folio-meeting-worker | 64 | 63 | 54 |

487 crates distintos en total, más 29 componentes que no son crates (bibliotecas C/C++, bibliotecas
precompiladas y lo que llevan dentro, 2 tipografías, 1 juego de iconos, 7 modelos). Licencia que figura en el inventario
(la que eligió cargo-about cuando el crate ofrece varias; si no la resolvió, la expresión entera): MIT 397,
Apache-2.0 28, Unicode-3.0 24, «MIT OR Apache-2.0» 17, BSD-3-Clause 12, Zlib 4, ISC 2, Unlicense 2,
expresiones ISC/Apache/MIT de AWS-LC 2, BSD-2-Clause 1, «BSD-3-Clause OR MIT» 1, CDLA-Permissive-2.0 1, MPL-2.0 1. Ninguna GPL, LGPL, AGPL,
EPL, CDDL, CC-BY-NC, «Commons Clause» ni licencia desconocida entre los crates.

## Hallazgos condicionales

| Componente | Licencia | Qué pide, según su texto | Recomendación |
|---|---|---|---|
| `option-ext` 0.2.0 (vía `dirs`, en `folio`) | MPL-2.0 | §3.2: al distribuir el ejecutable, el código fuente de los ficheros MPL debe estar disponible y hay que decir cómo obtenerlo; §3.3 permite distribuir el conjunto con otra licencia. [MPL 2.0](https://www.mozilla.org/en-US/MPL/2.0/) | Vale con aviso: el texto va en los avisos; el código sin modificar está en crates.io. Si se quiere evitar, `dirs` no tiene alternativa sin él; no merece la pena. |
| `svg2pdf` 0.13.0 (vía `printpdf`) | declara MIT OR Apache-2.0, pero su `NOTICE` dice que `image_rect`, `fit_view_box` y `calc_node_bbox` de `src/util/helper.rs` son MPL-2.0, y sus perfiles ICC (`src/icc`) CC0 | Lo mismo que arriba para esas funciones. | Vale con aviso (el NOTICE completo va en los avisos). El código está en crates.io sin modificar. |
| ONNX Runtime 1.28.2 (DLL junto al worker) | MIT, con Eigen (MPL-2.0) y muchas otras piezas dentro según su `ThirdPartyNotices.txt` | MPL §3.2 para Eigen; el resto, conservar avisos. | Vale con aviso: se incluyen LICENSE y ThirdPartyNotices de la etiqueta v1.28.2 y el enlace a Eigen. Ver «no verificado». |
| `webpki-roots` 1.0.12 (en ambos binarios) | CDLA-Permissive-2.0 | §2.1: al compartir los datos, poner a disposición el texto del acuerdo. | Vale con aviso (el texto va en los avisos). |
| AWS-LC (`aws-lc-sys` 0.47.0, TLS de `ureq`/`rustls`) | ISC AND Apache-2.0 AND MIT AND BSD-3-Clause … | Su `LICENSE` dice que el código derivado de OpenSSL está bajo Apache-2.0 (no la licencia antigua de OpenSSL/SSLeay con cláusula de publicidad). | Vale con aviso: se incluye su `LICENSE` completo. |
| OpenSSL 3.6.3 (`openssl-src`, motor de SQLCipher) | Apache-2.0 | Conservar avisos; no hay NOTICE. La cláusula de publicidad solo existía hasta OpenSSL 1.1. | Vale con aviso. |
| SQLCipher 4.6.1 community | BSD-3-Clause (Zetetic) | Reproducir el aviso de copyright en la documentación del binario. | Vale con aviso. |
| Inter 4.001 y Source Serif 4 4.005 | OFL-1.1 | Incluir copyright y licencia ([OFL FAQ 1.20](https://openfontlicense.org/ofl-faq/)); «Source» es nombre reservado: no usarlo en una versión modificada. Subconjuntos incrustados en el PDF de recuperación: la FAQ 1.12 dice que las restricciones de modificación no aplican al incrustar en documentos. | Vale con aviso; no renombrar ni modificar los ficheros. |
| Tipografías KaTeX 1.1 (dentro de `ratex-katex-fonts` 0.1.16, MIT; ecuaciones) | OFL-1.1 | Incluir copyright y licencia ([OFL FAQ 1.20](https://openfontlicense.org/ofl-faq/)). Los contornos de los glifos van en el SVG de cada ecuación y, como imagen, en los PDF y HTML exportados: la FAQ 1.12 dice que las restricciones de modificación no aplican al incrustar en documentos. | Vale con aviso (entrada en `licenses/extra.json`, texto en `licenses/texts/KaTeX-fonts-OFL.txt`); no modificar los ficheros. |
| Lucide (iconos) | ISC, y MIT (Feather) para los derivados de Feather | Conservar ambos avisos. | Vale con aviso (el `LUCIDE_LICENSE` del repositorio trae los dos). |
| 47 crates sin fichero de licencia en el paquete publicado (`accesskit*`, `objc2*` y familia, `lyon_*`, `pathfinder_*`, `zune-*` 0.4, `taffy`, `seahash`, `dasp_sample`, `profiling*`, `svg_fmt`, `alloc-stdlib`, `block2`, `dispatch2`, `cookie-factory`, `harfrust`, `mac-notification-sys`, `zed-xim-*`) | MIT o BSD-3-Clause (declarada en `Cargo.toml`) | MIT y BSD piden conservar el aviso de copyright, pero el paquete no lo trae. | **Hecho (2026-12-11)**: las 47 llevan su línea de copyright real, copiada del fichero de licencia del repositorio de cada una en el commit de la versión publicada (`.cargo_vcs_info.json`); `licenses/crate-texts.json` los lista (versión, SPDX, URL de origen, nota) y los textos están en `licenses/texts/crates/`. No se usó `[[clarify]]` de `about.toml` porque su `git` descarga de la red al generar y `files` solo lee dentro del paquete; `tools/licenses` lee el JSON sin red y falla si una entrada ya no hace falta (cambia la versión o el paquete trae ya su fichero). Casos que no son una copia literal de la etiqueta, para revisar: `objc2` 0.6, `block2`, `dispatch2`, `objc2-encode` y el resto de `objc2-*` 0.3 (la etiqueta solo tiene `LICENSE.md`, sin línea; se usa «Copyright 2026 Mads Marquart» de `LICENSE-MIT.txt` de la rama principal, commit ee9a7ada); `accesskit*` (su `LICENSE-MIT` no trae línea: se usan las cabeceras «Copyright … The AccessKit Authors» de sus fuentes y su `AUTHORS`, y `LICENSE.chromium` para el código de Chromium); `seahash` (upstream no tiene línea en ningún sitio: «Copyright (c) ticki, Tom Almeida», autores de `Cargo.toml`, marcado así en el texto); `zune-*` (solo `LICENSE.md` con «Copyright (c) zune-image developers», sin texto MIT: se añade el texto MIT estándar con esa línea); `pathfinder_geometry` (su commit ya no está en el repositorio: se usa el `LICENSE-MIT` de la raíz, igual que el de `pathfinder_simd`). Quedan 0 sin línea. Un crate nuevo sin fichero de licencia sigue saliendo con el texto genérico y la nota del inventario hasta añadirle su entrada. Pendiente menor: el código derivado de kurbo (Apache-2.0) en `accesskit` no lleva su aviso. Otros 19 crates sí traen su fichero con un nombre que cargo-about no reconoce (`license-mit` de `windows*`, `LICENSE_MIT` de `ouroboros`…): la herramienta usa ese fichero en lugar del genérico. El 2026-12-11 se añadió `objc2-local-authentication` 0.3.2 (desbloqueo rápido en macOS, PR #12) con la misma línea que el resto de `objc2-*` 0.3: ya son 48. |
| whisper-rs 0.16.0 / whisper-rs-sys 0.15.0 | Unlicense | Ninguna obligación. | Bien. |
| Modelo CAM++ | Apache-2.0 (ModelScope) | Ver «Modelos». | Decisión del dueño (abajo). |
| Modelo pyannote segmentation 3.0 | MIT | Ver «Modelos». | Vale con aviso. |

Además: el código de terceros que llevan dentro otros crates (ttf-parser y fonttools en `subsetter`, código
del proyecto Rust, de Alex Crichton y de Tokio en `parking`/`futures-lite`/`atomic-waker`) se incluye desde sus `NOTICE` y
`LICENSE-THIRD-PARTY`. Lo que el sistema ya trae (vulkan-1.dll del controlador, libasound en Linux, los
frameworks de macOS) no se distribuye y no está en los avisos; si un instalador futuro lo empaquetara (por
ejemplo, una AppImage o el redistribuible de Visual C++), habría que añadirlo.

## Modelos que se descargan al usarlos

| Modelo | Licencia | Dirección que usa Folio | Restricciones |
|---|---|---|---|
| Whisper Tiny, Base q8_0, Small q5_1, Medium q8_0, Large v3 Turbo q8_0 (ggml) | MIT («Copyright (c) 2022 OpenAI»; la ficha de `ggerganov/whisper.cpp` dice `license: mit`) | `https://huggingface.co/ggerganov/whisper.cpp/resolve/main/<fichero>` | Ninguna de uso; atribución con el texto MIT. |
| TinyASR (`en-es-it-pt.tzf.gz`, 2026-12-30) | Apache-2.0 (ficha de `TelegramMessenger/TinyASR` y `LICENSE` del código, **desde el 2026-12-29**; el paquete 0.1.0 de crates.io sigue en GPL-3.0 y no se usa) | `https://huggingface.co/TelegramMessenger/TinyASR/resolve/<revisión>/models/en-es-it-pt.tzf.gz` | Entrenado, entre otros, con YODAS v3 (CC BY 3.0). El código va en `vendor/tinyasr`, y con él, dentro del trabajador, tinylid (Apache-2.0) y Silero VAD (MIT). |
| pyannote segmentation 3.0 (conversión ONNX de k2-fsa) | MIT («Copyright (c) 2022 CNRS», `LICENSE` dentro del propio archivo; suma SHA-256 comprobada igual a la de `models.rs`) | `https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2` | El original en Hugging Face está «gated» (hay que aceptar condiciones de acceso: la API dice `gated: auto`); la licencia en sí es MIT y la copia de k2-fsa se descarga sin esas condiciones. |
| CAM++ VoxCeleb (`3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx`) | Apache-2.0 (la API de ModelScope de `iic/speech_campplus_sv_en_voxceleb_16k` dice «Apache License 2.0»; el repositorio 3D-Speaker, Apache-2.0) | `https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx` | Entrenado con VoxCeleb: la página de VoxCeleb1 dice que sus metadatos están bajo CC BY-SA 4.0. Si eso alcanza a un modelo entrenado con ellos es una cuestión abierta que no se resuelve aquí. |

Ninguno es no comercial ni pide compartir igual en su propia licencia. Ajustes › Reuniones muestra ahora la
licencia y el origen junto a cada modelo (se leen de los avisos embebidos).

## Lo que tiene que decidir el dueño

1. **El repositorio es público y no tiene fichero de licencia.** Según la documentación de GitHub
   ([Licensing a repository](https://docs.github.com/en/repositories/managing-your-repositorys-settings-and-features/customizing-your-repository/licensing-a-repository)),
   sin licencia «the default copyright laws apply, meaning that you retain all rights to your source code»
   y nadie puede reproducir, distribuir ni hacer obras derivadas; por los Términos de servicio, los usuarios
   de GitHub pueden ver el repositorio y hacer un fork en GitHub. El README dice «Código propietario. Todos
   los derechos reservados», que es coherente con eso, pero no hay un fichero que lo diga. Opciones:
   - Seguir sin licencia (todos los derechos reservados; ver y hacer fork en GitHub, nada más).
   - Licencia propietaria explícita o de «código disponible» (deja ver y quizá usar en ciertos casos, sin
     ser código abierto): hay que redactarla.
   - Licencia de código abierto permisiva (MIT, Apache-2.0): cualquiera puede reutilizar y vender el código.
   - Copyleft (GPL/AGPL): los que distribuyan derivados deben publicar su código; condiciona la venta.
   - Volver el repositorio privado (la razón de hacerlo público fue el coste de CI).
2. **EULA de los binarios**: condiciones de uso que acepta quien instala (la licencia del código no las
   sustituye). Debe ser compatible con los avisos de terceros (no puede prohibir lo que las licencias MPL-2.0
   o MIT permiten sobre esos componentes).
3. **Aviso de privacidad**: Folio guarda todo en local, pero descarga modelos (Hugging Face, GitHub) e
   imágenes remotas si se activa, y con Quill podrá enviar datos a proveedores que elija el usuario.
4. **Marca «Folio»**: es un nombre común en software; antes de vender conviene buscar registros.
5. **Licencias admitidas**: `about.toml` admite hoy MPL-2.0 y CDLA-Permissive-2.0 porque las usan
   `option-ext` y `webpki-roots`. Si prefiere que cualquier MPL nueva pare la compilación, se quita de la
   lista y se admite solo para esos crates.
6. **CAM++ y VoxCeleb** (arriba): aceptarlo, o cambiar a otro modelo de huellas de voz.
7. **Condiciones de Google** (2026-12-27): la app de Android lleva ML Kit (Gemini Nano) y Google Play services (passkeys antes de
   Android 14), que no son código abierto: van con las condiciones de Google (`Google-APIs-ToS` en `licenses/extra.json`).

## No verificado

- La ONNX Runtime que se distribuye la compila k2-fsa (`csukuangfj/onnxruntime-libs` v1.28.2), no Microsoft;
  se usan los avisos de la etiqueta v1.28.2 de Microsoft porque la compilación no trae los suyos.
- Qué piezas lleva exactamente `sherpa-onnx-c-api`: se dedujo del CMake de sherpa-onnx v2.0.4 y de las rutas
  que aparecen dentro del DLL de Windows; KISS FFT y utf8proc no se ven en el DLL y se listan por prudencia.
  El DLL dice «espeak-ng is no longer used»: no se ha encontrado GPL dentro. En macOS y Linux no se ha mirado
  el binario.
- La versión de Lucide de la que salen los iconos (el `LUCIDE_LICENSE` del repositorio es de una versión
  anterior a la actual: mismo contenido legal, otra redacción del copyright).
- Si los modelos convertidos o cuantizados se consideran obra derivada a efectos de atribución (se da por hecho
  que sí y se incluye la licencia del original).
- Ningún instalador existe todavía: falta comprobar que copie `THIRD-PARTY-NOTICES.md` junto al ejecutable.

## Trabajo de CI propuesto (para quien lleva `.github/workflows`)

```yaml
  licenses:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - uses: Swatinem/rust-cache@v2
      - name: Instalar cargo-about
        run: cargo install --locked cargo-about --version 0.9.3 --features cli
      - name: Licencias de terceros (lista admitida y avisos al día)
        run: cargo run --locked -p folio-licenses -- --check
```
