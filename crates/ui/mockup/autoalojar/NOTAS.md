# Asistente del servidor propio: notas de la maqueta (2026-12-23)

**Sin aprobar.** El dueño pidió que montar el servidor sea «plug and play» como los demás servicios de Docker. Todo lo de aquí es propuesta.

Maqueta: `index.html`, con el CSS de verdad del panel (`crates/cloud-server/src/web/admin/admin.css`): servir la carpeta `crates` con
`python -m http.server`. La tira negra no es del asistente. «Puerto cerrado» enseña el fallo más normal.

## Cómo sería

- **Un contenedor, dos puertos y una carpeta.** Se pega un `compose` de nueve líneas y se arranca. Sin `.env`, sin ficheros a mano, sin SSH y sin
  Caddy: el certificado lo pide el propio servidor (reto TLS-ALPN-01, solo por el 443).
- El 443 del router va al 8787 del NAS, así que los puertos 80 y 443 que usa el NAS no estorban.
- El contenedor arranca, hace suya la carpeta de datos y suelta los privilegios. Lo demás de la imagen sigue igual.
- El asistente y el panel, en el 8788. Hasta que hay contraseña, el asistente solo contesta a direcciones de la red de casa.
- **Solo en casa:** el servidor hace su propio certificado y Folio comprueba su huella, que va dentro de lo que se copia.
- **Correo opcional.** Sin él, el panel da un enlace de invitación y los códigos.
- En Folio falta «Usar mi servidor»: hoy solo se elige con un fichero. Su maqueta sale de la app y va aparte.
- Lo de ahora (`compose.yml` con Caddy y opciones) sigue valiendo. El servidor de Folio usa la misma imagen y el mismo asistente.
- «¿Para quién es?» y la licencia de empresa entran con los pagos (C9 y C10); en casa, 6 cuentas como mucho.

## Decisiones del dueño

1. Publicar la imagen ya compilada en GitHub (`ghcr.io`), pública y gratis.
2. Entrar al panel con contraseña en los servidores propios. Hoy solo se entra con passkey, y un navegador no las admite en
   `http://192.168.1.20`. La contraseña viajaría sin cifrar por la red de casa. El servidor de Folio seguiría solo con passkey.
3. Correo opcional en casa.
4. «Solo en casa», sin dominio.
