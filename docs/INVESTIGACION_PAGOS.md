# Cómo cobran las apps de notas (investigación para Folio Cloud)

Fecha: 2026-12-20. Pedido por el dueño antes del plan de Folio Cloud (`docs/PLAN_FOLIO_CLOUD.md`): «revisa un poco cómo
están hechos tanto el pago de Notion, Obsidian, todos estos. Es importante».

**Cómo leer las cifras.** Son precios en dólares de EE. UU. tal como salen hoy. Los precios cambian a menudo: Bear subió el
24 de noviembre, Anytype cambió sus planes el 4 de noviembre y Craft bajó Plus a mediados de noviembre. Cada cifra lleva su
fuente:
- **(oficial)**: leída en la página de la propia empresa.
- **(terceros)**: leída en comparadores y repetida por varios. Hay que comprobarla en la web oficial antes de decidir nada
  con ella.

No son cifras para escribir en el código. Folio leerá sus propios precios del servidor, como ya hacía la app antigua.

## 1. Resumen en una tabla

| App | Qué es gratis | Qué se paga | Unidad de cobro | IA | Cifrado de extremo a extremo |
|---|---|---|---|---|---|
| **Notion** | Uso personal con límites: 5 MB por fichero, 7 días de historial, IA solo de prueba | Plus 10 $/plaza/mes; Business 20 $/plaza/mes; Enterprise a medida; el pago anual ahorra «hasta un 20 %» (oficial) | Plaza (miembro); los invitados no pagan | Incluida solo desde Business: créditos mensuales por plaza (1.500 «Standard» y 500 «Select») y créditos extra que compra el administrador (oficial) | No; «standard data protection practices» (oficial) |
| **Obsidian** | La app entera, también para uso comercial desde el 20-02-2025 | **Sync**: 4 $/mes al año o 5 $ al mes. **Publish**: 8 $/sitio/mes al año o 10 $ al mes. **Catalyst**: 25 $ una vez (adelantos). **Licencia comercial**: 50 $/usuario/año, voluntaria (oficial) | Usuario para Sync; sitio para Publish | No vende IA | Sí en Sync (AES-256) (oficial) |
| **Anytype** | La app entera, local y cifrada; 100 MB en su red | Plus, Pro y Ultra a 4, 8 y 16 $/mes al año (5, 10 y 20 $ al mes): 1, 10 y 100 GB en la red, espacios compartidos sin límite y un nombre «ANY ID» más corto (terceros). Empresa, unos 20 €/editor/mes con lectores gratis (terceros) | Miembro (almacenamiento) | No vende IA | Sí, también en el plan gratuito |
| **Capacities** | Basic, el núcleo | Pro unos 9,99 $/mes al año (11,99 $ al mes); Believer unos 12,49 $ (14,99 $ al mes) (terceros) | Usuario | Presupuesto pequeño incluido en Pro; Pro+ añade presupuesto mensual y recargas que no caducan (oficial) | No |
| **Craft** | Starter, con 1.500 bloques (terceros) | Plus (unos 4,80 $/mes al año tras la rebaja), Family (hasta 6 cuentas), Team por miembro (terceros, cifras dispares) | Usuario o familia | Incluida según plan | No |
| **Logseq** | La app entera (código abierto) | Sync a través de Open Collective, desde unos 5 $/mes (terceros); la sincronización de la versión nueva sigue en pruebas | Mecenazgo | No | Sí en su Sync |
| **Standard Notes** | Notas de texto cifradas | Productivity 90 $/año; Professional 120 $/año, con 100 GB de ficheros cifrados (terceros, citan la página oficial) | Usuario, solo anual | No | Sí, todo |
| **Bear** (solo Apple) | Notas en un dispositivo | Pro 3,99 $/mes o 39,99 $/año desde el 24-11-2026; quien se suscribió antes conserva 2,99 $ / 29,99 $ (oficial) | Usuario | No | Opcional, por nota |

## 2. Cómo es por dentro cada uno

### Notion: la plaza manda y la IA es el gancho

- La plaza es la unidad (cada miembro paga) y los invitados son gratis. Todo vive en su servidor.
- El plan gratuito es para uso personal. Al equipo le empujan a pagar los límites de colaboración y de subidas.
- La IA es lo que separa Business de Plus.
  - Se mide en créditos mensuales por plaza, de dos clases según quién elige el modelo.
  - El administrador puede comprar más créditos para todo el espacio.
- Retención de datos con los proveedores de modelos: cero en Enterprise y 30 días en los demás (oficial).
- Lección para Folio: cobrar la IA por créditos funciona y la gente lo entiende. Notion la ata a la plaza; Folio no tiene por
  qué hacerlo.

### Obsidian: la app es gratis y se paga el servicio

- No hay nada que desbloquear en la app. Se paga lo que cuesta mantener (Sync y Publish) o se apoya al proyecto (Catalyst,
  licencia comercial voluntaria).
- Hay dos planes de Sync (oficial, `obsidian.md/help/sync/plans`):

  | | Standard | Plus |
  |---|---|---|
  | Bóvedas | 1 | 10 |
  | Tamaño máximo de fichero | 5 MB | 200 MB |
  | Espacio | 1 GB | 10 GB, ampliable a 100 GB |
  | Historial | 1 mes | 12 meses |
  | Dispositivos | sin límite | sin límite |
  | Bóvedas compartidas | sí | sí |

- Al llenarse el espacio, Sync deja de subir y pide podar. El historial cuenta para el espacio.
- Publish se cobra por sitio, no por usuario.
- Descuentos: 40 % a estudiantes, profesorado y ONG, y ninguno más. Reembolso completo en 7 días para Sync y Publish.
- Se compra en su web con una cuenta propia.
- Lección para Folio: es el modelo más parecido a lo que quiere el dueño (la libreta local manda y la nube es un relevo
  cifrado). Los límites se ponen en espacio, historial, número de libretas y tamaño de fichero, no en funciones de la app.

### Anytype: local primero, cifrado, y se paga espacio en la red

- El plan gratuito ya está cifrado de extremo a extremo y sincroniza (con poco espacio en su red).
- Lo que se paga es espacio en su red, espacios compartidos y nombres cortos (`ANY ID`, que sirve también para las URL de
  lo publicado).
- Cobro en escritorio con Stripe en dólares, convertidos a la moneda local. En iOS y Android, por la App Store y Google Play,
  que ponen el precio local (oficial, `doc.anytype.io`).
- 50 % a estudiantes y profesorado, y a quien contribuye.
- Se puede alojar uno mismo: entonces los límites de lectores y editores los pone quien aloja.
- Empresa, por editor, con los lectores gratis (terceros).
- Lección para Folio: es la prueba de que se puede dar sincronización cifrada gratis si el servidor solo guarda texto cifrado.
  Cuesta poco servirlo. Cobrar por editor y dejar gratis a los lectores encaja con los roles de la issue #59.

### Capacities: presupuesto de IA con recargas que no caducan

- Pro y Believer incluyen un presupuesto pequeño de IA que se reinicia cada mes y no se acumula.
- Pro+ / Believer+ son un complemento con mucho más presupuesto y recargas compradas que no caducan (oficial).
- Cobra por su web con Paddle, que es el vendedor legal (*merchant of record*) y se ocupa de impuestos y monedas.
- Precios por región, y no admite pagos con VPN.
- Lección para Folio: es casi la «tinta» de la app antigua (gotas del mes más gotas compradas que no caducan). Separan la IA
  del plan con un complemento, en vez de subir el precio de todos.

### Craft, Bear y Standard Notes: precio de app de consumo

- Craft:
  - Tiene un plan gratuito con límite de bloques y un plan **Family** (hasta 6 cuentas, solo uso personal).
  - La app antigua de Folio también tenía Familia.
- Bear:
  - Pocas funciones de pago y precio bajo.
  - Al subir el precio, respetó el antiguo a quien ya pagaba.
- Standard Notes:
  - Todo cifrado y solo pago anual.
  - Los ficheros cifrados (100 GB) solo en el plan alto.

## 3. Cobrar en el móvil: lo que obliga cada tienda

Esto decide cómo se compra Folio Cloud desde el teléfono.

### Apple (App Store Review Guidelines, leídas el 2026-12-20, oficial)

- **3.1.1:** para desbloquear funciones o suscripciones dentro de la app hay que usar la compra integrada (IAP).
- **3.1.1(a):** en la tienda de **EE. UU.** se pueden poner botones y enlaces a otra forma de pago sin pedir nada a Apple.
  - Las fuentes de terceros dicen que hoy Apple no cobra comisión por esas compras en EE. UU. por una orden judicial.
  - El caso está en el Tribunal Supremo y se espera decisión en 2027.
  - En otras tiendas (UE, Japón, Brasil…) hacen falta permisos (*entitlements*) y hay comisión reducida. En la UE, desde el
    1-10-2026, según terceros.
- **3.1.3:** fuera de EE. UU. no se puede animar, dentro de la app, a pagar fuera. Sí se puede escribir a los usuarios por
  otros medios (correo, web).
- **3.1.3(b), servicios multiplataforma:** la app puede dar acceso a lo comprado en la web, **siempre que también se pueda
  comprar con IAP dentro de la app**.
- **3.1.3(f), apps compañeras gratuitas:** una app gratuita que acompaña a un servicio web de pago de almacenamiento en la
  nube (entre otros) no necesita IAP, **si no hay compra dentro ni llamadas a comprar fuera**. No está claro que una app de
  notas entre aquí. Lo decide la revisión de Apple.
- Las «apps lectoras» (3.1.3(a)) son otra cosa: revistas, música, vídeo. Folio no lo es.

### Google Play (terceros: acuerdo Epic-Google del 4-3-2026)

- Según terceros, el acuerdo permite cobrar fuera de Google Play y enlazar a otra forma de pago en EE. UU., Reino Unido y el
  Espacio Económico Europeo desde el 30-6-2026.
- Las comisiones bajan, según terceros, a un 10 % en suscripciones y un 20 % en otras compras, más un 5 % si se usa la
  facturación de Google.
- No he podido confirmar en fuentes oficiales qué está en vigor hoy ni si el tribunal de EE. UU. lo aprobó. **Comprobar en la
  documentación de Google Play antes de decidir.**

### Qué significa para Folio

- **Opción A, la más sencilla para empezar:** la app móvil no vende nada.
  - Se entra con la cuenta y se usa lo que ya se tiene.
  - Ninguna llamada a comprar fuera de EE. UU.
  - Encaja con 3.1.3(f) si Apple acepta que Folio es «almacenamiento en la nube». Si no la acepta, la revisión la rechaza y
    hay que pasar a la B.
- **Opción B:** compra integrada con StoreKit y Google Play Billing, al mismo precio o algo más alto que en la web.
  - En EE. UU., además, el enlace a la web.
  - Anytype lo hace así: Stripe en escritorio y las tiendas en el móvil.
  - El servidor recibe los avisos de las tiendas (App Store Server Notifications y los avisos en tiempo real de Google) y
    apunta el derecho, igual que con Stripe.
- En los dos casos, el **derecho** (qué plan tiene la cuenta y hasta cuándo) vive en el servidor de Folio y no depende de por
  dónde se pagó.

## 4. Vender desde España: quién es el vendedor

- Vender suscripciones digitales a particulares de toda la UE obliga a cobrar el IVA del país de cada comprador (régimen de
  ventanilla única, OSS) y a guardar pruebas del país.
- Hay dos maneras de llevarlo:
  - **Stripe** (lo que usaba la app antigua): el vendedor es el dueño. Stripe calcula impuestos con Stripe Tax, pero las
    declaraciones son del dueño.
  - **Un vendedor legal** (*merchant of record*), como Paddle (Capacities) o Lemon Squeezy: venden ellos, se ocupan del IVA,
    las facturas y los reembolsos, y cobran algo más por venta.
- Para una persona sola, el vendedor legal ahorra mucho trabajo. Es una decisión del dueño (y de su gestoría), no técnica. El
  servidor de Folio se diseña para que cambiar de proveedor de pago no toque nada más (ver el plan, «Planes y pagos»).
- En el móvil, con compra integrada, el vendedor ante el comprador es Apple o Google.

## 5. Lo que hacía la app antigua de Folio (para comparar)

Detalle en `docs/referencia/cloud-y-cuenta.md`.

| Plan | Copias | Funciones | Tinta al mes |
|---|---|---|---|
| Gratuito | 500 MiB | Copias y sincronización | 0 |
| De pago (mensual) | 5 GiB, ampliable | IA en la nube, publicar, colaboración | 500 |
| Estudiante (correo institucional) | 15 GiB | Lo del de pago | 1.000 |
| Familia | 5 GiB | Lo del de pago | 500 |

- **Tinta:**
  - Gotas por operación de IA en la nube.
  - Se recarga cada mes el día 1.
  - Se compran tinteros de 300, 1.000 y 2.500 gotas, que no caducan.
  - Si falla el proveedor de IA, se devuelven.
- **Pago:**
  - Stripe en escritorio y web.
  - Microsoft Store en la versión MSIX.
  - Precios leídos del catálogo del servidor.
- **Borrar la cuenta:**
  - Espera de 30 días que se puede cancelar.
  - Mientras tanto, compras bloqueadas.
  - Se purga Stripe, el almacenamiento y la colaboración.

Lo antiguo ya iba en la buena dirección: sincronización gratuita con poco espacio, pago por espacio y funciones de nube, IA
aparte con unidades que no caducan, estudiante y familia. Lo que cambia con la propuesta nueva está en el plan.

## Fuentes

Oficiales:
- [Notion, precios](https://www.notion.com/pricing)
- [Obsidian, precios](https://obsidian.md/pricing)
- [Obsidian, planes de Sync](https://obsidian.md/help/sync/plans)
- [Anytype, membresías](https://doc.anytype.io/anytype-docs/advanced/monetization)
- [Capacities, suscripciones](https://docs.capacities.io/reference/subscriptions)
- [Bear, nuevo precio](https://blog.bear.app/2026/11/bear-web-is-almost-here-and-bear-pro-is-getting-a-new-price/)
- [Bear, preguntas sobre Pro](https://bear.app/faq/features-and-price-of-bear-pro/)
- [Apple, App Store Review Guidelines](https://developer.apple.com/app-store/review/guidelines/)
- [Apple, apps lectoras](https://developer.apple.com/support/reader-apps)

De terceros:
- Notion: [sentra.app](https://www.sentra.app/articles/notion-ai-pricing), [startupcredits.fyi](https://startupcredits.fyi/blog/notion-pricing/)
- Obsidian: [lindy.ai](https://www.lindy.ai/blog/obsidian-pricing), [everstood.com](https://everstood.com/teardowns/obsidian)
- Anytype: [toolradar.com](https://toolradar.com/tools/anytype?alert=anytype), [checkthat.ai](https://checkthat.ai/brands/anytype/pricing), [frontdeskreview.com](https://frontdeskreview.com/software/note-taking-apps/anytype/)
- Craft: [pricingsaas.com](https://pricingsaas.com/companies/craft/diffs/2026W47), [toolradar.com](https://toolradar.com/tools/craft/pricing)
- Capacities: [pricingsaas.com](https://pricingsaas.com/companies/capacities)
- Logseq: [capacities.io/compare/logseq](https://capacities.io/compare/logseq)
- Standard Notes: [koru.do](https://www.koru.do/en/blog/is-standard-notes-free)
- Apple, enlaces externos: [newly.app](https://newly.app/how-to/app-store-external-purchase-link), [fkks.com](https://technologylaw.fkks.com/post/102mp7y/update-your-app-external-purchase-developments-for-apple-google)
- Google Play: [foxdata.com](https://foxdata.com/en/blogs/google-play-store-opens-external-billing-fees-drop-to-10-starting-june-30-2026/), [Wikipedia, Epic contra Google](https://en.wikipedia.org/wiki/Epic_Games_v._Google)
