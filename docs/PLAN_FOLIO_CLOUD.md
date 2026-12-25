# Folio Cloud: plan del servidor, la sincronización y las apps (borrador)

Fecha: 2026-12-20. Pedido por el dueño: «un plan muy extenso de cómo abordarías Folio Cloud con las aplicaciones y todo»,
con un backend **«súper ligero, pocos recursos»**, revisando las issues abiertas y cómo estaba hecho antes.

Qué está hecho y qué falta se ve en la sección 10; **10.1 dice en qué fase va cada función**, y toda función nueva se apunta
allí. Lo decidido por el dueño está en la sección «Decisiones del dueño». Lo que sigue abierto va marcado **[decide el dueño]** y está en la sección 13.

## Decisiones del dueño (2026-12-20)

- **Servidor nuevo en Rust**, no adaptar el de Spring («Rust consume menos»).
- **CRDT también para la estructura** (árbol de páginas, lista de bloques), con la capa de choques de sentido (4.3).
- **Sincronizar con la libreta bloqueada** se ofrece, como en la app antigua (apagado por defecto), con un
  **buzón cifrado**: Folio olvida la clave de la libreta al bloquear igual que siempre (dueño, 2026-12-23).
- **Se sincroniza la memoria de Quill, las conversaciones y el índice de Quill**, cifrados con la libreta, «para no perder
  tiempo en rehacer cosas» (6.6).
- **Relleno de tamaños** en lotes, instantáneas y adjuntos: sí (6.5).
- **Dominio: `api.folio.com.es`.** La app antigua está retirada, todo el mundo avisado y las suscripciones canceladas.
- **Autoalojable:** gratis para particulares y familias; las empresas pagan una licencia única por versión mayor, con un
  límite de editores según la banda comprada (10, 50 o ilimitado) que el servidor hace cumplir. Se activa iniciando sesión con la
  cuenta de Folio que la compró (2026-12-21, 7.9).
- **Planes:** nivel gratis, Personal, Estudiante, Familiar (la propietaria y 5 más, 6 cuentas) y Teams (9.2). Propuesta del
  2026-12-21: Estudiante es Personal con descuento y Familiar no sale en el lanzamiento.
- **Recuperar el acceso sin passkeys:** con un código al correo, o desde cualquier dispositivo que aún tenga la sesión abierta
  (6.2). El correo devuelve la cuenta, no las claves.
- **Autoalojado sin licencia:** como mucho 6 cuentas, las mismas que el plan Familiar (7.9).
- **Audio de las reuniones:** se puede sincronizar, pero no se sube por defecto (6.6).
- **Móvil: Android primero** (es el teléfono del dueño).
- **Proveedor de pago:** sin decidir todavía.
- **Móvil sin pagos:** en el teléfono no se puede ni pagar ni gestionar la suscripción. Se entra con la cuenta de Folio, se usa
  el plan pagado en la web o en el PC y solo se ve que se está suscrito (9.4).
- **Sin revisión externa de la criptografía** (no hay presupuesto). Medidas en su lugar en la sección 6.
- **Sin QR para enlazar dispositivos.** Para entrar bastan el correo y la passkey; cada libreta con contraseña pide su
  contraseña y nada más. Con un PC y un Mac no hay con qué escanear, y fuera de casa uno se quedaría sin Folio. Cambia el
  diseño de claves: sección 6.
- **Todo de extremo a extremo** (dueño, a la vista de Muse): también las libretas sin contraseña propia, cifradas con la passkey
  o la contraseña del usuario. El servidor nunca guarda una clave con la que pueda abrir nada (6.1 y 6.2).
- **Contraseña de cifrado obligatoria** al crear la cuenta (6.2).

Documentos relacionados:
- `docs/PLAN_WEB_MOVIL.md`: la web y el móvil. Este documento sustituye su sección 3 («Lo primero: la sincronización») con más
  detalle.
- `docs/INVESTIGACION_PAGOS.md`: cómo cobran Notion, Obsidian, Anytype y las demás.
- Issues [#59](https://github.com/Minealex2001/Folio-Phoenix/issues/59) (CRDT de texto y roles por libreta) y
  [#60](https://github.com/Minealex2001/Folio-Phoenix/issues/60) (Folio Cloud: sincronización E2EE, passkeys, equipos,
  copias, publicar).
- Cómo era antes: `docs/referencia/cloud-y-cuenta.md`, `sync-y-copias.md` y `colaboracion.md`.

---

## 0. Resumen en diez líneas

1. **La libreta local sigue mandando.** La nube es un relevo cifrado, no la fuente de verdad (#60).
2. **Un solo binario en Rust** (`folio-cloud`) con SQLite y los ficheros cifrados en su propio disco. Cabe en un
   servidor pequeño. Sin Java, sin PostgreSQL obligatorio, sin MinIO, sin colas aparte.
3. **El servidor no puede leer ninguna libreta.** Todo va de extremo a extremo: las libretas sin contraseña propia con la
   clave de la cuenta (que sale de la passkey o de la contraseña de cifrado) y las que tienen contraseña, además, con la suya.
   Los permisos se comprueban dos veces: el servidor no deja
   escribir a un lector, y los demás dispositivos rechazan cambios sin una firma válida de un miembro con permiso.
4. **Sincronización por cambios pequeños, no por instantáneas:** CRDT para el texto y también para la estructura, con una capa
   de choques de sentido (#59, decidido). Va por una sola conexión WebSocket por dispositivo, con sondeo de respaldo y puesta al día desde un
   cursor.
5. **Cuenta con correo y passkey** (#60, sin QR). En escritorio, la passkey se usa en el navegador del sistema; en el móvil,
   la del propio sistema. Autenticar no es descifrar: la passkey (con PRF) o la contraseña de cifrado (con OPAQUE) abren la
   clave de la cuenta, y cada libreta con contraseña pide además **la suya**, como en local.
6. **Lo primero es la base de la #59** en el modelo de datos local (CRDT, IDs, reloj, roles), sin servidor. Después, el motor
   `folio-sync` y el relevo. Después, la cuenta y la sincronización de las libretas propias en escritorio. Luego la web y el
   móvil, los equipos y, por último, publicar.
7. **Copias en Folio Cloud:** el `.foliobackup` que ya existe, cifrado en el cliente y guardado en un almacén con bloqueo de
   borrado durante la retención.
8. **Publicar en la web:** una copia publicada explícita (sale del cifrado, con aviso) o un enlace privado con la clave en el
   fragmento de la URL. Nunca la libreta viva.
9. **Modelo de pago parecido a Obsidian y Anytype:** la app entera es gratis y se paga el servicio. Planes Personal,
   Estudiante y Teams (Familiar, más adelante); IA en la nube aparte, con «tinta» que no caduca. En el móvil no se vende nada.
10. **Lo que hacía el servidor Spring** se aprovecha como lista de funciones y de reglas, no como código: no se adapta,
    se sustituye. Ver la sección 2.

---

## 1. Qué piden las issues

### #59 — «Base para Folio Cloud: CRDT de texto y roles dueño/editor/lector por libreta» (2026-12-19)

Folio Cloud no se empieza todavía, pero dos piezas deben entrar ya en el modelo de datos, «porque retrofitearla después sería
muy caro»:

1. **CRDT para el texto.**
   - Evaluar Loro, Automerge… con criterios explícitos: rendimiento, tamaño, texto con formato, historial y compactación,
     deshacer, fusión sin conexión, y que funcione en móvil y web.
   - Modelo híbrido: CRDT para el texto y registro de operaciones con fusión determinista para estructura, propiedades y bases
     de datos. Lleva IDs estables, reloj lógico híbrido, lápidas (*tombstones*) y orden fraccional.
   - El conflicto solo se ve en un choque de sentido, como borrar contra editar.
   - Nunca «gana el último» para el texto.
2. **Roles por libreta: dueño, editor, lector.**
   - Libreta, miembro y rol en el modelo de datos aunque hoy solo haya un usuario.
   - Matriz de permisos.
   - Las operaciones del núcleo comprueban el rol de quien las hace.

Criterios de aceptación de la #59:
- documento de diseño;
- modelo con IDs, registro, lápidas y reloj (o un plan de migración);
- miembros y roles con la matriz;
- pruebas de fusión concurrente (mismo párrafo converge; borrar contra editar da el conflicto esperado);
- pruebas de permisos.

### #60 — «Folio Cloud (futuro)» (2026-12-19)

- Local primero; la nube es un relevo cifrado.
- **Sincronización automática** sin botón, casi en tiempo real.
  - Va por un WebSocket permanente que empuja operaciones cifradas o avisa de que hay cambios, con sondeo de respaldo y
    puesta al día desde un cursor.
  - Presencia (quién está, cursor) por un canal efímero cifrado, sin guardarla.
- **Cifrado de extremo a extremo por libreta.** El servidor solo guarda texto cifrado y metadatos mínimos: cuenta, libreta,
  tiempos y tamaños.
- **Passkey obligatoria.** «Autenticar no es descifrar.» Dispositivos nuevos por QR con código corto, y clave de recuperación. *(El QR lo descartó el dueño el 2026-12-20: ver la
  sección 6.)*
- **Libretas de equipo** con un dueño.
  - La clave de la libreta va envuelta para cada miembro.
  - Al expulsar a alguien, se rota la clave para lo que venga.
  - Lo que esa persona ya descargó no se puede borrar de su disco: no prometerlo.
- **Copias en Folio Cloud.**
  - Cifradas en el cliente, versionadas, inmutables durante la retención y restaurables a un momento concreto.
  - Sin la clave son ruido.
  - Sincronizar no es una copia, y hay que probar la restauración de verdad.
- **Publicar en la web**: copia publicada explícita con aviso, o enlace privado con la clave en el fragmento. Nunca la libreta
  viva.

> Sobre la conversación «con Muse» que menciona el dueño: las dos issues están escritas desde su cuenta y no citan a nadie
> más. No hay comentarios. Este plan sigue lo que dicen las issues. Si hubo más ideas en esa conversación, hay que añadirlas.

---

## 2. Cómo era Folio Cloud en la app antigua

Resumen de `docs/referencia/`.

| Pieza | Cómo era | Qué se aprende |
|---|---|---|
| Servidor | Spring Boot, Java 21, REST `/api/v1` + STOMP `/ws/collab`, PostgreSQL + MinIO/S3, repositorio aparte `Folio-Backend`, host `api.folio.com.es`. Firebase retirado el 2026-07-29 | Funcionaba, pero pesa: JVM, base de datos y almacén de objetos como tres servicios. Mucho código para una sola persona (30 fases) |
| Cuenta | Correo y contraseña, JWT HS256 de 15 min + refresco opaco de 30 días con rotación; varias cuentas; verificación de correo | Sin passkeys, y la #60 las exige. Contraseñas: restablecer, filtraciones, correo obligatorio |
| Planes | Gratuito 500 MiB (copias y sincronización); de pago 5 GiB y 500 de tinta; Estudiante 15 GiB; Familia | Buen punto de partida (ver la sección 9) |
| Pago | Stripe y Microsoft Store; catálogo de precios en el servidor | El catálogo en el servidor se conserva. Microsoft Store ya no hace falta: el instalador de Windows no es MSIX |
| Sincronización en la nube | Instantánea completa con fusión a tres bandas; subir unos 10 s después de editar; bajar cada 30 s la libreta activa y cada 15 min todas; ficheros direccionados por contenido + manifiesto cifrado (`syncFormatVersion: 2`); la DEK viajaba envuelta con una clave de cuenta | Las reglas de fusión eran buenas (se conservan). Enviar la libreta entera y sondear no escala y gasta batería |
| Sincronización P2P | Multidifusión UDP en la red local, X25519 con confianza en el primer uso, AES-256-GCM | Útil sin nube. Se puede rehacer encima de `folio-sync` más adelante |
| Copias en la nube | Paquetes incrementales cifrados + ZIP antiguos; lista para importar y borrar | Se sustituye por el `.foliobackup` que ya existe, subido cifrado |
| Colaboración | Salas por página con clave AES-256-GCM; gana la última escritura (sin CRDT); el chat de sala no funcionaba con Spring | Justo lo que la #59 quiere evitar |
| Compartir libreta | Enlace público `/s/{token}` **en claro** en el servidor; editores invitados por correo + código | Lo público en claro se queda solo para lo publicado a propósito |
| Publicar página | HTML en `/published-pages`, URL con slug, solo planes de pago | Se conserva la idea, con el exportador HTML de `folio-interop` |
| Organizaciones y consola de staff | Roles Propietario/Admin/Miembro/Invitado, dominios verificados; consola con métricas, usuarios, explorador de S3 y auditoría | La consola se cambia por un panel pequeño (7.8). Los equipos, con los roles de la #59 |
| Estado del servicio | `/api/folio/status`, punto en la barra lateral, sondeo cada 5 min | Se conserva (es barato) |
| Borrar cuenta | 30 días de gracia, cancelable | Se conserva |

**Sobre el servidor Spring.** Hay dos caminos: adaptarlo (opción «a» de `PLAN_WEB_MOVIL.md`) o un relevo nuevo (opción «b»).
**Se propone un servidor nuevo**, por estas razones:

- Lo que cambia es casi todo:
  - de contraseñas a passkeys;
  - de instantáneas a operaciones;
  - de STOMP a un WebSocket propio;
  - de gana la última a un CRDT;
  - de enlaces en claro a cifrado de extremo a extremo.
- El servidor nuevo hace mucho menos (no entiende el contenido). Escrito en Rust, comparte tipos y pruebas con el cliente, en
  el mismo repositorio.
- El dueño pide pocos recursos. Una JVM con Spring arranca con cientos de MB, y PostgreSQL y MinIO son dos procesos más que
  vigilar.

Las cuentas de la app antigua no pasan solas: son otra identidad (correo y contraseña). Cómo migrar a quien ya usaba Folio
Cloud está en la sección 11.

---

## 3. Principios

1. **Local primero.** Sin conexión, Folio hace todo menos ver cambios ajenos. Si el servidor cae, nadie pierde nada.
2. **El servidor es tonto a propósito.** Guarda bytes cifrados con un número de orden, reparte avisos y comprueba quién puede
   escribir. No fusiona, no indexa, no compacta contenido y no sabe qué es una página.
3. **Pocas piezas.** Un binario, un fichero SQLite, una carpeta o un *bucket*, y un proxy TLS delante. Si mañana hay que
   moverlo, se copian dos cosas.
4. **Todo lo difícil va en el cliente**, en Rust compartido (`folio-sync`): el mismo código en escritorio, web (wasm) y móvil
   (UniFFI).
5. **Nada de datos del usuario en el registro**, como en `folio-log`: ids, tamaños y tiempos, nunca contenido. El servidor ni
   siquiera tiene el contenido.
6. **Sincronizar no es una copia.** Las copias siguen siendo `.foliobackup`, con su retención.
7. **No prometer lo que no se cumple.** Quitar a alguien no borra lo que ya bajó. Publicar saca el texto del cifrado. Si se
   pierden todos los dispositivos y la clave de recuperación, no hay forma de recuperar la libreta.
8. **Probar de verdad.** Pruebas de convergencia aleatorias, servidor real en la CI con dos clientes, y simulacros de
   restaurar copias.

---

## 4. La base local (issue #59): lo primero, sin servidor

Esto se puede hacer ya, en escritorio, sin que el usuario vea nada nuevo. Es lo que más cuesta cambiar después.

### 4.1 Lo que hay hoy en `folio-store`

- `pages(seq, id, parent_id, sort_key, title, emoji, trashed_at, extra)`.
  - `sort_key` ya es un índice fraccional.
  - `id` ya es estable y único.
- `blocks(seq, id, page_id, ord, kind, text, depth, checked, extra)`.
  - `ord` ya es fraccional.
  - Los ids de bloque son únicos desde la migración 2.
  - El texto del bloque es una cadena con marcas en línea (enlaces, menciones, formato).
- `ops(id, ts, actor, page_id, block_id, kind, payload)`: registro de operaciones de solo añadir, «basis for history and
  future sync». Hoy sirve para el historial. `actor` es un texto y `ts` es la hora del reloj (no un reloj lógico).
- `history_chunks` y `snapshots`: historial de páginas.
- Adjuntos direccionados por el SHA-256 del contenido. En libretas cifradas, cada fichero va cifrado con una clave derivada de
  la DEK y del hash (`crypto.rs`).
- Cifrado:
  - DEK de 256 bits por libreta, envuelta por ranuras (contraseña, clave de recuperación, sistema).
  - La base entera con SQLCipher.

Ya hay mucho hecho: IDs estables, orden fraccional y un registro. Falta:
- un **reloj lógico** y un **id de dispositivo**;
- que el texto sea un **CRDT**;
- las **lápidas** de verdad;
- los **miembros y roles**.

### 4.2 Elegir el CRDT (spike con criterios, como pide la #59)

Candidatos, todos en Rust y con licencia MIT o equivalente (se confirma al empezar el spike):

| | Loro | Automerge | Yrs (Yjs en Rust) |
|---|---|---|---|
| Texto con formato | Sí (estilo Peritext, con Fugue) | Sí (marcas desde la 2.2) | Sí (atributos de Yjs) |
| Lista movible y árbol | Sí (`MovableList`, `Tree` con mover) | Lista; mover no es nativo | Sin árbol con mover nativo |
| Instantáneas y compactación | Instantáneas e historial poco profundo (*shallow snapshot*) | Guardado compacto; el historial completo se arrastra | Actualizaciones y vector de estado; recolección de basura |
| Deshacer | `UndoManager` | Por cuenta propia | `UndoManager` |
| Web (wasm) y móvil | Sí, wasm oficial | Sí, wasm oficial | Sí (`y-wasm`) |
| Madurez | 1.x (crate 1.13 en docs.rs) | 2.x, años en producción | Port de Yjs, muy usado |

Cómo se decide: una prueba de dos semanas como mucho, en una rama, con una página real de prueba (generada, nunca datos del
dueño). Se mide:

- Tiempo de abrir una página de 5.000 bloques y de escribir un carácter (debe quedar por debajo de un fotograma).
- Tamaño en disco del estado tras 10.000 ediciones, con y sin compactar.
- Tamaño del binario añadido (escritorio y wasm).
- Que dos escrituras a la vez en el mismo párrafo converjan, con formato y marcas.
- Deshacer local que no deshaga lo de otros.
- Mover bloques y páginas a la vez desde dos sitios sin ciclos ni duplicados.

**Resultado del spike (2026-12-20, `docs/INFORME_CRDT.md`, código en `tools/crdt-spike`): Loro**, confirmado por el dueño
el 2026-12-20 (comentario en la #59). Es el único con lista movible y árbol con mover nativos; abre una página de 5.000 bloques en ~1,5 ms. En
contra: su estado guardado ocupa unas 4 veces lo de Automerge (sin probar otra disposición ni zstd) y suma ~4,4 MB al binario.
Dos conclusiones cambian C1b:
- **Las marcas en línea, como atributos del CRDT**, no como texto: tratando la cadena con marcas como texto plano, 3 de 6
  casos concurrentes la rompieron en las tres librerías. El almacén tiene que comparar (texto, marcas), no la cadena.
- **Borrado suave**: quitar el bloque solo del orden y conservar su mapa. Así la edición hecha sin conexión sobrevive y el
  choque «borrar contra editar» se detecta. Con borrado duro, las tres librerías pierden la edición sin avisar.

Recomendación previa (antes del spike): Loro. Es Rust nativo y tiene texto con formato, lista movible y **árbol con mover** (el árbol de
páginas de Folio). También tiene instantáneas poco profundas para no arrastrar todo el historial. Se queda como hipótesis
hasta el spike.

**Nota sobre el «protocolo de Loro».** Loro publicó un protocolo para sincronizar por WebSocket con salas y un modo cifrado
(«%ELO»). Su blog dice que el cifrado es **experimental**, y la licencia de las implementaciones en Rust no está clara: el
README dice MIT en un sitio y AGPL en otro. **No se usa.** El relevo de Folio es propio y pequeño, y solo se usa la librería
CRDT.

### 4.3 El modelo híbrido

La #59 pide CRDT para el texto y operaciones para lo demás. Propuesta concreta:

- **Un documento CRDT por página** (`page doc`):
  - la lista de bloques, como lista movible de ids de bloque;
  - cada bloque, como un mapa con `kind`, `depth`, `checked` y propiedades;
  - el texto, como texto CRDT con marcas (negrita, enlace, mención, resaltado…).
- **Un documento por libreta** (`notebook doc`):
  - el árbol de páginas, como árbol con mover;
  - título, icono y portada de cada página;
  - las secciones;
  - los miembros y roles (4.4).
- **Bases de datos, lienzo y calendario propio:**
  - Las filas y tarjetas, como mapas con orden fraccional.
  - Las celdas de texto largo, como texto CRDT.
  - Cada base de datos o lienzo es su propio documento: no se carga un tablero entero para abrir una página.
- **Lo que no se sincroniza nunca:** el índice de búsqueda (FTS), las cachés y el estado de la ventana. Se reconstruyen en
  cada dispositivo. La memoria, las conversaciones y el índice de Quill **sí** se sincronizan (decidido por el dueño, 6.6).
- **El texto con marcas en línea es un riesgo** (revisión del 2026-12-20). Hoy el texto de un bloque es una cadena con las
  marcas dentro (enlaces, menciones, formato). Si se trata como texto CRDT plano, dos ediciones a la vez pueden romper una
  marca (uno pone un enlace a una palabra mientras otro la edita). El spike de C0 lo mide; si sale mal, las marcas pasan a
  atributos del CRDT desde la primera etapa y la cadena con marcas queda solo como vista en SQLite.

¿Y el «registro de operaciones con fusión determinista»? Con Loro, la estructura también es CRDT (lista movible, árbol y
mapas), y eso ya es una fusión determinista con IDs estables, reloj y lápidas. Escribir un segundo motor de operaciones para
la estructura sería duplicar. **Se propone usar el CRDT también para la estructura** y añadir encima una **capa de choques de
sentido**:

- **Borrar contra editar:**
  - Si al fusionar llega un borrado de un bloque o página con ediciones locales sin sincronizar, no se aplica en silencio.
  - El bloque se conserva, se marca «Borrado en otro dispositivo» y se pregunta: «Borrar igualmente / Conservar».
  - Es la regla de Flutter: lo borrado no resucita solo y lo editado no desaparece sin avisar.
- **Mover a una página borrada:** se queda en la papelera junto con la página, no se pierde.
- **Un lado vacío nunca pisa uno lleno** (regla de Flutter): una libreta que llega vacía a un dispositivo con contenido no se
  fusiona sin preguntar.
- Esto cumple el criterio de la #59 («borrar contra editar produce el conflicto esperado») sin un segundo motor.
- **Decidido por el dueño el 2026-12-20:** CRDT también para la estructura. El spike de C0 elige la librería y comprueba que
  el árbol y la lista movible aguantan los casos de la #59.

**SQLite sigue siendo la vista materializada.** Las tablas `pages` y `blocks` siguen existiendo y son lo que leen la
búsqueda, Quill, el grafo y la interfaz. El estado CRDT se guarda al lado y, tras cada cambio local o remoto, se actualizan las
filas afectadas. Así no hay que reescribir todo lo que hoy lee de `blocks`.

Tablas nuevas (migración del almacén):

```sql
-- Estado CRDT de cada documento (página, libreta, base de datos, lienzo).
CREATE TABLE crdt_docs (
  doc_id     TEXT PRIMARY KEY,        -- 'nb' | 'page:<id>' | 'db:<id>' | 'canvas:<id>'
  snapshot   BLOB NOT NULL,           -- instantánea compacta
  version    BLOB NOT NULL,           -- vector de versión / frontera
  updated_at INTEGER NOT NULL
) WITHOUT ROWID;
-- Cambios locales que aún no ha visto el servidor (cola de salida).
CREATE TABLE sync_outbox (
  seq     INTEGER PRIMARY KEY,
  doc_id  TEXT NOT NULL,
  change  BLOB NOT NULL,              -- actualización CRDT en claro (la base ya está cifrada si la libreta lo está)
  created_at INTEGER NOT NULL
);
-- Hasta dónde se ha bajado de cada libreta en cada servidor.
CREATE TABLE sync_state (key TEXT PRIMARY KEY, value) WITHOUT ROWID;   -- cursor, epoch de claves, id de dispositivo
-- Miembros y roles (4.4).
CREATE TABLE members (
  member_id  TEXT PRIMARY KEY,        -- id de cuenta, o 'local' para el dueño implícito
  role       TEXT NOT NULL,           -- 'owner' | 'editor' | 'reader'
  name       TEXT,                    -- nombre visible
  sign_key   BLOB,                    -- clave pública Ed25519 de la cuenta (NULL en local)
  added_by   TEXT, added_at INTEGER NOT NULL, removed_at INTEGER
) WITHOUT ROWID;
```

La tabla `ops` se conserva para el historial. Cada fila guarda el `actor` (id de miembro + id de dispositivo) y un reloj
lógico híbrido (HLC) además de la hora.

**Migración de libretas existentes:**
- Al abrir una libreta de formato anterior se hace antes la copia automática (como ya se hace con cada cambio de formato).
- Después se crean los documentos CRDT a partir de `pages` y `blocks`.
- Ningún dato cambia de sitio. Es un añadido, se puede rehacer y tiene su prueba.

**El editor no cambia de golpe.** Hoy el editor escribe el texto de un bloque entero. En la primera etapa, el almacén
convierte «el bloque ahora dice X» en la diferencia mínima sobre el texto CRDT (inserciones y borrados). Funciona igual que
hoy y produce cambios fusionables. Después, el editor puede enviar inserciones y borrados directamente; eso ya no cambia el
formato.

### 4.4 Roles: dueño, editor, lector

Matriz de permisos (propuesta):

| Acción | Dueño | Editor | Lector |
|---|---|---|---|
| Leer páginas, buscar, exportar | ✓ | ✓ | ✓ |
| Comentar *(cuando existan comentarios)* | ✓ | ✓ | ✓ |
| Crear, editar, mover y mandar a la papelera páginas y bloques | ✓ | ✓ | — |
| Vaciar la papelera / borrar para siempre | ✓ | ✓ (pregunta siempre) | — |
| Invitar, quitar miembros y cambiar roles | ✓ | — | — |
| Cambiar ajustes de la libreta («Solo esta libreta») | ✓ | — | — |
| Publicar una página en la web | ✓ | ✓ (si el dueño lo permite) | — |
| Restaurar una copia sobre la libreta compartida | ✓ | — | — |
| Borrar la libreta para todos | ✓ | — | — |
| Abandonar la libreta | — (antes, pasar la propiedad) | ✓ | ✓ |

- Siempre hay **un solo dueño**. Pasar la propiedad es una acción explícita que firman el dueño actual y el nuevo.
- En local, hoy, el único miembro es `local` con rol `owner`. Al conectar la libreta a una cuenta, `local` pasa a ser esa
  cuenta.
- **Dónde se comprueba:**
  1. **En el núcleo.** Cada operación del almacén recibe un `Actor { member, device }` y comprueba la matriz antes de
     escribir. Hoy siempre pasa. La #59 pide pruebas de esto.
  2. **Al recibir cambios.** Cada lote remoto va firmado por el dispositivo de un miembro (sección 6.5). El cliente rechaza
     los cambios de quien no tenía permiso en ese momento (un lector que edita, un expulsado).
  3. **En el servidor.** No deja subir cambios a quien no es editor o dueño. Es una protección de recursos, no de seguridad:
     la seguridad la dan las firmas.
- Quill actúa como el usuario que lo usa: con rol de lector, Quill tampoco puede cambiar nada.

**Pruebas que pide la #59:**
- dos ediciones simultáneas en el mismo párrafo convergen;
- borrar contra editar da el conflicto;
- permisos por rol en cada operación;
- además, pruebas aleatorias (*proptest*): N réplicas y cambios al azar en cualquier orden, que acaban iguales.

---

## 5. El motor de sincronización en el cliente: `folio-sync`

Crate nuevo, sin interfaz, que compila para escritorio, wasm y móvil.

```
folio-sync
├── model      documentos, cambios, actor, HLC          (sin E/S)
├── crypto     claves de libreta por época, sellar/abrir lotes, firmas
├── merge      aplicar remoto, choques de sentido, vista materializada (llama a folio-store)
├── outbox     cola de salida, reintentos, agrupar cambios
├── transport  WebSocket + HTTP (trait: Transport) — real, de memoria para pruebas, P2P más adelante
└── engine     bucle: subir, bajar, presencia, estado para la interfaz
```

- **Agrupar.** En una libreta que se sincroniza, lo escrito se guarda y sale como mucho cada 0,5 s mientras se escribe (0,2 s al parar);
  en las demás, cada 2 s. Es casi tiempo real sin un mensaje por tecla. Los cursores, en C7.
- **Lotes.** Un lote es la lista de actualizaciones CRDT de uno o varios documentos de una libreta, comprimida (zstd), sellada
  y firmada (sección 6).
- **Bajar.** El servidor reenvía los lotes de las libretas a las que está suscrito el dispositivo. Si estaba desconectado,
  pide «desde el cursor N».
- **Puesta al día rápida.** Un dispositivo nuevo, o uno que lleva mucho sin conectar, no baja millones de lotes:
  - baja la última **instantánea** cifrada de cada documento y los lotes posteriores;
  - las instantáneas las sube un cliente (el servidor no puede hacerlas: no lee el contenido).
- **Adjuntos.**
  - Se suben aparte, una vez, direccionados por un identificador que no revela el contenido: `HMAC(clave de adjuntos, sha256)`,
    nunca el SHA-256 en claro, que permitiría saber si alguien tiene un fichero concreto.
  - Se bajan cuando hacen falta. En el móvil, según los ajustes («solo con wifi», «bajar todo»).
- **Estado para la interfaz:**
  - al día;
  - subiendo N cambios;
  - sin conexión (con la hora del último contacto);
  - error con su porqué;
  - conflictos pendientes.
  Va en la barra de estado, donde ya está reservado el sitio de «sincronización».
- **Sin libreta desbloqueada** (decidido: se ofrece, como en la app antigua).
  - Por defecto, solo se sincroniza con la libreta desbloqueada.
  - Con «Sincronizar con la libreta bloqueada» (apagado por defecto), con un buzón cifrado (6.3).
- **Varias libretas.** Una sola conexión por dispositivo, suscrita a las libretas que tenga abiertas o marcadas para
  sincronizar.
- **Transporte P2P en la red local:** otro `Transport`, más adelante. La app antigua lo tenía. No hace falta para empezar.

---

## 6. Cifrado y claves

> **Cambios del 2026-12-20 (dueño):**
> - **Sin QR.** Para entrar en un dispositivo nuevo bastan el correo y la passkey. Con un PC y un Mac no hay con qué escanear,
>   y fuera de casa uno se quedaría sin Folio.
> - **Todas las libretas van cifradas de extremo a extremo**, también las que no tienen contraseña propia. Se cifran con la
>   passkey o la contraseña del usuario. El servidor nunca guarda una clave con la que pueda abrir nada. «Tiene que ser súper
>   seguro.»
>
> Esto sustituye lo que decía la #60 sobre el enrolado por QR y lo que decía el borrador anterior sobre cifrar en el
> servidor las libretas sin contraseña.

Todo con construcciones estándar y crates conocidos:
- XChaCha20-Poly1305, HKDF-SHA256 y Argon2id, que ya usa Folio;
- X25519 / HPKE (RFC 9180) para envolver una clave a un destinatario;
- Ed25519 para firmar;
- **OPAQUE** (RFC 9807, julio de 2025; crate `opaque-ke`, auditado por NCC Group) para las contraseñas;
- la extensión **PRF** de WebAuthn para sacar una clave de la passkey.

Nada inventado.

**Sin revisión externa** (no hay presupuesto, dueño, 2026-12-20). Lo que se hace en su lugar:
- solo crates mantenidos y, donde existe, auditados (`opaque-ke`), además de los RustCrypto que ya usa Folio;
- este diseño escrito y público en el repositorio;
- vectores de prueba de las RFC;
- pruebas aleatorias (*fuzzing*) del formato de lotes y sobres;
- nada de cifrado hecho a mano.

### 6.1 La regla: el servidor no puede abrir nada

| | **Libreta sin contraseña propia** | **Libreta con contraseña propia** |
|---|---|---|
| En el disco de cada dispositivo | Sin cifrar, como hoy | Cifrada (SQLCipher), como hoy |
| En Folio Cloud | **De extremo a extremo**, con la **clave de la cuenta** (6.2) | **De extremo a extremo**, con **su contraseña** (6.3); la clave de la cuenta no basta |
| En un dispositivo nuevo | Correo + passkey; la clave de la cuenta sale de la passkey o de la contraseña de cifrado (6.2) | Lo mismo, y además la contraseña de la libreta (o su clave de recuperación) |
| Quién puede leerla | Solo los dispositivos del usuario | Solo quien sepa la contraseña de la libreta |

- El servidor guarda bytes cifrados, sobres cerrados y los registros de OPAQUE. **Ninguno le sirve para descifrar**, ni
  aunque lo roben entero.
- Lo único que sale en claro es lo que el usuario publica a propósito en la web (7.6), con aviso.

### 6.2 La clave de la cuenta (AK)

Cada cuenta tiene una **clave de cuenta AK**:
- aleatoria, de 256 bits;
- creada en el primer dispositivo, al crear la cuenta;
- que **nunca sale en claro del dispositivo**.

Con ella se abren:
- las claves de las libretas sin contraseña propia;
- la privada del **par de identidad de la cuenta** (X25519 + Ed25519), que sirve para recibir libretas compartidas y para
  firmar la lista de dispositivos.

La AK va guardada en el servidor, envuelta en **ranuras**, como hoy la DEK local en su libreta:

| Ranura | Cómo se abre | Dónde funciona |
|---|---|---|
| **Passkey (PRF)** | La passkey da un secreto (extensión PRF de WebAuthn) del que sale, con HKDF, la clave que envuelve la AK. Hay una ranura por passkey | Android (Gestor de contraseñas de Google, estable), iOS 18.4+ y macOS 15+ (llavero de iCloud), Windows 11 24H2/25H2 con la actualización de febrero de 2026 (API de WebAuthn versión 8) y llaves físicas con `hmac-secret`. Hay que confirmarlo en la documentación oficial al implementarlo. Las passkeys sincronizadas llevan el mismo PRF a los otros dispositivos de su ecosistema |
| **Contraseña de cifrado** | La escribe el usuario. Con **OPAQUE**, el servidor no guarda nada con lo que se pueda probar contraseñas sin conexión: para cada intento hace falta hablar con el servidor, que limita los intentos. De OPAQUE sale una `export_key` que envuelve la AK | Todos los sistemas, también Linux y navegadores sin PRF |
| **Clave de recuperación de la cuenta** | 8 grupos de 4 caracteres (el formato de las libretas), mostrada una vez | Todos |
| **Este dispositivo** | La AK en el llavero del sistema de cada dispositivo con la sesión abierta | El dispositivo; en el día a día no se pide nada |

- **Al quitar un equipo la AK cambia** (dueño, 2026-12-25), y con ella la identidad, sin que nadie tenga que hacer nada en los demás
  (`docs/FOLIO_CLOUD_CRIPTO.md`, «Clave nueva al quitar un equipo»).
- **Crear la cuenta:**
  1. Correo verificado con un código.
  2. Passkey.
  3. Contraseña de cifrado.
  4. Clave de recuperación, que se puede saltar solo tras un aviso serio, como en el primer uso.

  La contraseña de cifrado **es obligatoria**. Hoy la PRF no está en todas partes: en Linux no hay passkeys del sistema y en
  Windows depende de la versión. Sin la contraseña, un usuario así no podría abrir sus libretas en un dispositivo nuevo. Si
  el dispositivo tiene PRF, en el día a día nunca se pide la contraseña. **Decidido por el dueño el 2026-12-20:
  obligatoria.**
- **Entrar en un dispositivo nuevo:**
  1. Correo + passkey (autentica).
  2. Si esa passkey tiene PRF, abre su ranura y ya está.
  3. Si no, se pide la contraseña de cifrado o la clave de recuperación.
  4. La AK queda en el llavero de ese dispositivo.
- **Desde un dispositivo con la sesión abierta** (decidido por el dueño, sin QR). **Solo es una vía de recuperación** (dueño,
  2026-12-21): entrar en un equipo nuevo no la necesita, basta con el correo y la passkey o la contraseña de cifrado. No hay
  «Añadir otro dispositivo» en Ajustes.
  1. En el equipo nuevo, al entrar, «¿No puedes entrar?» › «Usar un equipo con sesión».
  2. El equipo con sesión recibe el aviso «Un equipo nuevo quiere entrar» y, si se pulsa, enseña un **código para escribir a
     mano**: 4 letras que identifican el intento y 8 que son el secreto.
  3. Los dos dispositivos hacen un **PAKE** (SPAKE2 o CPace) con el secreto. El servidor solo reenvía mensajes y no puede
     probar códigos sin conexión.
  4. El dispositivo de siempre envuelve la AK para el nuevo.

  Sirve también cuando se han perdido todas las passkeys: el dispositivo nuevo registra una passkey y recibe la AK a la vez.
- **Con un código al correo** (decidido por el dueño):
  - Permite **entrar en la cuenta** y registrar una passkey nueva.
  - **No da la AK.** Después hace falta la contraseña de cifrado, la clave de recuperación o un dispositivo con sesión.
  - Si no hay ninguna de las tres, la cuenta sigue siendo del usuario, pero lo que hay en la nube no se puede leer. Las copias
    locales de cada dispositivo siguen intactas, y se pueden volver a subir con una AK nueva.
  - Es el precio del extremo a extremo, y la interfaz lo dice antes de crear la cuenta.
- **Avisos:** cualquier passkey, dispositivo o ranura nueva avisa a los demás dispositivos y al correo, y se puede quitar
  desde cualquiera.
- **Cambiar la contraseña de cifrado** vuelve a hacer la ranura de OPAQUE. La AK no cambia.
- **Sesiones:** un token opaco por dispositivo, guardado en el llavero. El servidor solo guarda su hash. Caduca a los 90 días
  sin uso. «Cerrar sesión» borra también la AK del llavero.
- **Por qué no solo la passkey:** el propio coeditor de la especificación de WebAuthn avisa de que una clave sacada solo de
  la passkey se pierde si se pierde la passkey. Por eso la PRF es una ranura más, nunca la única.

### 6.3 Libretas con contraseña propia

- **La DEK local no sale del dispositivo**, como hoy. Cada dispositivo cifra su copia con su propia DEK.
- Para la nube, cada libreta tiene una **clave de libreta NK** por **época** (e = 1, 2, 3…), aleatoria de 256 bits. De ella
  salen, con HKDF:
  - la clave de lotes;
  - la clave de instantáneas;
  - la clave de adjuntos;
  - la clave del índice;
  - la clave de presencia;
  - la clave de nombre (el título de la libreta en la lista).
- **Cada miembro tiene un par X25519 propio para esa libreta** (MK):
  - La parte pública está en el servidor.
  - La privada va guardada en el servidor envuelta en **ranuras**, exactamente como la DEK local hoy:
    - ranura de contraseña: con **OPAQUE**, como la contraseña de cifrado de la cuenta (6.2), para que quien robe la base no
      pueda probar contraseñas sin conexión;
    - ranura de clave de recuperación de la libreta.
  - Las NK de cada época van envueltas para la parte pública de cada miembro (HPKE).
- **Abrir en un dispositivo nuevo:**
  1. Entrar con correo y passkey.
  2. Bajar las ranuras del miembro.
  3. Escribir la contraseña de la libreta, que abre la privada de su MK.
  4. Con ella se abren las NK de todas las épocas.
  5. Se baja la libreta y se guarda en local con una DEK nueva de ese dispositivo.

  El dueño de una libreta personal usa su contraseña de siempre: al activar la nube se crea su ranura con la misma contraseña.
- **Cambiar la contraseña** en un dispositivo vuelve a envolver su ranura en la nube: milisegundos, como hoy en local.
- **Libretas de equipo:**
  - Cada miembro pone **su propia contraseña** para esa libreta al aceptar la invitación (su ranura).
  - Nadie comparte una contraseña común.
  - La invitación lleva la NK sellada para el invitado en el **fragmento** del enlace (el servidor no lo ve), o se envuelve en
    cuanto el invitado publica su parte pública.
- **Quitar a alguien:**
  1. El dueño crea la época e+1.
  2. La envuelve para las partes públicas de los que quedan; no necesita sus contraseñas.
  3. Lo nuevo se cifra con e+1.

  El expulsado conserva lo que ya bajó, y la interfaz lo dice con esas palabras.
- **Sincronizar con la libreta bloqueada** (como la app antigua, aprobado por el dueño el 2026-12-20; apagado por defecto):
  - Buzón cifrado (elegido por el dueño el 2026-12-23, en vez de dejar la clave de la libreta en memoria). La primera idea,
    guardar la clave de miembro, no bastaba: sin la clave local el fichero no se puede leer ni escribir.
  - Al bloquear, y al salir de Folio con la libreta desbloqueada, lo pendiente se deja sellado como va al servidor y sale con la
    libreta bloqueada. Lo que llega se guarda tal cual y se aplica al desbloquear, también sin conexión y tras reiniciar.
  - Las imágenes y los audios nuevos no bajan hasta desbloquear: hace falta la libreta para saber cuáles usa.

**Fuerza bruta:**
- Con OPAQUE, la base del servidor sola no sirve para probar contraseñas. Haría falta además la clave OPRF del servidor, que
  vive aparte, en el gestor de secretos del alojamiento.
- En línea, el servidor limita los intentos por cuenta y por libreta.
- Si roban las dos cosas a la vez, una contraseña débil sigue cayendo. Por eso:
  - el cliente pasa la contraseña por Argon2id antes de OPAQUE (la «función de estiramiento» que prevé la RFC);
  - se avisa de las contraseñas cortas;
  - la clave de recuperación (152 bits) no cae nunca por fuerza bruta.
- **Claves públicas sin QR.** Al no haber QR ni comparación de códigos, un servidor malicioso podría colar una parte pública
  falsa al invitar o al rotar. Mitigaciones:
  - la lista de miembros y sus partes públicas va **firmada por el dueño** dentro del documento de la libreta, y los clientes la
    comprueban;
  - cada miembro ve una «huella» corta de cada compañero en «Compartir» y puede compararla si quiere (opcional, nunca
    obligatorio).

### 6.4 Libretas sin contraseña propia

- Igual que una con contraseña (NK por épocas, lotes sellados y firmados), pero la NK va envuelta **para el par de identidad
  de la cuenta** (HPKE), cuya privada abre la AK.
- No se pide nada más que entrar en la cuenta.
- **Compartida con otros:** la NK se envuelve para la identidad de cada miembro. Cada uno la abre con su propia AK.
- **Poner contraseña después:**
  1. Se crea una época nueva con una NK nueva, envuelta solo con las ranuras de contraseña de los miembros (6.3).
  2. Se borran los sobres de la NK anterior.
  3. Para que la AK ya no abra nada de la libreta, se ofrece «Volver a cifrar todo en la nube»: sube la libreta entera con la
     NK nueva y borra los lotes viejos.
- **Quitar la contraseña** hace lo contrario. Pide confirmación y la contraseña actual.
- Hecho el 2026-12-23 para libretas de una sola persona; detalle en `docs/FOLIO_CLOUD_CRIPTO.md`, «Poner o quitar la contraseña».

### 6.5 Sellar y firmar un lote

```
cabecera (en claro, autenticada): versión, id de libreta, época, id de dispositivo, contador del dispositivo, tamaño con relleno
cuerpo:  XChaCha20-Poly1305( clave de lotes de la época, nonce aleatorio de 24 B, relleno(zstd(cambios CRDT)), AD = cabecera )
firma:   Ed25519( clave del dispositivo, cabecera || cuerpo cifrado )
```

- **Claves de dispositivo:**
  - Cada dispositivo crea al entrar un par Ed25519 y lo registra con su sesión.
  - La privada va en el llavero (en web, en IndexedDB como clave no exportable de WebCrypto cuando se pueda).
  - La lista de dispositivos de una cuenta va firmada con la Ed25519 de identidad de la cuenta (6.2), y los demás la
    comprueban. No con la MK, que es de una sola libreta.
- **Al recibir un lote, el cliente comprueba:**
  - que el dispositivo es de un miembro;
  - que ese miembro podía escribir en esa época (no es lector ni estaba expulsado);
  - que el contador del dispositivo no se repite.
- **Relleno de tamaños** (aprobado por el dueño el 2026-12-20):
  - los lotes se rellenan a tramos: 256 B, 1 KiB, 4 KiB, 16 KiB y luego múltiplos de 16 KiB;
  - las instantáneas y los adjuntos, a múltiplos de 64 KiB;
  - el servidor ve menos de lo que se escribe a cambio de algo más de espacio, que se cuenta en la cuota del usuario de forma
    honesta (el tamaño real cobrado es el que ocupa).

### 6.6 Qué se sincroniza

Ampliado por el dueño el 2026-12-20: «memoria sí, los chats también, el índice también, para no perder tiempo en rehacer cosas».

| Qué | Cómo |
|---|---|
| Páginas, bloques, árbol, bases de datos, lienzos, calendarios propios, tareas | Documentos CRDT (sección 4.3) |
| Adjuntos | Ficheros cifrados direccionados por HMAC (sección 5) |
| **Memoria de Quill** | Documento CRDT de la libreta (los recuerdos son filas con id) |
| **Conversaciones de Quill** | Un documento por conversación, de solo añadir mensajes; los borrados como lápidas |
| **Índice de Quill** (trozos y vectores) | Un fichero cifrado por página indexada, con el **id del modelo de embeddings** y su versión. Otro dispositivo con el mismo modelo lo usa tal cual; con otro modelo, lo rehace en local y no sube el suyo encima. Se sube desde el dispositivo que indexó, sin prisa y solo con wifi en el móvil |
| Índice de búsqueda (FTS) | No viaja: SQLite lo rellena solo al escribir las filas (es gratis). Bajar el de otro tardaría más que rehacerlo |
| Ajustes «Solo esta libreta» | En el documento de la libreta |
| **Ajustes globales y claves de proveedores de IA** | Sí (2026-12-25), en un documento de la cuenta, ajuste por ajuste (`docs/FOLIO_CLOUD_CRIPTO.md`, «Ajustes de la cuenta»). No los que son de cada equipo: bandeja, inicio, tamaño, micrófono y audio, modelos descargados, proveedores locales |
| Estado de ventana, cachés, registros | No (son del dispositivo) |
| Grabaciones de reuniones (audio) | Como adjuntos, con el interruptor «Subir el audio de las reuniones» (por libreta, **apagado por defecto**, decidido por el dueño). La transcripción y la página sí se sincronizan siempre |
| Eventos de calendarios propios (`cal_events`, `cal_calendars`) | Documento CRDT (4.3) |
| Suscripciones ICS y eventos bajados de cuentas (`cal_sources`, `cal_source_items`) | La suscripción sí, cifrada para su dueño (decidido el 2026-12-23); los eventos bajados no, cada dispositivo los vuelve a bajar |
| Cuentas de calendario y sus secretos (`cal_accounts`, `secrets`) | La cuenta sí, sin el secreto, cifrada para su dueño (decidido el 2026-12-23); cada dispositivo inicia sesión. El calendario del sistema, solo si el usuario lo enciende (2026-12-24): los demás equipos lo ven, no lo leen |
| Huellas de voz («Voces conocidas», `voices`) | Sí, cifradas para su dueño (decidido el 2026-12-23): son datos biométricos y ningún otro miembro las puede leer |
| Deshacer de Quill (`quill_changes`) | No: es del dispositivo |
| **Historial de cada página** | Hoy no: cada equipo guarda el suyo y uno nuevo empieza de cero. Con la C4, en la nube con los días de cada plan (7.4) |

### 6.7 Lo que ve el servidor (y lo que no)

| Ve | No ve |
|---|---|
| Correo, passkeys (clave pública), dispositivos y sesiones | Títulos, texto, adjuntos, chats, memoria e índice de **ninguna** libreta |
| Qué cuentas son miembros de qué libreta y con qué rol | La AK, las NK, ni las privadas de identidad o de miembro (solo sobres cerrados) |
| Cuándo y cuánto sube cada dispositivo (con relleno) | Contraseñas (con OPAQUE ni siquiera le llegan) |
| Registros de OPAQUE (no sirven para probar contraseñas sin el servidor) | — |
| Lo publicado a propósito, en claro (7.6) | — |

Amenazas que se aceptan y se dicen:
- el servidor puede negar servicio (no reenviar, borrar);
- puede ver el grafo social: quién comparte con quién;
- un servidor **activo y malicioso** podría:
  - colar claves públicas falsas al compartir. Se mitiga con la lista de miembros firmada y las huellas opcionales de 6.3;
  - servir una web modificada en el navegador (el problema de siempre del cifrado en páginas web). Las apps de escritorio y de
    móvil no tienen ese problema, porque su código va firmado en la instalación, siempre que no saquen la PRF por la página del servidor (ver 7.5);
- quien controle el correo de alguien entra en su cuenta, pero **no** lee sus libretas (6.2).

---

## 7. El servidor: `folio-cloud`

### 7.1 Forma

- **Un binario Rust**, en el mismo repositorio: `crates/cloud-server`. Comparte con el cliente los tipos del protocolo
  (`crates/cloud-proto`).
- Piezas:
  - `tokio` + `axum` (HTTP y WebSocket);
  - `rusqlite` (ya está en el proyecto);
  - `webauthn-rs` (passkeys);
  - un trait `BlobStore`, con el disco local. Sin almacén externo: las copias también se guardan en el servidor (**dueño**, 2026-12-23).
- **Una base SQLite** en modo WAL para todo lo que no son ficheros grandes: cuentas, dispositivos, miembros, sobres de claves
  y el registro de lotes.
  - Los lotes son pequeños (cientos de bytes a pocos KiB) y van en la base, no como ficheros.
  - Las instantáneas, los adjuntos y las copias, en el `BlobStore`.
- **Copia del servidor:** cada noche, con el servidor en marcha, a otra carpeta (`--backup-dir`, mejor en otro disco). Si la máquina
  muere, se levanta otra y se restaura en minutos.
- **Delante, Caddy** (TLS automático) o el proxy del proveedor.
- **Opcional, más adelante:** PostgreSQL detrás de un trait `Db`, solo si un día hace falta más de una máquina. Hasta entonces,
  no.

### 7.2 Recursos (estimación, se mide en la fase C2)

- **Memoria:**
  - Un proceso tokio en reposo ocupa decenas de MB.
  - Cada WebSocket abierto, del orden de pocos KB (búferes) más lo que esté en vuelo.
  - Con miles de dispositivos conectados a la vez, se espera estar por debajo de 1 GB.
- **CPU:**
  - No cifra ni descifra contenido.
  - Lo caro es TLS (lo hace Caddy) y comprobar passkeys (raro).
  - Reenviar un lote es copiar bytes.
- **Disco:**
  - El de los usuarios (cifrado, con relleno) más el registro de lotes hasta que se compacta (7.4).
  - Las cuotas de los planes lo limitan.
- **Máquina para empezar:** un servidor virtual pequeño (2 vCPU, 2–4 GB), con otro disco para las copias del servidor. Eso basta para el acceso
  anticipado y bastante más.
- **Escalar:**
  1. Primero, una máquina más grande.
  2. Después, repartir libretas entre máquinas por su id. Una libreta vive en una sola máquina, y una puerta de entrada
     encamina por id.

No se ponen precios de alojamiento en este documento: cambian y se miran al contratar.

### 7.3 Datos (SQLite del servidor)

```sql
CREATE TABLE accounts (
  id TEXT PRIMARY KEY, created_at INTEGER NOT NULL, email TEXT NOT NULL UNIQUE, email_verified INTEGER NOT NULL,
  display_name TEXT, identity_x25519 BLOB NOT NULL, identity_ed25519 BLOB NOT NULL,  -- partes públicas de la cuenta
  plan TEXT NOT NULL DEFAULT 'free', delete_after INTEGER          -- borrado con 30 días de gracia
);
CREATE TABLE passkeys (cred_id BLOB PRIMARY KEY, account_id TEXT NOT NULL, public_key BLOB NOT NULL,
  sign_count INTEGER NOT NULL, prf INTEGER NOT NULL, created_at INTEGER NOT NULL, last_used INTEGER);
CREATE TABLE devices (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, ed25519 BLOB NOT NULL,
  label TEXT, created_at INTEGER NOT NULL, revoked_at INTEGER, last_seen INTEGER);
CREATE TABLE account_slots (account_id TEXT, slot TEXT,         -- 'prf:<cred_id>' | 'opaque' | 'recovery'
  blob BLOB NOT NULL, PRIMARY KEY (account_id, slot));            -- AK envuelta; nunca la AK en claro (6.2)
CREATE TABLE opaque_records (owner TEXT PRIMARY KEY,             -- 'acct:<id>' | 'nb:<id>:<cuenta>'
  record BLOB NOT NULL, failed INTEGER NOT NULL DEFAULT 0, locked_until INTEGER);  -- registro OPAQUE (RFC 9807)
CREATE TABLE link_codes (id TEXT PRIMARY KEY, account_id TEXT NOT NULL, expires_at INTEGER NOT NULL,
  tries INTEGER NOT NULL);                                         -- «Usar un equipo con sesión» (PAKE, 6.2)
CREATE TABLE email_codes (account_id TEXT, purpose TEXT, code_hash BLOB, expires_at INTEGER, tries INTEGER,
  PRIMARY KEY (account_id, purpose));                              -- verificar correo, recuperar passkey
CREATE TABLE sessions (token_hash BLOB PRIMARY KEY, device_id TEXT NOT NULL, expires_at INTEGER NOT NULL);
CREATE TABLE notebooks (id TEXT PRIMARY KEY, owner_id TEXT NOT NULL, own_password INTEGER NOT NULL, -- todas son E2E; 1 = NK envuelta con ranuras de contraseña (6.3)
  epoch INTEGER NOT NULL, bytes INTEGER NOT NULL, created_at INTEGER NOT NULL, deleted_at INTEGER);
CREATE TABLE members (notebook_id TEXT, account_id TEXT, role TEXT NOT NULL, added_at INTEGER NOT NULL,
  member_pub BLOB,                                                 -- parte pública X25519 del miembro (MK)
  PRIMARY KEY (notebook_id, account_id));
CREATE TABLE member_slots (notebook_id TEXT, account_id TEXT, slot TEXT, -- 'password' | 'recovery'
  blob BLOB NOT NULL, PRIMARY KEY (notebook_id, account_id, slot));       -- privada del miembro, envuelta (6.3)
CREATE TABLE notebook_key_envelopes (notebook_id TEXT, epoch INTEGER, recipient TEXT, -- id de cuenta (HPKE a su identidad o a su MK)
  blob BLOB NOT NULL, PRIMARY KEY (notebook_id, epoch, recipient));
CREATE TABLE batches (notebook_id TEXT, seq INTEGER, device_id TEXT NOT NULL, epoch INTEGER NOT NULL,
  received_at INTEGER NOT NULL, body BLOB NOT NULL, PRIMARY KEY (notebook_id, seq)) WITHOUT ROWID;
CREATE TABLE snapshots (notebook_id TEXT, doc_key TEXT, upto_seq INTEGER, blob_id TEXT NOT NULL, bytes INTEGER,
  PRIMARY KEY (notebook_id, doc_key));
CREATE TABLE blobs (notebook_id TEXT, blob_id TEXT, bytes INTEGER NOT NULL, created_at INTEGER NOT NULL,
  PRIMARY KEY (notebook_id, blob_id));
CREATE TABLE invites (id TEXT PRIMARY KEY, notebook_id TEXT NOT NULL, role TEXT NOT NULL, created_by TEXT NOT NULL,
  expires_at INTEGER NOT NULL, used_by TEXT, sealed_key BLOB);
CREATE TABLE backups (account_id TEXT, notebook_id TEXT, blob_id TEXT, bytes INTEGER, created_at INTEGER,
  locked_until INTEGER NOT NULL, PRIMARY KEY (account_id, blob_id));
CREATE TABLE published (slug TEXT PRIMARY KEY, notebook_id TEXT, page_id_hash TEXT, kind TEXT, -- 'public' | 'private'
  blob_id TEXT NOT NULL, created_by TEXT, updated_at INTEGER);
CREATE TABLE entitlements (account_id TEXT, source TEXT,          -- 'stripe' | 'paddle' | 'apple' | 'google' | 'manual'
  plan TEXT, seats INTEGER, expires_at INTEGER, external_id TEXT, PRIMARY KEY (account_id, source, external_id));
```

### 7.4 Compactar sin leer

- El registro `batches` crece. Cuando un documento acumula muchos lotes, el servidor pide al próximo editor conectado: «sube
  una instantánea hasta seq N».
- El cliente la hace (ya tiene el estado), la cifra con la clave de instantáneas y la sube.
- Después de una retención (por ejemplo, 30 días, que es también el historial de la nube del plan), el servidor borra los
  lotes anteriores a N.
- Eso es interno, para sincronizar, y nadie lo ve.
- **Historial en la nube** (dueño, 2026-12-22; fase C4): es **de cada página** y se ve en el panel Historial de siempre desde
  cualquier equipo.
  - Las versiones que Folio ya guarda (`history_chunks`) se suben selladas. El servidor solo ve la fecha y el tamaño, y borra las que
    pasan de los días del plan: 7 en Gratis al empezar, a cambiar por el dueño en su panel.
  - El historial guardado en el equipo no se recorta en ningún plan. La libreta entera se recupera con las copias (7.7).

### 7.5 Protocolo

**HTTP** (JSON pequeño o binario):

| Ruta | Para qué |
|---|---|
| `GET /status` | Estado del servicio (como `/api/folio/status`) |
| `POST /auth/email/{start,verify}` | Código al correo: crear cuenta o recuperar el acceso (6.2); no da claves |
| `POST /opaque/{register,login}/{start,finish}` | Contraseña de cifrado de la cuenta y de cada libreta (OPAQUE) |
| `GET/PUT /account/slots` | Ranuras de la AK (PRF, OPAQUE, recuperación) |
| `POST /link/{create,join}` + mensajes por `/ws` | «Usar un equipo con sesión»: recuperación con código y PAKE |
| `POST /auth/passkey/register/{start,finish}` | Crear cuenta o añadir passkey |
| `POST /auth/passkey/login/{start,finish}` | Entrar, devuelve sesión del dispositivo |
| `GET /auth/desktop?state&challenge` | Inicio de sesión desde escritorio por el navegador (abajo) |
| `GET /devices`, `DELETE /devices/{id}` | Ver y cerrar sesiones de dispositivos |
| `GET/PUT /notebooks/{id}/slots`, `GET/PUT /notebooks/{id}/keys` | Ranuras del miembro y sobres de NK por época |
| `POST /notebooks`, `DELETE /notebooks/{id}` | Dar de alta o borrar una libreta en la nube |
| `GET /notebooks/{id}/batches?after=N` | Respaldo por sondeo |
| `PUT /notebooks/{id}/used` | Qué adjuntos usa la libreta (un equipo al día y que puede escribir, una vez al día) |
| `PUT/GET /blobs/{notebook}/{blob}` | Adjuntos e instantáneas |
| `POST /invites`, `POST /invites/{id}/accept`, `DELETE /members/{nb}/{acc}` | Equipos |
| `PUT/GET/DELETE /backups/...` | Copias |
| `PUT/DELETE /publish/{slug}` y `GET /p/{slug}` | Publicar y servir lo publicado |
| `POST /billing/webhook/{proveedor}` | Avisos de pago (sección 9) |
| `GET /account/export`, `POST /account/delete`, `POST /account/delete/cancel` | Privacidad |

**WebSocket** `/ws`, uno por dispositivo, con mensajes binarios (CBOR o postcard):

```
→ hello { device, session, subs: [(notebook, cursor)] }
← welcome { server_time, limits }
→ push  { notebook, batch }                 ← ack { notebook, seq }
← batch { notebook, seq, batch }            (de otros dispositivos)
← need_snapshot { notebook, doc_key, upto }
→ presence { notebook, sealed }             ← presence { notebook, from, sealed }   (no se guarda)
← keys_changed { notebook, epoch } | member_changed | passkey_added
↔ ping / pong
```

- **Si se corta:** el cliente reconecta con espera creciente y pide desde su cursor. Mientras tanto, sondeo HTTP cada 30 s
  si la app está en primer plano.
- **Presencia:** quién está en la página y dónde está su cursor. Va sellada con la clave de presencia y el servidor solo la
  reenvía a los conectados a esa libreta.
- **Límites por cuenta:** tamaño de lote, lotes por segundo y cuota de espacio. Lo que se pase se rechaza con un error claro
  que la interfaz explica.

**Entrar desde escritorio (los tres sistemas iguales):**
1. Folio abre el navegador del sistema en `https://<cloud>/auth/desktop`, con un `state` y un reto PKCE.
2. El usuario usa su passkey en el navegador. El gestor de passkeys del sistema funciona ahí en Windows, macOS y Linux.
3. El servidor redirige a `http://127.0.0.1:<puerto>/` (Folio escucha un momento) con un código de un solo uso.
4. Folio lo canjea por una sesión del dispositivo y registra sus claves públicas.

Es el flujo de OAuth para apps nativas (RFC 8252). Evita escribir integraciones de WebAuthn por sistema: en Linux no hay
passkeys del sistema, y en Windows y macOS habría que mantener dos API nativas. En móvil se usa la API del sistema (Credential
Manager en Android, `ASAuthorization` en iOS).

**Hueco de este flujo y cómo se cierra** (revisión del 2026-12-20). Para autenticar basta, pero para la **PRF** no:
- El secreto PRF sale en el navegador, dentro de una página que sirve el propio servidor. Un servidor malicioso (o robado)
  podría cambiar esa página y llevarse el secreto, y con él la ranura PRF de la AK. Es el problema de la web (6.7) colado en
  el escritorio.
- Tampoco puede viajar en la URL de vuelta a `127.0.0.1`: quedaría en el historial del navegador.

**Decidido por el dueño el 2026-12-21: se acepta también la PRF por la página del servidor**, en los tres sistemas.
1. **Página del navegador** (vía común): Folio manda una clave pública X25519 de un solo uso y la página devuelve el secreto
   PRF **sellado para ella**; nunca en claro, ni en la URL ni al servidor. La ranura PRF abierta así confía en la página del
   servidor, igual que la web (6.7), y se dice en la documentación.
2. **Windows y macOS, nativo** donde el sistema lo ofrezca (`webauthn.dll` versión 8 en Windows 11; `ASAuthorization` en
   macOS 15+, que además puede pedir la app firmada y asociada al dominio): evita esa confianza.
3. **Sin PRF:** contraseña de cifrado (el cálculo de OPAQUE lo hace Folio, nunca la página), clave de recuperación o un
   equipo con sesión.

Confirmar cada punto en la documentación oficial al implementarlo (C3b).

**Sesiones:**
- Un token opaco por dispositivo, guardado en el llavero. En el servidor solo se guarda su hash.
- Caduca a los 90 días sin uso y se renueva al usarse.
- Revocar un dispositivo lo invalida al momento.
- Sin JWT: con una sola máquina y SQLite no hace falta, y así no hay claves de firma que rotar.

### 7.6 Publicar en la web

Dos modos, como pide la #60:

1. **Copia publicada (pública):**
   - El cliente exporta la página o el subárbol a HTML con el exportador de `folio-interop`. Los adjuntos que use se copian
     en claro.
   - Se sube como paquete estático y el servidor lo sirve en `/p/{slug}`, con caché y un CDN delante si hace falta.
   - **Sale del cifrado, y se dice antes de publicar.**
   - «Actualizar» vuelve a subir y «Despublicar» lo borra.
   - Nunca es la libreta viva: lo que se edita después no aparece hasta que se actualiza (o con «Actualizar al guardar»,
     que es opcional).
2. **Enlace privado:**
   - El mismo paquete, pero cifrado con una clave aleatoria que va en el **fragmento** de la URL (`/p/{slug}#k=...`). El
     navegador no envía el fragmento al servidor.
   - Un visor pequeño (HTML + JS, o wasm) descifra en el navegador.
   - Quien tenga el enlace lo lee; el servidor no.

### 7.7 Copias en Folio Cloud

- El cliente sube el `.foliobackup` que ya genera (`crates/store/src/backup.rs`).
  - Si la libreta tiene contraseña, la copia ya va cifrada con ella.
  - Con contraseña o sin ella, se sella además con una clave que sale de la **clave de la cuenta** (AK), no de la NK: así se abre aunque
    la libreta ya no esté en la nube o haya cambiado de claves.
- **En el propio servidor, sin S3 ni Object Lock (dueño, 2026-12-23).** Mientras una copia está protegida (`locked_until`), el servidor no la
  borra por ninguna ruta, ni al rotar; solo se va antes con la cuenta entera. Quien controle la máquina sí podría borrarla: por eso las
  copias del servidor deben ir a otro disco.
- **7 últimas por libreta, 14 días protegidas (dueño, 2026-12-23)**; los dos números son de cada plan. Con una al día puede haber hasta 14:
  el tope de 7 solo cuenta para las que ya no están protegidas.
- Una al día si hubo cambios, por libreta; apagado al principio. Dejan libre un 20 % del espacio de la cuenta, para que nunca paren las notas; la app lo
  enseña como espacio reservado (**dueño**, 2026-12-23; `kept_for_sync` en `cloud-proto`).
- Restaurar siempre como libreta nueva, como hoy.
- **Simulacro en la CI:** crear libreta → copia → subir a un servidor de prueba → bajar → restaurar → comparar.

### 7.8 Administración: panel y órdenes

**El servidor lleva un panel de administración desde C3d** (pedido por el dueño el 2026-12-21; antes solo había órdenes de
terminal). Es el mismo panel para el servidor de Folio y, en C10, para las empresas que autoalojan; cada uno ve lo suyo.

**Tres ediciones del mismo panel** (maqueta ampliada y aprobada por el dueño el 2026-12-22): la de Folio, con planes (C4), descuentos,
suscripciones y licencias (C9); la de empresa, con su licencia, y la de particular o familia, con lo mínimo (C10).

Para la beta cerrada (maqueta aprobada por el dueño el 2026-12-21, `crates/ui/mockup/admin/`; preguntas abiertas en su `NOTAS.md`):
- **Invitaciones:** añadir y quitar correos. Solo un correo invitado puede crear cuenta. Un interruptor abre el registro a todos.
- **Cuentas:** correo, alta, última conexión, número de dispositivos y de libretas, espacio y límite. Suspender, cerrar sus
  sesiones, cambiar el límite y borrar (con los días de gracia).
- **Espacio por cuenta:** 1 GB en la beta, **configurable en el panel** (decidido por el dueño el 2026-12-21). El cambio vale para todas las
  cuentas sin un límite propio.
- **Avisos al administrador por correo** cuando algo falla (decidido por el dueño), y siempre también en el panel.
- **Servidor:** disco, conexiones, versión, últimos errores y la última copia.
- **Nunca** enseña títulos ni contenido, ni puede recuperar una contraseña: el servidor no tiene las claves.

Seguridad:
- Va en una dirección y un puerto aparte, que no se abren a internet salvo que se configure.
- El primer administrador se crea desde la terminal del servidor. Se entra con passkey; las acciones que borran piden otra vez
  la passkey. Cada acción queda en un registro.
- El panel no puede cambiar roles dentro de una libreta: la lista de miembros la firma su dueño (`FOLIO_CLOUD_CRIPTO.md`). Un administrador puede
  suspender una cuenta en el servidor; quitarla de una libreta con rotación de claves lo hace el dueño desde Folio. Cómo actúa
  una organización como dueña se diseña en C7.

**Cuentas:** se empieza de cero. El dueño borró las bases de datos del Folio anterior y las cuentas de la web de Minealex Games
están desactivadas, así que no hay nada que migrar. La cuenta es la de Folio, porque sus claves se crean en la app. Si la web de
Minealex Games vuelve a tener cuentas, propuesta: que entre con la de Folio, y no al revés.

**Órdenes de terminal** (para el primer arranque y emergencias):

- `folio-cloud admin <orden>` en el servidor:
  - `stats` (cuentas, libretas, bytes, conexiones);
  - `account show|grant|delete`;
  - `notebook usage`;
  - `purge-deleted`;
  - `backup-check`.
- El panel no lleva explorador de ficheros, como el de la app antigua: es superficie de ataque y aquí solo habría cifrado.
- Métricas mínimas en `/metrics` (formato Prometheus), solo en la red interna: conexiones, lotes/s, bytes y errores. Sin ids
  de usuario.

### 7.9 Despliegue

- **Imagen de contenedor** de unos pocos MB (binario estático + certificados) y un `docker-compose.yml` de ejemplo con Caddy.
- **CI:**
  - Se compila y se prueba en Linux.
  - Prueba de integración: el servidor real con SQLite temporal y dos clientes `folio-sync` que editan a la vez, se
    desconectan y convergen.
  - Prueba de carga corta (miles de WebSocket simulados) para medir memoria.
- **Entornos:** `cloud-dev` (pruebas), `cloud-beta` y producción. El cliente Nightly apunta a dev o beta y nunca mezcla datos
  con Estable.
- **Secretos del servidor:**
  - Clave del webhook de pago y credenciales del almacén, en el gestor del proveedor.
  - Nunca en el repositorio, que es público.
- **Dominio: `api.folio.com.es`** (decidido por el dueño). La app antigua está retirada y sus suscripciones canceladas, así que
  el servidor nuevo ocupa ese nombre cuando se estrene. Hasta entonces, las pruebas van en `beta`/`dev` en subdominios.
- **Autoalojable** (decidido por el dueño el 2026-12-20):
  - **No solo Docker** (dueño, 2026-12-22): también instalado directamente en un servidor Linux (servicio de systemd) y en un
    Windows siempre encendido (servicio de Windows), con el mismo programa y el mismo panel. Va en C10.
  - **Que sea «plug and play»** (dueño, 2026-12-23): montar el servidor tiene que ser tan fácil como los demás servicios de Docker, y va
    antes de seguir con la web. Maqueta aprobada (2026-12-23): `crates/ui/mockup/autoalojar/`. En `NOTAS.md`, qué ajustes son nuevos.
    Decidido: la imagen se publica compilada en GitHub, pública y gratis, y al panel de un servidor propio se puede entrar con contraseña
    (el de Folio también desde el 2026-12-23, solo desde casa: «sí a la contraseña desde casa»).
    **Instalar y conectar** (maqueta aprobada el 2026-12-23, `crates/ui/mockup/instalar/`; hecho): solo se pega el compose; «Usar lo recomendado»
    acaba el asistente de una vez; Folio busca el servidor en la red o basta con la IP (`crates/sync/src/find.rs`) y enseña su código una vez para
    compararlo. El servidor público es lo mismo con `folio-cloud public` (imagen `--target public`, sin publicar), con sus planes y sin límite de personas.
    **Hecho (2026-12-23):** `folio-cloud home` (`crates/cloud-server/src/home/`, contrato en `docs/FOLIO_CLOUD_PROPIO.md`): asistente, Ajustes,
    contraseña, HTTPS propio con huella, certificado de Let's Encrypt, restaurar desde el navegador y 6 personas como máximo.
    Folio se conecta con la dirección y su huella (`crates/sync/src/pinned.rs`) en Ajustes › Folio Cloud › Servidor › Propio. Fichero de Docker en
    `deploy/propio/`; guía en `docs/FOLIO_CLOUD_SERVIDOR.md`. La imagen la publicará `.github/workflows/cloud-image.yml` cuando esté en
    `master`. Fuera por ahora: audio de reuniones para todos, compartir entre cuentas (C7) y passkey en ese panel. Sin probar: un NAS de verdad,
    un nombre de internet de verdad (el certificado se probó contra Pebble, el servidor de pruebas de Let's Encrypt).
  - **Particulares y familias:** gratis. El mismo binario y la misma imagen, con un `docker-compose.yml` de ejemplo y una guía
    (`docs/AUTOALOJAR.md`, cuando toque).
  - **Empresas (Teams autoalojado, decidido por el dueño el 2026-12-21):** licencia **única por versión mayor**, sin
    suscripción.
    - **Precio por bandas de tamaño** (decidido por el dueño el 2026-12-21): hasta 10 editores, hasta 50 e ilimitado. Incluye
      todas las 1.x. **El límite se cumple en el servidor**, no es de buena fe.
    - Precio de ejemplo del dueño: **200 €** por Folio Cloud 1.0; propuesta: que sea el de la banda más pequeña. El de las otras
      dos, sin decidir.
    - La 2.0 es una licencia nueva; quien viene de la 1.x paga la mitad o menos.
    - **Parches de seguridad gratis**, también para la versión mayor anterior durante **12 meses** desde que sale la siguiente.
      Después se puede seguir usando para siempre, sin parches.
    - El soporte con respuesta garantizada, si se ofrece, se cobra aparte.
  - **Activación (decidido por el dueño el 2026-12-21):** al instalar el servidor (Docker), pide **iniciar sesión con la cuenta
    de Folio que compró la licencia**. Con eso queda limitado a los editores de su banda, y el resto se configura en un **panel
    de administración** (por hacer).
  - **Cuándo se comprueba (decidido por el dueño el 2026-12-21):** la licencia es de pago único y para siempre, así que el
    servidor solo habla con Folio en tres momentos, aparte de los primeros meses (abajo):
    1. al **activarla**;
    2. al **pasar a una versión mayor** (de la 1.x a la 2.0): el panel avisa al administrador de que actualizar cuesta un
       dinero, paga y se vuelve a activar;
    3. al **ampliar de banda** (de 10 a 50 editores, por ejemplo): paga y se vuelve a comprobar.
  - **Una licencia, un solo servidor (dueño, 2026-12-22):**
    - Si ya está activada en otra máquina, la segunda no se activa y dice «Esta licencia ya está activada».
    - Se puede **migrar**: el servidor antiguo suelta la licencia, deja de funcionar y entonces se activa el nuevo.
    - Si se devuelve el cobro, **ese servidor se bloquea**.
  - **Solo pregunta durante los primeros meses** (dueño, 2026-12-22): mientras el cobro aún se puede devolver, el servidor comprueba su
    licencia con Folio de vez en cuando. Después queda **fija para siempre** y no vuelve a preguntar.
    - Solo envía el identificador de la instalación.
    - Si en esos meses pasa demasiado tiempo sin poder preguntar, avisa con los días que quedan y acaba bloqueándose.
    - Cuántos meses: los que permita el proveedor de pago para devolver o reclamar un cobro. Se fija al elegirlo.
  - Propuesta para lo demás:
    - Bloqueado quiere decir que no sincroniza. No borra nada, el panel dice por qué y deja sacar una copia, y las libretas de cada
      equipo siguen funcionando. Al pagar otra vez, vuelve.
    - Si la máquina antigua se ha roto y no puede soltar la licencia, se pide desde la cuenta que la compró y la aprueba el dueño en
      su panel. La antigua se bloquea cuando vuelva a hablar con Folio; si su licencia ya era fija, eso puede no pasar
      nunca, así que el dueño lo aprueba sabiéndolo.
    - Una copia del servidor restaurada en otra máquina cuenta como otra máquina: hay que migrar.
  - Cómo se haría (propuesta):
    - Si alguien pone la imagen de la 2.0 con una licencia de la 1.x, el servidor lo dice y **no toca los datos** antes de que
      se pague, para que pueda volver a la 1.x sin perder nada.
    - El servidor enseña una dirección y un código corto; el administrador entra en la web de Folio y lo confirma allí, como en
      RFC 8628. El servidor de la empresa nunca ve la contraseña ni las claves de esa cuenta.
    - Folio devuelve una **licencia firmada** con una clave del dueño: banda, versión mayor e identificador de esa instalación.
      El servidor la guarda y la comprueba en local. No se envía nada de las libretas ni de los usuarios.
    - **Quién cuenta como editor:** cada cuenta que pueda escribir en alguna libreta, una sola vez. Quien solo lee no cuenta.
    - **Al llegar al límite** no se puede añadir ni ascender a otro editor, y el panel lo explica y ofrece ampliar. A los que ya
      están no se les corta nada.
    - Panel: el de 7.8, más editores usados y disponibles, invitar, suspender a alguien, licencia y versión, y copias.
      Nunca enseña contenido, porque el servidor no puede leerlo.
    - **Particulares y familias:** sin licencia ni inicio de sesión; «modo personal», con **6 cuentas como máximo** (decidido por
      el dueño) y sin libretas de equipo.

    El código es visible, así que esto no impide a quien quiera saltárselo. La protección real es la licencia (texto legal,
    que pone el dueño).
  - A tener en cuenta:
    - **Versión mayor del servidor y del protocolo son cosas distintas.** La app se actualiza sola y el servidor de una empresa
      no: la app tiene que seguir hablando con las versiones mayores que aún tienen soporte, y decir con claridad cuándo un
      servidor es demasiado antiguo. Hay que negociar la versión del protocolo al conectar antes de vender la primera licencia.
    - Un parche de seguridad de la 1.x no puede exigir una licencia de la 2.x.
  - Abierto **[decide el dueño]**: precio de cada banda y cómo se pasa a una mayor (propuesta: pagando la diferencia); empresas sin
    salida a internet; cortesía para
    quien compre la 1.x en los 6 meses anteriores a la 2.0; si cubre una organización con sus filiales o una instalación.
  - La app deja elegir el servidor en Ajustes › Folio Cloud («Servidor propio: dirección»). Por defecto, el de Folio.
  - Los pagos no existen en un servidor propio. Los planes los pone quien aloja, con `folio-cloud admin account grant`.

---

## 8. Las apps

### 8.1 Escritorio (lo primero)

- **Ajustes › Folio Cloud.** Sustituye el «Próximamente» del primer uso y de Ajustes. Contiene:
  - entrar con correo y passkey (crear cuenta: passkey, contraseña de cifrado y clave de recuperación);
  - servidor: el de Folio o uno propio (7.9);
  - plan y espacio;
  - passkeys y dispositivos (con «Quitar»); el código entre equipos solo aparece al recuperar el acceso (6.2);
  - contraseña de cifrado (cambiar) y clave de recuperación de la cuenta (volver a generar);
  - «Sincronizar con la libreta bloqueada»;
  - copias en la nube;
  - lo publicado;
  - privacidad (descargar mis datos, borrar cuenta).
- **Por libreta:** «Sincronizar esta libreta», un interruptor con la marca «Solo esta libreta». Se guarda en
  `settings.notebook`, como los demás ajustes por libreta. No hay avisos de «no cifrada»: todas van de extremo a extremo.
  Una libreta con contraseña pide la suya la primera vez en cada dispositivo.
- **Libretas de la cuenta en un dispositivo nuevo:**
  - tras entrar, una lista «En Folio Cloud» con las libretas de la cuenta y las compartidas;
  - abrir una con contraseña pide su contraseña (o la clave de recuperación);
  - se baja y queda como una libreta local más.
- **Barra de estado:** el indicador de sincronización en su sitio fijo, con una hoja de estado por libreta y los conflictos.
- **Compartir** (en la cabecera de página o en el menú de la libreta):
  - miembros con su rol;
  - invitar con un enlace (con la clave sellada en el fragmento, 7.6) o a una cuenta;
  - cambiar el rol, quitar, pasar la propiedad.
  Va en el sitio fijo de «presencia y compartir».
- **Presencia:** avatares en la tira de pestañas y cursores de otros en el editor (con color por persona). Con «Reducir
  movimiento» se mueven sin animación.
- **Conflictos de sentido:** una tarjeta en la página («Este bloque se borró en el portátil de Ana. Conservar / Borrar») y una
  lista en la hoja de estado.
- **Primer uso:** el paso de Folio Cloud se queda en «Ahora no» por defecto. No se empuja a crear cuenta.
- Todo con sus textos en `crates/i18n` (es y en) y sus animaciones (entrada, salida, cambios de estado), como cualquier
  pantalla nueva.
- Mockup antes de construir: `crates/ui/mockup/cloud/` (entrar, libretas en la nube, compartir, conflicto, estado).

### 8.2 Web

- Lo que dice `PLAN_WEB_MOVIL.md`: Folio de escritorio en el navegador (GPUI en wasm si el spike sale bien).
- **La web es un dispositivo más.**
  - Entra con correo y passkey. La clave de la cuenta sale de la PRF de la passkey o de la contraseña de cifrado.
  - Abre cada libreta con contraseña con la suya.
  - Guarda su copia local en OPFS, cifrada con su propia DEK.
- **Modo «ordenador ajeno»:** no guarda nada al cerrar la pestaña y pide las contraseñas cada vez.
- La web tiene el límite de siempre del cifrado en un navegador: depende del código que sirve el servidor (6.7). Por eso la web
  se sirve con integridad de subrecursos (SRI) y una versión firmada que las apps pueden comprobar. Para lo más delicado, la
  recomendación es la app de escritorio.
- La web estática (HTML, wasm) se sirve desde un CDN o desde el mismo `folio-cloud`. El servidor solo da la API.
- Lo que la web no puede hacer está en `PLAN_WEB_MOVIL.md`: reuniones con audio del sistema, motor local de Quill pesado, etc.

### 8.3 Móvil (Android e iOS)

- Interfaz nativa elegida por el dueño (segunda versión, `crates/ui/mockup/movil/index.html`) sobre el núcleo en Rust por
  UniFFI: `folio-store` + `folio-sync`.
- **En segundo plano:**
  - Ni iOS ni Android dejan un WebSocket abierto en segundo plano.
  - El servidor envía un **aviso sin contenido** («la libreta X tiene cambios») por APNs (iOS) y FCM (Android). La app se
    despierta poco tiempo y baja los cambios.
  - El aviso solo lleva un id opaco.
  - Esto añade una dependencia de Apple y Google para despertar la app, no para los datos.
  - Sin avisos (el usuario los apaga), sincroniza al abrir.
  - Encaja con `BGTaskScheduler` (iOS) y `WorkManager` (Android).
- **Adjuntos en el móvil:** se bajan cuando se abren, salvo «Bajar todo» o «Solo con wifi».
- **Espacio:** el móvil puede tener solo algunas libretas.
- **Entrar:** correo y passkey del sistema (Credential Manager en Android, `ASAuthorization` en iOS), con PRF para abrir la
  clave de la cuenta sin escribir nada. Luego, la contraseña de cada libreta con contraseña que se quiera tener en el
  teléfono.
- **Cobro en el móvil:** ver la sección 9.4.

---

## 9. Planes y pagos

Basado en `docs/INVESTIGACION_PAGOS.md`.

### 9.1 Lo que se aprende de las demás

- **Obsidian y Anytype** (local primero, como Folio) no cobran la app: cobran el servicio.
  - Obsidian pone los límites en espacio, historial, número de bóvedas y tamaño de fichero.
  - Anytype da sincronización cifrada **gratis** con poco espacio y cobra por espacio.
- **Notion** cobra por plaza y usa la IA (créditos mensuales) como razón para subir de plan.
- **Capacities** separa la IA en un complemento con presupuesto mensual y recargas que no caducan. Es casi la «tinta» de la
  app antigua.
- En equipos, **los lectores o invitados no pagan** (Notion, Anytype para empresas).
- Descuento a estudiantes del 40 % (Obsidian) o el 50 % (Anytype); la app antigua tenía un plan Estudiante.
- Familia: Craft y la app antigua.

### 9.2 Planes

Los nombres los decidió el dueño el 2026-12-20. El contenido y los precios son una **propuesta de Muse** que el dueño pasó el
2026-12-21; los precios son orientativos. Lo decidido por el dueño se indica.

| Plan | Precio orientativo | Qué incluye |
|---|---|---|
| **Folio** (sin cuenta) | Gratis | La app entera: Quill local o con claves propias, reuniones, copias a carpeta. Sincronización P2P en la red local cuando exista. Sin Folio Cloud |
| **Gratis** (con cuenta) | Gratis | Sincronización de extremo a extremo; 500 MB (**dueño**, 2026-12-23); historial de la nube corto (unos 7 días); recibir libretas compartidas. **Sin copias en la nube y sin publicar** (en la beta, 1 GB y con copias: **dueño**, 2026-12-23) |
| **Personal** | 6 €/mes pagando anual, 8 €/mes mensual | Unos 10 GiB contando adjuntos y copias; copias en Folio Cloud con retención inmutable; historial largo; publicar en la web; compartir libretas propias |
| **Estudiante** | 3 €/mes pagando anual | Es Personal con descuento: mismas funciones y espacio. Correo universitario, verificado de nuevo cada año. Al dejar de serlo pasa a Personal sin migrar nada |
| **Teams** (en la nube) | 8 € por editor/mes pagando anual, 10 € mensual | Libretas de equipo con un dueño (la organización), roles, rotación de claves al quitar a alguien, bolsa de espacio común que suma cada editor, quitar a alguien de todas las libretas a la vez y registro de actividad básico. Sin SSO ni auditoría completa |
| **Personal autoalojado** | Gratis (**dueño**) | 7.9 |
| **Teams autoalojado** | Licencia única por versión mayor, por bandas de tamaño; ejemplo, 200 € (**dueño**) | 7.9 |

**Más adelante, no en el lanzamiento** (propuesta):
- **Familiar:** la propietaria y 5 más (6 cuentas), 12 €/mes pagando anual, espacio compartido. Cuando haya demanda.
- **Tinta:** Quill en la nube sin clave propia, como complemento; gotas en los planes de pago y tinteros que no caducan (9.5).
- **Empresa:** SSO, auditoría completa y consola de administración, si Teams crece hacia ahí.

Reglas:
- **Nada de lo que hay en la app se bloquea por plan.** Se paga el servicio: espacio, historial de la nube, copias, publicar,
  compartir y equipos.
- **Dispositivos ilimitados en todos los planes. Lectores e invitados, siempre gratis.**
- Al pasarse de espacio no se borra nada. Se deja de subir, se avisa y se ofrece podar o ampliar.
- Bajar de plan nunca borra ni bloquea lo local: la nube pasa a solo lectura durante un tiempo.
- Precios y descuentos en el catálogo del servidor, nunca en el código ni en los `.ftl`; los edita el dueño en su panel.

Por concretar antes de C9: cuánto dura la nube en solo lectura y qué pasa después; el espacio de una libreta compartida cuenta
para su dueño (propuesta), para que quien la recibe con el plan Gratis pueda editarla; espacio que suma cada editor de Teams.

### 9.3 Cobro en escritorio y web

- **Checkout en la web de Folio** desde «Mejorar plan» en Ajustes. Se abre el navegador.
- **Proveedor:**
  - **Stripe** (lo que había); o
  - un **vendedor legal** (Paddle, Lemon Squeezy), que se ocupa del IVA de cada país de la UE, las facturas y los reembolsos.
  Para una persona sola, lo segundo ahorra trabajo fiscal. **[decide el dueño con su gestoría]**
- El servidor no ve tarjetas. Recibe **webhooks** firmados («suscripción activa hasta X») y actualiza `entitlements`. El
  cliente pregunta su plan a `folio-cloud`, nunca al proveedor.
- Cambiar de proveedor de pago solo toca el adaptador de su webhook.

### 9.4 Móvil: no se vende nada (decidido por el dueño el 2026-12-20)

«Para no quitar el porcentaje»:
- en el teléfono no se puede pagar ni gestionar la suscripción;
- se entra con la cuenta de Folio y se tiene lo que se pagó en la web o en el PC;
- en la app solo se ve el estado («Folio Cloud Personal, activo»), sin precios, sin botones de comprar, sin enlaces a la web
  de pago y sin «Gestionar suscripción».

Encaja con las reglas leídas abajo. Lo más parecido es 3.1.3(f): app gratuita que acompaña a un servicio en la nube, sin
comprar dentro ni invitar a comprar fuera. Riesgos y cómo se cubren:
- **Si Apple decide que no es «almacenamiento en la nube»** y pide compra integrada (3.1.3(b)), la revisión lo dirá.
  Entonces el dueño elige entre añadir compra integrada (la tabla `entitlements` ya admite `apple | google`) o seguir sin
  publicar en la App Store. No se toma esa decisión antes de que pase.
- **Crear cuenta desde el móvil:** si la app deja crear cuenta, Apple exige poder borrarla desde la app (guía 5.1.1(v)). Se
  ofrece «Borrar cuenta» en el móvil, que es la misma acción de la web, con los 30 días de gracia.
- En Android no hay ese problema para una app que no vende nada.

Notas de partida (lo que se leyó para la investigación):

Reglas de Apple leídas hoy (detalle en la investigación):
- Para desbloquear funciones dentro de la app, compra integrada (3.1.1).
- En la tienda de **EE. UU.** se puede enlazar a pagar fuera.
- Fuera de EE. UU. no se puede animar a pagar fuera, salvo con permisos por país.
- 3.1.3(b): lo comprado en la web se puede usar en la app **si también se puede comprar dentro**.
- 3.1.3(f): una app gratuita que acompaña a un servicio web de almacenamiento en la nube no necesita compra integrada si no
  vende ni invita a comprar.

En Google Play, el acuerdo con Epic de 2026 abre la facturación externa en EE. UU., Reino Unido y el EEE. Está sin confirmar
en fuentes oficiales.

El plan es de la cuenta: `folio-cloud` lo sabe y cada app lo pregunta allí.

### 9.5 IA en la nube («tinta») aparte

**Empezado el 2026-12-25** (dueño): varios proveedores y modelos, balanceador, y también en los servidores propios. El diseño, que sustituye a lo de abajo
donde no coincida, está en `docs/QUILL_CLOUD.md`.

- Quill Cloud (cuando llegue) es el único sitio donde el texto sale del cifrado, porque se lo envía el usuario a un modelo.
- Va en **otro servicio** (otro binario o una función aparte), con su propia política de retención (cero, como Notion
  Enterprise, si los proveedores lo permiten).
- Así el relevo sigue sin tocar nunca texto en claro.
- Tinta como antes: gotas del mes y tinteros que no caducan, con un coste por operación leído del servidor.
- Cada respuesta dice a qué proveedor fue, como ya hace Quill.

---

## 10. Fases

Cada fase termina con algo que funciona de principio a fin («nada de cascarones»). Lo que es solo preparación no sale en la
interfaz.

| Fase | Qué | Cómo se sabe que está | Visible |
|---|---|---|---|
| **C0** | Decisiones del dueño (sección 13) y spike de CRDT con informe | Informe con números de los tres candidatos; elección firmada en la #59 | No |
| **C1a** | Base local de la #59, la parte que no depende del CRDT: id de dispositivo, HLC y miembro en `ops`, tabla `members`, matriz de roles comprobada en cada operación del almacén; migración con copia previa | Pruebas de permisos de la #59; la app funciona igual; libretas antiguas migran | No |
| **C1b** | Documentos CRDT de páginas y de la libreta al lado de SQLite (vista materializada), choques de sentido | Pruebas de la #59 (mismo párrafo, borrar contra editar) y aleatorias de convergencia; la vista coincide con el CRDT tras cada cambio | No |
| **C1c** | Bases de datos y lienzos como documentos CRDT propios (antes, el JSON en el texto del bloque) | Mismas pruebas sobre filas, celdas y tarjetas | No |
| **C2** | `folio-sync` + `folio-cloud` mínimo: lotes sellados y firmados, WebSocket, cursor, instantáneas, adjuntos; cuenta de desarrollo sin passkey (solo debug) | Prueba de integración en CI: dos clientes contra el servidor real editan, se cortan y convergen; prueba de carga con medición de memoria | No (solo con variable de entorno de prueba) |
| **C3** | Cuenta con correo y passkey (navegador del sistema), libretas en la nube con su contraseña, sincronizar las libretas propias entre escritorios, indicador y conflictos | El dueño sincroniza dos PC (o PC y portátil) con libretas de prueba; Linux y macOS «probado en CI» con el servidor de prueba | Sí: **beta de Folio Cloud en escritorio** |
| **C3e** | Lo que falta por sincronizar: calendarios propios, Quill, ajustes de la libreta, audio si se activa y libretas que no están abiertas (10.1) | Dos equipos con lo mismo en cada pantalla, no solo en las páginas | Sí |
| **C4** | Copias en Folio Cloud con retención inmutable y restaurar; historial de páginas en la nube; planes con sus límites, que edita el dueño | Simulacro en CI y a mano: copia → restaurar → igual; volver a una versión hecha en otro equipo; cambiar un plan en el panel cambia lo que da | Sí |
| **C5** | Web (según `PLAN_WEB_MOVIL.md`) como un dispositivo más | Editar en la web y verlo en escritorio al momento | Sí |
| **C6** | Móvil: **Android primero** (decidido), luego iOS; avisos sin contenido | Editar en el teléfono sin conexión, reconectar, converge | Sí |
| **C7** | Equipos: invitar, roles, quitar con rotación, presencia y cursores | Tres cuentas de prueba: un lector no puede editar ni con un cliente modificado (se rechaza en los demás) | Sí |
| **C8** | Publicar: copia pública y enlace privado | Publicar, ver sin cuenta, despublicar | Sí |
| **C9** | Planes y pagos (escritorio y web; luego tiendas) | Compra de prueba en modo test del proveedor; webhook cambia el plan | Sí |
| **C10** | Autoalojar: Docker, Linux y Windows como servicio, guía, activación con la cuenta de Folio, límite de editores y lo de empresa en el panel (7.8) | Un servidor propio en la CI con la app apuntando a él | Sí |
| **Después** | Tinta y Quill Cloud; P2P en red local | | |

### 10.1 Cada cosa en su fase

Repaso completo del 2026-12-22, pedido por el dueño: que todo lo pedido y lo propuesto tenga fase. **(nuevo)**: estaba en el
plan o en la oferta, pero en ninguna fase. **(propuesta)**: no lo pidió el dueño; lo añade el repaso.

**C3c, antes de cerrarla**
- El audio de las reuniones **solo se sube si se activa** (confirmado por el dueño el 2026-12-22). Se estaba subiendo siempre,
  cifrado, como cualquier adjunto.

**C3d, beta cerrada** (además de lo ya escrito arriba)
- **Hecho (2026-12-22):** panel de administración (`docs/FOLIO_CLOUD_PANEL.md`), copias del servidor, copia de la base antes de
  actualizarlo, conexión segura en la app y límites por dirección detrás de un proxy.
- **Hecho (2026-12-22):** cuenta: borrar con 30 días de margen, descargar mis datos y cambiar el correo. Ajustes › Folio Cloud ›
  Cuenta › «Tus datos». Probado en Linux con dos ventanas; Windows y macOS sin ver.
  Decidido por el dueño (2026-12-22): antes de borrar la cuenta hay que pasar a otra persona cada libreta que se comparte (el servidor
  ya lo exige y `folio-sync` ya la pasa; la pantalla de pasarla va con «Compartir»). Se borra solo del servidor: las copias de los
  equipos se quedan.
- **Hecho (2026-12-22):** correos en el idioma de cada uno, con avisos de passkey, equipo y correo nuevos; aviso al 80 % del espacio y
  al llenarse.
- **Hecho (2026-12-23):** paso «Folio Cloud» del primer uso (entre «En tu equipo» y Reuniones, con «Solo en este equipo» elegido) y
  «Folio Cloud» como primera opción de «¿Qué quieres traer?». Probado en Linux; Windows y macOS sin ver.
- **Hecho en la app (2026-12-23):** servidores separados. Beta y Estable usan `api.folio.com.es`; la Nightly y las compilaciones de
  desarrollo, `cloud-dev.folio.com.es` (aprobado por el dueño el 2026-12-23; falta crear el subdominio), y tampoco dejan escribir a mano la dirección del otro.
  Falta desplegarlos.
- **Hecho (2026-12-23):** órdenes de terminal (`admin stats` y `admin account show|limit|suspend|resume|delete|keep`), métricas internas
  (`--metrics-listen`, apagadas por defecto y en su propia dirección) y prueba de carga en la CI de Linux (200 equipos, 10 s).
- **Hecho (2026-12-23):** pruebas con datos aleatorios (*fuzzing*) de lotes, sobres, tramas, todas las rutas del servidor y el
  contenido ya descifrado: es una de las medidas en lugar de la revisión externa. Encontraron que un miembro con permiso de
  escritura podía, con un lote dañado, atascar la libreta en los demás equipos o dejar allí una página ilegible. Arreglado:
  se rechaza solo ese documento.
- **Hecho (2026-12-23):** el servidor borra los adjuntos que nadie usa durante 30 días seguidos (`PUT /notebooks/{id}/used`). Los de la
  papelera de páginas cuentan como usados; si uno borrado se vuelve a usar, sube otra vez desde el equipo que lo tenga.
- **Hecho (2026-12-23):** inicio de sesión con Folio para la web (`crates/cloud-server/src/oauth/`), con la página de la maqueta
  `crates/ui/mockup/acceso/`, y `GET /web/v1/account`. La web es otro repositorio: aquí solo está el servidor.
- **Hecho (2026-12-23):** imagen de Docker básica (`deploy/docker/`), con Caddy, copias y un segundo servidor opcional para pruebas.
  La guía para ponerlo en marcha la tiene el dueño, fuera del repositorio. La imagen no se publica: se compila en el servidor. Linux y Windows
  como servicio, y la activación, siguen en C10.
- **Decidido (dueño, 2026-12-23):** la beta cerrada va, de momento, en el mismo servidor, `api.folio.com.es`; la página de acceso
  no pide permiso aparte, porque la web es de Folio.
- **Hecho (2026-12-23):** aviso claro cuando la app o el servidor son demasiado antiguos: «Actualiza Folio…» o «El servidor es
  demasiado antiguo…», al probar un servidor, al entrar y al sincronizar.
- Del dueño: privacidad y condiciones de uso, antes de invitar a otras personas.

**C3e, lo que falta por sincronizar** **(fase nueva)**. Al acabarla se invita a otras personas a la beta (dueño, 2026-12-22). Hoy viajan las páginas, las bases de datos, los lienzos y los adjuntos.
- **Hecho (2026-12-23):** calendarios propios y sus eventos. Los campos se fusionan uno a uno; el horario entero (inicio, fin y
  repetición) cuenta como uno solo. Borrar no se lleva lo que otro cambió a la vez: vuelve, sin preguntar. Un calendario
  borrado sigue si otro le añadió un evento. Mostrar u ocultar un calendario también viaja (revisar en C7).
- **Hecho (2026-12-23):** memoria y conversaciones de Quill, con sus fotos. Son **de cada persona** (confirmado por el
  dueño el 2026-12-23): van a sus otros equipos, cifradas también para los demás miembros de la libreta. Borrar una conversación
  o un recuerdo lo borra en todos sus equipos, aunque en otro se estuviera escribiendo en ella. Un equipo espera media hora
  antes de aprender de lo que se escribió en otro, para no aprenderlo dos veces. Quien solo puede leer o comentar una libreta
  las tiene solo en su equipo.
- **Hecho (2026-12-23):** suscripciones ICS, cuentas de calendario y voces conocidas (decidido por el dueño ese día). También
  **de cada persona**: los demás miembros no ven direcciones, cuentas ni voces. La clave de una cuenta no viaja: en el otro
  equipo la cuenta aparece y pide iniciar sesión. Borrarla en uno la quita de todos, con la clave que guardara cada uno. Los
  eventos bajados y el calendario del sistema son de cada equipo. El audio de muestra de una voz solo suena donde está la
  grabación.
- **Hecho (2026-12-23):** índice de Quill (decidido por el dueño el 2026-12-20). Cada equipo trocea sus páginas, que es rápido, y
  comparte los vectores, que es lo que tarda: un fichero cifrado por página. Su id sale de la página, el modelo y el contenido, así
  que un equipo nuevo pregunta por él y solo calcula lo que falte. Con otro modelo cada uno hace el suyo. Se sube cuando la
  página lleva 10 minutos sin cambiar. Los miembros de la libreta lo comparten, porque sale de páginas que ya leen; los eventos
  del calendario no viajan. Si no cabe, no se avisa: se calcula en cada equipo. En el móvil, solo con wifi (C6).
- **Hecho (2026-12-23):** ajustes «Solo esta libreta». Son de cada persona: van a sus otros equipos y nadie más puede cambiarlos.
  No viaja qué servidores MCP externos se usan, porque se configuran en cada equipo. En una libreta compartida solo el
  propietario puede guardarlos (regla de roles de antes); revisarlo en C7.
- **Hecho (2026-12-23):** «Subir el audio de las reuniones» (Ajustes › Reuniones › Almacenamiento), por libreta y apagado. Sin él,
  en otro equipo la reunión dice que su audio está donde se grabó. Encendido, sube también lo ya grabado y los demás equipos de
  la persona lo bajan solos. Apagarlo no borra lo que ya subió: eso se va al borrar el audio o la reunión. Un fichero de más de
  32 MB viaja en trozos y sigue donde iba tras un corte, así que el tope de 64 MB por objeto del servidor ya no limita ninguno.
- **Hecho (2026-12-23):** las libretas que no están abiertas se sincronizan mientras Folio está en marcha, si no tienen
  contraseña o ya se desbloquearon. El panel de la barra de estado dice cómo está cada una.
- **Hecho (2026-12-23):** «Sincronizar con la libreta bloqueada» (Ajustes › Folio Cloud › Seguridad), apagado, con el buzón
  cifrado (6.3). Vale para todas las libretas con contraseña de ese equipo.
- **Hecho (2026-12-23):** contraseñas de libreta después de publicar. Ponerla, cambiarla o quitarla en un equipo hace lo mismo en la
  nube; al ponerla, «Volver a cifrar lo que ya está en la nube» (marcado). Sin conexión se hace al volver o, si la libreta ya se
  bloqueó, al desbloquearla con su contraseña. La clave de recuperación que se crea en el equipo abre también la de la nube, y
  recuperarla con ella deja la contraseña nueva en los dos sitios. Los demás equipos piden la contraseña, o siguen solos si se
  quitó. Las libretas compartidas, en la C7. Con esto no queda nada por hacer de la C3e.

**C4, copias, historial y planes**. Hecha el 2026-12-23 (formatos en `docs/FOLIO_CLOUD_CRIPTO.md`, panel en `docs/FOLIO_CLOUD_PANEL.md`)
- Copias en la nube, en el disco del servidor, con bloqueo de borrado y simulacro de restauración en las pruebas (`tests/space.rs`).
- Historial de páginas en la nube, con los días de cada plan **(nuevo)**.
- Planes en el servidor: espacio, días de historial y funciones de cada uno, sin nada fijo en el código **(nuevo)**. Pantalla
  «Planes» del panel del dueño y dar un plan a mano.
- Ver qué ocupa el espacio y liberarlo **(nuevo)**.

**C5, web**
- Prueba de concepto hecha (2026-12-23, `docs/INFORME_WEB.md`): la interfaz y el almacén de Folio funcionan en el navegador. Partida
  en C5a (almacén) y C5b (sincronización), sin nada visible, y C5c (entrar, páginas y editor) y C5d (el resto).
- **C5a y C5b hechas (2026-12-23), sin nada visible:** un navegador es un dispositivo más, con el mismo almacén y el mismo motor. Probado en
  Chromium contra el servidor de verdad (`tools/ci/web-check.sh`). Detalle y límites en `docs/INFORME_WEB.md`, «Hecho después».
- **C5c hecha (2026-12-23): Folio entero en el navegador.** Primer uso, libreta, editor, ajustes, entrar o crear cuenta, traer una libreta y
  verla cambiar al momento en otro navegador, probado en Chromium contra `folio-cloud`. Cada Folio Cloud lleva la web dentro, en su
  propia dirección (`--web-dir`; en la imagen, `/web`); `app.folio.com.es` va en **Cloudflare Pages** (dueño, 2026-12-23). Cómo se
  compila y se despliega: `docs/FOLIO_WEB.md`. Qué no está: `docs/INFORME_WEB.md`.
- **Empezada la C5d (2026-12-23):** Quill con la clave del usuario, web instalable que abre sin conexión y «Descargar Folio» (`docs/FOLIO_WEB.md`).
  Probado en Chromium con un proveedor de imitación, sin claves de verdad.
- **Decidido por el dueño (2026-12-23):** el escritorio comparte los eventos de las cuentas y direcciones de calendario, cifrados, y la web los
  enseña; copias en la nube apagadas al principio; el servidor puede saber qué fichero es una grabación; varios administradores en el panel.
- **Calendarios en la web (2026-12-23):** cada equipo que lee un calendario comparte lo que trajo, un fichero cifrado por calendario y para su
  dueño (`crates/store/src/calendar/shared.rs`, migración 19); los demás lo enseñan hasta que lo lean ellos. En la web, solo lectura. Los calendarios
  del sistema, solo si el usuario enciende «Ver también en mis otros equipos» (dueño, 2026-12-24; `docs/CALENDARIO_SISTEMA.md`).
- **Entrar en la web sin crear una libreta (2026-12-23):** «Ya tengo cuenta» en la bienvenida; con la sesión abierta, la libreta
  que se crea sube al terminar.
- **Passkeys en la web, hecho (2026-12-24):** crearla al abrir la cuenta o en Ajustes y entrar solo con ella, con el diálogo del
  navegador. Un navegador solo las usa en una página de su mismo dominio: `app.folio.com.es` con el servidor de Folio y la web que
  lleva cada Folio Cloud con el suyo; en los demás casos no se ofrecen y se entra con el correo. Probado en Chromium con un
  autenticador virtual, no con uno real.
- **Firefox y Safari (2026-12-24):** probada en Firefox 162 y en WebKitGTK 2.52, que es el motor de Safari en Linux: entrar, abrir la
  libreta, escribir a la vez en los dos, copiar y pegar, recargar, y escribir sin conexión y que se junte al volver. En un Mac las
  teclas son las suyas (⌘ y ⌥; `keys::mac()` lo pregunta al navegador). El Safari de verdad, sin probar.
- **Tablet (2026-12-24):** con un iPad emulado en Chromium: tocar, escribir, desplazar, doble toque para seleccionar una palabra y pulsación
  larga como botón derecho. En vertical el panel derecho se recoge solo. Sin una tablet de verdad.
- **Teléfono (2026-12-24):** la web en una ventana de menos de 600 px usa el marco de la maqueta móvil elegida (`crates/app/src/phone.rs`):
  las cuatro secciones arriba, árbol y panel de la página como cajones (con botón o deslizando desde el borde), barra inferior
  (Árbol, Buscar, «+», Pestañas, Quill), barra del editor al escribir, Ajustes a pantalla completa y el «atrás» del navegador.
  Las pantallas son las de siempre. Probado en Chromium con un iPhone 14 y un Pixel 7 emulados, también el primer uso; sin un
  teléfono de verdad.
- **Tras probarlo el dueño en su Android (2026-12-24):** primer uso propio del teléfono (hoja abajo con Quill en su borde), diálogos como
  hojas, código del correo que se pega con un botón, barra del editor y línea por encima del teclado, añadir una libreta grande sin congelar
  la web y con progreso real, Inicio siempre al abrir o cambiar de libreta, y una sola columna en la memoria y en los proveedores de Quill.
  Visto en un Pixel 7 emulado.
- **Con el dedo y con lápiz, en la web y en el PC (2026-12-24):** una sola capa para todo Folio (`crates/ui/src/touch.rs`).
  - Mantener pulsado: menú del bloque; sobre el texto que se escribe, elige la palabra y saca cortar, copiar, pegar y seleccionar todo
    (`text_menu.rs`). Mantener y mover: arrastra bloques, páginas del árbol, tarjetas y eventos.
  - Deslizar de lado sobre un bloque lo selecciona, con sus acciones en la barra de abajo (teléfono) o encima (ventana ancha).
  - Lienzo y grafo: un dedo mueve o dibuja, dos acercan. Con un lápiz a la vista, el dedo solo mueve y el lápiz dibuja (sin presión).
  - Teléfono: tirar hacia abajo (buscar, página, tarea o nada) y botones de la barra, a elegir en Ajustes › Apariencia › Barra y gestos;
    mantener «+» crea una página; el calendario tiene vista de mes.
  - Escritorio: GPUI 0.3.0 no lee los dedos en Windows ni en Linux; los lee `crates/app/src/fingers/`. **Linux, X11 y Wayland:** probado
    en la app con una pantalla táctil simulada (Xorg con el controlador `inputtest`; Wayland, en cage). **Windows:** solo compila, también
    el teclado en pantalla (Windows solo lo saca si no hay teclado físico). Ningún Mac tiene pantalla táctil.
  - Sin probar: aparatos y lápices de verdad.
- C5d, pendiente: probarlo en aparatos de verdad.
- **Cloudflare solo (2026-12-23):** al escribir el nombre del servidor, el panel mira si está en Cloudflare y lo prepara con un token, con
  túnel o directo a casa (`cloud-server/src/home/{cloudflare,tunnel}.rs`, `docs/FOLIO_CLOUD_PROPIO.md`). Probado contra un Cloudflare de
  imitación, no con una cuenta de verdad.
- **Hecho (2026-12-24), lo último de 8.2:** «ordenador ajeno» (casilla al entrar en la web: nada queda en el navegador y, al cerrar la pestaña, el
  servidor cierra la sesión y quita el dispositivo), integridad (cada fichero de la página lleva su SHA-256 y el navegador no ejecuta otro) y
  versión firmada (`folio-web.json`, con la clave de las actualizaciones; el escritorio la comprueba en Ajustes › Folio Cloud › «Folio en el
  navegador»). Solo se firma desde `master`: las ramas y las imágenes de Docker salen sin firmar, y así se dice.

**C6, móvil** (`docs/FOLIO_MOVIL.md`)
- **Primera app nativa de Android (2026-12-24):** Kotlin y Compose sobre el mismo almacén y motor del escritorio (`crates/mobile`). Entrar o crear
  cuenta, servidor propio, sin cuenta, traer libretas, Inicio, Tareas, árbol, búsqueda y escribir páginas, también sin conexión.
- **Quill en Android (2026-12-24):** los mismos chats, permisos y deshacer del escritorio, con la clave del usuario o con Gemini Nano, que contesta
  dentro del teléfono (solo contesta: no cambia nada).
- Avisos sin contenido, adjuntos solo con wifi o al abrirlos, elegir libretas, ver el plan sin poder pagar y borrar la cuenta.

- **Avisos de tareas y sincronizar con la app cerrada (2026-12-24):** los avisos los da el teléfono solo, sin servidor.

**C7, compartir y equipos**
- **Hecho por dentro (2026-12-24):** invitar por correo o por enlace, aceptar, cambiar el papel, quitar, abandonar y presencia cifrada
  (`FOLIO_CLOUD_CRIPTO.md`).
- **Pantallas (2026-12-24)**, según la maqueta aprobada ese día (`crates/ui/mockup/compartir/`): `crates/app/src/cloud/share.rs` (avisos, traer
  la libreta aceptada, caras, solo lectura), `share_dialog.rs` («Compartir», invitación, «Tengo un enlace»), `peers.rs` (cursores de los demás)
  y la página `/i` del servidor (`crates/cloud-server/src/invited.rs`). Los cursores no se ven en bloques de código ni en tablas.
- Compartir libretas propias (Personal) y recibirlas (Gratis), con enlace o por correo; una libreta compartida **no aparece hasta que se
  acepta** (**dueño**, 2026-12-23); también las que tienen contraseña.
- Roles, pasar la propiedad, quitar a alguien, huella para comprobar a una persona, presencia y cursores.
- Teams: la organización como dueña, espacio común, quitar a alguien de todas las libretas a la vez y registro de actividad **(nuevo)**.
  Maqueta (2026-12-24, aprobada): `crates/ui/mockup/equipos/`. Diseño: `docs/FOLIO_CLOUD_EQUIPOS.md`.
  **Hecho (2026-12-24)** en el servidor, el motor y el escritorio (Ajustes › Folio Cloud › «Equipo», y las libretas de cada equipo en «Libretas»).
  Probado con dos Folio y dos cuentas: crear, invitar, aceptar, pasar una libreta, quién entra, quitar y actividad. Falta en Android.
- Repasadas en escritorio (2026-12-24) «Compartir» y «Tu código», con tema oscuro y vista de teléfono. En el teléfono, las páginas de Folio Cloud, Quill y
  Reuniones en Ajustes van arriba, una al lado de otra.
- Suscripciones y cuentas de calendario ante los demás miembros: apagado de serie; quien administra la libreta lo permite y cada persona elige
  cuáles enseña, en un calendario conjunto (**dueño**, 2026-12-24).
  **Hecho (2026-12-25):** interruptor en «Compartir» para quien decide sobre la libreta, botón «Enseñar a la libreta» en cada calendario suscrito o de
  cuenta y grupo «Calendario conjunto» con el nombre de quien enseña cada uno. Probado con dos cuentas en el escritorio (Linux) y contra el servidor en
  `crates/cloud-server/tests/sync.rs`. En Android, lo mismo. Las notas, los asistentes, los enlaces y los avisos de los eventos no salen.

**C8, publicar**
- Copia pública y enlace privado; lista de lo publicado en Ajustes.
- Avisar de un abuso en una página pública y retirarla desde el panel.
- **Hecha (2026-12-25)**, con la maqueta `crates/ui/mockup/publicar/`, que el dueño aprobó ese día («sí a todo»; el nombre de quien publica, «a su
  decisión»; y «como Notion, que se pueda crear una copia en su Folio»):
  - Menú «…» de la página › «Publicar…», en el panel derecho; «Solo con el enlace» (cifrada) o «Cualquiera»; subpáginas; «Actualizar» o «Actualizar sola»
    (25 s después del último cambio); «Duplicar en mi Folio», también desde la web y sin cuenta; Ajustes › Folio Cloud › «Publicado».
  - En una libreta compartida publica quien la lleva; los que editan, solo si se enciende «Publicar páginas» en «Compartir».
  - Publicar es un dato del plan (interruptor en el panel), encendido en todos en la beta.
  - Avisos y retirar, en «Publicado» del panel. Quien la publicó recibe un correo y no puede volver a publicarla.
  - Las páginas pueden tener su propio nombre (`paginas.folio.com.es` en el servidor de Folio): `FOLIO_PAGES_DOMAIN` con `deploy/docker/`, o en Ajustes del panel.
  - Probado en Linux con dos cuentas y en Chromium. Sin probar en Windows ni en un Mac. En Android, sin un teléfono de verdad.

**C9, pagos** (servidor hecho el 2026-12-25; detalle en `docs/FOLIO_CLOUD_PANEL.md`, «Cobros», y contrato en `docs/FOLIO_CLOUD_WEB.md`)
- Estudiantes (dueño, 2026-12-25): universidades de todo el mundo, y universidades, institutos y FP de España.
- Probado con un Stripe de mentira. Falta una compra con una cuenta de Stripe en modo de prueba, que tiene que crear el dueño.
- Compra, facturas y cancelación en la web; «Mejorar plan» en Ajustes; suscripciones y licencias vendidas en el panel del dueño.
- **Descuentos** (pedido por el dueño el 2026-12-22): los crea él en su panel, para un plan, varios o todos. En la maqueta del panel.
- Correo universitario, comprobado cada año **(nuevo)**.
- Qué pasa al bajar de plan o dejar de pagar: cuánto dura la nube en solo lectura y qué viene después **(nuevo)**.
- Venta de licencias de empresa.

**C10, servidor propio para otros**
- Docker, Linux y Windows como servicio, con su guía. Paneles de empresa y de particular o familia (6 cuentas). **Escrito (2026-12-25):**
  `folio-cloud install` (`docs/FOLIO_CLOUD_PROPIO.md`, «Sin Docker»).
- Activación, bandas de editores, ampliar de banda y pasar de versión mayor. **Hecho (2026-12-25):** `docs/FOLIO_CLOUD_LICENCIAS.md`, con «¿Para quién es?» en el
  asistente y la página Licencia. Falta la clave pública del servidor de Folio (la da el dueño), y decidir si ampliar cuesta solo la diferencia.
- La app sigue entendiéndose con las versiones del servidor que aún tienen soporte.

**Quill Cloud (tinta):** en marcha desde el 2026-12-25, `docs/QUILL_CLOUD.md`; el servidor y Folio (escritorio, web y Android), hechos. Sin probar con un proveedor de verdad. Voz e imágenes, también en Folio.

**Después, sin fecha:** plan Familiar; sincronizar por la red local sin nube; Empresa (SSO y auditoría);
comentarios; passkey nativa en macOS (necesita la app firmada).

**Ajustes en todos los equipos** (pedido por el dueño el 2026-12-25; antes estaba descartado): los ajustes generales y las claves de los
proveedores de IA, cifrados con la clave de la cuenta, ajuste por ajuste. Maqueta `crates/ui/mockup/ajustes-nube/`, aprobada.
Hecho en el escritorio (2026-12-25): `cloud-proto/src/settings.rs`, `cloud-server/src/settings.rs`, `sync/src/settings.rs` y
`app/src/cloud/prefs_sync.rs`, con su página en Ajustes › Folio Cloud › «Ajustes». Gana el último cambio; si dos equipos cambian lo mismo sin
saberlo, se avisa y se puede elegir el otro. La primera vez que un equipo con ajustes propios entra, pregunta cuáles se usan. Los mismos
proveedores puestos en dos equipos se juntan en uno. No viajan las contraseñas de calendarios ni los secretos de herramientas externas.

### 10.2 Lo que se ha ido haciendo

Notas:
- **C0 hecho el 2026-12-20** (spike en `tools/crdt-spike`, informe en `docs/INFORME_CRDT.md`): Loro, confirmado por el dueño
  (comentario en la #59). C1b en marcha.
- **C1a hecho el 2026-12-20**, en `folio-store`:
  - `hlc.rs`: reloj lógico híbrido, guardado en kv `local.hlc`;
  - `roles.rs`: matriz y tabla método → acción;
  - `members.rs`: miembros, un solo dueño, pasar la propiedad, abandonar;
  - migración 11 `members_and_clock`: `member`, `device` y `hlc` en `ops`, y la tabla `members` con `('local','owner')`;
  - `StoreOptions.member` y `.device`; el id de dispositivo va en kv `local.device_id` y se renueva al restaurar una copia.
  - Una prueba falla si un método público que escribe no comprueba el rol (137 métodos).
  - `cargo test --workspace` en verde (2.102); probado en la app: libreta nueva, escribir y guardar, sin avisos de permiso.
  - Pendiente para C2: poner tope a la hora de un reloj remoto adelantado (hoy `observe` acepta cualquiera); el rol se lee al
    abrir y otra conexión abierta no ve un cambio de rol hasta reabrir; la sincronización de cuentas de calendario y la
    limpieza automática (adjuntos, instantáneas, papelera) exigen dueño o editor, así que en una libreta compartida un lector
    no las hará.
  - Las claves `ui.*` de kv cuentan como del dispositivo, como `local.*`.
- **C1b hecho el 2026-12-20**, en `crates/store/src/crdt/` (Loro 1.21.2):
  - `page:<id>`: lista movible `order` y un mapa por bloque (tipo, nivel, casilla, texto con marcas, una entrada por clave de
    `extra`); borrado suave (`deleted`, `seen`, `prev`). `nb`: árbol de páginas con sus datos y la papelera heredada del
    antepasado (una página movida a una página en la papelera se va con ella y vuelve al restaurarla).
  - Texto: diferencia de caracteres y marcas por clave sobre lo que cambia. Negrita, cursiva, código, tachado y subrayado se
    extienden al escribir al final; resaltado, enlace y fórmula no. Una fórmula en línea es un solo carácter con su fuente.
    Si el editor escribe marcas no canónicas, la vista guarda su cadena en las escrituras locales; los cambios remotos
    escriben la forma canónica (`folio_core::spans_to_inline`, que se movió aquí desde `folio-interop`).
  - Migración 12 «crdt»: `crdt_docs`, `crdt_heads`, `sync_outbox`, `crdt_peers`, `crdt_conflicts`, `crdt_dropped` y marcas
    de filas cambiadas por disparadores (cualquier escritura SQL queda recogida). Los documentos se crean la primera vez
    que se escribe la página, desde sus filas y con un id de par sacado del contenido: dos copias de una libreta antigua
    los crean iguales y se fusionan sin duplicados.
  - `crdt_export` / `crdt_import`: rechaza cambios de quien no sea dueño o editor activo; reloj remoto con tope de 10 min;
    choques «borrar contra editar» en bloques y páginas, que se quedan en la vista hasta `resolve_conflict`.
  - Rendimiento (debug, PC del dueño): una pulsación en una página de 5.000 bloques, 0,31 ms de media y 3 ms como mucho;
    crear el documento de esa página la primera vez, 145 ms; 93 B de cola de salida por pulsación; insertar un bloque,
    unos 0,4 ms más que antes.
  - Probado: 19 pruebas de la #59 y una aleatoria con tres dispositivos (vista igual al documento tras cada paso y todo
    igual al final); en la app, una libreta de formato 11 hecha con C1a se abrió con C1b, hizo la copia «Antes del formato
    12», se editó y creó su documento. `cargo test --workspace` en verde (2.127).
  - Pendiente para C2: una página borrada para siempre en un dispositivo y cambiada en otro solo sale como conflicto en
    el que la cambió; los cambios de Loro que llegan sin sus anteriores no se guardan (C2 tendrá que reenviarlos); nada va
    firmado todavía.
  - El formato sobre espacios no siempre se puede escribir en Markdown (`==[ ]()==`): se pierde al escribir, sin efecto
    visible; la prueba de ida y vuelta lo tiene en cuenta.
- **C1c hecho el 2026-12-20**, en `crates/store/src/crdt/` (`json.rs`, `ext.rs`, `fast.rs`):
  - Repaso de los tipos de bloque con JSON (tabla completa en el comentario de `crdt/mod.rs`): `database` y `canvas` tienen
    documento propio (`db:<bloque>`, `canvas:<bloque>`); `task`, `kanban`, `drive`, `column_list`, `template_button`,
    `pageEmbed` y `table` (el de JSON) van como mapa `json` dentro del documento de la página; código, ecuación, Mermaid y la
    tabla antigua de barras siguen como texto. La página guarda del bloque el tipo, el sitio y el borrado.
  - Fallo de C1b arreglado: las tareas (`task`) se leían como Markdown y, al llegar a otro dispositivo, `\"` perdía la barra
    y `[` ganaba una: el JSON quedaba roto. Las tareas que C1b creó y nadie vuelve a escribir conservan su texto de antes en
    la página hasta la primera escritura.
  - Reglas: cada clave de un objeto gana la última escritura (también las desconocidas, que se conservan); las listas con
    `id` (filas, columnas, vistas, tarjetas, flechas, trazos, grupos, subtareas…) son id → objeto más un orden movible:
    dos filas añadidas a la vez se quedan las dos y reordenar converge sin duplicados. Se escriben como texto que se fusiona
    las celdas de propiedades de texto, el texto de las tarjetas y título y descripción de las tareas; fechas, selecciones y
    colores, último gana. Los puntos de un trazo, un solo valor. La cámara del lienzo y la vista activa de la base de datos
    son de cada dispositivo y no se sincronizan.
  - Borrar contra editar una fila, columna, vista, tarjeta o flecha: la fila vuelve y sale un conflicto nuevo de tipo `item`
    en la misma tabla, que se resuelve con `resolve_conflict` (sin migración nueva). Una flecha cuya tarjeta ya no está no se
    escribe en el texto; una base de datos nunca se queda sin columnas ni vistas. El texto que no es JSON se queda igual,
    byte a byte. Las escrituras locales conservan la cadena del editor.
  - Rendimiento (perfil de pruebas, PC del dueño): editar una celda en una base de datos de 5.000 filas (481 KB), 10 ms de
    media por escritura completa del almacén (2,4 ms la parte del CRDT); mover una tarjeta en un lienzo de 2.000, 5 ms
    (1,1 ms del CRDT); crear el documento la primera vez, 120 ms y 58 ms. Comparado: la misma escritura en un bloque de
    código de ese tamaño, que sigue como texto (C1b), tarda 139 ms.
  - Probado: 15 pruebas en `tests/crdt_structured.rs` (con una aleatoria de tres dispositivos, 48 casos en cada ejecución y
    500 una vez) y una que convierte bloques hechos con C1b en dos dispositivos. `cargo test --workspace` en verde (2.147). En la app (Windows): una página sembrada con una base de datos y un lienzo;
    editar celdas con el ratón crea el documento `db:`, el JSON se sigue leyendo y no hay conflictos. Lienzo (2026-12-21): mover un nodo con el
    ratón a pantalla completa crea el documento `canvas:` y guarda la posición, con la flecha intacta. Editar el texto de un nodo
    no se probó en la app (el guion no hace doble clic).
  - La prueba de rendimiento pone el límite de 16 ms a la parte CRDT (2–4 ms); el recorrido entero, que reescribe en SQLite el
    texto completo del bloque (481 KB) y depende de la máquina, solo tiene un tope amplio de 60 ms.
  - Pendiente: una tarjeta que vuelve por un conflicto vuelve sin sus flechas si el que la borró también las borró; las listas
    dentro de `extra` de las reuniones (marcadores) siguen siendo un solo valor; si dos dispositivos convierten a la vez un
    bloque de C1b desde textos distintos, pueden quedar las dos versiones mezcladas.
- **C2a hecho el 2026-12-21** (sin interfaz; cómo arrancarlo y probarlo en `docs/FOLIO_CLOUD_DESARROLLO.md`):
  - `crates/cloud-proto` (`folio-cloud-proto`, sin tokio ni ficheros: sirve para web y móvil): mensajes de 7.5 en **CBOR**
    (`ciborium`) con un byte de versión mayor delante de cada trama y cuerpo binario; una mayor desconocida se rechaza, los
    campos nuevos se ignoran (versiones menores). CBOR y no postcard: es un estándar (RFC 8949) con bibliotecas en Kotlin,
    Swift y JS, y se describe solo. Lo pequeño de control (entrar, crear libreta, errores) va en JSON.
  - Sellado (6.5): cabecera binaria fija (tipo, época, libreta, dispositivo, contador, tamaño con relleno, nonce y un campo
    auxiliar) como datos asociados de XChaCha20-Poly1305 sobre relleno(zstd(cambios)); firma Ed25519 del dispositivo sobre
    cabecera ‖ cifrado. Relleno: 256 B, 1, 4 y 16 KiB y luego múltiplos de 16 KiB; instantáneas y adjuntos, de 64 KiB.
    Contador por dispositivo que nunca se repite (se guarda antes de usarlo) y se comprueba al recibir. Claves de la
    libreta por HKDF-SHA256 de un secreto de libreta, con la libreta y la época en `info`: lotes, instantáneas, adjuntos y,
    del de adjuntos, la del HMAC que da el id de un adjunto (`HMAC(clave, sha256)`). Las entrega quien llama (cómo llega el
    secreto a cada dispositivo es C3).
  - `crates/cloud-server` (binario `folio-cloud`: tokio, axum, SQLite en WAL): tablas de 7.3 que hacen falta en C2
    (cuentas, dispositivos, sesiones, libretas, miembros, lotes, contadores, instantáneas, blobs), `BlobStore` con
    implementación en disco, cuenta de desarrollo solo con `--dev` (lo dicen `--help` y el registro). Comprueba firma,
    dispositivo de la sesión, época, contador y que la cuenta pueda escribir; asigna `seq`, guarda, confirma y reenvía (en
    orden de `seq`). Nunca descifra. Límites con tipo (lote, ritmo por cuenta, cuota de momento fija), `GET …/batches?after=`
    de respaldo, instantáneas, `need_snapshot`, compactación por retención y adjuntos con tope de tamaño.
  - **Cambio sobre el plan:** la instantánea es de toda la libreta (`doc_key = "*"`), no por documento: para compactar por
    documento el servidor tendría que saber qué documentos toca cada lote, y eso descubre la forma de las páginas.
  - `crates/sync` (`folio-sync`): `Transport` (WebSocket + HTTP real y relé en memoria), cola de salida agrupada unos 300 ms,
    sellada y marcada como enviada solo tras la confirmación; recibir verifica (dispositivo de la lista de miembros,
    puede escribir, firma, contador, remitente del sobre igual a la cuenta del dispositivo) y pasa a `crdt_import`; cursor
    en kv `local.sync.*`; reconexión con espera creciente y azar; sube la instantánea si se la piden y toma la del
    servidor si su cursor es anterior a lo compactado; publicar y unirse (`bootstrap.rs`); adjuntos por id en los dos
    sentidos; estado para la barra futura; una conexión por dispositivo y varias libretas. Claves del dispositivo en
    `<datos>/cloud/device.json` detrás de `DeviceKeyStore` (el llavero llega en C3).
  - `folio-store` (`crdt/sync.rs`): cola de salida por lotes y su confirmación, instantánea de toda la libreta, aplicar la
    lista de miembros del servidor (el `local` implícito pasa a ser la cuenta) y adjuntos que faltan. Un documento vacío
    creado para recibir un cambio remoto ya no deja una entrada en la cola (un lector la tendría para siempre).
  - Probado: 12 pruebas de `folio-cloud-proto`, 3 de `folio-sync`, 1 de `folio-cloud` y 5 de integración contra el binario
    real en 127.0.0.1 con dos y tres dispositivos (lista en el documento de desarrollo); ocho ejecuciones seguidas sin fallos.
    Carga (PC del dueño, Ryzen 7 9700X, 32 GB, Windows 11, cliente y servidor en la misma máquina, compilación release):
    1.000 conexiones en 50 libretas, 1.000 lotes por segundo guardados y 19.300 reenvíos por segundo, 164 MiB de memoria del
    servidor, latencia de reenvío p50 6,9 ms y p99 70 ms. La CI corre las pruebas en los tres sistemas.
    `cargo test --workspace`: 2.172 en verde, ninguna roja (la prueba de rendimiento de C1c ahora pone el tope de 16 ms
    solo al paso CRDT; ver la nota de C1c). CI parcial (`core store cloud-proto cloud sync`) en verde en Windows, macOS y
    Linux el 2026-12-21.
  - Pendiente: un solo cambio mayor que el tope de lote (4 MiB) no se puede enviar; quitar un miembro hace que se rechacen
    sus cambios antiguos que vengan dentro de un documento (el almacén mira el rol de hoy, no el de cada época); la lista de
    miembros se cree al servidor (C3 la firma); sin TLS; zstd es C (para wasm); la libreta, una vez publicada, se abre con
    `StoreOptions.member` = la cuenta.
- **C2b hecho el 2026-12-21** (solo en compilaciones de depuración, con `FOLIO_SYNC_DEV`; cómo probarlo en
  `docs/FOLIO_CLOUD_DESARROLLO.md`, «C2b: dos Folio sincronizando»):
  - `crates/app/src/cloud_dev.rs`: al abrir una libreta la publica (o, con `FOLIO_SYNC_JOIN`, se une a una de la nube en una
    libreta nueva) y arranca el motor; lo para al cerrarla o bloquearla. Los cambios remotos recargan el árbol y, si tocan la
    página abierta, la vuelven a abrir cuando lleva 1 s sin escribirse y todo está guardado. Sin interfaz (el indicador es C3).
  - `folio-sync`: `SyncEvent::Applied` (páginas tocadas y si cambió el árbol), `dev.rs` (cuenta de desarrollo con la sesión en
    `<datos>/cloud/account.json`; clave de libreta sacada de una frase, **insegura y solo de desarrollo**, la sustituye C3).
  - `folio-store`: kv `local.sync.member` (quién es este dispositivo en la libreta; abrir con el miembro por defecto actúa como
    él, así que el resto de la app no cambia). Restaurar una copia quita el enlace con la nube y conserva el miembro. Todas las
    conexiones de un fichero usan el mismo id de dispositivo (`join` ya no lo cambia).
  - Probado en la app (dos ventanas en Windows contra `folio-cloud --dev`): escribir en A sale en B en menos de un segundo, y al
    revés; una página nueva con su título en B aparece en el árbol de A; con el servidor parado A sigue escribiendo y, al
    volver el servidor, se reconecta y B lo recibe. Sin errores en los registros. `dev_flow.rs` hace lo mismo sin ventanas
    contra el servidor real. `cargo test --workspace`: 2.178 en verde.
  - Pendiente (C3): si los dos escriben a la vez en el mismo bloque, el que sigue escribiendo borra lo que llegó del otro en
    ese bloque (el editor guarda el texto entero del bloque; hay que aplicar los cambios remotos dentro del editor vivo);
    recargar la página pierde el cursor (no el desplazamiento); sin probar: bloquear y desbloquear una libreta cifrada con la
    sincronización activa. macOS y Linux «solo compila».
- **C3 partido en cuatro** (2026-12-21, al empezarla):
  - **C3a**, sin interfaz ni passkeys: código al correo, contraseña de cifrado con OPAQUE y la AK con sus ranuras (OPAQUE y
    clave de recuperación), par de identidad de la cuenta, lista de dispositivos firmada por la cuenta, NK por época
    (envuelta para la identidad o para la MK de las libretas con contraseña), lista de miembros firmada por el dueño y rol
    comprobado por época. Sustituye la clave de desarrollo de C2b. Formatos en `docs/FOLIO_CLOUD_CRIPTO.md`.
  - **C3b**: passkeys (autenticar por el navegador del sistema, PRF nativa en Windows y macOS) y «Usar un equipo con sesión»
    (recuperación con código y PAKE, 6.2). PRF también por la página del servidor (7.5, decidido el 2026-12-21).
  - **C3c**: la interfaz (Ajustes › Folio Cloud, «Sincronizar esta libreta», «En Folio Cloud», indicador, hoja de estado y
    conflictos), con la maqueta `crates/ui/mockup/cloud/` (aprobada por el dueño el 2026-12-21; hecha a partir de capturas
    de la app real en `ref/`; preguntas abiertas en su `NOTAS.md`).
  - **C3d**: beta cerrada. Imagen de Docker básica y TLS detrás de Caddy, envío real de correo, **panel de administración con
    invitaciones** (7.8), límite de espacio por cuenta, borrar del servidor los adjuntos que ya no se usan (hecho),
    copias del servidor y la prueba del dueño con dos PC.
    - **Orden** (dueño, 2026-12-22): primero el panel y todo lo del servidor; al final, la imagen de Docker, que es como el
      dueño alojará el suyo.
    - **Inicio de sesión con Folio para la web** (decidido por el dueño el 2026-12-22): la página principal de Folio es
      minealexgames.com (descargas, planes, pagos y cuenta) y se entra con la cuenta de Folio. OpenID Connect con PKCE, página de acceso en el servidor de Folio y `GET /web/v1/account`
      (correo, plan y espacio). **Hecho el 2026-12-23.** Sus tokens solo valen para `/web/v1/*`. Durante la beta, la página de acceso respeta las
      invitaciones. Contrato: `docs/FOLIO_CLOUD_WEB.md`, §§ 4 y 5.
    - Catálogo, compra, portal y licencias de ese contrato (§§ 5 y 6) siguen en C9.
- **C3a hecho el 2026-12-21** (sin interfaz; en la app solo en depuración, con `FOLIO_SYNC_PASSWORD`):
  - Formatos y claves en `docs/FOLIO_CLOUD_CRIPTO.md`; cómo probarlo en `docs/FOLIO_CLOUD_DESARROLLO.md`.
  - Probado con dos ventanas en Windows: A crea la cuenta y publica; B entra con el mismo correo y contraseña y se une; lo
    escrito en cada una llega a la otra. El texto escrito no aparece en ningún fichero del servidor (sí en la libreta local).
  - Por confirmar por el dueño: un miembro nuevo recibe las claves de las épocas anteriores, para leer el historial.
  - Sin hacer: miembros en libretas con contraseña propia (C7), restablecer la contraseña de una libreta con su clave de
    recuperación (hecho en la C3e), traspaso de propiedad desde la app. Quien se une por primera vez se fía del dueño que firma la lista
    (se resuelve comparando la huella, C7). SMTP escrito y sin probar.
- **C3b hecho el 2026-12-21** (sin interfaz): passkeys (`webauthn-rs`), página `/auth/desktop`, ranura PRF sellada para Folio y «Usar
  un equipo con sesión» (SPAKE2, crate `spake2`, sin auditoría independiente). Detalle en `docs/FOLIO_CLOUD_CRIPTO.md`.
  - Probado con un autenticador por software y con la página en Chrome y Edge sin ventana. Windows Hello, sin probar (lo prueba el
    dueño); macOS nativo, sin hacer (pide app firmada con dominio asociado): usa la página, como Linux.
  - **RP ID: `folio.com.es`** (confirmado por el dueño el 2026-12-21). No se puede cambiar sin perder las passkeys.
  - Para C3d: aviso por correo al añadir una passkey y límites por IP detrás de Caddy.
- **C3c, conflictos y edición a la vez** (2026-12-22):
  - Dos valores puestos a la vez en un campo (fecha, prioridad, columna de una tarjeta, celda, propiedad de la página…) también
    preguntan. Qué campos cuentan y por qué: principio de `crates/store/src/crdt/values.rs`. Mientras, todos ven el mismo valor;
    elegir, o volver a cambiar el campo, lo resuelve en todos. Migración 13.
  - Tarjetas en la página (`crates/app/src/cloud/conflict_ui.rs`) y lista para la hoja de estado (`conflicts.rs`).
  - Lo que escriben otros entra en la página abierta sin recargarla (`page_live.rs`), también en el bloque en el que se está
    escribiendo: el guardado lleva el texto del que partió y se fusiona (`crates/store/src/merge.rs`). «Deshacer» solo quita lo propio.
  - Probar sin servidor (depuración): `FOLIO_TEST_REMOTE=<carpeta>` y el ejemplo `crdt_peer` de `folio-store`; en `kdrive.ps1`,
    el verbo `feed:<fichero>`.
- C2 y C3 son lo más largo. El orden de C4 a C8 se puede cambiar según lo que pida el dueño.
- Los pagos (C9) van al final a propósito: primero tiene que funcionar lo que se va a cobrar.
- **Reparto con subagentes** (como el resto del proyecto, `sonnet` por defecto y `opus` como máximo):
  - C1 y C2 tocan el almacén y el protocolo: interfaces definidas antes.
  - El servidor, el motor y la interfaz pueden ir en paralelo una vez fijado `cloud-proto`.

---

## 11. Quien ya usaba Folio Cloud con la app antigua

- La app antigua está retirada (dueño, 2026-12-20): todo el mundo avisado y las suscripciones canceladas. El servidor nuevo
  ocupará `api.folio.com.es`.
- Sus libretas están también en local (`%APPDATA%\Folio` en Windows). El importador de Folio anterior ya las abre, también las
  cifradas. No hace falta tocar la nube antigua para migrar.
- Un importador desde la nube antigua ya no tiene sentido: ese servidor está apagado y sus datos, borrados (dueño, 2026-12-21).
- La app nueva no escribe nunca en `%APPDATA%\Folio` (regla del proyecto).

---

## 12. Riesgos

| Riesgo | Qué se hace |
|---|---|
| El cambio a CRDT en el almacén rompe algo del editor o de la búsqueda | SQLite sigue como vista; migración con copia previa; pruebas que comparan la vista con el CRDT tras cada cambio |
| El CRDT crece sin control | Instantáneas poco profundas y compactación (7.4); medir en el spike |
| Errores de criptografía (sin revisión externa) | Construcciones estándar, crates conocidos, diseño público, vectores de prueba y *fuzzing*, nada hecho a mano |
| Perder passkeys, contraseña de cifrado, clave de recuperación y todos los dispositivos = no poder leer la nube | Varias ranuras (6.2), aviso serio al crear la cuenta; las copias locales siguen y se pueden volver a subir |
| Fuerza bruta de contraseñas si roban el servidor | OPAQUE (la base sola no basta), Argon2id antes de OPAQUE, límite de intentos, aviso de contraseña corta, clave de recuperación de 152 bits |
| Quien controla el correo entra en la cuenta | Aviso a todos los dispositivos; el correo no da la clave de la cuenta, así que no lee nada (6.2) |
| PRF desigual entre sistemas | La PRF es una ranura más; la contraseña de cifrado funciona en todos |
| Web servida por el servidor | SRI y versión firmada; apps de escritorio y móvil como vía recomendada (6.7, 8.2) |
| Apple pide compra integrada | Se decide si pasa; el servidor ya admite derechos de `apple`/`google` (9.4) |
| Avisos móviles dependen de Apple y Google | Solo despiertan; sin avisos, sincroniza al abrir |
| Un solo servidor es un punto único | Local primero: si cae, nadie pierde nada; Litestream para levantar otro en minutos |
| Costes de almacenamiento | Cuotas por plan, relleno moderado, compactación, adjuntos deduplicados por libreta |
| Metadatos (quién comparte con quién) | Se dicen en la política de privacidad; correo opcional; sin analíticas |
| Empresas que autoalojan sin licencia | Activación con la cuenta y límite de editores en el servidor (7.9); contra quien recompile, el texto legal |

---

## 13. Preguntas para el dueño

Las de los dos primeros borradores ya están contestadas (ver «Decisiones del dueño»). Quedan:

1. **Confirmar la propuesta de planes y precios** del 2026-12-21 (9.2), dejar Familiar para después, y lo abierto de la licencia
   de empresa (7.9): precio de cada banda, cortesía antes de la 2.0 y qué cubre.
2. **Quién vende** (Stripe en los dos casos; se elige en el panel, «Cobros»). Lo que se valoró: Stripe (el dueño es el vendedor y lleva el IVA de cada país) o un vendedor legal (Paddle, Lemon
   Squeezy). Mejor con su gestoría.
3. **La conversación con Muse:** si salió algo más que no está en las issues #59 y #60, añadirlo aquí.
4. **Qué viaja de calendario y voces: resuelta el 2026-12-23:** las suscripciones, las cuentas sin su clave y las voces.
5. **Quill en libretas compartidas: resuelta el 2026-12-23:** las conversaciones y la memoria son de cada miembro.
6. **Invitar a otras personas: resuelta el 2026-12-22:** después de la C3e. En la C3d prueba el dueño con sus dos PC.
7. **PRF por el navegador en escritorio** (7.5): **resuelta el 2026-12-21:** también con la página del servidor.
