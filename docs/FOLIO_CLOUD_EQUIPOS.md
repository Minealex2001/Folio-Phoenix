# Equipos (Teams)

Maqueta aprobada por el dueño el 2026-12-24: `crates/ui/mockup/equipos/`. Motor hecho el 2026-12-24, sin interfaz
(`cloud-proto/src/team.rs`, `cloud-server/src/teams.rs`, `sync/src/team.rs`, pruebas en `cloud-server/tests/teams.rs`); formatos en
`docs/FOLIO_CLOUD_CRIPTO.md`, «Equipos».

## Decidido por el dueño

- Las libretas son del equipo. Espacio común, que suma cada persona que edita. Quitar a alguien lo saca de todas a la vez. Actividad básica.
- El equipo tiene página propia en Ajustes › Folio Cloud, y nombre e **icono**.
- Calendarios de cuentas y suscripciones en una libreta compartida: apagado de serie. **Quien administra la libreta lo permite**, y entonces hay un
  calendario conjunto en el que cada persona elige cuáles de los suyos enseña (2026-12-24).

## Qué es un equipo

- Una **identidad** propia (X25519 + Ed25519), como la de una cuenta, sin sesión, correo ni contraseña. Es el `owner` del roster de sus libretas,
  y recibe sus sobres como un miembro más. Así, las libretas, las épocas y los traspasos funcionan como ahora.
  Cada identidad que tiene el equipo lleva su propio id, distinto del id del equipo.
- La parte privada va sellada (HPKE) para cada persona que **administra**, dentro del documento. El servidor no la tiene en claro.
- **Documento del equipo**, firmado por esa identidad y con versión, como el roster: personas (cuenta, identidad, papel) y, por libreta, quién entra.
  El nombre y el icono van cifrados con una clave del equipo, sellada para cada persona. Lo demás lo ven el servidor y todo el equipo
  (también quién entra en una libreta de la que no son; no su nombre).
- Papeles: `admin`, `editor` y `reader`. Siempre queda al menos un `admin`.
- Acceso de una libreta: `team` (cada uno según su papel), `team-read` (todos leen) o `listed` (solo las personas añadidas). Además, personas de
  fuera, con las invitaciones de siempre. A alguien del equipo se le puede dar en una libreta un papel propio, nunca mayor que el suyo.
- En el roster, quien administra es `editor`: el dueño es el equipo. Lo que el almacén de Folio reserva al dueño (`Role::Owner`: ajustes de
  la libreta y demás) no lo puede hacer nadie en una libreta de equipo hasta que la aplicación lo resuelva.

## Cómo cambia

- **Entrar:** invitación como la de una libreta, pero al equipo, y hay que aceptarla. Un Folio de quien administra añade a la persona al documento y a
  los rosters de las libretas que le tocan. Las invitaciones que nadie ha aceptado se pierden si el equipo cambia de identidad.
- **Quitar:** el servidor corta el acceso a todas las libretas del equipo en la misma transacción; después, un Folio de quien administra firma los
  rosters nuevos con otra época. Lo que falte por firmar se termina la siguiente vez que alguien que administra se conecta.
- **Quitar a quien administraba, o que deje de administrar:** además, el equipo cambia de identidad. La vieja firma el traspaso a la nueva, en el
  documento y en cada roster (`roster_handovers`). Hacer que alguien administre no pide la contraseña.
- **Pasar una libreta al equipo:** traspaso de propiedad de siempre, con la contraseña, al equipo en vez de a una persona. La pasa
  su dueño, si en el equipo administra o edita. Quien ya estaba en ella y no es del equipo sigue, como persona de fuera.
- **Darla a una persona:** solo quien administra, con la contraseña, a alguien que esté en ella y tenga sitio. Los demás siguen en ella.
- **Libretas con contraseña:** cada persona sigue poniendo la suya. El equipo, como propietario, no tiene ninguna.
  Quien es del equipo la ve en la lista y elige la suya; entra cuando un Folio de quien administra lo ve. **Quien administra puede abrirla sin
  contraseña**, porque tiene la identidad del equipo. Un Folio anterior a los equipos no abre estas libretas; las demás, sí.
- **Salir:** cualquiera, salvo la última persona que administra. **Deshacer el equipo:** solo sin libretas.

## Espacio y pago

- Lo que ocupa una libreta cuenta en el espacio de su dueño: aquí, el equipo. Límite = espacio por persona × personas que editan (`admin` y
  `editor`, y las personas de fuera que editan en alguna libreta). Quien solo lee no cuenta.
- El espacio por persona y si se puede crear un equipo salen del **plan** de quien lo paga, nunca del código. Un plan puede ser «de equipo»
  (`Plan::team`, en el panel).
- Lo paga quien lo creó, mientras lo administre y tenga un plan de equipo; si no, otra persona que lo administre y lo tenga. Si nadie, el
  límite es cero.
- Una suscripción por equipo, por persona que edita. Se paga en la web (C9), nunca en el móvil. Hasta entonces se da a mano en el panel.
- Al bajar de espacio o dejar de pagar, lo de siempre: no se borra nada y se deja de subir.
- En un servidor propio no hay planes: el espacio por persona es el de sus ajustes, y cualquiera puede hacer los equipos que quiera.

## Actividad

Quién entra, sale o cambia de papel, y qué libretas se pasan, se comparten o se borran, con quién y cuándo. Nunca lo que se escribe. Los
nombres de las libretas se resuelven en cada equipo. Un año, y la ve quien administra.
