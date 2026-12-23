# Asistente del servidor propio: notas de la maqueta (2026-12-23)

**Maqueta aprobada por el dueño el 2026-12-23** (segunda versión, con espacio, copias y ajustes). Pidió que montar el servidor sea «plug and play»
como los demás servicios de Docker. Las decisiones del final, decididas con ella; a la 1 y la 2 dijo que sí
expresamente.

Maqueta: `index.html`, con el CSS de verdad del panel (`crates/cloud-server/src/web/admin/admin.css`): servir la carpeta `crates` con
`python -m http.server`. La primera pantalla no es de Folio: es lo que se pega en la app de Docker, y el texto va en la guía. La tira negra no es del asistente. «Puerto cerrado» enseña el fallo más normal.

## Cómo sería

- **Un contenedor, dos puertos y dos carpetas (datos y copias).** Se pega un `compose` de diez líneas y se arranca. Sin `.env`, sin ficheros a mano, sin SSH y sin
  Caddy: el certificado lo pide el propio servidor (reto TLS-ALPN-01, solo por el 443).
- El 443 del router va al 23650 del NAS, así que los puertos 80 y 443 que usa el NAS no estorban.
- El contenedor arranca, hace suya la carpeta de datos y suelta los privilegios. Lo demás de la imagen sigue igual.
- El asistente y el panel, en el 23651. Hasta que hay contraseña, el asistente solo contesta a direcciones de la red de casa.
- **Solo en casa:** el servidor hace su propio certificado y Folio comprueba su huella, que va dentro de lo que se copia.
- **Correo opcional.** Sin él, el panel da un enlace de invitación y los códigos.
- En Folio falta «Usar mi servidor»: hoy solo se elige con un fichero. Su maqueta sale de la app y va aparte.
- Lo de ahora (`compose.yml` con Caddy y opciones) sigue valiendo. El servidor de Folio usa la misma imagen y el mismo asistente.
- «¿Para quién es?» y la licencia de empresa entran con los pagos (C9 y C10); en casa, 6 cuentas como mucho.

## Asistente y ajustes (segunda versión, pedida por el dueño el 2026-12-23)

El dueño pidió poder configurar el espacio y más cosas, en el asistente y después. Qué cosas, es propuesta.

- **Asistente:** contraseña (o restaurar una copia), dirección, espacio, copias, correo y listo. Todo viene puesto; «Usar lo recomendado» salta al final.
- **Ajustes del panel:** las mismas filas que el asistente y las que no hacen falta el primer día. Cada cambio se guarda solo.
- El panel es el de la edición de familia aprobada, con «Ajustes» en lugar de «Servidor». El registro y la ficha de cada persona siguen, no están dibujados.

| Ajuste | Hoy en el servidor |
|---|---|
| Espacio por persona | Sí: `--quota-bytes` y el límite propio en el panel |
| Hora de las copias, cuántas se guardan, copiar ahora, comprobar | Sí: opciones y panel |
| Días de historial en la nube y copias de libretas | Sí, en los planes; falta sacarlos aquí |
| Correo y prueba de envío | Sí: opciones al arrancar; falta cambiarlo en el panel |
| Máximo de disco para Folio, fichero más grande, aviso de espacio | Nuevo |
| Copia semanal, comprobarla sola, aviso de mismo disco, restaurar desde el asistente | Nuevo (restaurar existe en la terminal) |
| Apagar el audio de reuniones, quién invita, caducidad, compartir | Nuevo |
| Avisos por ntfy o webhook, buscar versiones | Nuevo; salen de casa y se pueden apagar |
| Contraseña, duración de la sesión, nombre, idioma, zona horaria, diagnóstico, pasar a otro equipo | Nuevo |

El espacio máximo cuenta solo los datos; las copias van aparte, porque lo normal es que estén en otro disco.

## Decisiones del dueño (2026-12-23)

1. Publicar la imagen ya compilada en GitHub (`ghcr.io`), pública y gratis.
2. Entrar al panel con contraseña en los servidores propios. Hoy solo se entra con passkey, y un navegador no las admite en
   `http://192.168.1.20`. La contraseña viajaría sin cifrar por la red de casa. El servidor de Folio seguiría solo con passkey.
   (Cambiado por el dueño el 2026-12-23: el público también, con contraseña y solo desde casa.)
3. Correo opcional en casa.
4. «Solo en casa», sin dominio.

## Qué cambió al programarlo (2026-12-23)

- Fuera, porque el servidor todavía no puede cumplirlo: «Audio de reuniones», «Compartir libretas», «Quién invita», la passkey y «Pasar a otro
  equipo» (se hace restaurando una copia).
- Más: remitente y destinatario de la prueba en «Correo», «Para conectar Folio» en «Dirección» y la llave al restaurar una copia.
