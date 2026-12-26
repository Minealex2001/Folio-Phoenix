# Integraciones, comentarios y chat (2026-12-26)

**Aprobada por el dueño (2026-12-26).** Bloques 8 y 9 de «Terminar la migración». Sobre capturas de la app de ese día.

| Pantalla | Qué hacía la app antigua | Qué cambia |
|---|---|---|
| Integraciones | Una pantalla de ajustes por servicio, con conexiones, fuentes y correspondencias | Tarjetas como las de los calendarios; las correspondencias, en el tablero |
| Tablero conectado | Traer y enviar a mano, tarjeta «en conflicto» | Se sincroniza solo; el conflicto se resuelve en la tarjeta |
| Avisos a un canal | Slack, Teams y Discord por webhook; órdenes `/folio` a través del servidor | Igual los avisos; las órdenes, fuera de momento |
| Música | Spotify con cuenta, YouTube Music experimental o los controles del sistema | **Cambiado por el dueño:** Spotify y Spotify Soloist, con pantalla propia (maqueta aparte), además de los controles del sistema |
| Comentarios y chat | Chat de sala que no funcionaba con el último servidor; sin comentarios | Los dos, cifrados, en el panel derecho |

## Lo que ha cambiado fuera desde la app antigua (consultado el 2026-12-26)

- **Spotify:** una app sin empresa verificada la pueden usar cinco personas además de su dueño, que necesita Premium. Para todo el mundo hace falta una
  empresa registrada y su aprobación. [Aviso de diciembre de 2026](https://developer.spotify.com/blog/2026-12-08-updates-to-spotify-for-developers),
  [niveles de acceso](https://developer.spotify.com/personal/documentation/web-api/concepts/access-tiers).
- **Jira en la nube:** entrar con la cuenta pide un secreto que solo puede guardar un servidor; con correo y token no hace falta nada.
  [OAuth 2.0 (3LO)](https://developer.atlassian.com/cloud/jira/platform/oauth-2-3lo-apps/).
- **Teams:** los webhooks de siempre están retirados; ahora se hacen con Workflows.
  [Retirada](https://devblogs.microsoft.com/microsoft365dev/retirement-of-office-365-connectors-within-microsoft-teams/).

## A decidir por el dueño

1. **Spotify:** ¿basta con los controles del sistema, o también buscar y elegir listas? Lo segundo pide registrar Folio como empresa en Spotify.
2. **Órdenes desde Slack o Teams** (`/folio create task`): los mensajes pasarían por Folio Cloud sin cifrar. Propuesta: dejarlas fuera.
