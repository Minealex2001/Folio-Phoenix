# Folio Cloud para una empresa: la licencia (C10)

Un servidor propio es gratis para una persona o una familia (6 personas). Una empresa necesita una licencia: un pago único, para una versión mayor
y con un tope de editores. **Una licencia vale para un solo servidor.** Código en `crates/cloud-server/src/license/`: `mod.rs` (la licencia firmada y el
límite), `folio.rs` (el servidor de Folio, que las da) y `own.rs` (el de la empresa).

## Activar

1. El panel de la empresa pide un código (`POST /license/v1/ask` al servidor de Folio) y lo enseña.
2. Quien compró la licencia entra en la web, escribe el código, ve qué servidor lo pide y elige la licencia (`docs/FOLIO_CLOUD_WEB.md`, 6).
3. El servidor de la empresa recoge la licencia firmada. No sabe quién la compró, ni ve su contraseña.

El código dura 15 minutos y vale una vez. Pedir otro anula el anterior. Activar otra licencia en el mismo servidor (ampliar) suelta la que tenía.

## Qué se comprueba, y cuándo

- La licencia va firmada (Ed25519) para ese servidor concreto. La clave sale de `server-setup.key` del servidor de Folio; la pública se ve en su
  panel (Licencias › Clave de firma) y va en `crates/cloud-server/license-keys.txt`. **Mientras el fichero esté vacío, no se puede activar nada.**
- Una vez al día se pregunta a Folio si sigue siendo buena, solo durante los 120 días en los que el pago se puede devolver. Después es
  **para siempre** y no se vuelve a preguntar.
- Si en ese tiempo no se llega a Folio, el panel avisa a los 3 días y el servidor se para a los 30.
- A Folio solo viajan el número del servidor, el nombre que le puso su dueño, la versión y la licencia.

## Cuándo se para

Pago devuelto, licencia soltada o movida, de otra versión mayor, 30 días sin poder preguntar, o una copia restaurada en otra máquina. Parado,
contesta `503` a todo lo que no sea público y no se borra nada: cada persona sigue con sus libretas en su equipo, y el panel deja hacer copias, activar
otra licencia o volver a uso familiar si caben.

## Editores

Cuenta quien puede escribir en alguna libreta, una vez. No cuentan quien solo lee, las cuentas suspendidas ni las que se están borrando. Al llegar al tope,
el servidor contesta `402` a lo que añada uno más; nadie de los que están pierde nada. No hay tope de personas.

## Mover

Se suelta en el panel del servidor antiguo, con contraseña. Si ya no funciona, quien la compró lo pide en la web y se aprueba en el panel de Folio, con
passkey. Si la licencia ya era fija, el servidor antiguo podría seguir: no pregunta.

## Entre servidores (`folio.rs`)

| Ruta | Qué |
|---|---|
| `POST /license/v1/ask` `{install, name, version, major}` | `{code, secret, site, expires_ms}` |
| `POST /license/v1/poll` `{secret}` | `{state: waiting, expired, ok, …}`; con `ok`, `license` |
| `POST /license/v1/check` `{id, secret}` | `ok` (con la licencia renovada), `refunded` o `moved` |
| `POST /license/v1/release` `{id, secret}` | La suelta |

## Probar

`web.rs::a_companys_server_and_its_licence`: un servidor de Folio y dos de empresa de verdad, de la compra a la devolución. A mano, solo con `--dev`:
`folio-cloud home --dev --license-server http://… --license-key <pública>`.
