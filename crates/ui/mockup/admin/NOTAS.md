# Panel de administración de Folio Cloud: notas de la maqueta (2026-12-21)

**Aprobada por el dueño el 2026-12-21.** Las preguntas del final siguen abiertas.

Maqueta: `index.html`, con las fuentes de `../cloud/fonts.css` (servir la carpeta `mockup`). No usa la red. Los correos son inventados y los
códigos se generan al azar al cargar. Para verla, abre la carpeta con `python -m http.server`: con `file://` pueden no cargar
las fuentes. Plan: `docs/PLAN_FOLIO_CLOUD.md`, §§ 7.8, 7.9, 6.7 y 9.2.

La tira negra de arriba no es del panel: cambia de pantalla, de estado del servidor, de datos (normales, vacío, cargando, error),
de licencia y de tema. Lo que lleva borde discontinuo tampoco es del panel.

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
  un límite propio; «cerca del límite» es a partir del 80 %.
- Las libretas salen como «Libreta 1», «Libreta 2», con tamaño y fecha. No se enseña quién comparte con quién, aunque el servidor lo ve.
- Copia cada noche, guardando las últimas 30 (o 14, o 7). Bajar el número borra copias y pide la passkey.
- Quitar una invitación o cambiar un límite se puede deshacer; borrar una cuenta pide la passkey y se cancela durante 30 días.
- Los errores se agrupan: qué pasa, qué hacer, código técnico y a cuántas cuentas afecta, sin decir cuáles.
- El administrador puede tener varias passkeys. Si las pierde todas, pide otro código en la terminal.
- El propio administrador no puede suspenderse ni borrarse desde el panel.
- Colores del disco: verde, azul y rosa, elegidos para distinguirse con daltonismo. El azul y el rosa no están en `tokens.rs`.

## Preguntas para el dueño

1. **¿Dónde van las copias del servidor?** Fuera de su disco (si se rompe, se perderían también). Falta elegir el sitio.
2. ~~¿Cuánto espacio por cuenta en la beta?~~ 1 GB, configurable en el panel (dueño, 2026-12-21).
3. ~~¿Un aviso por correo cuando algo vaya mal?~~ Sí (dueño, 2026-12-21); además se ve en el Resumen, por si falla el correo.
4. **¿La contraseña del correo se cambia en el panel** o solo en la configuración del servidor? Puesto lo segundo, más seguro.
5. **¿Los nombres de los equipos se ven en el panel?** El servidor los guarda; pueden llevar el nombre de la persona.
6. **Al borrar una cuenta que comparte libretas,** ¿dejan de sincronizarse para los demás o se avisa antes para pasarlas a otro?
7. **¿Más de un administrador?** La maqueta tiene uno; el registro ya dice quién hizo cada cosa.
8. **¿Caducan las invitaciones?** Puesto a los 14 días.
