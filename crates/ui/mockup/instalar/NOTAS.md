# Instalar y conectar un servidor propio: notas de la maqueta (2026-12-23)

**Aprobada por el dueño el 2026-12-23**, con contraseña desde casa también en el servidor público. Sale de lo que le pasó al dueño al instalarlo en su NAS. Usa el CSS del panel.

## Lo que hacen los demás (documentación oficial, leída el 2026-12-23)

| | Antes de arrancar | Primera vez | Cómo lo encuentra la app |
|---|---|---|---|
| Jellyfin | Rutas; usuario opcional | Asistente en el navegador | UDP 7359 en la red de casa |
| Home Assistant | Ruta y zona horaria | Asistente en el navegador | Lo busca sola; si no, dirección a mano |
| Immich | `.env` con rutas y contraseña de la base de datos | Crear la cuenta en el navegador | Dirección entera, con `http://` y puerto |
| Nextcloud AIO | Nada | Navegador: dominio; el certificado se pide solo | No lo dice lo leído |
| Vaultwarden | Dominio y proxy con HTTPS | Ajustes en `/admin`, que mandan sobre el fichero | No lo dice lo leído |
| Forgejo | Usuario y grupo; dueño de la carpeta a mano | Navegador | No busca |
| Plex | Token, rutas, usuario; sin token, túnel SSH | No lo dice lo leído | No lo dice lo leído |

Nos quedamos con: nada que rellenar (Nextcloud AIO), asistente en el navegador (todos) y que la app busque sola (Home Assistant, Jellyfin).

## Propuesta

- **Compose** mínimo, sin opciones de seguridad ni `.env`: el servidor deja de ser root solo.
- **Lo recomendado** lleva directo al panel. La llave del servidor pasa a ser un aviso en el panel; hoy bloquea el final del asistente.
- **Panel:** «Conecta Folio» arriba, con dirección, código y versión.
- **Folio:** al elegir «Propio» busca en la red de casa. Si se escribe, basta `192.168.1.2`: pone él `https` y el puerto 23650.
- **Código:** la huella del certificado. Se confirma una vez y luego se comprueba siempre; hoy hay que copiarla con la dirección.
- **Errores:** dicen qué pasa y qué hacer. Hoy, casi todos son «No responde».
