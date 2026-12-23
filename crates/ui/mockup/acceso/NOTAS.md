# Entrar con Folio en la web

**Estado:** pendiente de que el dueño la valide (2026-12-23).

La página del servidor de Folio donde se entra desde minealexgames.com (`docs/FOLIO_CLOUD_WEB.md`, sección 4). Sale de la página de
passkeys que ya existe (`crates/cloud-server/src/web/desktop.*`): mismos colores, tarjeta y botones.

- Se entra con un código al correo o con una passkey. Nunca pide la contraseña, porque abre las notas.
- Al pie dice siempre a qué web se vuelve.
- Con un correo sin cuenta, el código llega igual si está invitado, y la cuenta se crea solo al pulsar «Crear cuenta»: un correo mal
  escrito no deja una cuenta suelta. Sin invitación no llega ningún código, y la página no lo dice, como en la app.
- Propuesta: no pedir permiso aparte («minealexgames.com quiere ver tu correo…»), porque es la web de Folio.
