# Quill Cloud

Quill sin clave propia: lo pone el servidor. Pedido por el dueño el 2026-12-25. Maqueta: `crates/ui/mockup/quill-cloud/`, aprobada ese mismo día, con las
gotas y precios de partida y dentro del mismo servidor. **(dueño)**: lo pidió expresamente.

## Qué es

- **Varios proveedores y modelos (dueño).** Cada proveedor tiene sus claves (una o más, por turnos), su región, lo que guarda y su tope al mes.
- **En Folio no salen nombres de modelos (dueño).** Se elige «Rápida» o «Capaz»; el modelo de verdad solo se ve en el panel. Las empresas que pueden recibir
  el texto sí se dicen, en el permiso: es a quién se le da.
- **Balanceador (dueño).** Cada nombre que ve la gente es una fila del panel. Cada uno se apoya en uno o varios pares proveedor y modelo:
  - «Por orden»: el primero que esté libre. «Repartir»: por porcentajes.
  - Uno que falla, contesta «demasiadas peticiones» o llega a su tope se salta. Se vuelve a probar a los 30 s, y luego cada vez más tarde, hasta 10 min.
  - Se cambia de proveedor solo antes de la primera palabra. Una respuesta empezada no se mezcla con otra: se dice que se cortó y no se cobra.
  - Una conversación sigue con el mismo mientras pueda: aprovecha su caché, que es mucho más barata, y no reparte lo mismo entre varios.
- **Servidores propios (dueño).** El mismo sistema, con sus claves o con modelos suyos: Ollama, LM Studio, vLLM o cualquiera que hable como OpenAI. Sin tinta:
  tope de gasto y, si se quiere, límite por persona.
- Gasto, gotas por plan, tinteros y precios, en el panel. Nada en el código.

## Qué sale y quién lo ve

Es el único sitio donde el texto de una libreta sale del cifrado de extremo a extremo. Por eso:

- Se pide permiso antes de la primera pregunta, con la lista de quienes pueden contestar. Si se añade uno, se vuelve a pedir.
- «Solo proveedores de la Unión Europea», encendido de serie. Sin ninguno libre, se dice; nunca se pregunta fuera.
- El servidor no guarda ni registra preguntas ni respuestas: solo cuándo, qué modelo, cuántos tokens y cuántas gotas. Al proveedor no le llega quién pregunta.
- Con un túnel de Cloudflare, Cloudflare descifra lo que pasa. Por eso la pregunta y la respuesta van además selladas entre Folio y el servidor.
- En un servidor propio, quien lo administra podría cambiar el programa y leerlas. No se promete lo contrario.
- La memoria se aprende con modelos del equipo salvo que el usuario elija Quill Cloud para ella y lo permita en esa libreta (dueño, 2026-12-29). Las reuniones se resumen en la nube solo con el botón.
- «No guarda nada» solo se enseña de un proveedor que haya confirmado la retención cero en esa cuenta. En Mistral se pide y puede negarla.

## Tinta

- **Una gota es una milésima de euro de lo que cobra el proveedor.** Se cobra por lo gastado, no por pregunta. El panel dice cuántas gotas por cada 1.000 tokens.
- Antes de preguntar se reserva lo máximo que puede costar; al acabar se cobra lo real y se devuelve el resto. Si falla, no se cobra.
- Primero la del mes, que no se acumula; después la comprada, que no caduca.
- Topes: el del mes para todo el servidor, el de cada proveedor y uno por persona y día contra abusos.
- En el móvil se usa y no se vende.

### Costes (páginas oficiales, 2026-12-25)

Mistral, en su servidor de la UE (precio de lista más un 10 %), por millón de tokens:

| | Entra | Sale |
|---|---|---|
| Mistral Small 4 | 0,14 € | 0,56 € |
| Mistral Large 4 | 0,65 € | 1,96 € |

Los dos son versiones estables. La retención cero de Mistral no cubre los que están en vista previa, como los de la serie 5.

Estimado, sin medir todavía con preguntas reales:

| | Small 4 | Large 4 |
|---|---|---|
| Pregunta sencilla (6.000 tokens entran, 500 salen) | 1 gota | 5 gotas |
| Pregunta que usa herramientas (3 vueltas de 12.000, 800 salen) | 5 a 6 gotas | 13 gotas con caché, 25 sin ella |
| Resumen de una hora de reunión (14.000 y 1.000) | 3 gotas | 11 gotas |

- 500 gotas al mes cuestan 0,50 € como mucho por persona.
- Un tintero de 1.000 gotas a 4,99 € deja unos 2,80 € después del IVA (21 %), la comisión de Stripe (se ha supuesto 1,5 % + 0,25 €) y el modelo.
- Los precios de otros proveedores se pondrán con su página oficial delante. La gestoría tiene que decir cómo tributan los tinteros.

Fuentes: <https://docs.mistral.ai/inference/pricing.md>, <https://docs.mistral.ai/inference/regional-inference.md>,
<https://docs.mistral.ai/admin/monitor-comply/zero-data-retention.md>.

## Dónde vive

En el mismo programa `folio-cloud`, en un módulo aparte (`ink`). El plan decía otro servicio; se propone el mismo porque un NAS o un servidor propio no debe
necesitar otro contenedor, otro nombre ni otro certificado. A cambio, una prueba comprueba que nada de lo que se pregunta acaba en el registro ni en la base de datos.

## Contrato con Folio

`crates/cloud-proto/src/ink.rs`. `GET /ink` da la clave del servidor, los modelos, quién puede contestar y el saldo. `POST /ink/ask` lleva la pregunta sellada para
esa clave y ligada a la cuenta; la respuesta llega como `text/event-stream`, cada trozo sellado, con un latido cada 15 s. Solo con una sesión que haya
demostrado su contraseña. La misma pregunta enviada dos veces no se contesta dos veces. Tres a la vez por cuenta.

- Al proveedor solo le llega un identificador de conversación, distinto para cada proveedor, para que use su caché.
- Si quien pregunta para la respuesta, paga lo que se llegó a escribir. Si queda poca tinta, se pide una respuesta más corta.
- Una imagen que se para mientras se dibuja se paga entera y cuenta para el tope del día (dueño, 2026-12-25): el proveedor ya la cobra. Folio lo dice junto a «Parar». Igual si se corta la conexión. No, si es el servidor quien se cansa de esperar.
- Una parte de una grabación que se para no gasta tinta.
- Pruebas: `crates/cloud-server/tests/ink.rs`; una busca lo preguntado y lo contestado en todos los ficheros del servidor.

### Voz e imágenes

La misma puerta y la misma tinta: `Ask::task` lleva un trozo de grabación (`Hear`, FLAC o WAV, 15 minutos como mucho, con unos segundos de quienes ya
hablaron) o lo que hay que dibujar (`Draw`), y vuelve `Piece::Heard` o `Piece::Picture`. `crates/cloud-server/src/ink/media.rs`; con el proveedor habla
`crates/llm/src/media.rs`.

- En el panel tienen su propia lista de quién lo hace, por orden o repartido, con el precio por minuto o por imagen. `GET /ink` dice quién puede y lo máximo que gasta.
- La voz se cobra por lo que dura el audio (lo mide el servidor; si el proveedor dice que era más, eso). La imagen, a precio fijo. Si falla, nada.
- El permiso es aparte del de las preguntas: `quill-cloud-voice:<sello>` y `quill-cloud-picture:<sello>`.
- Solo Mistral separa a quienes hablan. La etiqueta que pone vale para un trozo: por eso se le manda cómo suena cada uno (`speaker_references`).
- `crates/meeting/src/far.rs` parte la grabación en trozos de unos diez minutos, donde hay silencio, y la comprime (`flac.rs`). Lo que vuelve se apunta en el
  diario de la sesión: si se corta, sigue desde ahí. «Tú» es lo que suena más en el micrófono que en el sistema. El silencio no se manda.
- Black Forest Labs, descartado: sus condiciones permiten entrenar con lo que recibe.

## En Folio

- `crates/sync/src/ink.rs` (red) y `crates/quill/src/cloud.rs` (el proveedor, común a escritorio, web y teléfono): lo que ofrece el servidor (`now`), quién puede
  contestar, el permiso, el saldo y los errores en palabras. No guarda nada: se vuelve a leer al entrar en la cuenta, al fallar y donde se enseña, una vez por minuto.
- El permiso es de cada libreta: una entrada por empresa (`quill-cloud:<sello>`) y otra por la clave del servidor (`quill-cloud-key:`). Solo se manda como permitido lo
  que está ahí. El sello cambia si cambia la empresa, dónde está o lo que guarda.
- Escritorio y web: `quill/cloud_ui.rs`. Es una conexión fija (`CLOUD_ID`) que nunca se guarda en `connections`; la elección y «Solo proveedores de la Unión
  Europea» viajan con los ajustes. Quién contestó se guarda en `via`, como ya se hacía con las direcciones propias.
- Sin tinta, la pregunta se queda y se puede hacer con otro modelo. El saldo solo sale junto al chat cuando queda poco.
- Android: `quill.rs` y `ui/Quill.kt`. Sin precio, botón ni enlace de compra.
- **Transcribir** (escritorio, web no graba): en la hoja de nueva reunión y en «Transcribir otra vez» se elige «En este equipo» o Quill Cloud. Con Quill Cloud el
  trabajador graba sin transcribir (protocolo 9: `./x.ps1 worker`) y al terminar `crates/quill/src/hearing.rs` manda los trozos. Si se para, falla o no queda
  tinta, la grabación se queda como «Grabada, sin transcribir del todo», y se sigue desde ahí en un sitio o en el otro. Los nombres puestos se conservan.
- **Imágenes:** `crates/quill/src/pictures.rs` (quién dibuja, la herramienta `create_image`, lo que se guarda); `quill/draw.rs` en el chat y `page_draw.rs` en la
  página (`/imagen`). Quill Cloud, o la clave de OpenAI de cada uno. Siempre se dice antes lo que gasta y se pulsa «Crear»; el modelo solo propone. A una página
  no llega ninguna sin un botón, y va marcada (`aiGenerated`), con el pie «Generado por IA» si no tiene otro.
- En Android, `crates/mobile/src/meeting.rs` y `quill/pictures.rs`; prueba con el servidor de verdad en `crates/mobile/tests/cloud_quill.rs`.
- La memoria nunca usa Quill Cloud; resumir una reunión, solo con el botón.

## Pasos

1. **Q1:** maqueta y este documento.
2. **Q2, servidor (hecho el 2026-12-25; probado con proveedores de mentira, sin una cuenta de verdad):** proveedores y claves, modelos y balanceador, gotas (reserva, cobro, devolución), relevo sellado, topes; el panel; los tinteros con Stripe y
   su contrato para la web.
3. **Q3, Folio (hecho el 2026-12-25; probado contra el servidor real con un proveedor de mentira):** la conexión en escritorio, web y Android; permiso, saldo,
   sin tinta, consumo.
4. **Q4, servidor de voz e imágenes (hecho el 2026-12-25; probado con proveedores de mentira):** y el núcleo que parte y comprime la grabación.
5. **Q5, Folio:** transcribir y crear imágenes en escritorio, web y Android. Maqueta en `crates/ui/mockup/quill-voz/`, aprobada el 2026-12-25. Hecho ese mismo
   día y probado contra el servidor real con un proveedor de mentira; la web solo se ha compilado, y el teléfono, sin un aparato.
