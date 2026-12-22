# Panel de administración de Folio Cloud: notas de la maqueta (2026-12-21)

**Aprobada por el dueño el 2026-12-21:** Resumen, Invitaciones, Cuentas, Servidor, Registro y Licencia. Las preguntas del final siguen abiertas.
**Ampliada y aprobada por el dueño el 2026-12-22:** las tres ediciones, Planes, Descuentos, Suscripciones, Licencias (una por servidor) y dar un
plan a mano. Las preguntas de esas secciones siguen abiertas; precios, espacios, días y plazos son ejemplos.

Maqueta: `index.html`, con las fuentes de `../cloud/fonts.css` (servir la carpeta `mockup`). No usa la red. Los correos son inventados y los
códigos se generan al azar al cargar. Para verla, abre la carpeta con `python -m http.server`: con `file://` pueden no cargar
las fuentes. Plan: `docs/PLAN_FOLIO_CLOUD.md`, §§ 7.8, 7.9, 6.7 y 9.2.

La tira negra de arriba no es del panel: cambia de edición (también con `?edicion=empresa` o `?edicion=familia`), de pantalla, de estado del servidor, de datos (normales, vacío, cargando, error),
de cobros, de licencia, de peticiones para mover licencias y de tema. Lo que lleva borde discontinuo tampoco es del panel.

## Las tres ediciones y los planes (aprobado el 2026-12-22)

El reparto entre ediciones y que el dueño pueda editar planes y precios lo pidió el dueño. Cómo se hace es propuesta.

| | Folio | Empresa | Particular o familia |
|---|---|---|---|
| Menú | Resumen, Invitaciones, Cuentas, **Planes, Suscripciones, Licencias**, Servidor, Registro | Resumen, Invitaciones, Cuentas, **Licencia**, Servidor, Registro | Resumen (con las personas), Servidor (con el registro dentro) |
| Primera vez | Código y passkey, como estaba | Código, passkey, «¿Para quién es?» y activar | Código, passkey y «¿Para quién es?» |

**Qué cambia en lo aprobado.** Resumen añade «Cobros» (Folio) o «Editores» (Empresa). Cuentas enseña el plan o «Solo lee». «Licencia» deja de
estar en «Más adelante». La dirección para activar es la de `docs/FOLIO_CLOUD_WEB.md` (minealexgames.com), no la de antes.

**El espacio, en un solo sitio.** En Folio, el límite de una cuenta es su límite propio o, si no tiene, el de su plan. El 1 GB de la beta pasa a ser el
espacio del plan Gratis: es el mismo dato y se cambia solo en Planes; la fila de Cuentas lo enseña y lleva allí. El plan 9.2 propone
250-500 MiB para Gratis: bajar a eso es un cambio más del borrador, que dice a cuántos afecta. Mientras no haya planes (antes de C4), la beta
sigue con el ajuste de Cuentas aprobado, y ese valor se copia al plan Gratis. En los servidores propios no hay planes, así que el ajuste sigue
donde estaba (Cuentas o, en familia, Servidor).

**Planes**
- Cada cambio se guarda solo en un borrador. «Revisar y publicar» enseña qué cambia y a cuántas cuentas, pide la passkey y queda en el registro.
- Quien ya paga conserva su precio. En el resumen se puede elegir «Pasa al nuevo al renovar». Vale igual al subir y al bajar.
- Bajar el espacio o quitar una función sí afecta a quien ya lo tiene; el resumen dice a cuántos.
- **Historial en la nube:** los días que se guarda en cada plan (dueño, 2026-12-22). 7 en Gratis; los 180 de los demás son un ejemplo. Bajarlos
  borra de la nube las versiones más antiguas, y el resumen lo avisa; las guardadas en cada equipo no se tocan.
- Un plan que tiene alguien no se borra, solo se quita de la venta. Gratis no se puede quitar de la venta.
- Para vender hacen falta el precio y los textos en los dos idiomas. Si el proveedor de pago falla, no se publica nada y el borrador se conserva.
- Se pueden crear planes y licencias (por ejemplo, Familiar o la 2.0, con precio para quien viene de la 1.x).
- Las funciones no se escriben: la lista la da el servidor y solo debe tener las que ya existen. Las de la maqueta son de ejemplo (9.2).
- Precios, espacios y textos son ejemplos. Las licencias de 50 y sin límite salen «Sin precio» porque no está decidido.
- La tarjeta «En la web» es orientativa: el diseño es de la web.

**Suscripciones y licencias vendidas**
- El panel solo enseña el estado que manda el proveedor de pago. Tarjetas, facturas y devoluciones se abren allí. No se nombra ninguno.
- Las claves del proveedor se ponen en el servidor, no en el panel.
- Dar un plan: plan, editores si es Teams, y fecha de fin opcional. Manda sobre el que se paga, y avisa de que el pago sigue.

**Empresa**
- Cuenta como editor quien puede escribir en alguna libreta. No cuentan quien solo lee, las cuentas suspendidas ni las que se están borrando.
- Al llegar al límite, quien entra solo puede leer. Reactivar a un editor suspendido pide ampliar.

**Particular o familia:** seis sitios a la vista; una invitación enviada ocupa uno. Sin registro abierto, sin suspender y sin licencia.

**Hace falta en otros documentos.** Al catálogo de `FOLIO_CLOUD_WEB.md` (§ 5) le faltan la descripción, los días de historial, las funciones, si pide correo universitario, si el
espacio es por editor y el precio viniendo de otra versión; y `plan.id` no puede ser una lista cerrada si se pueden crear planes.

**Iconos** nuevos que habría que añadir: `credit-card`, `gift`, `percent` y `copy` (Lucide).

### Preguntas nuevas

1. **Bajar el espacio o quitar una función a quien ya paga:** ¿se le aplica al momento (como está), al renovar o nunca?
2. **¿Cuánto espacio tendrá Gratis** al acabar la beta: 1 GB o los 250-500 MiB del plan?
3. **¿Cuenta como editor quien solo escribe en sus libretas privadas?** Puesto que sí; entonces casi todos cuentan.
4. **¿Una cuenta suspendida libera su sitio de editor?** Puesto que sí.
5. **En casa, ¿es obligatorio configurar un correo?** Sin él no llegan las invitaciones ni los códigos.

## Descuentos (aprobado el 2026-12-22)

**Lo que pidió el dueño:** poder hacer descuentos, por plan o en general. **Todo lo demás de esta sección es propuesta.** Las cifras son de ejemplo.

- **Dónde:** segunda pestaña de Planes, sin entrada nueva en el menú. Un plan con descuento activo lleva la marca en la lista.
- **Crear:** para qué, cuánto (% o euros) y hasta cuándo. Lo demás va en «Más opciones»: código, cuántos pagos dura, mensual o anual, inicio, máximo de
  usos y nombre. A la derecha, los precios antes y después y la tarjeta de la web en los dos idiomas.
- «Todo» es lo que esté a la venta en cada momento, licencias incluidas. Al precio por venir de otra versión mayor no se le aplica.
- Un importe mayor que un precio no se acepta, y dice cuál. Dejarlo a 0 € sí, con aviso.
- **Solo compras nuevas.** Quien ya paga o ya lo usó no cambia, tampoco al editar o parar. En Suscripciones sale lo que paga y cuándo vuelve al normal.
- **No se suman:** gana el que más ahorre en los 12 primeros meses y, si empatan, en 36. Así un 20 % para siempre gana a un 50 % del primer mes.
- **Estados:** programado, activo, agotado, terminado y parado. Uno parado no se reanuda, se duplica. Uno usado no se borra.
- Crear, cambiar y parar enseñan los precios antes y después, piden la passkey y quedan en el registro.
- **Con código** no sale en la web. Los códigos de la maqueta se generan al azar.
- **Cobros sin conectar:** se puede preparar, pero nadie puede comprar. **Si el proveedor no responde:** no se crea, cambia ni para nada, el borrador
  se guarda y lo dice. Falta ver qué permite el proveedor que se elija (varios pagos, fecha de fin, máximo de usos).

**El precio tachado (norma europea, «Ómnibus»).** Leído en fuentes oficiales el 2026-12-22:
- Directiva 98/6/CE, artículo 6 bis (lo añade la 2019/2161), [EUR-Lex 01998L0006-20220528](https://eur-lex.europa.eu/legal-content/ES/TXT/?uri=CELEX:01998L0006-20220528): quien anuncia una rebaja enseña el precio anterior, que es
  «el precio más reducido aplicado por el comerciante» en, al menos, los 30 días previos.
- Tribunal de Justicia, [C-330/23](https://eur-lex.europa.eu/legal-content/ES/TXT/?uri=CELEX:62023CJ0330) (26-9-2024): el porcentaje anunciado se calcula sobre ese precio anterior, no sobre otro.
- España: Ley 7/1996, [artículo 20](https://www.boe.es/buscar/act.php?id=BOE-A-1996-1072), con el mismo plazo. Habla de «artículos».
- **No está claro que se aplique a suscripciones y licencias.** Según el resumen de un buscador, la guía de la Comisión (DO C 526, 29-12-2021) la limita a bienes, sin servicios ni
  contenido digital, y algunos países la han ampliado. Esa guía no se pudo abrir. **Lo decide el asesor del dueño**, también para las licencias a empresas.

Mientras tanto, el panel está dibujado para cumplirla: tacha el precio más bajo de los 30 días anteriores, contando otros descuentos sin código, y recalcula el
porcentaje sobre él. Si el precio nuevo no es más bajo, la web lo enseña sin tachar y el panel lo dice (pruébalo con Estudiante al 20 %). Cambiar el precio
de un descuento en marcha vuelve a contar los 30 días. El servidor tiene que guardar todos los precios que ha tenido cada plan. Los descuentos con código no cuentan;
también es cosa del asesor.

**Falta en `FOLIO_CLOUD_WEB.md`:** en cada precio, el rebajado, el de referencia, cuántos pagos dura y hasta cuándo; y el código al comprar, con su respuesta si no vale.

## Una licencia, un servidor (aprobado el 2026-12-22)

**Decidido por el dueño:** una licencia vale para un solo servidor y activarla en otro se rechaza («Esta licencia ya está activada»); se puede mover soltándola
desde el panel del antiguo, que deja de funcionar; si se devuelve el pago, ese servidor se bloquea; y se comprueba solo los primeros meses, mientras el pago se
puede devolver, y después es fija para siempre.

**Cuántos meses, sin decidir:** depende del proveedor de pago. La maqueta usa 90 días desde la compra y «Quedan 12 días» solo como ejemplo.

**Propuesta:**
- **Folio › Licencias:** Sin activar, Activa («Comprobándose hasta el …»), Fija, Migrando, «Se bloqueará al conectar» y Bloqueada (devuelta), con el historial de cada una.
- **Devuelta cuando ya era fija:** no debería pasar. Si pasa, sigue activa, y el panel dice que ese servidor no se entera hasta que amplíe o cambie de versión mayor.
- **Servidor roto que no puede soltarla:** quien la compró lo pide en su cuenta y sale en Licencias y en Resumen. Aprobar y rechazar piden la passkey y quedan
  en el registro. Si ya era fija, la confirmación avisa de que la antigua puede seguir funcionando.
- **Empresa, primera vez:** el rechazo da las dos salidas, moverla desde el antiguo o pedir el cambio.
- **Empresa › Licencia:** «Mover a otra máquina» enseña de cuándo es la última copia, pide la passkey y suelta la licencia.
- **Empresa bloqueada o soltada:** quedan Resumen, Servidor y Registro. Dice por qué, que no se ha borrado nada y que cada persona sigue con sus libretas en su
  equipo. Deja sacar una copia y pagar otra vez (o volver a activarla aquí, si se soltó).
- **Sin poder comprobar la licencia:** aviso con los días que quedan. Solo ocurre en los primeros meses.

## De dónde sale cada pieza

- **Colores, medidas y movimiento:** `crates/ui/src/tokens.rs`, los dos temas, con la misma mezcla que `set_accent()`.
- **Filas, tarjetas, menú con la marca que se desliza, interruptor, selector segmentado, avisos, diálogos y menús:** CSS de
  `../cloud/index.html`, comparado con las capturas de `../cloud/ref/`.
- **Títulos de pantalla:** los de una página de Folio (serifa, 38 px).
- **Menú en el teléfono:** la fila de iconos de la barra lateral de la app.
- **Iconos:** los de `crates/ui/assets/icons`; `mail`, `server`, `laptop` y `smartphone` vienen de `../cloud/`.
  `hard-drive`, `user-plus` y `ban` son de Lucide y habría que añadirlos.
- **Teclado:** foco dentro del borde (`DESIGN.md`), Esc cierra, el foco vuelve al botón y los menús van con las flechas.

## Propuestas (no están en el plan)

- El título del Resumen es el estado: «Todo bien» o «Hay 3 cosas que mirar», y cada una lleva su botón.
- Las invitaciones caducan a los 14 días. Si el correo no sale, quedan «Sin enviar» y salen solas al arreglarlo.
- **Decidido por el dueño:** 1 GB por cuenta en la beta, a cambiar en Cuentas › «Espacio por cuenta». Vale para todas las que no tienen
  un límite propio (con los planes, ver «El espacio, en un solo sitio»); «cerca del límite» es a partir del 80 %.
- Las libretas salen como «Libreta 1», «Libreta 2», con tamaño y fecha. No se enseña quién comparte con quién, aunque el servidor lo ve.
- Copia cada noche, guardando las últimas 30 (o 14, o 7). Bajar el número borra copias y pide la passkey.
- Quitar una invitación o cambiar un límite se puede deshacer; borrar una cuenta pide la passkey y se cancela durante 30 días.
- Los errores se agrupan: qué pasa, qué hacer, código técnico y a cuántas cuentas afecta, sin decir cuáles.
- El administrador puede tener varias passkeys. Si las pierde todas, pide otro código en la terminal.
- El propio administrador no puede suspenderse ni borrarse desde el panel.
- Colores del disco: verde, azul y rosa, elegidos para distinguirse con daltonismo. El azul y el rosa no están en `tokens.rs`.

## Preguntas para el dueño (de la primera versión)

1. **¿Dónde van las copias del servidor?** Fuera de su disco (si se rompe, se perderían también). Falta elegir el sitio.
2. ~~¿Cuánto espacio por cuenta en la beta?~~ 1 GB, configurable en el panel (dueño, 2026-12-21).
3. ~~¿Un aviso por correo cuando algo vaya mal?~~ Sí (dueño, 2026-12-21); además se ve en el Resumen, por si falla el correo.
4. **¿La contraseña del correo se cambia en el panel** o solo en la configuración del servidor? Puesto lo segundo, más seguro.
5. **¿Los nombres de los equipos se ven en el panel?** El servidor los guarda; pueden llevar el nombre de la persona.
6. **Al borrar una cuenta que comparte libretas,** ¿dejan de sincronizarse para los demás o se avisa antes para pasarlas a otro?
7. **¿Más de un administrador?** La maqueta tiene uno; el registro ya dice quién hizo cada cosa.
8. **¿Caducan las invitaciones?** Puesto a los 14 días.
