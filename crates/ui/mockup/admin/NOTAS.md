# Panel de administración de Folio Cloud: notas de la maqueta (2026-12-21)

**Aprobada por el dueño el 2026-12-21:** Resumen, Invitaciones, Cuentas, Servidor, Registro y Licencia. Las preguntas del final siguen abiertas.
**Ampliada el 2026-12-22, sin validar todavía:** las tres ediciones, Planes, Suscripciones, Licencias vendidas y dar un plan a mano (sección siguiente).

Maqueta: `index.html`, con las fuentes de `../cloud/fonts.css` (servir la carpeta `mockup`). No usa la red. Los correos son inventados y los
códigos se generan al azar al cargar. Para verla, abre la carpeta con `python -m http.server`: con `file://` pueden no cargar
las fuentes. Plan: `docs/PLAN_FOLIO_CLOUD.md`, §§ 7.8, 7.9, 6.7 y 9.2.

La tira negra de arriba no es del panel: cambia de edición (también con `?edicion=empresa` o `?edicion=familia`), de pantalla, de estado del servidor, de datos (normales, vacío, cargando, error),
de cobros, de licencia y de tema. Lo que lleva borde discontinuo tampoco es del panel.

## Las tres ediciones y los planes (2026-12-22, propuesta)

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
- Una licencia devuelta, o la máquina antigua de una que se ha movido, sigue funcionando: el panel dice que no se puede apagar a distancia.

**Empresa**
- Cuenta como editor quien puede escribir en alguna libreta. No cuentan quien solo lee, las cuentas suspendidas ni las que se están borrando.
- Al llegar al límite, quien entra solo puede leer. Reactivar a un editor suspendido pide ampliar.

**Particular o familia:** seis sitios a la vista; una invitación enviada ocupa uno. Sin registro abierto, sin suspender y sin licencia.

**Hace falta en otros documentos.** Al catálogo de `FOLIO_CLOUD_WEB.md` (§ 5) le faltan la descripción, los días de historial, las funciones, si pide correo universitario, si el
espacio es por editor y el precio viniendo de otra versión; y `plan.id` no puede ser una lista cerrada si se pueden crear planes.

**Iconos** nuevos que habría que añadir: `credit-card` y `gift` (Lucide).

### Preguntas nuevas

1. **Bajar el espacio o quitar una función a quien ya paga:** ¿se le aplica al momento (como está), al renovar o nunca?
2. **¿Cuánto espacio tendrá Gratis** al acabar la beta: 1 GB o los 250-500 MiB del plan?
3. **¿Cuenta como editor quien solo escribe en sus libretas privadas?** Puesto que sí; entonces casi todos cuentan.
4. **¿Una cuenta suspendida libera su sitio de editor?** Puesto que sí.
5. **¿Puede una licencia moverse de máquina las veces que se quiera?** Puesto que sí; la máquina antigua no se puede apagar.
6. **En casa, ¿es obligatorio configurar un correo?** Sin él no llegan las invitaciones ni los códigos.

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
