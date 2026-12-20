# Informe del spike C0: Loro, Automerge o Yrs

Fecha: 2026-12-20. Fase C0 de `docs/PLAN_FOLIO_CLOUD.md` (sección 4.2). Código y pruebas en `tools/crdt-spike/`.

## Resumen

- **Recomendación: Loro.** La hipótesis del plan se confirma, con un coste que hay que conocer: el estado guardado
  pesa unas 4 veces más que el de Automerge y el binario añade unos 4,4 MB.
- Las tres librerías cumplen el límite de un fotograma (16 ms) por una distancia enorme. **El tiempo de escribir un
  carácter no decide nada.** Decide lo que cada una trae hecho: lista movible, árbol con mover, formato nativo con
  reglas por marca y deshacer local.
- **Solo Loro trae lista movible y árbol con mover.** Automerge y Yrs necesitan un apaño (lo hice y funciona, pero es
  código nuestro que mantener).
- **Riesgo del marcado en línea, confirmado.** Si el almacén trata el texto con marcado (`[palabra](url)`, `==x==`) como
  texto plano, las tres librerías dejan el marcado roto en 3 de 6 casos concurrentes. Con marcas nativas, en ningún caso.
  Por tanto, **la primera etapa no debe diferenciar cadenas de marcado**: tiene que convertir «texto con marcado» a
  «texto + marcas» y diferenciar las dos cosas (sección «Marcado en línea»).
- **Yrs 0.28.2 tiene un fallo de convergencia** cuando las actualizaciones llegan fuera de orden causal (sección
  «Problemas encontrados»). Con entrega en orden converge. Es un motivo más para descartarlo.

## Qué se midió y cómo

- Mismo modelo en las tres, detrás de dos interfaces (`PageDoc`, `TreeDoc` en `src/model.rs`), así que el código de
  las pruebas y de las mediciones es el mismo.
  - **Documento de página:** mapa `blocks` (id → mapa con `kind`, `depth`, `checked` y `text`) y lista `order` con los ids.
    El texto es texto CRDT con marcas nativas (`link`, `mention`, `highlight`).
  - **Documento de libreta:** árbol de páginas con mover.
- Datos generados con semilla fija (`ChaCha8`, semilla `0xF0110`). Nada de datos reales.
- Máquina: Windows 11, compilación `--release` (LTO). Una sola pasada por medición: **los milisegundos varían hasta el
  doble entre pasadas** (vi 78 ms y 237 ms para la misma materialización de Yrs). Léelos como orden de magnitud.
- Posiciones de texto en caracteres; los datos son ASCII. Con texto que no sea ASCII hay que mirar la unidad de cada
  librería (Loro: Unicode por defecto; Automerge: configurable (`TextEncoding`); Yrs:
  bytes por defecto). **No se probó con texto no ASCII.**

## Versiones y licencias

| | Versión | Licencia | Dependencias que llaman la atención |
|---|---|---|---|
| Loro | 1.21.2 | MIT | `imbl` y `imbl-sized-chunks` (MPL-2.0+, copyleft débil por fichero) |
| Automerge | 0.13.0 | MIT | `ed25519-dalek`, `curve25519-dalek` (BSD-3-Clause) |
| Yrs | 0.28.2 | MIT | ninguna |

Todo lo demás del árbol es MIT, Apache-2.0, BSD, Zlib o similar (comprobado con `cargo metadata`). La MPL-2.0 de
`imbl` obliga a ofrecer el código fuente de esos ficheros si se modifican; no impide usarla en un programa propietario,
pero conviene anotarla en `docs/LICENCIAS.md` si se elige Loro. Árbol de dependencias normales por librería: Loro 134
entradas, Automerge 53, Yrs 40 (cuentan repetidas; sirve de orden de magnitud).

## Tabla de números

Página de 5.000 bloques (6 a 14 palabras cada uno, marcas en un 25 % de ellos), salvo donde se dice otra cosa.

| Criterio | Loro | Automerge | Yrs |
|---|---|---|---|
| 1. Abrir desde bytes (mediana) | **1,5 ms** (carga perezosa) | 115 ms | 24 ms |
| 1. Primera pulsación tras abrir | 4,6 ms | 1,0 ms | 0,1 ms |
| 1. Un carácter en el bloque del medio, solo aplicar (mediana / p99) | 0,002 / 0,03 ms | 0,025 / 0,05 ms | 0,04 / 0,07 ms |
| 1. Un carácter + cerrar cambio + sacar la actualización (mediana / p99) | 0,005 / 0,02 ms | 0,03 / 0,07 ms | 0,06 / 0,1 ms |
| 1. Materializar toda la página a `Vec<Block>` | 20 ms | 93 ms | 78 a 237 ms |
| 2. Estado guardado inicial | 1.005 KB | **233 KB** | 871 KB |
| 2. Inicial, compactado | 576 KB (instantánea poco profunda) | no hay | 749 KB (codificación v2) |
| 2. Tras 10.000 ediciones (5.000 bloques, cambio por ráfaga) | 1.053 KB | 268 KB | 902 KB |
| 2. Ídem, compactado | 606 KB | no hay | 774 KB |
| 2. Tras 10.000 ediciones (200 bloques; parte de 40 / 11 / 34 KB) | 74 KB | 36 KB | 61 KB |
| 2. Ídem, compactado | 42 KB | no hay | 54 KB |
| 3. Actualización de 1 pulsación | 92 B | 124 B | **14 B** |
| 3. Actualización de un lote de 300 ms (5 / 12 letras seguidas) | 97 / 104 B | 135 / 144 B | **21 / 27 B** |
| 3. Borrar 1 carácter / insertar bloque con 5 letras / mover un bloque | 104 / 189 / 102 B | 131 / 240 / 157 B | 8 / 116 / 29 B |
| 8. Ejecutable de escritorio de prueba, añadido sobre la base (125 KB) | **+4,35 MB** | +2,68 MB | +0,65 MB |
| 8. wasm32 de prueba, sin `wasm-opt` (sin comprimir / gzip -9) | 4,7 MB / 1,6 MB | 3,5 MB / 1,1 MB | 1,2 MB / 0,35 MB |

Notas sobre la tabla:

- El texto plano de la página inicial son 307 KB. Loro guarda cada bloque con dos contenedores (mapa y texto), y eso
  pesa. Con «cambio cerrado en cada pulsación» los tamaños salen casi iguales a los de «por ráfaga» (diferencia menor
  del 2,5 %), así que no hay que agrupar para que el tamaño no se dispare.
- «Compactado» de Loro es un `ExportMode::shallow_snapshot` en el estado actual: pierde el historial anterior (no se
  puede volver atrás ni fusionar con un dispositivo que no haya visto ese estado). Yrs recoge basura de lo borrado
  solo (GC activado); lo que muestro es la codificación v2. **Automerge no ofrece nada para recortar historial.**
- Con 200 bloques y 10.000 ediciones, el historial duplica o triplica el tamaño en las tres (Loro 40 → 74 KB, Automerge
  11 → 36 KB, Yrs 34 → 61 KB). Crece de forma lineal con las ediciones; Loro y Yrs permiten recortarlo, Automerge no.
- El tamaño del binario cuenta solo lo que usa un programa mínimo con LTO (`src/bin/size_*.rs`: una página, marcas,
  deshacer, un árbol, exportar e importar). No es el coste final dentro de `folio.exe`.
- El tiempo de **abrir** de Automerge (115 ms con 5.000 bloques) supera un fotograma, aunque no es una pulsación. Para
  Folio, una página de 5.000 bloques es un caso extremo; una página de 200 bloques con 10.000 ediciones encima abrió en 13 ms.
- No medido: tamaño tras comprimir con zstd (para lo que se sella y se sube), memoria, y tiempos en un portátil
  lento o en móvil.

## 4. Convergencia en el mismo párrafo, con formato

Prueba `t4_converge_marks` (pasa en las tres). A escribe en medio y enlaza una palabra; B borra una palabra, resalta
otra y escribe al final, todo a la vez: las dos réplicas acaban con el mismo texto y las mismas marcas (`link` en
10..15 y `highlight` en 16..21).

Una diferencia: en **Yrs**, escribir justo pegado al final de un resaltado **hereda el formato** (el resaltado pasó de
16..21 a 16..23). Yrs no tiene «expandir: nada» por marca. Lo resolví en `YPage::insert_text` apagando a mano el atributo
de las marcas que tocan la posición por fuera. Loro lo trae configurado por clave (`ExpandType::None` para enlace,
mención y resaltado; `After` para negrita). En Automerge se indica en cada llamada a `mark` (`ExpandMark`).

## 5. Marcado en línea: el riesgo

Texto base `see the word here`. En cada caso, A y B editan a la vez. «Como texto» significa que el marcado
(`[palabra](url)`, `==x==`) es parte de la cadena y el almacén convierte cada edición en inserciones y borrados.
«Nativo» significa que la marca es un atributo del texto del CRDT. El validador (`src/markup.rs`) dice si el resultado
sigue bien formado: enlace sin texto vacío, sin enlaces dentro de enlaces, destino no vacío, resaltado cerrado y no vacío.

| Caso (A / B) | Como texto (igual en las tres) | Nativo |
|---|---|---|
| A enlaza «word» / B borra «word» | `see the [](http://x) here` **roto: enlace vacío** | sin marca, texto `see the  here` |
| A enlaza «the word» / B enlaza «word here» (se cruzan) | `see [the [wor](http://u1)d her](http://u2)e` **roto: enlace dentro de enlace** | Loro y Automerge: `link[4..8]=u1`, `link[8..17]=u2`. Yrs: `link[4..8]=u1`, `link[8..12]=u2` (ver nota) |
| A resalta «word» / B borra «the word» | `see ==== here` **roto: resaltado vacío** | sin marca |
| A enlaza «word» / B escribe «XY» dentro de «word» | `see the [woXYr](http://x)d here` bien formado, **pero el enlace se partió: «XY» y la «d» quedaron fuera** | `link[8..14]`, «woXYrd» entero |
| A enlaza «word» / B escribe «s» detrás de «word» | `see the [wor](http://x)ds here`, bien formado, **pero el enlace cubre «wor» y no «word»** | `link[8..12]`, la «s» queda fuera |
| A enlaza «word» / B reemplaza « word » por « term » | `see the term [](http://x)here` (Yrs: `see the[](http://x) term here`) **roto: enlace vacío** | sin marca |

(En «como texto», la posición de los signos cambia entre ejecuciones y librerías, porque el orden entre inserciones
concurrentes en el mismo punto es arbitrario pero igual en todas las réplicas. Lo que importa: 3 casos de 6 se
rompen, y otros 2 «bien formados» cambian el significado.)

Conclusiones:

- **Con marcado en texto plano, la fusión puede corromper el marcado.** No es teórico: sale con ediciones
  corrientes (borrar una palabra que otro acaba de enlazar). Y la cadena rota, cuando se muestre, se verá como
  corchetes y paréntesis sueltos.
- **Con marcas nativas, el resultado siempre es bien formado:** una marca sin texto desaparece y el rango siempre es
  contiguo. Las pruebas `t5_markup_risk` lo comprueban en las tres.
- **Marcas nativas prácticas:** Loro (reglas de expansión por clave, `mark`/`unmark`, `to_delta`, estilo Peritext) y
  Automerge (`mark`/`unmark`/`marks`, expansión indicada en cada llamada). **Yrs, menos:** sin reglas de expansión y,
  además, al cruzarse dos marcas con la misma clave, **la de B perdió su cola** (`link[8..12]` en vez de `8..17`:
  en Yjs el formato son cambios de atributo en puntos, y el final de la marca de A, `link = null` en 12, borra la de B).
  Esto es consecuencia del modelo de Yjs; no hay arreglo salvo usar claves distintas por marca (`link:<id>`).
- **Qué debe hacer la primera etapa del almacén.** Convertir el bloque «ahora dice X» en una diferencia sobre
  **(texto sin marcado, lista de marcas)**, no sobre la cadena con los signos. Es decir: analizar el marcado a
  texto + intervalos, diferenciar el texto con inserciones y borrados, y las marcas con `mark`/`unmark`; al leer,
  volver a escribir el marcado. Hay que ver cómo guarda hoy el almacén ese marcado (no lo miré en este spike) y
  **comprobar que el viaje de ida y vuelta (marcado → texto + marcas → marcado) es exacto antes de la C1.** Si no se hace
  así, hace falta al menos una pasada de reparación tras cada fusión, que es peor.

## 6. Deshacer local

Pruebas `t6_undo` (pasan en las tres). A escribe «AAA» al final, B escribe «BBB» al principio, se fusionan, A
deshace: queda «BBBbase» en las dos (solo desapareció lo de A). Y A borra «ba», B añade «XX», A deshace: queda «baseXX».

| | Loro | Automerge | Yrs |
|---|---|---|---|
| Deshacer local sin deshacer lo ajeno | `UndoManager` | **hecho a mano** (cursores) | `UndoManager` |
| Deshacer una inserción de bloque | sí | **no hecho** | sí |

- En **Automerge** no hay deshacer. Escribí uno solo para texto (apunto cursores de la primera y última letra
  insertada, y cursor de la letra anterior al borrado). Aguanta ediciones ajenas fuera del rango, pero no está probado si
  alguien escribe *dentro* del rango deshecho (borraría también esas letras). Estructura y marcas: sin deshacer.
- En **Yrs**, `UndoManager::new()` no existe en wasm y `Options::default()` tampoco (falta el reloj del sistema): hay
  que dar uno a mano. Además, las actualizaciones ajenas las aplico con un origen distinto (`transact_mut_with`), para que el gestor
  no las tome por cambios propios (no probé qué pasa si no se hace).
- En **Loro**, su documentación avisa de que deshacer un borrado de un hijo de mapa lo reconstruye en un contenedor
  **nuevo**, y las ediciones concurrentes al antiguo no pasan al nuevo. Para bloques borrados: no borrar el
  contenedor, sino quitar el id del orden (borrado blando, sección 9).

## 7. Mover a la vez

Lista de bloques (prueba `t7_moves_blocks`, 6 bloques): A mueve el 1 a la posición 4 y el 5 al principio; B mueve el 1 a
la posición 2 y borra el 6. Resultado en las tres, en las dos réplicas: `[5, 2, 3, 1, 4]`, sin perder ni duplicar.

| | Loro | Automerge | Yrs |
|---|---|---|---|
| Mover bloque | `MovableList::mov` nativo | **borrar + insertar** | **borrar + insertar** |
| Longitud cruda tras mover el mismo bloque a la vez | 5 | **6** (el id 1 duplicado) | **6** |

- Con el apaño de borrar e insertar, dos movimientos del mismo bloque lo dejan **duplicado en la lista**. Hay que
  quitar duplicados al leer (me quedo con la primera aparición, igual en todas las réplicas) y, al guardar, limpiarlos.
  Otro efecto: mover un bloque que otro acaba de borrar lo hace reaparecer. Con una clave de orden fraccionaria en el
  mapa del bloque no habría duplicados, pero habría que mantener el índice y reordenar 5.000 claves: no lo probé.
- Yrs 0.28.2 no trae mover en `ArrayRef` (no hay `move_to`).

Árbol de páginas (prueba `t7_moves_pages`). Casos: A mete la página 2 en la 3 y B mete la 3 en la 2; y A mueve la 4 bajo
la 5 mientras B borra la 5.

| | Loro | Automerge | Yrs |
|---|---|---|---|
| Árbol | `LoroTree` nativo | mapa `id → {parent}`, último escritor gana | ídem |
| Ciclo 2↔3 | **nunca se forma**: gana un movimiento (2 bajo 3, 3 en la raíz) | se forma; al leer, se rompe el ciclo: el id menor vuelve a la raíz | ídem |
| Mover 4 bajo la 5 borrada | la 4 se va a la papelera con la 5 (coincide con el plan) | la 4 sube a la raíz | ídem |

- En todas: sin duplicados, sin páginas perdidas, réplicas iguales, árbol válido (las 6 páginas del primer caso).
- El apaño de Automerge y Yrs (`src/tree_fix.rs`) es determinista, pero **hay que ejecutarlo en cada lectura** y el
  resultado no se guarda: dos dispositivos lo calculan igual, pero un servidor que no lo ejecute vería el ciclo.
  Tampoco guarda el orden entre hermanos (habría que añadir una clave fraccionaria).
- Loro es la única que cumple «la estructura también es CRDT» sin código propio. El caso de la papelera, además,
  sigue la regla del plan (4.3: «mover a una página borrada se queda en la papelera junto con la página»).

## 9. Borrar contra editar

Prueba `t9_delete_vs_edit`. A borra un bloque; B, sin conexión, escribe en él; se fusionan.

| Variante | Loro | Automerge | Yrs |
|---|---|---|---|
| **Borrado blando** (solo se quita el id de `order`; el mapa y el texto siguen) | el bloque sale del orden y su texto **conserva la edición de B** | igual | igual |
| **Borrado duro** (se borra también el mapa del bloque) | el bloque se va y **la edición de B se pierde sin aviso** | igual | igual |

Es decir: las tres se comportan igual y **ninguna avisa de un conflicto**. Para detectarlo hace falta el borrado blando
y comparar:

- Señal: un bloque que no está en `order` pero cuyo texto actual **difiere del texto de la versión común**
  (la última versión sincronizada). `all_texts()` del spike lo permite en las tres.
- O, antes de importar, mirar la cola de salida: ¿la actualización recibida borra un id que la cola local toca?
- Con borrado duro no hay señal en el estado fusionado. Por tanto, el modelo de Folio tiene que ser **borrado blando
  con marca** (y la papelera de la libreta lo es de todos modos).

## Convergencia al azar

3 réplicas, operaciones al azar (insertar, borrar, mover y marcar bloques; escribir y borrar texto; marcar casillas),
semilla de `proptest`, 2 a 5 rondas.

| Entrega | Loro | Automerge | Yrs |
|---|---|---|---|
| En orden causal (mensajes aplicados al momento) | pasa (1.000 casos) | pasa (1.000 casos) | pasa (1.000 casos) |
| Fuera de orden (mensajes en orden aleatorio, todos entregados al final) | pasa (500 casos) | pasa (500 casos) | **falla** |

La prueba por defecto corre 64 casos; `PROPTEST_CASES=1000` para más. La de fuera de orden de Yrs está `#[ignore]`.

## Problemas encontrados

1. **Yrs 0.28.2, fuera de orden.** Con los mensajes (diferencias contra un vector de estado) entregados en orden
   aleatorio, y todos entregados al final, dos réplicas acaban distintas: en una, la lista `order` tiene el id de un
   bloque pero el mapa `blocks` no tiene su clave (el programa del spike entra en pánico al abrirlo); en otras, las marcas
   difieren con el mismo texto. Reproducción: `cargo test -- --ignored yrs::random_converges_reordered`
   (semilla de ejemplo `17826662706234456226`, 4 rondas). No investigué si es un fallo de Yrs o de cómo usé las
   actualizaciones pendientes; **no lo declaro fallo confirmado de la librería**, pero Loro y Automerge pasan la misma
   prueba con el mismo código. En Folio el servidor da un orden total, así que se daría pocas veces; aun así, se pierde
   confianza.
2. **Automerge: los objetos raíz hay que crearlos una vez.** Si dos réplicas crean cada una su `blocks` desde cero, no se
   fusionan (son objetos distintos bajo la misma clave). Loro y Yrs tienen contenedores raíz con nombre. Hay que crear
   el documento una vez y que las demás lo carguen.
3. **Yrs: pegado a una marca, escribir hereda el formato** y las marcas que se cruzan con la misma clave se recortan
   (sección 5).
4. **Loro: tamaño.** 1 MB para una página de 5.000 bloques frente a 233 KB de Automerge y 871 KB de Yrs. Probablemente
   por los dos contenedores por bloque (mapa + texto); **no lo investigué ni probé otra disposición** (por ejemplo, un
   solo texto por bloque con `kind`/`depth` como valores del mapa en línea).
5. **Loro: materializar toda la página** tarda 20 ms con 5.000 bloques. No es por pulsación, pero hay que actualizar
   SQLite solo con las filas tocadas (que es lo que dice el plan), no volver a materializar todo.
6. **Automerge: abrir** 115 ms con 5.000 bloques, y sin forma de recortar el historial.
7. Dependencia `imbl` de Loro con licencia MPL-2.0+ (sección de licencias).
8. Mensajes del compilador, no de los datos: las tres cambiaron de API en versiones recientes (Yrs `UndoManager` sin
   ámbito en `new`; Automerge 0.13 exporta `ObjId` y no `ExId`). Se leyó la fuente de cada versión exacta; los apaños están
   hechos contra esas versiones.

## Recomendación

**Loro**, por estas razones, en este orden:

1. Trae todo lo que pide el plan sin código nuestro: lista movible, árbol con mover sin ciclos, marcas con reglas
   de expansión por clave, deshacer que también cubre estructura, y recorte de historial.
2. La concurrencia sobre estructura (mover bloques y páginas, mover a una página borrada) da el resultado que el plan quiere.
3. Rendimiento sobrado en pulsaciones (0,005 ms de extremo a extremo) y abrir una página en 1,5 ms.

Lo que cuesta, para decidirlo con los ojos abiertos:

- **Estado guardado 4 veces mayor que Automerge** (y 1,15 veces mayor que Yrs) en la disposición probada. Antes de
  la C1, probar otra disposición y medir comprimido con zstd, porque lo que se guarda en SQLite y se sube sellado es
  esa instantánea.
- Binario +4,35 MB (escritorio) y wasm 4,7 MB (1,6 MB comprimido). Para la web y el móvil se nota; Yrs
  pesa cuatro veces menos.
- Actualización de una pulsación: 92 B (Yrs: 14 B). Con relleno de tamaños y sellado, no importa.
- Dependencia con MPL-2.0 (`imbl`).
- Madurez: 1.x y activo, pero es el más nuevo de los tres. Hay que fijar versión exacta y tener la prueba de
  convergencia aleatoria de este spike en la CI.

**Automerge** sería la alternativa si pesara más el tamaño del estado y no se quisiera depender de Loro: es el único con el
estado pequeño, pero requiere código propio para mover, árbol (con reparación en cada lectura) y deshacer, y no recorta
historial. **Yrs: descartado** por no tener mover, por su modelo de formato y por el fallo fuera de orden.

## Qué no se pudo medir o probar

- Texto no ASCII (unidades de posición distintas en cada librería).
- Memoria en uso, y tiempos en otra máquina o en móvil.
- Tamaño comprimido con zstd.
- wasm: solo el tamaño del binario de prueba, sin `wasm-opt` y sin ejecutarlo en un navegador.
- macOS y Linux: no se compiló allí; el spike es código portable (`std`, sin API del sistema), pero no hay prueba.
- Una disposición de datos distinta para Loro (un contenedor por bloque).
- Árbol de páginas con orden entre hermanos (Loro lo tiene; en Automerge y Yrs habría que añadirlo).
- Sincronización entre más de 3 réplicas o con historiales de meses.

## Cómo repetirlo

Siempre con PowerShell desde la raíz de la copia de trabajo (`x.ps1` prepara el enlazador de MSVC):

```powershell
# pruebas (los casos 4, 5, 6, 7, 9 y la convergencia al azar; unos 5 s)
pwsh -NoProfile -File ./x.ps1 test --manifest-path tools/crdt-spike/Cargo.toml
# más casos al azar
$env:PROPTEST_CASES = 1000; pwsh -NoProfile -File ./x.ps1 test --manifest-path tools/crdt-spike/Cargo.toml --test suite random
# el fallo conocido de Yrs
pwsh -NoProfile -File ./x.ps1 test --manifest-path tools/crdt-spike/Cargo.toml --test suite -- --ignored yrs::random_converges_reordered
# mediciones (unos segundos cada una; la primera compilación con LTO tarda unos minutos)
pwsh -NoProfile -File ./x.ps1 run --release --manifest-path tools/crdt-spike/Cargo.toml -- bench all     # o loro | automerge | yrs
# lo que pasa en cada escenario (secciones 4 a 9)
pwsh -NoProfile -File ./x.ps1 run --release --manifest-path tools/crdt-spike/Cargo.toml -- report all
# tamaños de binario de escritorio
pwsh -NoProfile -File ./x.ps1 build --release --manifest-path tools/crdt-spike/Cargo.toml --bins
Get-ChildItem tools/crdt-spike/target/release/size_*.exe | Select-Object Name, Length
# tamaños de wasm (necesita el objetivo wasm32-unknown-unknown ya instalado)
$env:RUSTFLAGS = '--cfg getrandom_backend="wasm_js"'
pwsh -NoProfile -File ./x.ps1 build --release --manifest-path tools/crdt-spike/Cargo.toml --target wasm32-unknown-unknown --bins
```

La carpeta `tools/crdt-spike/` es un espacio de trabajo aparte (está en `exclude` del raíz), con su propio
`Cargo.lock` y su propio `target` (unos 2,3 GB tras compilar todo; se puede borrar sin perder nada). Estructura:

- `src/model.rs`: las interfaces `PageDoc` y `TreeDoc`.
- `src/{loro,automerge,yrs}_impl.rs`: el modelo en cada librería.
- `src/scenarios.rs`: los escenarios concurrentes; `tests/suite.rs`: las pruebas; `src/main.rs`: mediciones e informe.
- `src/markup.rs`: validador del marcado en línea; `src/tree_fix.rs`: reparación de ciclos.
