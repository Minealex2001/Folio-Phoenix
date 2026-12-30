# Inventario de terceros (generado)

Generado por `tools/licenses` (`./x.ps1 licenses`); no se edita a mano. Lo que se distribuye es lo que se
compila en cada binario con las funciones activas (dependencias normales, incluidas las macros de
procedimiento); las de compilación y las de pruebas van aparte porque no se distribuyen.

Sistemas: x86_64-pc-windows-msvc, aarch64-apple-darwin, x86_64-apple-darwin, x86_64-unknown-linux-gnu, wasm32-unknown-unknown, aarch64-linux-android.

## Recuento

| Binario | Windows | macOS | Linux | Web | Android |
|---|---|---|---|---|---|
| folio | 592 | 620 | 724 | 561 | — |
| folio-meeting-worker | 91 | 91 | 88 | — | — |
| folio-llm-worker | 29 | 27 | 27 | — | — |
| folio-android | — | — | — | — | 498 |
| total (sin repetir) | | | | | 838 crates |

## Licencias elegidas (crates)

La que se aplica cuando el crate ofrece varias (orden de `about.toml`).

| Licencia | Crates |
|---|---|
| Apache-2.0 | 47 |
| Apache-2.0 AND MIT | 1 |
| Apache-2.0 OR MIT | 1 |
| BSD-2-Clause | 2 |
| BSD-3-Clause | 19 |
| BSD-3-Clause OR MIT | 1 |
| BSL-1.0 | 1 |
| CC0-1.0 | 1 |
| CDLA-Permissive-2.0 | 1 |
| ISC | 4 |
| ISC AND (Apache-2.0 OR ISC) | 1 |
| ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | 1 |
| MIT | 693 |
| MIT OR Apache-2.0 | 26 |
| MPL-2.0 | 16 |
| Unicode-3.0 | 25 |
| Unlicense | 3 |
| Zlib | 4 |
| Zlib OR Apache-2.0 OR MIT | 1 |

## Crates distribuidos

| Crate | Versión | Licencia (SPDX) | Sistemas | Binarios | Fuente |
|---|---|---|---|---|---|
| ab_glyph | 0.2.33 | Apache-2.0 | todos | folio, folio-android | https://github.com/alexheretic/ab-glyph |
| ab_glyph_rasterizer | 0.1.10 | Apache-2.0 | todos | folio, folio-android | https://github.com/alexheretic/ab-glyph |
| accesskit | 0.24.1 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/AccessKit/accesskit |
| accesskit_atspi_common | 0.19.1 | MIT OR Apache-2.0 | linux | folio | https://github.com/AccessKit/accesskit |
| accesskit_consumer | 0.38.0 | MIT OR Apache-2.0 | linux, macos, windows | folio | https://github.com/AccessKit/accesskit |
| accesskit_macos | 0.26.3 | MIT OR Apache-2.0 | macos | folio | https://github.com/AccessKit/accesskit |
| accesskit_unix | 0.22.1 | MIT OR Apache-2.0 | linux | folio | https://github.com/AccessKit/accesskit |
| accesskit_windows | 0.34.0 | MIT OR Apache-2.0 | windows | folio | https://github.com/AccessKit/accesskit |
| addr2line | 0.27.1 | Apache-2.0 OR MIT | linux, macos, web | folio | https://github.com/gimli-rs/addr2line |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/oyvindln/adler2 |
| aead | 0.6.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/traits |
| aes | 0.9.4 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/block-ciphers |
| aes-gcm | 0.11.1 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/AEADs |
| ahash | 0.8.12 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/tkaitchuck/ahash |
| aho-corasick | 1.1.5 | Unlicense OR MIT | todos | folio, folio-android | https://github.com/BurntSushi/aho-corasick |
| aliasable | 0.1.3 | MIT | todos | folio, folio-android | https://github.com/avitex/rust-aliasable |
| alloc-no-stdlib | 2.0.4 | BSD-3-Clause | todos | folio, folio-android | https://github.com/dropbox/rust-alloc-no-stdlib |
| alloc-stdlib | 0.2.4 | BSD-3-Clause | todos | folio, folio-android | https://github.com/dropbox/rust-alloc-no-stdlib |
| allocator-api2 | 0.2.22 | MIT OR Apache-2.0 | linux | folio | https://github.com/zakarumych/allocator-api2 |
| allsorts-azul | 0.17.4 | Apache-2.0 | todos | folio, folio-android | https://github.com/fschutt/allsorts-azul |
| alsa | 0.11.0 | Apache-2.0 OR MIT | linux | folio, folio-meeting-worker | https://github.com/diwic/alsa-rs |
| alsa-sys | 0.4.0 | MIT | linux | folio, folio-meeting-worker | https://github.com/diwic/alsa-sys |
| android_system_properties | 0.1.7 | MIT OR Apache-2.0 | android | folio-android | https://github.com/nical/android_system_properties |
| anyhow | 1.0.105 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/dtolnay/anyhow |
| append-only-bytes | 0.1.12 | MIT | todos | folio, folio-android | https://github.com/zxch3n/append-only-bytes |
| apple-native-keyring-store | 1.0.3 | MIT OR Apache-2.0 | macos | folio | https://github.com/open-source-cooperative/apple-native-keyring-store.git |
| arbitrary | 1.5.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-fuzz/arbitrary/ |
| arboard | 3.7.0 | MIT OR Apache-2.0 | linux | folio | https://github.com/1Password/arboard |
| arc-swap | 1.9.5 | MIT OR Apache-2.0 | linux | folio | https://github.com/vorner/arc-swap |
| archery | 1.2.3 | MIT | todos | folio, folio-android | https://github.com/orium/archery |
| argon2 | 0.5.3 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/password-hashes/tree/master/argon2 |
| argon2 | 0.6.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/password-hashes |
| arrayref | 0.3.9 | BSD-2-Clause | todos | folio, folio-android | https://github.com/droundy/arrayref |
| arrayvec | 0.7.9 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/bluss/arrayvec |
| arref | 0.1.0 | MIT | todos | folio, folio-android | https://github.com/zxch3n/arref |
| as-raw-xcb-connection | 1.0.1 | MIT OR Apache-2.0 | linux | folio | https://github.com/psychon/as-raw-xcb-connection |
| ash | 0.38.0+1.3.281 | MIT OR Apache-2.0 | linux | folio | https://github.com/ash-rs/ash |
| ashpd | 0.13.13 | MIT | linux | folio | https://github.com/bilelmoussaoui/ashpd |
| ashpd | 0.14.3 | MIT | linux | folio | https://github.com/bilelmoussaoui/ashpd |
| async-broadcast | 0.7.2 | MIT OR Apache-2.0 | linux | folio | https://github.com/smol-rs/async-broadcast |
| async-channel | 2.5.0 | Apache-2.0 OR MIT | linux, macos, web, windows | folio | https://github.com/smol-rs/async-channel |
| async-executor | 1.14.1 | Apache-2.0 OR MIT | linux | folio | https://github.com/smol-rs/async-executor |
| async-fs | 2.3.0 | Apache-2.0 OR MIT | linux | folio | https://github.com/smol-rs/async-fs |
| async-io | 2.6.0 | Apache-2.0 OR MIT | linux | folio | https://github.com/smol-rs/async-io |
| async-lock | 3.5.0 | Apache-2.0 OR MIT | linux | folio | https://github.com/smol-rs/async-lock |
| async-net | 2.0.0 | Apache-2.0 OR MIT | linux | folio | https://github.com/smol-rs/async-net |
| async-process | 2.6.0 | Apache-2.0 OR MIT | linux | folio | https://github.com/smol-rs/async-process |
| async-recursion | 1.2.0 | MIT OR Apache-2.0 | linux | folio | https://github.com/dcchut/async-recursion |
| async-signal | 0.2.15 | Apache-2.0 OR MIT | linux | folio | https://github.com/smol-rs/async-signal |
| async-task | 4.8.0 | Apache-2.0 OR MIT | linux, macos, web, windows | folio | https://github.com/smol-rs/async-task |
| async-trait | 0.1.92 | MIT OR Apache-2.0 | android, linux | folio, folio-android | https://github.com/dtolnay/async-trait |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT | linux | folio | https://github.com/smol-rs/atomic-waker |
| atspi | 0.29.0 | Apache-2.0 OR MIT | linux | folio | https://github.com/odilia-app/atspi |
| atspi-common | 0.13.0 | Apache-2.0 OR MIT | linux | folio | https://github.com/odilia-app/atspi |
| atspi-proxies | 0.13.0 | Apache-2.0 OR MIT | linux | folio | https://github.com/odilia-app/atspi |
| aws-lc-rs | 1.19.0 | ISC AND (Apache-2.0 OR ISC) | android, linux, macos, windows | folio, folio-android, folio-meeting-worker | https://github.com/aws/aws-lc-rs |
| aws-lc-sys | 0.47.0 | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | android, linux, macos, windows | folio, folio-android, folio-meeting-worker | https://github.com/aws/aws-lc-rs |
| azul-core | 0.0.22 | MIT | todos | folio, folio-android | https://github.com/maps4print/azul |
| azul-css | 0.0.22 | MIT | todos | folio, folio-android | https://github.com/maps4print/azul |
| azul-layout | 0.0.22 | MIT | todos | folio, folio-android | https://github.com/maps4print/azul |
| azul-simplecss | 0.2.3 | MPL-2.0 | todos | folio, folio-android | https://github.com/fschutt/simplecss |
| backtrace | 0.3.77 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/rust-lang/backtrace-rs |
| base16ct | 0.2.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/formats/tree/master/base16ct |
| base64 | 0.22.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/marshallpierce/rust-base64 |
| base64 | 0.23.1 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/marshallpierce/rust-base64 |
| base64ct | 1.8.3 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/formats |
| bit-set | 0.11.1 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/contain-rs/bit-vec |
| bit-set | 0.8.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/contain-rs/bit-set |
| bit-vec | 0.10.2 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/contain-rs/bit-vec |
| bit-vec | 0.8.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/contain-rs/bit-vec |
| bit_field | 0.10.4 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/phil-opp/rust-bit-field |
| bitflags | 2.13.2 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/bitflags/bitflags |
| blake2 | 0.10.6 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/hashes |
| blake2 | 0.11.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/hashes |
| block-buffer | 0.10.4 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/utils |
| block-buffer | 0.12.2 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/RustCrypto/utils |
| block-padding | 0.4.2 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/utils |
| block2 | 0.6.2 | MIT | macos | folio, folio-meeting-worker | https://github.com/madsmtm/objc2 |
| blocking | 1.7.0 | Apache-2.0 OR MIT | linux | folio | https://github.com/smol-rs/blocking |
| brotli | 8.0.4 | BSD-3-Clause AND MIT | todos | folio, folio-android | https://github.com/dropbox/rust-brotli |
| brotli-decompressor | 5.0.3 | BSD-3-Clause OR MIT | todos | folio, folio-android | https://github.com/dropbox/rust-brotli-decompressor |
| bumpalo | 3.20.4 | MIT OR Apache-2.0 | web | folio | https://github.com/fitzgen/bumpalo |
| bytemuck | 1.25.2 | Zlib OR Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/Lokathor/bytemuck |
| bytemuck_derive | 1.12.1 | Zlib OR Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/Lokathor/bytemuck |
| byteorder | 1.5.1 | Unlicense OR MIT | todos | folio, folio-android | https://github.com/BurntSushi/byteorder |
| byteorder-lite | 0.1.0 | Unlicense OR MIT | todos | folio, folio-android | https://github.com/image-rs/byteorder-lite |
| bytes | 1.12.2 | MIT | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/tokio-rs/bytes |
| cab | 0.6.0 | MIT | android, linux, macos, windows | folio, folio-android | https://github.com/mdsteele/rust-cab |
| calloop | 0.14.5 | MIT | linux | folio | https://github.com/Smithay/calloop |
| calloop-wayland-source | 0.4.1 | MIT | linux | folio | https://github.com/smithay/calloop-wayland-source |
| camino | 1.2.6 | MIT OR Apache-2.0 | android | folio-android | https://github.com/camino-rs/camino |
| cargo-platform | 0.3.3 | MIT OR Apache-2.0 | android | folio-android | https://github.com/rust-lang/cargo |
| cargo_metadata | 0.23.1 | MIT | android | folio-android | https://github.com/oli-obk/cargo_metadata |
| cbc | 0.2.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/block-modes |
| cfg-if | 1.0.5 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/rust-lang/cfg-if |
| chacha20 | 0.10.2 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/stream-ciphers |
| chacha20poly1305 | 0.11.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/AEADs |
| ciborium | 0.2.2 | Apache-2.0 | todos | folio, folio-android | https://github.com/enarx/ciborium |
| ciborium-io | 0.2.2 | Apache-2.0 | todos | folio, folio-android | https://github.com/enarx/ciborium |
| ciborium-ll | 0.2.2 | Apache-2.0 | todos | folio, folio-android | https://github.com/enarx/ciborium |
| cipher | 0.5.2 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/traits |
| cmov | 0.5.4 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/utils |
| cobs | 0.3.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/jamesmunns/cobs.rs |
| codespan-reporting | 0.13.1 | Apache-2.0 | linux, web | folio | https://github.com/brendanzab/codespan |
| color | 0.3.3 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/linebender/color |
| color_quant | 1.1.0 | MIT | todos | folio, folio-android | https://github.com/image-rs/color_quant.git |
| concurrent-queue | 2.5.0 | Apache-2.0 OR MIT | linux, macos, web, windows | folio | https://github.com/smol-rs/concurrent-queue |
| console_error_panic_hook | 0.1.7 | Apache-2.0 OR MIT | web | folio | https://github.com/rustwasm/console_error_panic_hook |
| const-oid | 0.10.3 | Apache-2.0 OR MIT | todos | folio, folio-android, folio-meeting-worker | https://github.com/RustCrypto/formats |
| const-oid | 0.9.6 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/formats/tree/master/const-oid |
| const-random | 0.1.20 | MIT OR Apache-2.0 | linux | folio | https://github.com/tkaitchuck/constrandom |
| const-random-macro | 0.1.18 | MIT OR Apache-2.0 | linux | folio | https://github.com/tkaitchuck/constrandom |
| constant_time_eq | 0.6.2 | CC0-1.0 OR MIT-0 OR Apache-2.0 | todos | folio, folio-android | https://codeberg.org/cesarb/constant_time_eq |
| convert_case | 0.10.0 | MIT | linux, macos, web, windows | folio | https://github.com/rutrum/convert-case |
| cookie-factory | 0.3.3 | MIT | linux | folio, folio-meeting-worker | https://github.com/rust-bakery/cookie-factory |
| core-foundation | 0.10.1 | MIT OR Apache-2.0 | macos | folio | https://github.com/servo/core-foundation-rs |
| core-foundation-sys | 0.8.7 | MIT OR Apache-2.0 | macos | folio | https://github.com/servo/core-foundation-rs |
| core-graphics | 0.24.0 | MIT OR Apache-2.0 | macos | folio | https://github.com/servo/core-foundation-rs |
| core-graphics-types | 0.2.0 | MIT OR Apache-2.0 | macos | folio | https://github.com/servo/core-foundation-rs |
| core-text | 21.0.0 | MIT OR Apache-2.0 | macos | folio | https://github.com/servo/core-foundation-rs |
| core_detect | 1.0.0 | MIT OR Apache-2.0 | linux, macos, windows | folio | https://github.com/thomcc/core_detect |
| core_maths | 0.1.1 | MIT | todos | folio, folio-android | https://github.com/robertbastian/core_maths |
| coreaudio-rs | 0.14.2 | MIT OR Apache-2.0 | macos | folio, folio-meeting-worker | https://github.com/RustAudio/coreaudio-rs.git |
| cosmic-text | 0.19.0 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/pop-os/cosmic-text |
| cpal | 0.18.2 | Apache-2.0 | linux, macos, web, windows | folio, folio-meeting-worker | https://github.com/RustAudio/cpal |
| cpubits | 0.1.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/utils |
| cpufeatures | 0.2.17 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/RustCrypto/utils |
| cpufeatures | 0.3.1 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/RustCrypto/utils |
| cpufeatures | 0.3.2 | MIT OR Apache-2.0 | linux, macos, windows | folio-meeting-worker | https://github.com/RustCrypto/utils |
| crc32fast | 1.5.6 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/srijs/rust-crc32fast |
| crossbeam-channel | 0.5.17 | MIT OR Apache-2.0 | linux, macos, windows | folio | https://github.com/crossbeam-rs/crossbeam |
| crossbeam-deque | 0.8.8 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/crossbeam-rs/crossbeam |
| crossbeam-epoch | 0.9.21 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/crossbeam-rs/crossbeam |
| crossbeam-queue | 0.3.14 | MIT OR Apache-2.0 | linux | folio | https://github.com/crossbeam-rs/crossbeam |
| crossbeam-utils | 0.8.23 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/crossbeam-rs/crossbeam |
| crunchy | 0.2.4 | MIT | linux | folio | https://github.com/eira-fransham/crunchy |
| crypto-bigint | 0.5.5 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/crypto-bigint |
| crypto-common | 0.1.7 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/traits |
| crypto-common | 0.2.2 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/RustCrypto/traits |
| cssparser | 0.38.0 | MPL-2.0 | todos | folio, folio-android | https://github.com/servo/rust-cssparser |
| cssparser-macros | 0.7.1 | MPL-2.0 | todos | folio, folio-android | https://github.com/servo/rust-cssparser |
| ctor | 1.0.14 | Apache-2.0 OR MIT | macos | folio | https://github.com/mmastrac/linktime |
| ctr | 0.10.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/block-modes |
| ctutils | 0.4.9 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/utils |
| curve25519-dalek | 4.1.3 | BSD-3-Clause | todos | folio, folio-android | https://github.com/dalek-cryptography/curve25519-dalek/tree/main/curve25519-dalek |
| curve25519-dalek | 5.1.0 | BSD-3-Clause | todos | folio, folio-android | https://github.com/dalek-cryptography/curve25519-dalek/tree/main/curve25519-dalek |
| curve25519-dalek-derive | 0.1.1 | MIT OR Apache-2.0 | linux, macos, windows | folio | https://github.com/dalek-cryptography/curve25519-dalek |
| darling | 0.20.11 | MIT | todos | folio, folio-android | https://github.com/TedDriggs/darling |
| darling_core | 0.20.11 | MIT | todos | folio, folio-android | https://github.com/TedDriggs/darling |
| darling_macro | 0.20.11 | MIT | todos | folio, folio-android | https://github.com/TedDriggs/darling |
| dasp_sample | 0.11.0 | MIT OR Apache-2.0 | linux, macos, web, windows | folio, folio-meeting-worker | https://github.com/rustaudio/sample.git |
| data-encoding | 2.11.1 | MIT | android, linux, macos, windows | folio, folio-android | https://github.com/ia0/data-encoding |
| data-url | 0.3.2 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/rust-url |
| der | 0.7.10 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/formats/tree/master/der |
| deranged | 0.5.9 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/jhpratt/deranged |
| derive-where | 1.7.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/ModProg/derive-where |
| derive_arbitrary | 1.5.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-fuzz/arbitrary |
| derive_more | 2.1.1 | MIT | todos | folio, folio-android | https://github.com/JelteF/derive_more |
| derive_more-impl | 2.1.1 | MIT | todos | folio, folio-android | https://github.com/JelteF/derive_more |
| digest | 0.10.7 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/traits |
| digest | 0.11.3 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/RustCrypto/traits |
| dirs | 6.0.0 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/soc/dirs-rs |
| dirs-sys | 0.5.0 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/dirs-dev/dirs-sys-rs |
| dispatch2 | 0.3.1 | Zlib OR Apache-2.0 OR MIT | macos | folio, folio-meeting-worker | https://github.com/madsmtm/objc2 |
| displaydoc | 0.2.7 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/yaahc/displaydoc |
| dlib | 0.5.3 | MIT | linux | folio | https://github.com/elinorbgr/dlib |
| document-features | 0.2.12 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/slint-ui/document-features |
| dom_query | 0.30.0 | MIT | todos | folio, folio-android | https://github.com/niklak/dom_query |
| dom_smoothie | 0.20.0 | MIT | todos | folio, folio-android | https://github.com/niklak/dom_smoothie |
| downcast-rs | 1.2.1 | MIT OR Apache-2.0 | linux | folio | https://github.com/marcianx/downcast-rs |
| dpi | 0.1.2 | Apache-2.0 AND MIT | linux, macos | folio | https://github.com/rust-windowing/winit |
| dtoa | 1.0.11 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/dtolnay/dtoa |
| dtoa-short | 0.3.5 | MPL-2.0 | todos | folio, folio-android | https://github.com/upsuper/dtoa-short |
| dunce | 1.0.5 | CC0-1.0 OR MIT-0 OR Apache-2.0 | windows | folio | https://gitlab.com/kornelski/dunce |
| dyn-clone | 1.0.20 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/dtolnay/dyn-clone |
| ecb | 0.2.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/block-modes |
| ed25519 | 3.0.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/signatures |
| ed25519-dalek | 3.0.0 | BSD-3-Clause | todos | folio, folio-android | https://github.com/dalek-cryptography/curve25519-dalek/tree/main/ed25519-dalek |
| ego-tree | 0.11.1 | ISC | todos | folio, folio-android | https://github.com/rust-scraper/ego-tree |
| either | 1.19.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rayon-rs/either |
| elliptic-curve | 0.13.8 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/traits/tree/master/elliptic-curve |
| emojis | 0.9.1 | (MIT OR Apache-2.0) AND Unicode-3.0 | todos | folio, folio-android | https://github.com/rossmacarthur/emojis |
| encoding_rs | 0.8.44 | (Apache-2.0 OR MIT) AND BSD-3-Clause | todos | folio, folio-android | https://github.com/hsivonen/encoding_rs |
| endi | 1.1.1 | MIT | linux | folio | https://github.com/zeenix/endi |
| ensure-cov | 0.1.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/zxch3n/ensure-cov |
| enum-as-inner | 0.5.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/bluejekyll/enum-as-inner |
| enum-as-inner | 0.6.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/bluejekyll/enum-as-inner |
| enum-primitive-derive | 0.3.0 | MIT | android, linux, macos, windows | folio, folio-android | https://gitlab.com/cardoe/enum-primitive-derive.git |
| enum_dispatch | 0.3.13 | MIT OR Apache-2.0 | todos | folio, folio-android | https://gitlab.com/antonok/enum_dispatch |
| enumflags2 | 0.7.12 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/meithecatte/enumflags2 |
| enumflags2_derive | 0.7.12 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/meithecatte/enumflags2 |
| enumn | 0.1.14 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/dtolnay/enumn |
| equivalent | 1.0.3 | Apache-2.0 OR MIT | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/indexmap-rs/equivalent |
| errno | 0.3.15 | MIT OR Apache-2.0 | android, linux, macos | folio, folio-android | https://github.com/lambda-fairy/rust-errno |
| etagere | 0.2.15 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/nical/etagere |
| euclid | 0.22.14 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/euclid |
| event-listener | 5.4.2 | Apache-2.0 OR MIT | linux, macos, web, windows | folio | https://github.com/smol-rs/event-listener |
| event-listener-strategy | 0.5.4 | Apache-2.0 OR MIT | linux, macos, web, windows | folio | https://github.com/smol-rs/event-listener-strategy |
| exr | 1.74.3 | BSD-3-Clause | linux, macos, web, windows | folio | https://github.com/johannesvollmer/exrs |
| fallible-iterator | 0.3.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/sfackler/rust-fallible-iterator |
| fallible-streaming-iterator | 0.1.9 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/sfackler/fallible-streaming-iterator |
| fancy-regex | 0.20.2 | MIT | todos | folio, folio-android | https://github.com/fancy-regex/fancy-regex |
| fastrand | 2.5.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/smol-rs/fastrand |
| fax | 0.2.7 | MIT | linux, macos, web, windows | folio | https://github.com/pdf-rs/fax |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/image-rs/fdeflate |
| fearless_simd | 1.4.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/linebender/fearless_simd |
| fearless_simd_macros | 0.1.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/linebender/fearless_simd |
| ff | 0.13.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/zkcrypto/ff |
| filedescriptor | 0.8.3 | MIT | linux | folio | https://github.com/wezterm/wezterm |
| filetime | 0.2.30 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/alexcrichton/filetime |
| fixedbitset | 0.5.9 | MIT OR Apache-2.0 | linux | folio | https://github.com/petgraph/fixedbitset |
| flagset | 0.4.7 | Apache-2.0 | todos | folio, folio-android | https://github.com/enarx/flagset |
| flate2 | 1.1.11 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/rust-lang/flate2-rs |
| float-cmp | 0.9.0 | MIT | todos | folio, folio-android | https://github.com/mikedilger/float-cmp |
| float-ord | 0.3.2 | MIT  OR  Apache-2.0 | linux, macos | folio | https://github.com/notriddle/rust-float-ord |
| fluent-bundle | 0.16.0 | Apache-2.0 OR MIT | todos | folio, folio-android, folio-meeting-worker | https://github.com/projectfluent/fluent-rs |
| fluent-langneg | 0.13.1 | Apache-2.0 OR MIT | todos | folio, folio-android, folio-meeting-worker | https://github.com/projectfluent/fluent-langneg-rs |
| fluent-syntax | 0.12.0 | Apache-2.0 OR MIT | todos | folio, folio-android, folio-meeting-worker | https://github.com/projectfluent/fluent-rs |
| flume | 0.12.0 | Apache-2.0 OR MIT | linux, macos, web, windows | folio | https://github.com/zesterer/flume |
| fnv | 1.0.7 | Apache-2.0  OR  MIT | todos | folio, folio-android | https://github.com/servo/rust-fnv |
| foldhash | 0.1.5 | Zlib | linux | folio | https://github.com/orlp/foldhash |
| foldhash | 0.2.0 | Zlib | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/orlp/foldhash |
| font-types | 0.11.3 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/googlefonts/fontations |
| font-types | 0.12.7 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/googlefonts/fontations |
| fontconfig-parser | 0.5.9 | MIT | linux | folio | https://github.com/Riey/fontconfig-parser |
| fontdb | 0.23.0 | MIT | todos | folio, folio-android | https://github.com/RazrFalcon/fontdb |
| fontdb | 0.24.0 | MIT | todos | folio, folio-android | https://github.com/RazrFalcon/fontdb |
| foreign-types | 0.5.0 | MIT OR Apache-2.0 | macos | folio | https://github.com/sfackler/foreign-types |
| foreign-types-macros | 0.2.4 | MIT OR Apache-2.0 | macos | folio | https://github.com/sfackler/foreign-types |
| foreign-types-shared | 0.3.1 | MIT OR Apache-2.0 | macos | folio | https://github.com/sfackler/foreign-types |
| form_urlencoded | 1.2.3 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/rust-url |
| freetype-sys | 0.20.1 | MIT | linux | folio | https://github.com/PistonDevelopers/freetype-sys.git |
| fs-err | 3.3.3 | MIT OR Apache-2.0 | android | folio-android | https://github.com/andrewhickman/fs-err |
| futures | 0.3.34 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/rust-lang/futures-rs |
| futures-channel | 0.3.34 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/rust-lang/futures-rs |
| futures-core | 0.3.34 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-lang/futures-rs |
| futures-executor | 0.3.34 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/rust-lang/futures-rs |
| futures-io | 0.3.34 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/rust-lang/futures-rs |
| futures-lite | 2.7.0 | Apache-2.0 OR MIT | linux | folio | https://github.com/smol-rs/futures-lite |
| futures-macro | 0.3.34 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/rust-lang/futures-rs |
| futures-sink | 0.3.34 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-lang/futures-rs |
| futures-task | 0.3.34 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-lang/futures-rs |
| futures-util | 0.3.34 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-lang/futures-rs |
| generic-array | 0.14.7 | MIT | todos | folio, folio-android | https://github.com/fizyk20/generic-array.git |
| generic-btree | 0.10.9 | MIT | todos | folio, folio-android | https://github.com/loro-dev/generic-btree |
| gethostname | 1.1.0 | Apache-2.0 | linux | folio | https://codeberg.org/swsnr/gethostname.rs.git |
| getrandom | 0.2.17 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-random/getrandom |
| getrandom | 0.3.4 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-random/getrandom |
| getrandom | 0.4.4 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker | https://github.com/rust-random/getrandom |
| ghash | 0.6.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/universal-hashes |
| gif | 0.14.2 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/image-rs/image-gif |
| gimli | 0.34.0 | MIT OR Apache-2.0 | linux, macos, web | folio | https://github.com/gimli-rs/gimli |
| gjson | 0.8.1 | MIT | todos | folio, folio-android | https://github.com/tidwall/gjson.rs |
| gl-context-loader | 0.1.10 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/fschutt/gl-context-loader |
| global-hotkey | 0.11.0 | Apache-2.0 OR MIT | linux, macos, windows | folio | https://github.com/tauri-apps/global-hotkey |
| glow | 0.18.0 | MIT OR Apache-2.0 OR Zlib | linux, web | folio | https://github.com/grovesNL/glow |
| glyph-names | 0.2.0 | BSD-3-Clause | todos | folio, folio-android | https://github.com/yeslogic/glyph-names |
| gpu-allocator | 0.28.0 | MIT OR Apache-2.0 | linux | folio | https://github.com/Traverse-Research/gpu-allocator |
| gpui | 0.3.0 | Apache-2.0 | linux, macos, web, windows | folio | https://github.com/zed-industries/gpui |
| gpui-macros | 0.3.0 | Apache-2.0 | linux, macos, web, windows | folio | https://github.com/zed-industries/gpui |
| gpui_derive_refineable | 0.3.0 | Apache-2.0 | linux, macos, web, windows | folio | https://github.com/zed-industries/gpui |
| gpui_http_client | 0.3.0 | Apache-2.0 | linux, macos, web, windows | folio | https://github.com/zed-industries/gpui |
| gpui_platform | 0.3.0 | Apache-2.0 | linux, macos, web, windows | folio | https://github.com/zed-industries/gpui |
| gpui_platform_apple | 0.3.0 | Apache-2.0 | macos | folio | https://github.com/zed-industries/gpui |
| gpui_platform_linux | 0.3.0 | Apache-2.0 | linux | folio | https://github.com/zed-industries/gpui |
| gpui_platform_macos | 0.3.0 | Apache-2.0 | macos | folio | https://github.com/zed-industries/gpui |
| gpui_platform_web | 0.3.0 | Apache-2.0 | web | folio | https://github.com/zed-industries/gpui |
| gpui_platform_windows | 0.3.0 | Apache-2.0 | windows | folio | https://github.com/zed-industries/gpui |
| gpui_refineable | 0.3.0 | Apache-2.0 | linux, macos, web, windows | folio | https://github.com/zed-industries/gpui |
| gpui_renderer_d3d11 | 0.3.0 | Apache-2.0 | windows | folio | https://github.com/zed-industries/gpui |
| gpui_renderer_wgpu | 0.3.0 | Apache-2.0 | linux, web | folio | https://github.com/zed-industries/gpui |
| gpui_scheduler | 0.3.0 | Apache-2.0 | linux, macos, web, windows | folio | https://github.com/zed-industries/gpui |
| gpui_shared_string | 0.3.0 | Apache-2.0 | linux, macos, web, windows | folio | https://github.com/zed-industries/gpui |
| gpui_sum_tree | 0.3.0 | Apache-2.0 | linux, macos, web, windows | folio | https://github.com/zed-industries/gpui |
| gpui_util | 0.3.0 | Apache-2.0 | linux, macos, web, windows | folio | https://github.com/zed-industries/gpui |
| grid | 1.0.1 | MIT | todos | folio, folio-android | https://github.com/becheran/grid |
| group | 0.13.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/zkcrypto/group |
| guillotiere | 0.7.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/nical/guillotiere |
| half | 2.7.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/VoidStarKat/half-rs |
| harfrust | 0.12.0 | MIT | todos | folio, folio-android | https://github.com/harfbuzz/harfrust |
| harfrust | 0.5.2 | MIT | linux, web | folio | https://github.com/harfbuzz/harfrust |
| hash32 | 0.2.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/japaric/hash32 |
| hash32 | 0.3.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/japaric/hash32 |
| hashbrown | 0.14.5 | MIT OR Apache-2.0 | linux | folio | https://github.com/rust-lang/hashbrown |
| hashbrown | 0.15.5 | MIT OR Apache-2.0 | linux | folio | https://github.com/rust-lang/hashbrown |
| hashbrown | 0.16.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-lang/hashbrown |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/rust-lang/hashbrown |
| hashlink | 0.12.3 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/djc/hashlink |
| hayro | 0.10.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/LaurenzV/hayro |
| hayro-ccitt | 0.6.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/LaurenzV/hayro |
| hayro-cmap | 0.1.2 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/LaurenzV/hayro |
| hayro-font | 0.6.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/LaurenzV/hayro |
| hayro-interpret | 0.10.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/LaurenzV/hayro |
| hayro-jbig2 | 0.5.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/LaurenzV/hayro |
| hayro-jpeg2000 | 0.6.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/LaurenzV/hayro |
| hayro-postscript | 0.2.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/LaurenzV/hayro |
| hayro-syntax | 0.10.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/LaurenzV/hayro |
| heapless | 0.7.17 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/japaric/heapless |
| heapless | 0.9.4 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-embedded/heapless |
| heck | 0.4.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/withoutboats/heck |
| heck | 0.5.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/withoutboats/heck |
| hex | 0.4.3 | MIT OR Apache-2.0 | linux | folio | https://github.com/KokaKiwi/rust-hex |
| hkdf | 0.12.4 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/KDFs/ |
| hkdf | 0.13.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/KDFs/ |
| hmac | 0.12.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/MACs |
| hmac | 0.13.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/MACs |
| hpke | 0.15.3 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rozbb/rust-hpke |
| htmd | 0.8.0 | Apache-2.0 | todos | folio, folio-android | https://github.com/letmutex/htmd |
| html-escape | 0.2.15 | MIT | todos | folio, folio-android | https://github.com/magiclen/html-escape |
| html5ever | 0.40.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/html5ever |
| http | 1.6.0 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/hyperium/http |
| http-body | 1.1.0 | MIT | linux, macos, web, windows | folio | https://github.com/hyperium/http-body |
| httparse | 1.10.1 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/seanmonstar/httparse |
| httpdate | 1.0.4 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/pyfisch/httpdate |
| hybrid-array | 0.4.16 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/RustCrypto/hybrid-array |
| iana-time-zone | 0.1.65 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/strawlab/iana-time-zone |
| icu_collections | 2.4.0 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| icu_locale_core | 2.4.0 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| icu_locale_fallback | 2.4.0 | Unicode-3.0 | linux, macos, web, windows | folio | https://github.com/unicode-org/icu4x |
| icu_locale_fallback_data | 2.4.0 | Unicode-3.0 | linux, macos, web, windows | folio | https://github.com/unicode-org/icu4x |
| icu_normalizer | 2.4.0 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| icu_normalizer_data | 2.4.0 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| icu_properties | 2.4.0 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| icu_properties_data | 2.4.0 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| icu_provider | 2.4.0 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| icu_segmenter | 2.4.0 | Unicode-3.0 | linux, macos, web, windows | folio | https://github.com/unicode-org/icu4x |
| icu_segmenter_data | 2.4.0 | Unicode-3.0 | linux, macos, web, windows | folio | https://github.com/unicode-org/icu4x |
| ident_case | 1.0.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/TedDriggs/ident_case |
| idna | 1.1.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/rust-url/ |
| idna_adapter | 1.2.2 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/hsivonen/idna_adapter |
| image | 0.25.10 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/image-rs/image |
| image-webp | 0.2.5 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/image-rs/image-webp |
| imagesize | 0.15.0 | MIT | todos | folio, folio-android | https://github.com/Roughsketch/imagesize |
| imbl | 7.1.0 | MPL-2.0+ | todos | folio, folio-android | https://github.com/jneem/imbl |
| imbl-sized-chunks | 0.2.0 | MPL-2.0+ | todos | folio, folio-android | https://github.com/jneem/imbl-sized-chunks |
| indexmap | 2.14.2 | Apache-2.0 OR MIT | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/indexmap-rs/indexmap |
| inout | 0.2.6 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/utils |
| intl-memoizer | 0.5.3 | Apache-2.0 OR MIT | todos | folio, folio-android, folio-meeting-worker | https://github.com/projectfluent/fluent-rs |
| intl_pluralrules | 7.0.2 | Apache-2.0 OR MIT | todos | folio, folio-android, folio-meeting-worker | https://github.com/zbraniecki/pluralrules |
| inventory | 0.3.25 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/dtolnay/inventory |
| is-docker | 0.2.0 | MIT | linux | folio | https://github.com/TheLarkInn/is-docker |
| is-wsl | 0.4.0 | MIT | linux | folio | https://github.com/TheLarkInn/is-wsl |
| itertools | 0.11.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-itertools/itertools |
| itertools | 0.12.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-itertools/itertools |
| itertools | 0.14.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-itertools/itertools |
| itoa | 1.0.19 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/dtolnay/itoa |
| jiff | 0.2.46 | Unlicense OR MIT | linux, macos, web, windows | folio | https://github.com/BurntSushi/jiff |
| jiff-core | 0.1.8 | Unlicense OR MIT | linux, macos, web, windows | folio | https://github.com/BurntSushi/jiff |
| jiff-tzdb | 0.1.10 | Unlicense OR MIT | web, windows | folio | https://github.com/BurntSushi/jiff |
| jiff-tzdb-platform | 0.1.3 | Unlicense OR MIT | web, windows | folio | https://github.com/BurntSushi/jiff |
| js-sys | 0.3.107 | MIT OR Apache-2.0 | web | folio | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys |
| json5 | 1.3.8 | MIT | todos | folio, folio-android | https://github.com/callum-oakley/json5-rs |
| keyboard-types | 0.8.3 | MIT OR Apache-2.0 | linux, macos, windows | folio | https://github.com/rust-windowing/keyboard-types |
| keyring-core | 1.1.0 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/open-source-cooperative/keyring-core.git |
| khronos-egl | 6.0.0 | MIT OR Apache-2.0 | linux | folio | https://github.com/timothee-haudebourg/khronos-egl |
| ksni | 0.3.8 | Unlicense | linux | folio | https://github.com/iovxw/ksni |
| kurbo | 0.13.1 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/linebender/kurbo |
| lazy_static | 1.5.1 | MIT OR Apache-2.0 | linux, macos | folio | https://github.com/rust-lang-nursery/lazy-static.rs |
| leb128 | 0.2.7 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/gimli-rs/leb128 |
| lebe | 0.5.3 | BSD-3-Clause | linux, macos, web, windows | folio | https://github.com/johannesvollmer/lebe |
| libc | 0.2.191 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/rust-lang/libc |
| libloading | 0.8.9 | ISC | linux | folio | https://github.com/nagisa/rust_libloading/ |
| libm | 0.2.16 | MIT | todos | folio, folio-android | https://github.com/rust-lang/compiler-builtins |
| libspa | 0.10.1 | MIT | linux | folio, folio-meeting-worker | https://gitlab.freedesktop.org/pipewire/pipewire-rs |
| libspa-sys | 0.10.1 | MIT | linux | folio, folio-meeting-worker | https://gitlab.freedesktop.org/pipewire/pipewire-rs |
| libsqlite3-sys | 0.41.0 | MIT | todos | folio, folio-android | https://github.com/rusqlite/rusqlite |
| linebender_resource_handle | 0.1.1 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/linebender/raw_resource_handle |
| link-section | 0.19.4 | Apache-2.0 OR MIT | macos | folio | https://github.com/mmastrac/linktime |
| linktime-proc-macro | 0.2.3 | Apache-2.0 OR MIT | macos | folio | https://github.com/mmastrac/linktime |
| linux-raw-sys | 0.12.1 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | android, linux | folio, folio-android, folio-meeting-worker | https://github.com/sunfishcode/linux-raw-sys |
| litemap | 0.8.3 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| litrs | 1.1.0 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/LukasKalbertodt/litrs |
| lock_api | 0.4.14 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/Amanieu/parking_lot |
| log | 0.4.35 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/rust-lang/log |
| lopdf | 0.47.0 | MIT | todos | folio, folio-android | https://github.com/J-F-Liu/lopdf.git |
| loro | 1.21.2 | MIT | todos | folio, folio-android | https://github.com/loro-dev/loro/ |
| loro-common | 1.21.2 | MIT | todos | folio, folio-android | https://github.com/loro-dev/loro |
| loro-delta | 1.21.0 | MIT | todos | folio, folio-android | https://github.com/loro-dev/loro/ |
| loro-internal | 1.21.2 | MIT | todos | folio, folio-android | https://github.com/loro-dev/loro/ |
| loro-kv-store | 1.21.2 | MIT | todos | folio, folio-android | https://github.com/loro-dev/loro/ |
| loro-rle | 1.6.0 | MIT | todos | folio, folio-android | https://github.com/loro-dev/loro/ |
| loro-thunderdome | 0.6.2 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/LPGhatguy/thunderdome |
| loro_fractional_index | 1.18.0 | MIT | todos | folio, folio-android | https://github.com/loro-dev/loro/ |
| lru | 0.18.5 | MIT | todos | folio, folio-android | https://github.com/jeromefroe/lru-rs.git |
| lyon_geom | 1.0.20 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/nical/lyon |
| lyon_path | 1.0.19 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/nical/lyon |
| lz4_flex | 0.11.7 | MIT | todos | folio, folio-android | https://github.com/pseitz/lz4_flex |
| lzxd | 0.2.7 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/Lonami/lzxd |
| mac-notification-sys | 0.6.16 | MIT OR Apache-2.0 | macos | folio | https://github.com/h4llow3En/mac-notification-sys |
| mach2 | 0.6.0 | BSD-2-Clause OR MIT OR Apache-2.0 | macos | folio, folio-meeting-worker | https://github.com/JohnTitor/mach2 |
| macro_rules_attribute | 0.2.3 | Apache-2.0 OR MIT OR Zlib | linux, web | folio | https://github.com/danielhenrymantilla/macro_rules_attribute-rs |
| macro_rules_attribute-proc_macro | 0.2.3 | Apache-2.0 OR MIT OR Zlib | linux, web | folio | https://github.com/danielhenrymantilla/macro_rules_attribute-rs |
| markup5ever | 0.40.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/html5ever |
| md-5 | 0.11.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/hashes |
| md5 | 0.7.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/stainless-steel/md5 |
| memchr | 2.8.4 | Unlicense OR MIT | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/BurntSushi/memchr |
| memmap2 | 0.9.12 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RazrFalcon/memmap2-rs |
| mermaid-rs-renderer | 0.3.1 | MIT | todos | folio, folio-android | https://github.com/1jehuang/mermaid-rs-renderer |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | todos | folio, folio-android | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| miniz_oxide | 0.9.1 | MIT OR Zlib OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| mio | 1.2.5 | MIT | android, linux, macos, windows | folio, folio-android | https://github.com/tokio-rs/mio |
| mmapio | 0.9.1 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/henrylee2cn/mmapio |
| moxcms | 0.8.1 | BSD-3-Clause OR Apache-2.0 | todos | folio, folio-android | https://github.com/awxkee/moxcms.git |
| muda | 0.22.2 | Apache-2.0 OR MIT | linux, macos | folio | https://github.com/tauri-apps/muda |
| multiversion | 0.8.1 | MIT OR Apache-2.0 | linux, macos, windows | folio | https://github.com/calebzulawski/multiversion |
| multiversion-macros | 0.8.1 | MIT OR Apache-2.0 | linux, macos, windows | folio | https://github.com/calebzulawski/multiversion |
| multiversion_no_op | 1.0.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/hsivonen/multiversion_no_op |
| naga | 31.0.1 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/gfx-rs/wgpu |
| naga-types | 31.0.1 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/gfx-rs/wgpu |
| new_debug_unreachable | 1.0.6 | MIT | todos | folio, folio-android | https://github.com/mbrubeck/rust-debug-unreachable |
| nix | 0.32.0 | MIT | macos | folio | https://github.com/nix-rust/nix |
| nom | 8.0.0 | MIT | todos | folio, folio-android, folio-meeting-worker | https://github.com/rust-bakery/nom |
| nonmax | 0.5.5 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/LPGhatguy/nonmax |
| notify-rust | 4.19.0 | MIT OR Apache-2.0 | linux, macos | folio | https://github.com/hoodie/notify-rust |
| ntapi | 0.4.3 | Apache-2.0 OR MIT | windows | folio | https://github.com/MSxDOS/ntapi |
| num | 0.4.3 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-num/num |
| num-bigint | 0.4.8 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-num/num-bigint |
| num-bigint-dig | 0.9.1 | MIT OR Apache-2.0 | linux | folio | https://github.com/dignifiedquire/num-bigint |
| num-complex | 0.4.6 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-num/num-complex |
| num-conv | 0.2.2 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/jhpratt/num-conv |
| num-integer | 0.1.47 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-num/num-integer |
| num-iter | 0.1.46 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-num/num-iter |
| num-rational | 0.4.2 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-num/num-rational |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-num/num-traits |
| num_cpus | 1.17.0 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/seanmonstar/num_cpus |
| objc-sys | 0.3.5 | MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2 | 0.5.3 | MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2 | 0.6.5 | MIT | macos | folio, folio-meeting-worker | https://github.com/madsmtm/objc2 |
| objc2-app-kit | 0.2.2 | MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-app-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-audio-toolbox | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio, folio-meeting-worker | https://github.com/madsmtm/objc2 |
| objc2-av-foundation | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-avf-audio | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-core-audio | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio, folio-meeting-worker | https://github.com/madsmtm/objc2 |
| objc2-core-audio-types | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio, folio-meeting-worker | https://github.com/madsmtm/objc2 |
| objc2-core-foundation | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio, folio-meeting-worker | https://github.com/madsmtm/objc2 |
| objc2-core-graphics | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-core-media | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-core-text | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-core-video | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-encode | 4.1.0 | MIT | macos | folio, folio-meeting-worker | https://github.com/madsmtm/objc2 |
| objc2-event-kit | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-foundation | 0.2.2 | MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-foundation | 0.3.2 | MIT | macos | folio, folio-meeting-worker | https://github.com/madsmtm/objc2 |
| objc2-local-authentication | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-metal | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-quartz-core | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-security | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-uniform-type-identifiers | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| objc2-user-notifications | 0.3.2 | Zlib OR Apache-2.0 OR MIT | macos | folio | https://github.com/madsmtm/objc2 |
| object | 0.40.0 | Apache-2.0 OR MIT | linux, macos, web | folio | https://github.com/gimli-rs/object |
| once_cell | 1.21.4 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/matklad/once_cell |
| onenote_parser | 2.1.1 | MPL-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/msiemens/onenote.rs |
| onenote_parser-macros | 2.1.1 | MPL-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/msiemens/onenote.rs |
| oo7 | 0.7.3 | MIT | linux | folio | https://github.com/linux-credentials/oo7 |
| opaque-ke | 4.0.1 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/facebook/opaque-ke |
| open | 5.4.5 | MIT | linux | folio | https://github.com/Byron/open-rs |
| openssl-probe | 0.2.2 | MIT OR Apache-2.0 | linux | folio | https://github.com/rustls/openssl-probe |
| openssl-sys | 0.9.118 | MIT | android, linux, macos, windows | folio, folio-android | https://github.com/rust-openssl/rust-openssl |
| option-ext | 0.2.0 | MPL-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/soc/option-ext.git |
| ordered-float | 5.5.1 | MIT | linux | folio | https://github.com/reem/rust-ordered-float |
| ordered-stream | 0.2.0 | MIT OR Apache-2.0 | linux | folio | https://github.com/danieldg/ordered-stream |
| os_pipe | 1.2.4 | MIT | linux | folio | https://github.com/oconnor663/os_pipe.rs |
| ouroboros | 0.18.5 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/someguynamedjosh/ouroboros |
| ouroboros_macro | 0.18.5 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/someguynamedjosh/ouroboros |
| owned_ttf_parser | 0.25.3 | Apache-2.0 | todos | folio, folio-android | https://github.com/alexheretic/owned-ttf-parser |
| parking | 2.2.1 | Apache-2.0 OR MIT | linux, macos, web, windows | folio | https://github.com/smol-rs/parking |
| parking_lot | 0.12.5 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/Amanieu/parking_lot |
| parking_lot_core | 0.9.12 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/Amanieu/parking_lot |
| password-hash | 0.5.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/traits/tree/master/password-hash |
| password-hash | 0.6.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/traits |
| pastey | 0.2.3 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/as1100k/pastey |
| pathfinder_geometry | 0.5.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/pathfinder |
| pathfinder_simd | 0.5.7 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/pathfinder |
| pbkdf2 | 0.13.0 | MIT OR Apache-2.0 | linux | folio | https://github.com/RustCrypto/password-hashes |
| peniko | 0.6.1 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/linebender/peniko |
| percent-encoding | 2.3.2 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/servo/rust-url/ |
| petgraph | 0.8.3 | MIT OR Apache-2.0 | linux | folio | https://github.com/petgraph/petgraph |
| phc | 0.6.1 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/formats |
| phf | 0.13.1 | MIT | todos | folio, folio-android | https://github.com/rust-phf/rust-phf |
| phf | 0.14.0 | MIT | todos | folio, folio-android | https://github.com/rust-phf/rust-phf |
| phf_generator | 0.13.1 | MIT | todos | folio, folio-android | https://github.com/rust-phf/rust-phf |
| phf_generator | 0.14.0 | MIT | todos | folio, folio-android | https://github.com/rust-phf/rust-phf |
| phf_macros | 0.13.1 | MIT | todos | folio, folio-android | https://github.com/rust-phf/rust-phf |
| phf_macros | 0.14.0 | MIT | todos | folio, folio-android | https://github.com/rust-phf/rust-phf |
| phf_shared | 0.13.1 | MIT | todos | folio, folio-android | https://github.com/rust-phf/rust-phf |
| phf_shared | 0.14.0 | MIT | todos | folio, folio-android | https://github.com/rust-phf/rust-phf |
| pic-scale | 0.7.18 | BSD-3-Clause OR Apache-2.0 | todos | folio, folio-android | https://github.com/awxkee/pic-scale |
| pico-args | 0.5.0 | MIT | todos | folio, folio-android | https://github.com/RazrFalcon/pico-args |
| pin-project | 1.2.0 | Apache-2.0 OR MIT | linux, macos, web, windows | folio | https://github.com/taiki-e/pin-project |
| pin-project-internal | 1.2.0 | Apache-2.0 OR MIT | linux, macos, web, windows | folio | https://github.com/taiki-e/pin-project |
| pin-project-lite | 0.2.19 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/taiki-e/pin-project-lite |
| piper | 0.2.5 | MIT OR Apache-2.0 | linux | folio | https://github.com/smol-rs/piper |
| pipewire | 0.10.1 | MIT | linux | folio, folio-meeting-worker | https://gitlab.freedesktop.org/pipewire/pipewire-rs |
| pipewire-sys | 0.10.1 | MIT | linux | folio, folio-meeting-worker | https://gitlab.freedesktop.org/pipewire/pipewire-rs |
| plist | 1.10.5 | MIT | todos | folio, folio-android | https://github.com/ebarnard/rust-plist/ |
| png | 0.18.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/image-rs/image-png |
| polling | 3.12.0 | Apache-2.0 OR MIT | linux | folio | https://github.com/smol-rs/polling |
| pollster | 0.4.0 | Apache-2.0 OR MIT | linux, macos, windows | folio | https://github.com/zesterer/pollster |
| poly1305 | 0.9.1 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/universal-hashes |
| polycool | 0.4.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/linebender/kurbo |
| polyval | 0.7.3 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/universal-hashes |
| postcard | 1.2.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/jamesmunns/postcard |
| potential_utf | 0.1.6 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| powerfmt | 0.2.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/jhpratt/powerfmt |
| ppv-lite86 | 0.2.21 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/cryptocorrosion/cryptocorrosion |
| precomputed-hash | 0.1.1 | MIT | todos | folio, folio-android | https://github.com/emilio/precomputed-hash |
| presser | 0.3.1 | MIT OR Apache-2.0 | linux | folio | https://github.com/EmbarkStudios/presser |
| printpdf | 0.13.1 | MIT AND BSD-3-Clause | todos | folio, folio-android | https://github.com/fschutt/printpdf |
| proc-macro-crate | 3.5.0 | MIT OR Apache-2.0 | linux | folio | https://github.com/bkchr/proc-macro-crate |
| proc-macro2 | 1.0.107 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/dtolnay/proc-macro2 |
| proc-macro2-diagnostics | 0.10.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/SergioBenitez/proc-macro2-diagnostics |
| profiling | 1.0.18 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/aclysma/profiling |
| profiling-procmacros | 1.0.18 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/aclysma/profiling |
| pulldown-cmark | 0.13.6 | MIT | todos | folio, folio-android | https://github.com/raphlinus/pulldown-cmark |
| pxfm | 0.1.30 | BSD-3-Clause OR Apache-2.0 | todos | folio, folio-android | https://github.com/awxkee/pxfm |
| pxfm | 0.2.4 | BSD-3-Clause OR Apache-2.0 | todos | folio, folio-android | https://github.com/awxkee/pxfm |
| qoi | 0.4.1 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/aldanor/qoi-rust |
| quick-error | 2.0.1 | MIT OR Apache-2.0 | todos | folio, folio-android | http://github.com/tailhook/quick-error |
| quick-xml | 0.41.0 | MIT | linux | folio | https://github.com/tafia/quick-xml |
| quick-xml | 0.42.0 | MIT | todos | folio, folio-android | https://github.com/tafia/quick-xml |
| quick_cache | 0.6.24 | MIT | todos | folio, folio-android | https://github.com/arthurprs/quick-cache |
| quote | 1.0.47 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/dtolnay/quote |
| rand | 0.10.5 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-random/rand |
| rand | 0.8.8 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-random/rand |
| rand | 0.9.5 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-random/rand |
| rand_chacha | 0.3.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-random/rand |
| rand_chacha | 0.9.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-random/rand |
| rand_core | 0.10.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-random/rand_core |
| rand_core | 0.6.4 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-random/rand |
| rand_core | 0.9.5 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-random/rand |
| rand_xoshiro | 0.7.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-random/rngs |
| rangemap | 1.9.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/jeffparsons/rangemap |
| ratex-font | 0.1.16 | MIT | todos | folio, folio-android | https://github.com/erweixin/RaTeX |
| ratex-font-loader | 0.1.16 | MIT | todos | folio, folio-android | https://github.com/erweixin/RaTeX |
| ratex-katex-fonts | 0.1.16 | MIT | todos | folio, folio-android | https://github.com/erweixin/RaTeX |
| ratex-layout | 0.1.16 | MIT | todos | folio, folio-android | https://github.com/erweixin/RaTeX |
| ratex-lexer | 0.1.16 | MIT | todos | folio, folio-android | https://github.com/erweixin/RaTeX |
| ratex-parser | 0.1.16 | MIT | todos | folio, folio-android | https://github.com/erweixin/RaTeX |
| ratex-svg | 0.1.16 | MIT | todos | folio, folio-android | https://github.com/erweixin/RaTeX |
| ratex-types | 0.1.16 | MIT | todos | folio, folio-android | https://github.com/erweixin/RaTeX |
| ratex-unicode-font | 0.1.16 | MIT | todos | folio, folio-android | https://github.com/erweixin/RaTeX |
| raw-window-handle | 0.6.2 | MIT OR Apache-2.0 OR Zlib | linux, macos, web, windows | folio | https://github.com/rust-windowing/raw-window-handle |
| rayon | 1.12.0 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/rayon-rs/rayon |
| rayon-core | 1.13.0 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/rayon-rs/rayon |
| read-fonts | 0.37.0 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/googlefonts/fontations |
| read-fonts | 0.41.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/googlefonts/fontations |
| read-fonts | 0.47.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/googlefonts/fontations |
| ref-cast | 1.0.27 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/dtolnay/ref-cast |
| ref-cast-impl | 1.0.27 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/dtolnay/ref-cast |
| regex | 1.13.2 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-lang/regex |
| regex-automata | 0.4.19 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-lang/regex |
| regex-lite | 0.1.9 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-lang/regex |
| regex-syntax | 0.8.12 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/rust-lang/regex |
| renderdoc-sys | 1.1.0 | MIT OR Apache-2.0 | linux | folio | https://github.com/ebkalderon/renderdoc-rs |
| resvg | 0.49.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/linebender/resvg |
| rgb | 0.8.53 | MIT | todos | folio, folio-android | https://github.com/kornelski/rust-rgb |
| roxmltree | 0.21.2 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RazrFalcon/roxmltree |
| rsqlite-vfs | 0.2.0 | MIT | web | folio | https://github.com/Spxg/sqlite-wasm-rs |
| rusqlite | 0.44.0 | MIT | todos | folio, folio-android | https://github.com/rusqlite/rusqlite |
| rust-fontconfig | 5.3.0 | MIT | todos | folio, folio-android | https://github.com/fschutt/rust-fontconfig |
| rustc-demangle | 0.1.28 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/rust-lang/rustc-demangle |
| rustc-hash | 1.1.0 | Apache-2.0 OR MIT | linux, web | folio | https://github.com/rust-lang-nursery/rustc-hash |
| rustc-hash | 2.1.4 | Apache-2.0 OR MIT | todos | folio, folio-android, folio-meeting-worker | https://github.com/rust-lang/rustc-hash |
| rustix | 1.1.6 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | android, linux, macos | folio, folio-android, folio-meeting-worker | https://github.com/bytecodealliance/rustix |
| rustls | 0.23.48 | Apache-2.0 OR MIT OR ISC | android, linux, macos, windows | folio, folio-android, folio-meeting-worker | https://github.com/rustls/rustls |
| rustls-native-certs | 0.8.5 | Apache-2.0 OR ISC OR MIT | linux | folio | https://github.com/rustls/rustls-native-certs |
| rustls-pki-types | 1.16.0 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android, folio-meeting-worker | https://github.com/rustls/pki-types |
| rustls-platform-verifier | 0.7.1 | MIT OR Apache-2.0 | linux, macos, windows | folio | https://github.com/rustls/rustls-platform-verifier |
| rustls-webpki | 0.103.17 | ISC | android, linux, macos, windows | folio, folio-android, folio-meeting-worker | https://github.com/rustls/webpki |
| rustversion | 1.0.23 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/dtolnay/rustversion |
| ryu | 1.0.23 | Apache-2.0 OR BSL-1.0 | linux, macos, web, windows | folio | https://github.com/dtolnay/ryu |
| safe_arch | 0.7.4 | Zlib OR Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/Lokathor/safe_arch |
| same-file | 1.0.6 | Unlicense OR MIT | linux, macos | folio | https://github.com/BurntSushi/same-file |
| sanitize-filename | 0.6.0 | MIT | android, linux, macos, windows | folio, folio-android | https://github.com/kardeiz/sanitize-filename |
| schemars | 1.2.3 | MIT | linux, macos, web, windows | folio | https://github.com/GREsau/schemars |
| schemars_derive | 1.2.3 | MIT | linux, macos, web, windows | folio | https://github.com/GREsau/schemars |
| scoped-tls | 1.0.1 | MIT OR Apache-2.0 | linux | folio | https://github.com/alexcrichton/scoped-tls |
| scopeguard | 1.2.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/bluss/scopeguard |
| seahash | 4.1.0 | MIT | linux, macos, web, windows | folio | https://gitlab.redox-os.org/redox-os/seahash |
| sec1 | 0.7.3 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/formats/tree/master/sec1 |
| secret-service | 5.2.0 | MIT OR Apache-2.0 | linux | folio | https://github.com/hwchen/secret-service-rs.git |
| security-framework | 3.7.0 | MIT OR Apache-2.0 | macos | folio | https://github.com/kornelski/rust-security-framework |
| security-framework-sys | 2.17.0 | MIT OR Apache-2.0 | macos | folio | https://github.com/kornelski/rust-security-framework |
| selectors | 0.41.0 | MPL-2.0 | todos | folio, folio-android | https://github.com/servo/stylo |
| self_cell | 1.3.0 | Apache-2.0 OR GPL-2.0-only | todos | folio, folio-android, folio-meeting-worker | https://github.com/Voultapher/self_cell |
| semver | 1.0.28 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/dtolnay/semver |
| serde | 1.0.230 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/serde-rs/serde |
| serde_bytes | 0.11.19 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/serde-rs/bytes |
| serde_columnar | 0.3.14 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/loro-dev/columnar |
| serde_columnar_derive | 0.3.7 | MIT OR Apache-2.0 | todos | folio, folio-android | https://crates.io/crates/serde_columnar_derive/0.3.7 |
| serde_core | 1.0.230 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/serde-rs/serde |
| serde_derive | 1.0.230 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/serde-rs/serde |
| serde_derive_internals | 0.30.0 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/serde-rs/serde |
| serde_json | 1.0.157 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/serde-rs/json |
| serde_repr | 0.1.21 | MIT OR Apache-2.0 | linux | folio | https://github.com/dtolnay/serde-repr |
| serde_spanned | 1.1.3 | MIT OR Apache-2.0 | android | folio-android | https://github.com/toml-rs/toml |
| serde_urlencoded | 0.7.1 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/nox/serde_urlencoded |
| servo_arc | 0.5.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/stylo |
| sha1 | 0.10.7 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/RustCrypto/hashes |
| sha1_smol | 1.0.1 | BSD-3-Clause | linux, windows | folio | https://github.com/mitsuhiko/sha1-smol |
| sha2 | 0.10.9 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/hashes |
| sha2 | 0.11.3 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/RustCrypto/hashes |
| sherpa-onnx | 2.0.4 | Apache-2.0 | android, linux, macos, windows | folio-android, folio-meeting-worker | https://github.com/k2-fsa/sherpa-onnx |
| sherpa-onnx-sys | 2.0.4 | Apache-2.0 | android, linux, macos, windows | folio-android, folio-meeting-worker | https://github.com/k2-fsa/sherpa-onnx |
| signal-hook-registry | 1.4.9 | MIT OR Apache-2.0 | linux | folio | https://github.com/vorner/signal-hook |
| signature | 3.0.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/traits |
| simd-adler32 | 0.3.10 | MIT | todos | folio, folio-android, folio-meeting-worker | https://github.com/mcountryman/simd-adler32 |
| simdutf8 | 0.1.5 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/rusticstuff/simdutf8 |
| simplecss | 0.2.2 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/linebender/simplecss |
| siphasher | 1.0.4 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/jedisct1/rust-siphash |
| skrifa | 0.40.0 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/googlefonts/fontations |
| skrifa | 0.44.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/googlefonts/fontations |
| skrifa | 0.50.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/googlefonts/fontations |
| slab | 0.4.12 | MIT | todos | folio, folio-android | https://github.com/tokio-rs/slab |
| slotmap | 1.1.1 | Zlib | todos | folio, folio-android | https://github.com/orlp/slotmap |
| smallvec | 1.16.6 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/smallvec/smallvec |
| smol | 2.0.2 | Apache-2.0 OR MIT | linux | folio | https://github.com/smol-rs/smol |
| smol_str | 0.3.7 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/rust-lang/rust-analyzer/tree/master/lib/smol_str |
| socket2 | 0.6.5 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/rust-lang/socket2 |
| spake2 | 0.4.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/PAKEs/tree/master/spake2 |
| spin | 0.10.1 | MIT | linux, macos, web, windows | folio | https://github.com/mvdnes/spin-rs.git |
| spin | 0.9.9 | MIT | linux, macos, web, windows | folio | https://github.com/mvdnes/spin-rs.git |
| spirv | 0.4.0+sdk-1.4.341.0 | Apache-2.0 | linux | folio | https://github.com/gfx-rs/rspirv |
| sqlite-wasm-rs | 0.7.1 | MIT | web | folio | https://github.com/Spxg/sqlite-wasm-rs |
| stable_deref_trait | 1.2.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/storyyeller/stable_deref_trait |
| static_assertions | 1.1.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/nvzqz/static-assertions-rs |
| strict-num | 0.1.1 | MIT | todos | folio, folio-android | https://github.com/RazrFalcon/strict-num |
| string_cache | 0.11.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/string-cache |
| stringprep | 0.1.5 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/sfackler/rust-stringprep |
| strsim | 0.11.1 | MIT | todos | folio, folio-android | https://github.com/rapidfuzz/strsim-rs |
| strum | 0.28.0 | MIT | linux, macos, web, windows | folio | https://github.com/Peternator7/strum |
| strum_macros | 0.28.0 | MIT | linux, macos, web, windows | folio | https://github.com/Peternator7/strum |
| subtle | 2.6.1 | BSD-3-Clause | todos | folio, folio-android, folio-meeting-worker | https://github.com/dalek-cryptography/subtle |
| svg_fmt | 0.4.5 | MIT OR Apache-2.0 | linux, macos, web, windows | folio | https://github.com/nical/rust_debug |
| svgtypes | 0.16.2 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/linebender/svgtypes |
| swash | 0.2.10 | Apache-2.0 OR MIT | linux, web | folio | https://github.com/dfrg/swash |
| syn | 1.0.109 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/dtolnay/syn |
| syn | 2.0.119 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/dtolnay/syn |
| syn | 3.0.10 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/dtolnay/syn |
| synstructure | 0.14.0 | MIT | todos | folio, folio-android | https://github.com/mystor/synstructure |
| sys-locale | 0.3.2 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/1Password/sys-locale |
| sysinfo | 0.31.4 | MIT | linux, macos, web, windows | folio | https://github.com/GuillaumeGomez/sysinfo |
| system-fonts | 0.1.2 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/yijehyung/system-fonts |
| taffy | 0.10.1 | MIT | todos | folio, folio-android | https://github.com/DioxusLabs/taffy |
| taffy | 0.16.1 | MIT | linux, macos, web, windows | folio | https://github.com/DioxusLabs/taffy |
| tar | 0.4.46 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/composefs/tar-rs |
| target-features | 0.1.6 | MIT OR Apache-2.0 | linux, macos, windows | folio | https://github.com/calebzulawski/target-features |
| task-local | 0.1.1 | MIT OR Apache-2.0 | linux | folio | https://github.com/BugenZhao/task-local |
| tempfile | 3.27.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/Stebalien/tempfile |
| tendril | 0.5.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/html5ever |
| thiserror | 1.0.69 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/dtolnay/thiserror |
| thiserror | 2.0.21 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/dtolnay/thiserror |
| thiserror-impl | 1.0.69 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/dtolnay/thiserror |
| thiserror-impl | 2.0.21 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/dtolnay/thiserror |
| thread_local | 1.1.10 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/Amanieu/thread_local-rs |
| tiff | 0.11.3 | MIT | linux, macos, web, windows | folio | https://github.com/image-rs/image-tiff |
| time | 0.3.55 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/time-rs/time |
| time-core | 0.1.9 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/time-rs/time |
| time-macros | 0.2.32 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/time-rs/time |
| tiny-keccak | 2.0.2 | CC0-1.0 | linux | folio | https://github.com/debris/tiny-keccak |
| tiny-skia | 0.12.0 | BSD-3-Clause | todos | folio, folio-android | https://github.com/linebender/tiny-skia |
| tiny-skia-path | 0.12.0 | BSD-3-Clause | todos | folio, folio-android | https://github.com/linebender/tiny-skia/tree/master/path |
| tinyasr | 0.1.0 | Apache-2.0 | linux, macos, windows | folio-meeting-worker | https://github.com/dkaraush/tinyasr |
| tinystr | 0.8.5 | Unicode-3.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/unicode-org/icu4x |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/Lokathor/tinyvec |
| tokio | 1.54.1 | MIT | todos | folio, folio-android | https://github.com/tokio-rs/tokio |
| tokio-macros | 2.7.2 | MIT | todos | folio, folio-android | https://github.com/tokio-rs/tokio |
| tokio-rustls | 0.26.6 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/rustls/tokio-rustls |
| tokio-tungstenite | 0.28.0 | MIT | android, linux, macos, windows | folio, folio-android | https://github.com/snapview/tokio-tungstenite |
| toml | 1.2.3+spec-1.1.0 | MIT OR Apache-2.0 | android | folio-android | https://github.com/toml-rs/toml |
| toml_datetime | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 | android, linux | folio, folio-android | https://github.com/toml-rs/toml |
| toml_edit | 0.25.21+spec-1.1.0 | MIT OR Apache-2.0 | linux | folio | https://github.com/toml-rs/toml |
| toml_parser | 1.1.7+spec-1.1.0 | MIT OR Apache-2.0 | android, linux | folio, folio-android | https://github.com/toml-rs/toml |
| toml_writer | 1.2.0+spec-1.1.0 | MIT OR Apache-2.0 | android | folio-android | https://github.com/toml-rs/toml |
| tracing | 0.1.44 | MIT | todos | folio, folio-android | https://github.com/tokio-rs/tracing |
| tracing-attributes | 0.1.31 | MIT | todos | folio, folio-android | https://github.com/tokio-rs/tracing |
| tracing-core | 0.1.36 | MIT | todos | folio, folio-android | https://github.com/tokio-rs/tracing |
| tray-icon | 0.28.0 | MIT OR Apache-2.0 | linux, macos | folio | https://github.com/tauri-apps/tray-icon |
| tree_magic_mini | 3.2.2 | MIT | linux | folio | https://github.com/mbrubeck/tree_magic/ |
| ttf-parser | 0.25.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/harfbuzz/ttf-parser |
| tungstenite | 0.28.0 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/snapview/tungstenite-rs |
| type-map | 0.5.1 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/kardeiz/type-map |
| typed-path | 0.12.4 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/chipsenkbeil/typed-path |
| typed-path | 0.13.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/chipsenkbeil/typed-path |
| typenum | 1.20.1 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/paholg/typenum |
| ucd-trie | 0.1.8 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/BurntSushi/ucd-generate |
| unic-langid | 0.9.6 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/zbraniecki/unic-locale |
| unic-langid-impl | 0.9.6 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/zbraniecki/unic-locale |
| unicase | 2.10.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/seanmonstar/unicase |
| unicode-bidi | 0.3.18 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/unicode-bidi |
| unicode-canonical-combining-class | 1.0.0 | Apache-2.0 | todos | folio, folio-android | https://github.com/yeslogic/unicode-canonical-combining-class |
| unicode-general-category | 1.1.0 | Apache-2.0 | todos | folio, folio-android | https://github.com/yeslogic/unicode-general-category |
| unicode-ident | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/dtolnay/unicode-ident |
| unicode-joining-type | 1.0.0 | Apache-2.0 | todos | folio, folio-android | https://github.com/yeslogic/unicode-joining-type |
| unicode-linebreak | 0.1.5 | Apache-2.0 | linux, web | folio | https://github.com/axelf4/unicode-linebreak |
| unicode-normalization | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-rs/unicode-normalization |
| unicode-properties | 0.1.3 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/unicode-rs/unicode-properties |
| unicode-script | 0.5.9 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/unicode-rs/unicode-script |
| unicode-segmentation | 1.14.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/unicode-rs/unicode-segmentation |
| unicode-vo | 0.1.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RazrFalcon/unicode-vo |
| unicode-width | 0.2.3 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/unicode-rs/unicode-width |
| uniffi | 0.33.0 | MPL-2.0 | android | folio-android | https://github.com/mozilla/uniffi-rs |
| uniffi_core | 0.33.0 | MPL-2.0 | android | folio-android | https://github.com/mozilla/uniffi-rs |
| uniffi_internal_macros | 0.33.0 | MPL-2.0 | android | folio-android | https://github.com/mozilla/uniffi-rs |
| uniffi_macros | 0.33.0 | MPL-2.0 | android | folio-android | https://github.com/mozilla/uniffi-rs |
| uniffi_meta | 0.33.0 | MPL-2.0 | android | folio-android | https://github.com/mozilla/uniffi-rs |
| uniffi_pipeline | 0.33.0 | MPL-2.0 | android | folio-android | https://github.com/mozilla/uniffi-rs |
| universal-hash | 0.6.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RustCrypto/traits |
| untrusted | 0.9.0 | ISC | android, linux, macos, windows | folio, folio-android, folio-meeting-worker | https://github.com/briansmith/untrusted |
| ureq | 3.6.0 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/algesten/ureq |
| ureq-proto | 0.7.2 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/algesten/ureq-proto |
| url | 2.5.9 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/rust-url |
| usvg | 0.49.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/linebender/resvg |
| utf-8 | 0.7.6 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/SimonSapin/rust-utf8 |
| utf8-zero | 0.8.1 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/algesten/utf8-zero |
| utf8_iter | 1.1.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/hsivonen/utf8_iter |
| utf_types | 1.0.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/hsivonen/utf_types |
| uuid | 1.29.3 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/uuid-rs/uuid |
| vello_common | 0.4.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/linebender/vello |
| vello_cpu | 0.4.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/linebender/vello |
| voprf | 0.5.0 | MIT | todos | folio, folio-android | https://github.com/facebook/voprf/ |
| waker-fn | 1.2.0 | Apache-2.0 OR MIT | linux, macos, web, windows | folio | https://github.com/smol-rs/waker-fn |
| walkdir | 2.5.1 | Unlicense OR MIT | linux, macos | folio | https://github.com/BurntSushi/walkdir |
| wasm-bindgen | 0.2.130 | MIT OR Apache-2.0 | web | folio | https://github.com/wasm-bindgen/wasm-bindgen |
| wasm-bindgen-futures | 0.4.80 | MIT OR Apache-2.0 | web | folio | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures |
| wasm-bindgen-macro | 0.2.130 | MIT OR Apache-2.0 | web | folio | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro |
| wasm-bindgen-macro-support | 0.2.130 | MIT OR Apache-2.0 | web | folio | https://github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support |
| wasm-bindgen-shared | 0.2.130 | MIT OR Apache-2.0 | web | folio | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared |
| wayland-backend | 0.3.17 | MIT | linux | folio | https://github.com/smithay/wayland-rs |
| wayland-client | 0.31.15 | MIT | linux | folio | https://github.com/smithay/wayland-rs |
| wayland-cursor | 0.31.14 | MIT | linux | folio | https://github.com/smithay/wayland-rs |
| wayland-protocols | 0.32.13 | MIT | linux | folio | https://github.com/smithay/wayland-rs |
| wayland-protocols-plasma | 0.3.12 | MIT | linux | folio | https://github.com/smithay/wayland-rs |
| wayland-protocols-wlr | 0.3.12 | MIT | linux | folio | https://github.com/smithay/wayland-rs |
| wayland-scanner | 0.31.11 | MIT | linux | folio | https://github.com/smithay/wayland-rs |
| wayland-sys | 0.31.11 | MIT | linux | folio | https://github.com/smithay/wayland-rs |
| web-sys | 0.3.107 | MIT OR Apache-2.0 | web | folio | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys |
| web-time | 1.1.0 | MIT OR Apache-2.0 | todos | folio, folio-android, folio-meeting-worker | https://github.com/daxpedda/web-time |
| web_atoms | 0.3.0 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/servo/html5ever |
| webpki-roots | 1.0.12 | CDLA-Permissive-2.0 | android, linux, macos, windows | folio, folio-android, folio-meeting-worker | https://github.com/rustls/webpki-roots |
| weezl | 0.1.12 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/image-rs/weezl |
| weezl | 0.2.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/image-rs/weezl |
| wgpu | 31.0.1 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/gfx-rs/wgpu |
| wgpu-core | 31.0.1 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/gfx-rs/wgpu |
| wgpu-core-deps-linux-android-bsd | 31.0.1 | MIT OR Apache-2.0 | linux | folio | https://github.com/gfx-rs/wgpu |
| wgpu-core-deps-wasm | 31.0.1 | MIT OR Apache-2.0 | web | folio | https://github.com/gfx-rs/wgpu |
| wgpu-hal | 31.0.1 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/gfx-rs/wgpu |
| wgpu-naga-bridge | 31.0.1 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/gfx-rs/wgpu |
| wgpu-sync | 31.0.1 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/gfx-rs/wgpu |
| wgpu-types | 31.0.1 | MIT OR Apache-2.0 | linux, web | folio | https://github.com/gfx-rs/wgpu |
| which | 8.0.7 | MIT | windows | folio | https://github.com/harryfei/which-rs.git |
| whisper-rs | 0.16.0 | Unlicense | android, linux, macos, windows | folio-android, folio-meeting-worker | https://codeberg.org/tazz4843/whisper-rs |
| whisper-rs-sys | 0.15.0 | Unlicense | android, linux, macos, windows | folio-android, folio-meeting-worker | https://codeberg.org/tazz4843/whisper-rs |
| wide | 0.7.33 | Zlib OR Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/Lokathor/wide |
| widestring | 1.2.1 | MIT OR Apache-2.0 | android, linux, macos, windows | folio, folio-android | https://github.com/VoidStarKat/widestring-rs |
| winapi | 0.3.9 | MIT OR Apache-2.0 | windows | folio | https://github.com/retep998/winapi-rs |
| windows | 0.57.0 | MIT OR Apache-2.0 | windows | folio | https://github.com/microsoft/windows-rs |
| windows | 0.62.2 | MIT OR Apache-2.0 | windows | folio, folio-meeting-worker | https://github.com/microsoft/windows-rs |
| windows-collections | 0.3.2 | MIT OR Apache-2.0 | windows | folio, folio-meeting-worker | https://github.com/microsoft/windows-rs |
| windows-core | 0.57.0 | MIT OR Apache-2.0 | windows | folio | https://github.com/microsoft/windows-rs |
| windows-core | 0.62.2 | MIT OR Apache-2.0 | windows | folio, folio-meeting-worker | https://github.com/microsoft/windows-rs |
| windows-future | 0.3.2 | MIT OR Apache-2.0 | windows | folio, folio-meeting-worker | https://github.com/microsoft/windows-rs |
| windows-implement | 0.57.0 | MIT OR Apache-2.0 | windows | folio | https://github.com/microsoft/windows-rs |
| windows-implement | 0.60.2 | MIT OR Apache-2.0 | windows | folio, folio-meeting-worker | https://github.com/microsoft/windows-rs |
| windows-interface | 0.57.0 | MIT OR Apache-2.0 | windows | folio | https://github.com/microsoft/windows-rs |
| windows-interface | 0.59.3 | MIT OR Apache-2.0 | windows | folio, folio-meeting-worker | https://github.com/microsoft/windows-rs |
| windows-link | 0.101.0 | MIT OR Apache-2.0 | windows | folio | https://github.com/microsoft/windows-rs |
| windows-link | 0.2.1 | MIT OR Apache-2.0 | android, windows | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/microsoft/windows-rs |
| windows-native-keyring-store | 1.1.0 | MIT OR Apache-2.0 | windows | folio | https://github.com/open-source-cooperative/windows-native-keyring-store.git |
| windows-numerics | 0.3.1 | MIT OR Apache-2.0 | windows | folio, folio-meeting-worker | https://github.com/microsoft/windows-rs |
| windows-registry | 0.6.1 | MIT OR Apache-2.0 | windows | folio | https://github.com/microsoft/windows-rs |
| windows-result | 0.1.2 | MIT OR Apache-2.0 | windows | folio | https://github.com/microsoft/windows-rs |
| windows-result | 0.4.1 | MIT OR Apache-2.0 | windows | folio, folio-meeting-worker | https://github.com/microsoft/windows-rs |
| windows-strings | 0.5.1 | MIT OR Apache-2.0 | windows | folio, folio-meeting-worker | https://github.com/microsoft/windows-rs |
| windows-sys | 0.101.0 | MIT OR Apache-2.0 | windows | folio | https://github.com/microsoft/windows-rs |
| windows-sys | 0.59.0 | MIT OR Apache-2.0 | windows | folio | https://github.com/microsoft/windows-rs |
| windows-sys | 0.61.2 | MIT OR Apache-2.0 | android, windows | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/microsoft/windows-rs |
| windows-targets | 0.52.6 | MIT OR Apache-2.0 | windows | folio | https://github.com/microsoft/windows-rs |
| windows-threading | 0.2.1 | MIT OR Apache-2.0 | windows | folio, folio-meeting-worker | https://github.com/microsoft/windows-rs |
| windows_x86_64_msvc | 0.52.6 | MIT OR Apache-2.0 | windows | folio | https://github.com/microsoft/windows-rs |
| winnow | 1.0.5 | MIT | android, linux | folio, folio-android | https://github.com/winnow-rs/winnow |
| wl-clipboard-rs | 0.9.5 | MIT OR Apache-2.0 | linux | folio | https://github.com/YaLTeR/wl-clipboard-rs |
| writeable | 0.6.4 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| x11rb | 0.13.2 | MIT OR Apache-2.0 | linux | folio | https://github.com/psychon/x11rb |
| x11rb-protocol | 0.13.2 | MIT OR Apache-2.0 | linux | folio | https://github.com/psychon/x11rb |
| x25519-dalek | 3.0.0 | BSD-3-Clause | todos | folio, folio-android | https://github.com/dalek-cryptography/curve25519-dalek/tree/main/x25519-dalek |
| xcursor | 0.3.11 | MIT | linux | folio | https://github.com/esposm03/xcursor-rs |
| xkbcommon | 0.8.0 | MIT | linux | folio | https://github.com/rust-x-bindings/xkbcommon-rs |
| xkeysym | 0.2.1 | MIT OR Apache-2.0 OR Zlib | linux | folio | https://github.com/notgull/xkeysym |
| xmlparser | 0.13.6 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/RazrFalcon/xmlparser |
| xmlwriter | 0.1.0 | MIT | todos | folio, folio-android | https://github.com/RazrFalcon/xmlwriter |
| xxhash-rust | 0.8.21 | BSL-1.0 | todos | folio, folio-android | https://github.com/DoumanAsh/xxhash-rust |
| yansi | 1.0.1 | MIT OR Apache-2.0 | todos | folio, folio-android | https://github.com/SergioBenitez/yansi |
| yazi | 0.2.2 | Apache-2.0 OR MIT | linux, web | folio | https://github.com/dfrg/yazi |
| yeslogic-fontconfig-sys | 6.0.2 | MIT | linux | folio | https://github.com/yeslogic/fontconfig-rs |
| yoke | 0.8.4 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| yoke-derive | 0.8.4 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| zbus | 5.19.0 | MIT | linux | folio | https://github.com/z-galaxy/zbus/ |
| zbus | 6.6.0 | MIT | linux | folio | https://github.com/z-galaxy/zbus/ |
| zbus-lockstep | 0.5.2 | MIT | linux | folio | https://github.com/luukvanderduim/zbus-lockstep |
| zbus-lockstep-macros | 0.5.2 | MIT | linux | folio | https://github.com/luukvanderduim/zbus-lockstep |
| zbus-secret-service-keyring-store | 1.0.1 | MIT OR Apache-2.0 | linux | folio | https://github.com/open-source-cooperative/zbus-secret-service-keyring-store.git |
| zbus_macros | 5.19.0 | MIT | linux | folio | https://github.com/z-galaxy/zbus/ |
| zbus_macros | 6.6.0 | MIT | linux | folio | https://github.com/z-galaxy/zbus/ |
| zbus_names | 4.3.5 | MIT | linux | folio | https://github.com/z-galaxy/zbus/ |
| zbus_utils | 6.2.0 | MIT | linux | folio | https://github.com/z-galaxy/zbus/ |
| zbus_xml | 5.2.1 | MIT | linux | folio | https://github.com/z-galaxy/zbus/ |
| zcheapstr | 1.4.0 | MIT | linux | folio | https://github.com/z-galaxy/zcheapstr/ |
| zed-font-kit | 0.3.0 | MIT OR Apache-2.0 | linux, macos | folio | https://github.com/servo/font-kit |
| zed-xim | 0.3.0 | MIT | linux | folio | https://github.com/Riey/xim-rs |
| zed-xim-ctext | 0.3.0 | MIT | linux | folio | https://github.com/Riey/xim-rs |
| zed-xim-parser | 0.3.0 | MIT | linux | folio | https://github.com/Riey/xim-rs |
| zeno | 0.3.3 | Apache-2.0 OR MIT | linux, web | folio | https://github.com/dfrg/zeno |
| zerocopy | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/google/zerocopy |
| zerocopy-derive | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/google/zerocopy |
| zerofrom | 0.1.8 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| zerofrom-derive | 0.1.8 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| zeroize | 1.9.2 | Apache-2.0 OR MIT | todos | folio, folio-android, folio-meeting-worker | https://github.com/RustCrypto/utils |
| zeroize_derive | 1.5.0 | Apache-2.0 OR MIT | todos | folio, folio-android | https://github.com/RustCrypto/utils |
| zerotrie | 0.2.5 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| zerovec | 0.11.9 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| zerovec-derive | 0.11.7 | Unicode-3.0 | todos | folio, folio-android | https://github.com/unicode-org/icu4x |
| zgvariant | 2.0.0 | MIT | linux | folio | https://github.com/z-galaxy/zgvariant/ |
| zgvariant_derive | 2.0.0 | MIT | linux | folio | https://github.com/z-galaxy/zgvariant/ |
| zip | 9.9.0 | MIT | todos | folio, folio-android | https://github.com/zip-rs/zip2 |
| zlib-rs | 0.6.9 | Zlib | todos | folio, folio-android | https://github.com/trifectatechfoundation/zlib-rs |
| zmij | 1.0.23 | MIT | todos | folio, folio-android, folio-llm-worker, folio-meeting-worker | https://github.com/dtolnay/zmij |
| zruntime | 0.2.4 | MIT | linux | folio | https://github.com/z-galaxy/zruntime |
| zstd | 0.14.5 | BSD-3-Clause | todos | folio, folio-android | https://github.com/gyscos/zstd-rs |
| zstd-safe | 8.4.0 | BSD-3-Clause | todos | folio, folio-android | https://github.com/gyscos/zstd-rs |
| zstd-sys | 2.2.0+zstd.1.6.0 | BSD-3-Clause AND BSD-2-Clause | todos | folio, folio-android | https://github.com/gyscos/zstd-rs |
| zune-core | 0.5.4 | MIT OR Apache-2.0 OR Zlib | todos | folio, folio-android | https://github.com/etemesi254/zune-image |
| zune-inflate | 0.2.54 | MIT OR Apache-2.0 OR Zlib | linux, macos, web, windows | folio | https://github.com/etemesi254/zune-image/tree/main/zune-inflate |
| zune-jpeg | 0.5.15 | MIT OR Apache-2.0 OR Zlib | todos | folio, folio-android | https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg |
| zvariant | 5.15.1 | MIT | linux | folio | https://github.com/z-galaxy/zbus/ |
| zvariant_derive | 5.15.1 | MIT | linux | folio | https://github.com/z-galaxy/zbus/ |
| zvariant_utils | 4.2.0 | MIT | linux | folio | https://github.com/z-galaxy/zbus/ |

## Fuera de los crates

| Componente | Versión | Tipo | Licencia | Binarios | Fuente | Nota |
|---|---|---|---|---|---|---|
| AWS-LC | aws-lc-sys 0.47.0 | biblioteca C/C++ compilada dentro | ISC AND (Apache-2.0 OR ISC) AND Apache-2.0 AND MIT AND BSD-3-Clause AND (Apache-2.0 OR ISC OR MIT) AND (Apache-2.0 OR ISC OR MIT-0) | folio, folio-android, folio-meeting-worker | https://github.com/aws/aws-lc | Criptografía de TLS (rustls, descargas por HTTPS). Fichero de licencia completo del proyecto. |
| musl | 1.2 | biblioteca C/C++ compilada dentro | MIT | folio | https://musl.libc.org | Dentro de sqlite-wasm-rs, para SQLite en el navegador. |
| OpenSSL | 3.6.3 | biblioteca C/C++ compilada dentro | Apache-2.0 | folio, folio-android | https://github.com/openssl/openssl | libcrypto, proveedor criptográfico de SQLCipher; compilado dentro de folio por openssl-src. |
| printf (Marco Paland) | 4.0 | biblioteca C/C++ compilada dentro | MIT | folio | https://github.com/mpaland/printf | Dentro de sqlite-wasm-rs, para SQLite en el navegador. |
| SQLCipher | 4.21.0 community | biblioteca C/C++ compilada dentro | BSD-3-Clause | folio, folio-android | https://github.com/sqlcipher/sqlcipher | Compilado dentro de folio desde el código que trae sqlcipher-src (libsqlite3-sys, función bundled-sqlcipher-vendored-openssl). |
| SQLite | 3.54.1 | biblioteca C/C++ compilada dentro | blessing | folio, folio-android | https://sqlite.org/copyright.html | Dominio público. Base de SQLCipher. |
| whisper.cpp y ggml | whisper-rs-sys 0.15.0 | biblioteca C/C++ compilada dentro | MIT | folio-android, folio-meeting-worker | https://github.com/ggml-org/whisper.cpp | Motor de transcripción, compilado dentro de folio-meeting-worker. Incluye sgemm de llamafile (Mozilla Foundation, MIT) y el código YaRN (Quesnelle y Peng, MIT). |
| darts-clone | (dentro de simple-sentencepiece 0.7) | biblioteca precompilada junto al worker | BSD-2-Clause | folio-meeting-worker | https://github.com/s-yata/darts-clone | Enlazado de forma estática dentro de sherpa-onnx. |
| fastcluster (hclust-cpp) | 2026-02-25 | biblioteca precompilada junto al worker | BSD-2-Clause | folio-meeting-worker | https://github.com/csukuangfj/hclust-cpp | Agrupación de hablantes, enlazada de forma estática dentro de sherpa-onnx. |
| Jetpack Compose y AndroidX | compose-bom 2026.12.00 | biblioteca precompilada junto al worker | Apache-2.0 | folio-android | https://android.googlesource.com/platform/frameworks/support | Compose, Activity, Lifecycle, WorkManager y Credentials (`android/gradle/libs.versions.toml`). |
| JNA | 5.19.1 | biblioteca precompilada junto al worker | Apache-2.0 | folio-android | https://github.com/java-native-access/jna | A elegir entre Apache-2.0 y LGPL-2.1: se usa con la primera. |
| JSON for Modern C++ (nlohmann/json) | 3.12.0 | biblioteca precompilada junto al worker | MIT | folio-meeting-worker | https://github.com/nlohmann/json | Enlazado de forma estática dentro de sherpa-onnx. |
| kaldi-decoder | 0.6.5 | biblioteca precompilada junto al worker | Apache-2.0 | folio-meeting-worker | https://github.com/k2-fsa/kaldi-decoder | Enlazado de forma estática dentro de sherpa-onnx. |
| kaldi-hmm-gmm | 1.4.0 | biblioteca precompilada junto al worker | Apache-2.0 | folio-meeting-worker | https://github.com/csukuangfj/kaldi-hmm-gmm | Enlazado de forma estática dentro de sherpa-onnx. |
| kaldi-native-fbank | 1.23.3 | biblioteca precompilada junto al worker | Apache-2.0 | folio-meeting-worker | https://github.com/csukuangfj/kaldi-native-fbank | Enlazado de forma estática dentro de sherpa-onnx. |
| kaldi_native_io | 1.23.2 | biblioteca precompilada junto al worker | Apache-2.0 | folio-meeting-worker | https://github.com/csukuangfj/kaldi_native_io | Enlazado de forma estática dentro de sherpa-onnx. |
| kaldifst | 1.9.2 | biblioteca precompilada junto al worker | Apache-2.0 | folio-meeting-worker | https://github.com/k2-fsa/kaldifst | Enlazado de forma estática dentro de sherpa-onnx. |
| KISS FFT | febd4ca | biblioteca precompilada junto al worker | BSD-3-Clause | folio-meeting-worker | https://github.com/mborgerding/kissfft | Lo incluye el CMake de sherpa-onnx 2.0.4; no se ve en las cadenas de la biblioteca, se lista por prudencia. |
| Kotlin y kotlinx.coroutines | 2.5.0 y 1.11.0 | biblioteca precompilada junto al worker | Apache-2.0 | folio-android | https://github.com/JetBrains/kotlin | La biblioteca de Kotlin y las corrutinas. |
| llama.cpp (llama-server y ggml) | b12977 (v1.1.1) | biblioteca precompilada junto al worker | MIT | llama-server | https://github.com/ggml-org/llama.cpp | Motor de los modelos locales de Quill: compilación oficial de la versión de GitHub (Vulkan en Windows y Linux, Metal en macOS), sin modificar, en la carpeta llama junto a folio-llm-worker. Fijada en crates/llm-worker/llama.json. |
| LLVM OpenMP (libomp) | de llama.cpp b12977 | biblioteca precompilada junto al worker | Apache-2.0 WITH LLVM-exception | llama-server | https://github.com/llvm/llvm-project/tree/main/openmp | libomp.dll, incluida en la compilación oficial de llama.cpp para Windows. |
| ML Kit GenAI y Google Play services | genai-prompt 1.0.0 | biblioteca precompilada junto al worker | Google-APIs-ToS | folio-android | https://developers.google.com/ml-kit/terms | Gemini Nano en los teléfonos que lo tienen y las passkeys antes de Android 14. |
| ONNX Runtime | 1.28.2 | biblioteca precompilada junto al worker | MIT | folio-meeting-worker | https://github.com/microsoft/onnxruntime | Biblioteca precompilada (onnxruntime) que se distribuye junto a folio-meeting-worker, compilada por k2-fsa (csukuangfj/onnxruntime-libs v1.28.2). Avisos de terceros de la etiqueta v1.28.2 de Microsoft. Incluye Eigen (MPL-2.0): código fuente en https://gitlab.com/libeigen/eigen. |
| OpenFst | 1.8.5 (copia de csukuangfj) | biblioteca precompilada junto al worker | Apache-2.0 | folio-meeting-worker | https://github.com/csukuangfj/openfst | Enlazado de forma estática dentro de sherpa-onnx. |
| sherpa-onnx-c-api | 2.0.4 | biblioteca precompilada junto al worker | Apache-2.0 | folio-meeting-worker | https://github.com/k2-fsa/sherpa-onnx | Biblioteca precompilada (sherpa-onnx-c-api) que se distribuye junto a folio-meeting-worker; la descarga sherpa-onnx-sys de las versiones oficiales de k2-fsa. El archivo oficial no trae ficheros de licencia. |
| simple-sentencepiece | 0.7 | biblioteca precompilada junto al worker | Apache-2.0 | folio-meeting-worker | https://github.com/pkufool/simple-sentencepiece | Enlazado de forma estática dentro de sherpa-onnx. |
| utf8proc | 2.12.0 | biblioteca precompilada junto al worker | MIT AND Unicode-DFS-2015 | folio-meeting-worker | https://github.com/JuliaStrings/utf8proc | Lo incluye el CMake de sherpa-onnx 2.0.4; no se ve en las cadenas de la biblioteca, se lista por prudencia. El texto de Unicode es el de los ficheros de datos (1991-2007). |
| Inter | 4.001 | tipografía | OFL-1.1 | folio, folio-android | https://github.com/rsms/inter | Tipografía de la interfaz (InterVariable, normal y cursiva), sin modificar. Un subconjunto va incrustado en el PDF de la clave de recuperación. |
| JetBrains Mono | 2.211 | tipografía | OFL-1.1 | folio, folio-android | https://github.com/JetBrains/JetBrainsMono | Código en el navegador, donde no se pueden usar las tipografías del sistema (normal), sin modificar. |
| KaTeX fonts | 1.1 | tipografía | OFL-1.1 | folio, folio-android | https://github.com/KaTeX/KaTeX | Tipografías de las ecuaciones (KaTeX_*.ttf, sin modificar), dentro del crate ratex-katex-fonts (MIT). Los contornos de los glifos van en el SVG de cada ecuación y, como imagen, en los PDF exportados. |
| Source Serif 4 | 4.005 | tipografía | OFL-1.1 | folio, folio-android | https://github.com/adobe-fonts/source-serif | Títulos con serifa (variable, normal y cursiva), sin modificar. Nombre de fuente reservado: «Source». Un subconjunto va incrustado en el PDF de la clave de recuperación. |
| GeoNames | 2026-12-26 | datos | CC-BY-4.0 | folio | https://www.geonames.org | Lista de ciudades de «El tiempo» (crates/weather/data), un extracto de cities5000 hecho con tools/weather/cities.py. |
| MET Norway | locationforecast 2.0 | datos | CC-BY-4.0 | folio | https://api.met.no/doc/License | El tiempo que se ve en Inicio se pide a su servicio; no va dentro de Folio. |
| Lucide | subconjunto | iconos | ISC AND MIT | folio, folio-android | https://github.com/lucide-icons/lucide | Iconos SVG. Parte de ellos proceden de Feather (MIT, Cole Bemis). |
| EmbeddingGemma 2 (embeddinggemma-2-Q8_0.gguf) | GGUF Q8_0 | modelo descargado | Apache-2.0 | descarga | https://huggingface.co/ggml-org/embeddinggemma-2-GGUF | Modelo de búsqueda por significado de Google (google/embeddinggemma-2, Apache-2.0) convertido a GGUF por ggml-org; se descarga para el índice de Quill. |
| Gemma 4 12B (gemma-4-12B-it-Q4_0.gguf) | GGUF Q4_0 | modelo descargado | Apache-2.0 | descarga | https://huggingface.co/ggml-org/gemma-4-12B-it-GGUF | Modelo de Google (google/gemma-4-12B-it, Apache-2.0) convertido a GGUF por ggml-org; se descarga al elegirlo para Quill. |
| gpt-oss 20B (gpt-oss-20b-MXFP4.gguf) | GGUF MXFP4 | modelo descargado | Apache-2.0 | descarga | https://huggingface.co/ggml-org/gpt-oss-20b-GGUF | Modelo de OpenAI (openai/gpt-oss-20b, Apache-2.0 con su política de uso) convertido a GGUF por ggml-org; se descarga al elegirlo para Quill. |
| Huella de voz (CAM++ VoxCeleb) | 3dspeaker_speech_campplus_sv_en_voxceleb_16k | modelo descargado | Apache-2.0 | descarga | https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/3dspeaker_speech_campplus_sv_en_voxceleb_16k.onnx | Modelo de 3D-Speaker (ModelScope iic/speech_campplus_sv_en_voxceleb_16k, «Apache License 2.0») convertido a ONNX por k2-fsa. Entrenado con VoxCeleb, cuyos metadatos publica la Universidad de Oxford con CC BY-SA 4.0. |
| Qwen3 Embedding 0.6B (Qwen3-Embedding-0.6B-Q8_0.gguf) | GGUF Q8_0 | modelo descargado | Apache-2.0 | descarga | https://huggingface.co/Qwen/Qwen3-Embedding-0.6B-GGUF | Modelo de búsqueda por significado de Alibaba Cloud (Apache-2.0), GGUF oficial de Qwen; alternativa para el índice de Quill. |
| Qwen3.5 0.8B (Qwen3.5-0.8B-Q8_0.gguf) | GGUF Q8_0 | modelo descargado | Apache-2.0 | descarga | https://huggingface.co/ggml-org/Qwen3.5-0.8B-GGUF | Modelo de Alibaba Cloud (Qwen/Qwen3.5-0.8B, Apache-2.0) convertido a GGUF por ggml-org; se descarga al elegirlo para Quill. |
| Qwen3.5 4B (Qwen3.5-4B-Q4_K_M.gguf) | GGUF Q4_K_M | modelo descargado | Apache-2.0 | descarga | https://huggingface.co/ggml-org/Qwen3.5-4B-GGUF | Modelo de Alibaba Cloud (Qwen/Qwen3.5-4B, Apache-2.0) convertido a GGUF por ggml-org; se descarga al elegirlo para Quill. |
| Segmentación de voces (pyannote segmentation 3.0) | conversión ONNX de k2-fsa | modelo descargado | MIT | descarga | https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-segmentation-models/sherpa-onnx-pyannote-segmentation-3-0.tar.bz2 | Modelo de pyannote.audio (CNRS) convertido por k2-fsa; el texto es el LICENSE del propio archivo. El original en Hugging Face (pyannote/segmentation-3.0) pide aceptar condiciones de acceso; la conversión de k2-fsa se descarga sin ellas. |
| Silero VAD (silero_vad.onnx.gz) | 0b8ad96 | modelo descargado | MIT | folio-meeting-worker | https://github.com/snakers4/silero-vad | Encuentra dónde hay voz; va dentro del trabajador de reuniones. |
| TinyASR (en-es-it-pt.tzf.gz) | 0b8ad96 | modelo descargado | Apache-2.0 | descarga | https://huggingface.co/TelegramMessenger/TinyASR/resolve/0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239/models/en-es-it-pt.tzf.gz | Modelo de voz de Telegram; se descarga al elegirlo. Entrenado, entre otros, con YODAS v3 (CC BY 3.0). |
| tinylid (tinylid.bin.gz) | 0b8ad96 | modelo descargado | Apache-2.0 | folio-meeting-worker | https://huggingface.co/TelegramMessenger/TinyASR | Reconoce el idioma; va dentro del trabajador de reuniones. |
| Whisper Base (ggml-base-q8_0.bin) | ggml q8_0 | modelo descargado | MIT | descarga | https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base-q8_0.bin | Pesos de Whisper de OpenAI convertidos a ggml por el proyecto whisper.cpp; se descarga al elegirlo en Ajustes › Reuniones. |
| Whisper Large v3 Turbo (ggml-large-v3-turbo-q8_0.bin) | ggml q8_0 | modelo descargado | MIT | descarga | https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q8_0.bin | Pesos de Whisper de OpenAI convertidos a ggml por el proyecto whisper.cpp; se descarga al elegirlo en Ajustes › Reuniones. |
| Whisper Medium (ggml-medium-q8_0.bin) | ggml q8_0 | modelo descargado | MIT | descarga | https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-medium-q8_0.bin | Pesos de Whisper de OpenAI convertidos a ggml por el proyecto whisper.cpp; se descarga al elegirlo en Ajustes › Reuniones. |
| Whisper Small (ggml-small-q5_1.bin) | ggml q5_1 | modelo descargado | MIT | descarga | https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small-q5_1.bin | Pesos de Whisper de OpenAI convertidos a ggml por el proyecto whisper.cpp; se descarga al elegirlo en Ajustes › Reuniones. |
| Whisper Tiny (ggml-tiny.bin) | ggml | modelo descargado | MIT | descarga | https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.bin | Pesos de Whisper de OpenAI convertidos a ggml por el proyecto whisper.cpp; se descarga al elegirlo en Ajustes › Reuniones. |

## Solo para compilar (no se distribuyen)

| Binario | Crate | Versión | Licencia | Sistemas |
|---|---|---|---|---|
| folio | annotate-snippets | 0.11.5 | MIT OR Apache-2.0 | linux |
| folio | anstyle | 1.0.14 | MIT OR Apache-2.0 | linux |
| folio | autocfg | 1.5.1 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | bindgen | 0.72.1 | BSD-3-Clause | linux |
| folio | cc | 1.13.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | cexpr | 0.6.0 | Apache-2.0/MIT | linux |
| folio | cfg-expr | 0.20.11 | MIT OR Apache-2.0 | linux |
| folio | cfg_aliases | 0.2.2 | MIT | linux, macos, web |
| folio | clang-sys | 1.9.1 | Apache-2.0 | linux |
| folio | cmake | 0.1.58 | MIT OR Apache-2.0 | linux, macos, windows |
| folio | embed-resource | 3.0.12 | MIT | linux, macos, web, windows |
| folio | find-msvc-tools | 0.1.17 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | fs_extra | 1.3.0 | MIT | linux, macos, windows |
| folio | glob | 0.3.4 | MIT OR Apache-2.0 | linux |
| folio | jobserver | 0.1.35 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | minimal-lexical | 0.2.1 | MIT/Apache-2.0 | linux |
| folio | nom | 7.1.3 | MIT | linux |
| folio | openssl-src | 300.6.1+3.6.3 | MIT/Apache-2.0 | linux, macos, windows |
| folio | phf_codegen | 0.14.0 | MIT | linux, macos, web, windows |
| folio | pkg-config | 0.3.34 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | rustc_version | 0.4.1 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | shlex | 1.3.0 | MIT OR Apache-2.0 | linux |
| folio | shlex | 2.0.1 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | sqlcipher-src | 421.0.0+sqlcipher-4.21.0-sqlite-3.54.1-libtomcrypt-1.18.2 | MIT AND BSD-3-Clause AND blessing AND WTFPL | linux, macos, windows |
| folio | sqlcipher-src | 422.0.0+sqlcipher-4.22.0-sqlite-3.55.0-libtomcrypt-1.18.2 | MIT AND BSD-3-Clause AND blessing AND WTFPL | web |
| folio | string_cache_codegen | 0.11.2 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | system-deps | 7.0.8 | MIT OR Apache-2.0 | linux |
| folio | target-lexicon | 0.13.5 | Apache-2.0 WITH LLVM-exception | linux |
| folio | vcpkg | 0.2.15 | MIT/Apache-2.0 | linux, macos, web, windows |
| folio | version-compare | 0.2.1 | MIT | linux |
| folio | version_check | 0.9.5 | MIT/Apache-2.0 | linux, macos, web, windows |
| folio | vswhom | 0.1.0 | MIT | linux, macos, web, windows |
| folio | vswhom-sys | 0.1.3 | MIT | linux, macos, web, windows |
| folio | winreg | 0.56.0 | MIT | linux, macos, web, windows |
| folio-android | autocfg | 1.5.1 | Apache-2.0 OR MIT | android |
| folio-android | bindgen | 0.72.1 | BSD-3-Clause | android |
| folio-android | bzip2 | 0.4.4 | MIT/Apache-2.0 | android |
| folio-android | bzip2 | 0.6.1 | MIT OR Apache-2.0 | android |
| folio-android | bzip2-sys | 0.1.13+1.0.8 | MIT/Apache-2.0 | android |
| folio-android | cc | 1.13.0 | MIT OR Apache-2.0 | android |
| folio-android | cexpr | 0.6.0 | Apache-2.0/MIT | android |
| folio-android | clang-sys | 1.9.1 | Apache-2.0 | android |
| folio-android | cmake | 0.1.58 | MIT OR Apache-2.0 | android |
| folio-android | deflate64 | 0.1.12 | MIT | android |
| folio-android | find-msvc-tools | 0.1.17 | MIT OR Apache-2.0 | android |
| folio-android | fs_extra | 1.3.0 | MIT | android |
| folio-android | glob | 0.3.4 | MIT OR Apache-2.0 | android |
| folio-android | jobserver | 0.1.35 | MIT OR Apache-2.0 | android |
| folio-android | libbz2-rs-sys | 0.2.7 | bzip2-1.0.6 | android |
| folio-android | lzma-rust2 | 0.25.0 | Apache-2.0 | android |
| folio-android | minimal-lexical | 0.2.1 | MIT/Apache-2.0 | android |
| folio-android | nom | 7.1.3 | MIT | android |
| folio-android | openssl-src | 300.6.1+3.6.3 | MIT/Apache-2.0 | android |
| folio-android | phf_codegen | 0.14.0 | MIT | android |
| folio-android | pkg-config | 0.3.34 | MIT OR Apache-2.0 | android |
| folio-android | ppmd-rust | 1.5.2 | CC0-1.0 OR MIT-0 | android |
| folio-android | prettyplease | 0.2.37 | MIT OR Apache-2.0 | android |
| folio-android | ring | 0.17.14 | Apache-2.0 AND ISC | android |
| folio-android | rustc_version | 0.4.1 | MIT OR Apache-2.0 | android |
| folio-android | sha1 | 0.11.0 | MIT OR Apache-2.0 | android |
| folio-android | shlex | 1.3.0 | MIT OR Apache-2.0 | android |
| folio-android | shlex | 2.0.1 | MIT OR Apache-2.0 | android |
| folio-android | sqlcipher-src | 421.0.0+sqlcipher-4.21.0-sqlite-3.54.1-libtomcrypt-1.18.2 | MIT AND BSD-3-Clause AND blessing AND WTFPL | android |
| folio-android | string_cache_codegen | 0.11.2 | MIT OR Apache-2.0 | android |
| folio-android | ureq | 2.12.1 | MIT OR Apache-2.0 | android |
| folio-android | vcpkg | 0.2.15 | MIT/Apache-2.0 | android |
| folio-android | version_check | 0.9.5 | MIT/Apache-2.0 | android |
| folio-android | webpki-roots | 0.26.11 | CDLA-Permissive-2.0 | android |
| folio-android | zopfli | 0.8.4 | Apache-2.0 | android |
| folio-meeting-worker | annotate-snippets | 0.11.5 | MIT OR Apache-2.0 | linux |
| folio-meeting-worker | anstyle | 1.0.15 | MIT OR Apache-2.0 | linux |
| folio-meeting-worker | bindgen | 0.72.1 | BSD-3-Clause | linux, macos, windows |
| folio-meeting-worker | bzip2 | 0.4.4 | MIT/Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | bzip2 | 0.6.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | bzip2-sys | 0.1.13+1.0.8 | MIT/Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | cc | 1.13.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | cexpr | 0.6.0 | Apache-2.0/MIT | linux, macos, windows |
| folio-meeting-worker | cfg-expr | 0.20.11 | MIT OR Apache-2.0 | linux |
| folio-meeting-worker | clang-sys | 1.9.1 | Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | cmake | 0.1.58 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | deflate64 | 0.1.12 | MIT | linux, macos, windows |
| folio-meeting-worker | find-msvc-tools | 0.1.17 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | fs_extra | 1.3.0 | MIT | linux, macos, windows |
| folio-meeting-worker | glob | 0.3.4 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | itertools | 0.13.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | jobserver | 0.1.35 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | libbz2-rs-sys | 0.2.7 | bzip2-1.0.6 | linux, macos, windows |
| folio-meeting-worker | lzma-rust2 | 0.25.0 | Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | minimal-lexical | 0.2.1 | MIT/Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | nom | 7.1.3 | MIT | linux, macos, windows |
| folio-meeting-worker | pkg-config | 0.3.34 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | ppmd-rust | 1.5.2 | CC0-1.0 OR MIT-0 | linux, macos, windows |
| folio-meeting-worker | prettyplease | 0.2.37 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | ring | 0.17.14 | Apache-2.0 AND ISC | linux, macos, windows |
| folio-meeting-worker | sha1 | 0.11.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | shlex | 1.3.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | shlex | 2.0.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | system-deps | 7.0.8 | MIT OR Apache-2.0 | linux |
| folio-meeting-worker | target-lexicon | 0.13.5 | Apache-2.0 WITH LLVM-exception | linux |
| folio-meeting-worker | ureq | 2.12.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-meeting-worker | version-compare | 0.2.1 | MIT | linux |
| folio-meeting-worker | webpki-roots | 0.26.11 | CDLA-Permissive-2.0 | linux, macos, windows |
| folio-meeting-worker | zopfli | 0.8.4 | Apache-2.0 | linux, macos, windows |

## Solo para pruebas o herramientas (no se distribuyen)

| Binario | Crate | Versión | Licencia | Sistemas |
|---|---|---|---|---|
| folio | aes-kw | 0.3.1 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | anstyle | 1.0.14 | MIT OR Apache-2.0 | macos, web, windows |
| folio | askama | 0.16.1 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | askama_derive | 0.16.1 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | askama_macros | 0.16.1 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | askama_parser | 0.16.1 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | asn1-rs | 0.7.2 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | asn1-rs-derive | 0.6.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | asn1-rs-impl | 0.2.0 | MIT/Apache-2.0 | linux, macos, web, windows |
| folio | axum | 0.8.9 | MIT | linux, macos, web, windows |
| folio | axum-core | 0.5.6 | MIT | linux, macos, web, windows |
| folio | base16ct | 1.0.0 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | base64 | 0.21.7 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | basic-toml | 0.1.10 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | clap | 4.6.10 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | clap_builder | 4.6.10 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | clap_derive | 4.6.9 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | clap_lex | 1.1.2 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | cmake | 0.1.58 | MIT OR Apache-2.0 | web |
| folio | coset | 0.4.2 | Apache-2.0 | linux, macos, web, windows |
| folio | crypto-bigint | 0.7.12 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | crypto-glue | 0.2.3 | MPL-2.0 | linux, macos, web, windows |
| folio | crypto-primes | 0.7.2 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | cts | 0.7.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | darling | 0.24.1 | MIT | linux, macos, web, windows |
| folio | darling_core | 0.24.1 | MIT | linux, macos, web, windows |
| folio | darling_macro | 0.24.1 | MIT | linux, macos, web, windows |
| folio | der | 0.8.3 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | der-parser | 10.0.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | der_derive | 0.8.0 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | ecdsa | 0.17.1 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | elliptic-curve | 0.14.3 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | email-encoding | 0.4.4 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | email_address | 0.2.10 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | ff | 0.14.0 | MIT/Apache-2.0 | linux, macos, web, windows |
| folio | fs_extra | 1.3.0 | MIT | web |
| folio | glob | 0.3.4 | MIT OR Apache-2.0 | macos, web, windows |
| folio | goblin | 0.8.2 | MIT | linux, macos, web, windows |
| folio | group | 0.14.0 | MIT/Apache-2.0 | linux, macos, web, windows |
| folio | http-body-util | 0.1.5 | MIT | linux, macos, web, windows |
| folio | hyper | 1.13.1 | MIT | linux, macos, web, windows |
| folio | hyper-util | 0.1.22 | MIT | linux, macos, web, windows |
| folio | instant-acme | 0.8.6 | Apache-2.0 | linux, macos, web, windows |
| folio | kbkdf | 0.1.0-rc.1 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | keccak | 0.2.2 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | lettre | 0.11.26 | MIT | linux, macos, web, windows |
| folio | matchit | 0.8.4 | MIT AND BSD-3-Clause | linux, macos, web, windows |
| folio | md5 | 0.8.1 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | memory-stats | 1.2.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | mime | 0.3.18 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | minimal-lexical | 0.2.1 | MIT/Apache-2.0 | macos, web, windows |
| folio | ml-dsa | 0.1.3 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | module-lattice | 0.2.7 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | nom | 7.1.3 | MIT | macos, web, windows |
| folio | openssl-src | 300.6.1+3.6.3 | MIT/Apache-2.0 | web |
| folio | p256 | 0.14.0 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | p384 | 0.14.0 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | p521 | 0.14.1 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | passkey-authenticator | 0.6.1 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | passkey-client | 0.6.1 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | passkey-crypto | 0.1.2 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | passkey-types | 0.6.1 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | pem | 4.0.1 | MIT | linux, macos, web, windows |
| folio | pem-rfc7468 | 1.0.0 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | pkcs1 | 0.8.0 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | pkcs5 | 0.8.1 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | pkcs8 | 0.11.0 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | plain | 0.2.3 | MIT/Apache-2.0 | linux, macos, web, windows |
| folio | primefield | 0.14.0 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | primeorder | 0.14.0 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | proptest | 1.12.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | public-suffix | 0.2.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | quick-error | 1.2.3 | MIT/Apache-2.0 | linux, macos, web, windows |
| folio | quoted_printable | 0.5.2 | 0BSD | linux, macos, web, windows |
| folio | rand_chacha | 0.10.1 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | rand_xorshift | 0.5.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | rcgen | 0.14.12 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | rfc6979 | 0.6.0 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | ring | 0.17.14 | Apache-2.0 AND ISC | linux, macos, web, windows |
| folio | rsa | 0.10.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | rusticata-macros | 4.1.0 | MIT/Apache-2.0 | linux, macos, web, windows |
| folio | rusty-fork | 0.3.1 | MIT/Apache-2.0 | linux, macos, web, windows |
| folio | salsa20 | 0.11.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | scroll | 0.12.0 | MIT | linux, macos, web, windows |
| folio | scroll_derive | 0.12.1 | MIT | linux, macos, web, windows |
| folio | scrypt | 0.12.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | sec1 | 0.8.1 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | serde_cbor_2 | 0.13.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | serde_path_to_error | 0.1.20 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | serde_with | 3.25.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | serde_with_macros | 3.25.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | sha1 | 0.11.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | shake | 0.1.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | smawk | 0.3.3 | MIT | linux, macos, web, windows |
| folio | spki | 0.8.1 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | sponge-cursor | 0.1.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | sqlcipher-src | 421.0.0+sqlcipher-4.21.0-sqlite-3.54.1-libtomcrypt-1.18.2 | MIT AND BSD-3-Clause AND blessing AND WTFPL | web |
| folio | strum | 0.27.2 | MIT | linux, macos, web, windows |
| folio | strum_macros | 0.27.2 | MIT | linux, macos, web, windows |
| folio | sync_wrapper | 1.0.3 | Apache-2.0 | linux, macos, web, windows |
| folio | synstructure | 0.13.2 | MIT | linux, macos, web, windows |
| folio | target-lexicon | 0.13.5 | Apache-2.0 WITH LLVM-exception | macos, web, windows |
| folio | termcolor | 1.4.1 | Unlicense OR MIT | linux, macos, web, windows |
| folio | textwrap | 0.16.4 | MIT | linux, macos, web, windows |
| folio | tokio-tungstenite | 0.29.0 | MIT | linux, macos, web, windows |
| folio | tower | 0.5.3 | MIT | linux, macos, web, windows |
| folio | tower-layer | 0.3.3 | MIT | linux, macos, web, windows |
| folio | tower-service | 0.3.3 | MIT | linux, macos, web, windows |
| folio | tungstenite | 0.29.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | unarray | 0.1.4 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio | uniffi_bindgen | 0.33.0 | MPL-2.0 | linux, macos, web, windows |
| folio | uniffi_parse_rs | 0.33.0 | MPL-2.0 | linux, macos, web, windows |
| folio | uniffi_udl | 0.33.0 | MPL-2.0 | linux, macos, web, windows |
| folio | wait-timeout | 0.2.1 | MIT/Apache-2.0 | linux, macos, web, windows |
| folio | wasm_thread | 0.3.3 | Apache-2.0 OR MIT | web |
| folio | webauthn-attestation-ca | 0.6.3 | MPL-2.0 | linux, macos, web, windows |
| folio | webauthn-rs | 0.6.3 | MPL-2.0 | linux, macos, web, windows |
| folio | webauthn-rs-core | 0.6.3 | MPL-2.0 | linux, macos, web, windows |
| folio | webauthn-rs-proto | 0.6.3 | MPL-2.0 | linux, macos, web, windows |
| folio | weedle2 | 5.0.0 | MIT | linux, macos, web, windows |
| folio | winapi-util | 0.1.11 | Unlicense OR MIT | windows |
| folio | windows-sys | 0.52.0 | MIT OR Apache-2.0 | windows |
| folio | wnaf | 0.14.1 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | x509-cert | 0.3.2 | Apache-2.0 OR MIT | linux, macos, web, windows |
| folio | yasna | 0.6.0 | MIT OR Apache-2.0 | linux, macos, web, windows |
| folio-android | aes-kw | 0.3.1 | MIT OR Apache-2.0 | android |
| folio-android | anstyle | 1.0.14 | MIT OR Apache-2.0 | android |
| folio-android | askama | 0.16.1 | MIT OR Apache-2.0 | android |
| folio-android | askama_derive | 0.16.1 | MIT OR Apache-2.0 | android |
| folio-android | askama_macros | 0.16.1 | MIT OR Apache-2.0 | android |
| folio-android | askama_parser | 0.16.1 | MIT OR Apache-2.0 | android |
| folio-android | asn1-rs | 0.7.2 | MIT OR Apache-2.0 | android |
| folio-android | asn1-rs-derive | 0.6.0 | MIT OR Apache-2.0 | android |
| folio-android | asn1-rs-impl | 0.2.0 | MIT/Apache-2.0 | android |
| folio-android | axum | 0.8.9 | MIT | android |
| folio-android | axum-core | 0.5.6 | MIT | android |
| folio-android | base16ct | 1.0.0 | Apache-2.0 OR MIT | android |
| folio-android | base64 | 0.21.7 | MIT OR Apache-2.0 | android |
| folio-android | basic-toml | 0.1.10 | MIT OR Apache-2.0 | android |
| folio-android | clap | 4.6.10 | MIT OR Apache-2.0 | android |
| folio-android | clap_builder | 4.6.10 | MIT OR Apache-2.0 | android |
| folio-android | clap_derive | 4.6.9 | MIT OR Apache-2.0 | android |
| folio-android | clap_lex | 1.1.2 | MIT OR Apache-2.0 | android |
| folio-android | coset | 0.4.2 | Apache-2.0 | android |
| folio-android | crypto-bigint | 0.7.12 | Apache-2.0 OR MIT | android |
| folio-android | crypto-glue | 0.2.3 | MPL-2.0 | android |
| folio-android | crypto-primes | 0.7.2 | Apache-2.0 OR MIT | android |
| folio-android | cts | 0.7.0 | MIT OR Apache-2.0 | android |
| folio-android | darling | 0.24.1 | MIT | android |
| folio-android | darling_core | 0.24.1 | MIT | android |
| folio-android | darling_macro | 0.24.1 | MIT | android |
| folio-android | der | 0.8.3 | Apache-2.0 OR MIT | android |
| folio-android | der-parser | 10.0.0 | MIT OR Apache-2.0 | android |
| folio-android | der_derive | 0.8.0 | Apache-2.0 OR MIT | android |
| folio-android | ecdsa | 0.17.1 | Apache-2.0 OR MIT | android |
| folio-android | elliptic-curve | 0.14.3 | Apache-2.0 OR MIT | android |
| folio-android | email-encoding | 0.4.4 | MIT OR Apache-2.0 | android |
| folio-android | email_address | 0.2.10 | MIT OR Apache-2.0 | android |
| folio-android | embed-resource | 3.0.12 | MIT | android |
| folio-android | ff | 0.14.0 | MIT/Apache-2.0 | android |
| folio-android | goblin | 0.8.2 | MIT | android |
| folio-android | group | 0.14.0 | MIT/Apache-2.0 | android |
| folio-android | http-body-util | 0.1.5 | MIT | android |
| folio-android | hyper | 1.13.1 | MIT | android |
| folio-android | hyper-util | 0.1.22 | MIT | android |
| folio-android | instant-acme | 0.8.6 | Apache-2.0 | android |
| folio-android | kbkdf | 0.1.0-rc.1 | MIT OR Apache-2.0 | android |
| folio-android | keccak | 0.2.2 | Apache-2.0 OR MIT | android |
| folio-android | lettre | 0.11.26 | MIT | android |
| folio-android | matchit | 0.8.4 | MIT AND BSD-3-Clause | android |
| folio-android | md5 | 0.8.1 | Apache-2.0 OR MIT | android |
| folio-android | memory-stats | 1.2.0 | MIT OR Apache-2.0 | android |
| folio-android | mime | 0.3.18 | MIT OR Apache-2.0 | android |
| folio-android | ml-dsa | 0.1.3 | Apache-2.0 OR MIT | android |
| folio-android | module-lattice | 0.2.7 | Apache-2.0 OR MIT | android |
| folio-android | p256 | 0.14.0 | Apache-2.0 OR MIT | android |
| folio-android | p384 | 0.14.0 | Apache-2.0 OR MIT | android |
| folio-android | p521 | 0.14.1 | Apache-2.0 OR MIT | android |
| folio-android | passkey-authenticator | 0.6.1 | MIT OR Apache-2.0 | android |
| folio-android | passkey-client | 0.6.1 | MIT OR Apache-2.0 | android |
| folio-android | passkey-crypto | 0.1.2 | MIT OR Apache-2.0 | android |
| folio-android | passkey-types | 0.6.1 | MIT OR Apache-2.0 | android |
| folio-android | pem | 4.0.1 | MIT | android |
| folio-android | pem-rfc7468 | 1.0.0 | Apache-2.0 OR MIT | android |
| folio-android | pkcs1 | 0.8.0 | Apache-2.0 OR MIT | android |
| folio-android | pkcs5 | 0.8.1 | Apache-2.0 OR MIT | android |
| folio-android | pkcs8 | 0.11.0 | Apache-2.0 OR MIT | android |
| folio-android | plain | 0.2.3 | MIT/Apache-2.0 | android |
| folio-android | primefield | 0.14.0 | Apache-2.0 OR MIT | android |
| folio-android | primeorder | 0.14.0 | Apache-2.0 OR MIT | android |
| folio-android | proptest | 1.12.0 | MIT OR Apache-2.0 | android |
| folio-android | public-suffix | 0.2.0 | MIT OR Apache-2.0 | android |
| folio-android | quick-error | 1.2.3 | MIT/Apache-2.0 | android |
| folio-android | quoted_printable | 0.5.2 | 0BSD | android |
| folio-android | rand_chacha | 0.10.1 | MIT OR Apache-2.0 | android |
| folio-android | rand_xorshift | 0.5.0 | MIT OR Apache-2.0 | android |
| folio-android | rcgen | 0.14.12 | MIT OR Apache-2.0 | android |
| folio-android | rfc6979 | 0.6.0 | Apache-2.0 OR MIT | android |
| folio-android | rsa | 0.10.0 | MIT OR Apache-2.0 | android |
| folio-android | rusticata-macros | 4.1.0 | MIT/Apache-2.0 | android |
| folio-android | rusty-fork | 0.3.1 | MIT/Apache-2.0 | android |
| folio-android | salsa20 | 0.11.0 | MIT OR Apache-2.0 | android |
| folio-android | scroll | 0.12.0 | MIT | android |
| folio-android | scroll_derive | 0.12.1 | MIT | android |
| folio-android | scrypt | 0.12.0 | MIT OR Apache-2.0 | android |
| folio-android | sec1 | 0.8.1 | Apache-2.0 OR MIT | android |
| folio-android | serde_cbor_2 | 0.13.0 | MIT OR Apache-2.0 | android |
| folio-android | serde_path_to_error | 0.1.20 | MIT OR Apache-2.0 | android |
| folio-android | serde_with | 3.25.0 | MIT OR Apache-2.0 | android |
| folio-android | serde_with_macros | 3.25.0 | MIT OR Apache-2.0 | android |
| folio-android | shake | 0.1.0 | MIT OR Apache-2.0 | android |
| folio-android | smawk | 0.3.3 | MIT | android |
| folio-android | spki | 0.8.1 | Apache-2.0 OR MIT | android |
| folio-android | sponge-cursor | 0.1.0 | MIT OR Apache-2.0 | android |
| folio-android | strum | 0.27.2 | MIT | android |
| folio-android | strum_macros | 0.27.2 | MIT | android |
| folio-android | sync_wrapper | 1.0.3 | Apache-2.0 | android |
| folio-android | synstructure | 0.13.2 | MIT | android |
| folio-android | target-lexicon | 0.13.5 | Apache-2.0 WITH LLVM-exception | android |
| folio-android | termcolor | 1.4.1 | Unlicense OR MIT | android |
| folio-android | textwrap | 0.16.4 | MIT | android |
| folio-android | tokio-tungstenite | 0.29.0 | MIT | android |
| folio-android | tower | 0.5.3 | MIT | android |
| folio-android | tower-layer | 0.3.3 | MIT | android |
| folio-android | tower-service | 0.3.3 | MIT | android |
| folio-android | tungstenite | 0.29.0 | MIT OR Apache-2.0 | android |
| folio-android | unarray | 0.1.4 | MIT OR Apache-2.0 | android |
| folio-android | uniffi_bindgen | 0.33.0 | MPL-2.0 | android |
| folio-android | uniffi_parse_rs | 0.33.0 | MPL-2.0 | android |
| folio-android | uniffi_udl | 0.33.0 | MPL-2.0 | android |
| folio-android | vswhom | 0.1.0 | MIT | android |
| folio-android | vswhom-sys | 0.1.3 | MIT | android |
| folio-android | wait-timeout | 0.2.1 | MIT/Apache-2.0 | android |
| folio-android | webauthn-attestation-ca | 0.6.3 | MPL-2.0 | android |
| folio-android | webauthn-rs | 0.6.3 | MPL-2.0 | android |
| folio-android | webauthn-rs-core | 0.6.3 | MPL-2.0 | android |
| folio-android | webauthn-rs-proto | 0.6.3 | MPL-2.0 | android |
| folio-android | weedle2 | 5.0.0 | MIT | android |
| folio-android | winreg | 0.56.0 | MIT | android |
| folio-android | wnaf | 0.14.1 | Apache-2.0 OR MIT | android |
| folio-android | x509-cert | 0.3.2 | Apache-2.0 OR MIT | android |
| folio-android | yasna | 0.6.0 | MIT OR Apache-2.0 | android |
| folio-llm-worker | aes-kw | 0.3.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | annotate-snippets | 0.11.5 | MIT OR Apache-2.0 | linux |
| folio-llm-worker | anstyle | 1.0.14 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | askama | 0.16.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | askama_derive | 0.16.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | askama_macros | 0.16.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | askama_parser | 0.16.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | asn1-rs | 0.7.2 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | asn1-rs-derive | 0.6.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | asn1-rs-impl | 0.2.0 | MIT/Apache-2.0 | linux, macos, windows |
| folio-llm-worker | autocfg | 1.5.1 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | axum | 0.8.9 | MIT | linux, macos, windows |
| folio-llm-worker | axum-core | 0.5.6 | MIT | linux, macos, windows |
| folio-llm-worker | base16ct | 1.0.0 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | base64 | 0.21.7 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | basic-toml | 0.1.10 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | bindgen | 0.72.1 | BSD-3-Clause | linux |
| folio-llm-worker | cc | 1.13.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | cexpr | 0.6.0 | Apache-2.0/MIT | linux |
| folio-llm-worker | cfg-expr | 0.20.11 | MIT OR Apache-2.0 | linux |
| folio-llm-worker | cfg_aliases | 0.2.2 | MIT | linux, macos |
| folio-llm-worker | clang-sys | 1.9.1 | Apache-2.0 | linux |
| folio-llm-worker | clap | 4.6.10 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | clap_builder | 4.6.10 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | clap_derive | 4.6.9 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | clap_lex | 1.1.2 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | cmake | 0.1.58 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | coset | 0.4.2 | Apache-2.0 | linux, macos, windows |
| folio-llm-worker | crypto-bigint | 0.7.12 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | crypto-glue | 0.2.3 | MPL-2.0 | linux, macos, windows |
| folio-llm-worker | crypto-primes | 0.7.2 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | cts | 0.7.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | darling | 0.24.1 | MIT | linux, macos, windows |
| folio-llm-worker | darling_core | 0.24.1 | MIT | linux, macos, windows |
| folio-llm-worker | darling_macro | 0.24.1 | MIT | linux, macos, windows |
| folio-llm-worker | der | 0.8.3 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | der-parser | 10.0.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | der_derive | 0.8.0 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | ecdsa | 0.17.1 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | elliptic-curve | 0.14.3 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | email-encoding | 0.4.4 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | email_address | 0.2.10 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | embed-resource | 3.0.12 | MIT | linux, macos, windows |
| folio-llm-worker | ff | 0.14.0 | MIT/Apache-2.0 | linux, macos, windows |
| folio-llm-worker | find-msvc-tools | 0.1.17 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | fs_extra | 1.3.0 | MIT | linux, macos, windows |
| folio-llm-worker | glob | 0.3.4 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | goblin | 0.8.2 | MIT | linux, macos, windows |
| folio-llm-worker | group | 0.14.0 | MIT/Apache-2.0 | linux, macos, windows |
| folio-llm-worker | http-body-util | 0.1.5 | MIT | linux, macos, windows |
| folio-llm-worker | hyper | 1.13.1 | MIT | linux, macos, windows |
| folio-llm-worker | hyper-util | 0.1.22 | MIT | linux, macos, windows |
| folio-llm-worker | instant-acme | 0.8.6 | Apache-2.0 | linux, macos, windows |
| folio-llm-worker | jobserver | 0.1.35 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | kbkdf | 0.1.0-rc.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | keccak | 0.2.2 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | lettre | 0.11.26 | MIT | linux, macos, windows |
| folio-llm-worker | matchit | 0.8.4 | MIT AND BSD-3-Clause | linux, macos, windows |
| folio-llm-worker | md5 | 0.8.1 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | memory-stats | 1.2.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | mime | 0.3.18 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | minimal-lexical | 0.2.1 | MIT/Apache-2.0 | linux, macos, windows |
| folio-llm-worker | ml-dsa | 0.1.3 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | module-lattice | 0.2.7 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | nom | 7.1.3 | MIT | linux, macos, windows |
| folio-llm-worker | openssl-src | 300.6.1+3.6.3 | MIT/Apache-2.0 | linux, macos, windows |
| folio-llm-worker | p256 | 0.14.0 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | p384 | 0.14.0 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | p521 | 0.14.1 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | passkey-authenticator | 0.6.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | passkey-client | 0.6.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | passkey-crypto | 0.1.2 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | passkey-types | 0.6.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | pem | 4.0.1 | MIT | linux, macos, windows |
| folio-llm-worker | pem-rfc7468 | 1.0.0 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | phf_codegen | 0.14.0 | MIT | linux, macos, windows |
| folio-llm-worker | pkcs1 | 0.8.0 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | pkcs5 | 0.8.1 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | pkcs8 | 0.11.0 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | pkg-config | 0.3.34 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | plain | 0.2.3 | MIT/Apache-2.0 | linux, macos, windows |
| folio-llm-worker | primefield | 0.14.0 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | primeorder | 0.14.0 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | proptest | 1.12.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | public-suffix | 0.2.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | quick-error | 1.2.3 | MIT/Apache-2.0 | linux, macos, windows |
| folio-llm-worker | quoted_printable | 0.5.2 | 0BSD | linux, macos, windows |
| folio-llm-worker | rand_chacha | 0.10.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | rand_xorshift | 0.5.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | rcgen | 0.14.12 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | rfc6979 | 0.6.0 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | ring | 0.17.14 | Apache-2.0 AND ISC | linux, macos, windows |
| folio-llm-worker | rsa | 0.10.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | rustc_version | 0.4.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | rusticata-macros | 4.1.0 | MIT/Apache-2.0 | linux, macos, windows |
| folio-llm-worker | rusty-fork | 0.3.1 | MIT/Apache-2.0 | linux, macos, windows |
| folio-llm-worker | salsa20 | 0.11.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | scroll | 0.12.0 | MIT | linux, macos, windows |
| folio-llm-worker | scroll_derive | 0.12.1 | MIT | linux, macos, windows |
| folio-llm-worker | scrypt | 0.12.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | sec1 | 0.8.1 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | serde_cbor_2 | 0.13.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | serde_path_to_error | 0.1.20 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | serde_with | 3.25.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | serde_with_macros | 3.25.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | sha1 | 0.11.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | shake | 0.1.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | shlex | 1.3.0 | MIT OR Apache-2.0 | linux |
| folio-llm-worker | shlex | 2.0.1 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | smawk | 0.3.3 | MIT | linux, macos, windows |
| folio-llm-worker | spki | 0.8.1 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | sponge-cursor | 0.1.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | sqlcipher-src | 421.0.0+sqlcipher-4.21.0-sqlite-3.54.1-libtomcrypt-1.18.2 | MIT AND BSD-3-Clause AND blessing AND WTFPL | linux, macos, windows |
| folio-llm-worker | string_cache_codegen | 0.11.2 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | strum | 0.27.2 | MIT | linux, macos, windows |
| folio-llm-worker | strum_macros | 0.27.2 | MIT | linux, macos, windows |
| folio-llm-worker | sync_wrapper | 1.0.3 | Apache-2.0 | linux, macos, windows |
| folio-llm-worker | synstructure | 0.13.2 | MIT | linux, macos, windows |
| folio-llm-worker | system-deps | 7.0.8 | MIT OR Apache-2.0 | linux |
| folio-llm-worker | target-lexicon | 0.13.5 | Apache-2.0 WITH LLVM-exception | linux, macos, windows |
| folio-llm-worker | termcolor | 1.4.1 | Unlicense OR MIT | linux, macos, windows |
| folio-llm-worker | textwrap | 0.16.4 | MIT | linux, macos, windows |
| folio-llm-worker | tokio-tungstenite | 0.29.0 | MIT | linux, macos, windows |
| folio-llm-worker | tower | 0.5.3 | MIT | linux, macos, windows |
| folio-llm-worker | tower-layer | 0.3.3 | MIT | linux, macos, windows |
| folio-llm-worker | tower-service | 0.3.3 | MIT | linux, macos, windows |
| folio-llm-worker | tungstenite | 0.29.0 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | unarray | 0.1.4 | MIT OR Apache-2.0 | linux, macos, windows |
| folio-llm-worker | uniffi_bindgen | 0.33.0 | MPL-2.0 | linux, macos, windows |
| folio-llm-worker | uniffi_parse_rs | 0.33.0 | MPL-2.0 | linux, macos, windows |
| folio-llm-worker | uniffi_udl | 0.33.0 | MPL-2.0 | linux, macos, windows |
| folio-llm-worker | vcpkg | 0.2.15 | MIT/Apache-2.0 | linux, macos, windows |
| folio-llm-worker | version-compare | 0.2.1 | MIT | linux |
| folio-llm-worker | version_check | 0.9.5 | MIT/Apache-2.0 | linux, macos, windows |
| folio-llm-worker | vswhom | 0.1.0 | MIT | linux, macos, windows |
| folio-llm-worker | vswhom-sys | 0.1.3 | MIT | linux, macos, windows |
| folio-llm-worker | wait-timeout | 0.2.1 | MIT/Apache-2.0 | linux, macos, windows |
| folio-llm-worker | webauthn-attestation-ca | 0.6.3 | MPL-2.0 | linux, macos, windows |
| folio-llm-worker | webauthn-rs | 0.6.3 | MPL-2.0 | linux, macos, windows |
| folio-llm-worker | webauthn-rs-core | 0.6.3 | MPL-2.0 | linux, macos, windows |
| folio-llm-worker | webauthn-rs-proto | 0.6.3 | MPL-2.0 | linux, macos, windows |
| folio-llm-worker | weedle2 | 5.0.0 | MIT | linux, macos, windows |
| folio-llm-worker | winapi-util | 0.1.11 | Unlicense OR MIT | windows |
| folio-llm-worker | windows-sys | 0.52.0 | MIT OR Apache-2.0 | windows |
| folio-llm-worker | winreg | 0.56.0 | MIT | linux, macos, windows |
| folio-llm-worker | wnaf | 0.14.1 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | x509-cert | 0.3.2 | Apache-2.0 OR MIT | linux, macos, windows |
| folio-llm-worker | yasna | 0.6.0 | MIT OR Apache-2.0 | linux, macos, windows |

## Dependencias opcionales que no se compilan

cargo-about las ve (y comprueba su licencia), pero ninguna función activa las compila en estos sistemas.

| Binario | Crate | Versión |
|---|---|---|
| folio | android_system_properties | 0.1.7 |
| folio | clipboard-win | 5.5.0 |
| folio | combine | 4.6.10 |
| folio | dwrote | 0.11.5 |
| folio | error-code | 3.4.0 |
| folio | glutin_wgl_sys | 0.6.1 |
| folio | jni | 0.22.4 |
| folio | jni-macros | 0.22.4 |
| folio | jni-sys | 0.3.1 |
| folio | jni-sys | 0.4.1 |
| folio | jni-sys-macros | 0.4.1 |
| folio | memoffset | 0.9.1 |
| folio | ndk | 0.9.0 |
| folio | ndk-context | 0.1.1 |
| folio | ndk-sys | 0.6.0+11769913 |
| folio | num-derive | 0.4.2 |
| folio | num_enum | 0.7.6 |
| folio | num_enum_derive | 0.7.6 |
| folio | range-alloc | 0.1.5 |
| folio | raw-window-metal | 1.1.0 |
| folio | rustls-platform-verifier-android | 0.2.0 |
| folio | schannel | 0.1.31 |
| folio | simd_cesu8 | 1.2.1 |
| folio | tauri-winrt-notification | 0.8.1 |
| folio | uds_windows | 1.2.1 |
| folio | wasm_thread | 0.3.3 |
| folio | webpki-root-certs | 1.0.12 |
| folio | wgpu-core-deps-apple | 31.0.1 |
| folio | wgpu-core-deps-windows | 31.0.1 |
| folio | winapi-util | 0.1.11 |
| folio | windows-version | 0.1.7 |
| folio | windows_x86_64_gnu | 0.52.6 |
| folio | wio | 0.2.2 |
| folio-android | alsa | 0.11.0 |
| folio-android | alsa-sys | 0.4.0 |
| folio-android | apple-native-keyring-store | 1.0.3 |
| folio-android | async-broadcast | 0.7.2 |
| folio-android | async-channel | 2.5.0 |
| folio-android | async-executor | 1.14.1 |
| folio-android | async-io | 2.6.0 |
| folio-android | async-lock | 3.5.0 |
| folio-android | async-process | 2.6.0 |
| folio-android | async-recursion | 1.2.0 |
| folio-android | async-signal | 0.2.15 |
| folio-android | async-task | 4.8.0 |
| folio-android | atomic-waker | 1.1.2 |
| folio-android | block2 | 0.6.2 |
| folio-android | blocking | 1.7.0 |
| folio-android | bumpalo | 3.20.4 |
| folio-android | combine | 4.6.10 |
| folio-android | concurrent-queue | 2.5.0 |
| folio-android | cookie-factory | 0.3.3 |
| folio-android | core-foundation | 0.10.1 |
| folio-android | core-foundation-sys | 0.8.7 |
| folio-android | core_detect | 1.0.0 |
| folio-android | coreaudio-rs | 0.14.2 |
| folio-android | cpal | 0.18.2 |
| folio-android | crossbeam-utils | 0.8.23 |
| folio-android | curve25519-dalek-derive | 0.1.1 |
| folio-android | dasp_sample | 0.11.0 |
| folio-android | dispatch2 | 0.3.1 |
| folio-android | endi | 1.1.1 |
| folio-android | event-listener | 5.4.2 |
| folio-android | event-listener-strategy | 0.5.4 |
| folio-android | fontconfig-parser | 0.5.9 |
| folio-android | futures-io | 0.3.34 |
| folio-android | futures-lite | 2.7.0 |
| folio-android | futures-macro | 0.3.34 |
| folio-android | hex | 0.4.3 |
| folio-android | jni | 0.22.4 |
| folio-android | jni-macros | 0.22.4 |
| folio-android | jni-sys | 0.3.1 |
| folio-android | jni-sys | 0.4.1 |
| folio-android | jni-sys-macros | 0.4.1 |
| folio-android | js-sys | 0.3.107 |
| folio-android | libspa | 0.10.1 |
| folio-android | libspa-sys | 0.10.1 |
| folio-android | mach2 | 0.6.0 |
| folio-android | memoffset | 0.9.1 |
| folio-android | ndk | 0.9.0 |
| folio-android | ndk-context | 0.1.1 |
| folio-android | ndk-sys | 0.6.0+11769913 |
| folio-android | nix | 0.32.0 |
| folio-android | num-derive | 0.4.2 |
| folio-android | num_enum | 0.7.6 |
| folio-android | num_enum_derive | 0.7.6 |
| folio-android | objc2 | 0.6.5 |
| folio-android | objc2-audio-toolbox | 0.3.2 |
| folio-android | objc2-core-audio | 0.3.2 |
| folio-android | objc2-core-audio-types | 0.3.2 |
| folio-android | objc2-core-foundation | 0.3.2 |
| folio-android | objc2-encode | 4.1.0 |
| folio-android | objc2-foundation | 0.3.2 |
| folio-android | openssl-probe | 0.2.2 |
| folio-android | ordered-stream | 0.2.0 |
| folio-android | parking | 2.2.1 |
| folio-android | piper | 0.2.5 |
| folio-android | pipewire | 0.10.1 |
| folio-android | pipewire-sys | 0.10.1 |
| folio-android | polling | 3.12.0 |
| folio-android | proc-macro-crate | 3.5.0 |
| folio-android | rsqlite-vfs | 0.2.0 |
| folio-android | rustls-native-certs | 0.8.5 |
| folio-android | rustls-platform-verifier | 0.7.1 |
| folio-android | rustls-platform-verifier-android | 0.2.0 |
| folio-android | rustversion | 1.0.23 |
| folio-android | schannel | 0.1.31 |
| folio-android | secret-service | 5.2.0 |
| folio-android | security-framework | 3.7.0 |
| folio-android | security-framework-sys | 2.17.0 |
| folio-android | serde_repr | 0.1.21 |
| folio-android | signal-hook-registry | 1.4.9 |
| folio-android | simd_cesu8 | 1.2.1 |
| folio-android | spin | 0.9.9 |
| folio-android | sqlite-wasm-rs | 0.7.1 |
| folio-android | toml_edit | 0.25.21+spec-1.1.0 |
| folio-android | uds_windows | 1.2.1 |
| folio-android | wasm-bindgen | 0.2.130 |
| folio-android | wasm-bindgen-futures | 0.4.80 |
| folio-android | wasm-bindgen-macro | 0.2.130 |
| folio-android | wasm-bindgen-macro-support | 0.2.130 |
| folio-android | wasm-bindgen-shared | 0.2.130 |
| folio-android | web-sys | 0.3.107 |
| folio-android | webpki-root-certs | 1.0.12 |
| folio-android | winapi | 0.3.9 |
| folio-android | windows | 0.62.2 |
| folio-android | windows-collections | 0.3.2 |
| folio-android | windows-core | 0.62.2 |
| folio-android | windows-future | 0.3.2 |
| folio-android | windows-implement | 0.60.2 |
| folio-android | windows-interface | 0.59.3 |
| folio-android | windows-link | 0.101.0 |
| folio-android | windows-native-keyring-store | 1.1.0 |
| folio-android | windows-numerics | 0.3.1 |
| folio-android | windows-result | 0.4.1 |
| folio-android | windows-strings | 0.5.1 |
| folio-android | windows-sys | 0.101.0 |
| folio-android | windows-threading | 0.2.1 |
| folio-android | zbus | 5.19.0 |
| folio-android | zbus-secret-service-keyring-store | 1.0.1 |
| folio-android | zbus_macros | 5.19.0 |
| folio-android | zbus_names | 4.3.5 |
| folio-android | zcheapstr | 1.4.0 |
| folio-android | zvariant | 5.15.1 |
| folio-android | zvariant_derive | 5.15.1 |
| folio-android | zvariant_utils | 4.2.0 |
| folio-meeting-worker | bumpalo | 3.20.4 |
| folio-meeting-worker | combine | 4.6.10 |
| folio-meeting-worker | errno | 0.3.15 |
| folio-meeting-worker | futures-core | 0.3.34 |
| folio-meeting-worker | futures-task | 0.3.34 |
| folio-meeting-worker | futures-util | 0.3.34 |
| folio-meeting-worker | jni | 0.22.4 |
| folio-meeting-worker | jni-macros | 0.22.4 |
| folio-meeting-worker | jni-sys | 0.3.1 |
| folio-meeting-worker | jni-sys | 0.4.1 |
| folio-meeting-worker | jni-sys-macros | 0.4.1 |
| folio-meeting-worker | js-sys | 0.3.107 |
| folio-meeting-worker | ndk | 0.9.0 |
| folio-meeting-worker | ndk-context | 0.1.1 |
| folio-meeting-worker | ndk-sys | 0.6.0+11769913 |
| folio-meeting-worker | num-derive | 0.4.2 |
| folio-meeting-worker | num-traits | 0.2.19 |
| folio-meeting-worker | num_enum | 0.7.6 |
| folio-meeting-worker | num_enum_derive | 0.7.6 |
| folio-meeting-worker | pin-project-lite | 0.2.19 |
| folio-meeting-worker | proc-macro-crate | 3.5.0 |
| folio-meeting-worker | rustversion | 1.0.23 |
| folio-meeting-worker | simd_cesu8 | 1.2.1 |
| folio-meeting-worker | simdutf8 | 0.1.5 |
| folio-meeting-worker | slab | 0.4.12 |
| folio-meeting-worker | thiserror | 1.0.69 |
| folio-meeting-worker | thiserror-impl | 1.0.69 |
| folio-meeting-worker | toml_datetime | 1.1.3+spec-1.1.0 |
| folio-meeting-worker | toml_edit | 0.25.21+spec-1.1.0 |
| folio-meeting-worker | toml_parser | 1.1.7+spec-1.1.0 |
| folio-meeting-worker | wasm-bindgen | 0.2.130 |
| folio-meeting-worker | wasm-bindgen-macro | 0.2.130 |
| folio-meeting-worker | wasm-bindgen-macro-support | 0.2.130 |
| folio-meeting-worker | wasm-bindgen-shared | 0.2.130 |
| folio-meeting-worker | web-sys | 0.3.107 |
| folio-meeting-worker | winnow | 1.0.5 |
