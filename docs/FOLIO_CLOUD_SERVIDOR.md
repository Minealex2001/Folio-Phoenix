# Poner en marcha un servidor de Folio Cloud

Con Docker. Los servicios de Linux y de Windows sin Docker vendrán en la fase C10.

**La imagen de GitHub** (`ghcr.io/minealex2001/folio-cloud`) la publica `.github/workflows/cloud-image.yml`, para x86-64 y ARM: `nightly` con cada
cambio en `master`, `beta` con cada beta y `latest` con cada versión estable. **Todavía no existe:** hace falta que ese flujo llegue a `master`. La primera
vez, GitHub crea el paquete en privado: en su página, *Package settings › Change visibility › Public*, una sola vez.

# Tu propio servidor

1. En la app de Docker del NAS (en UGOS, Docker › Proyecto › Crear), pega `deploy/propio/compose.yml` y arráncalo. Sin app:

   ```sh
   mkdir folio && cd folio        # y dentro, el compose.yml
   docker compose up -d
   ```

2. Abre `http://<la dirección del NAS>:23651` desde casa. Elige la contraseña y sigue los pasos.
3. **Guarda la llave** que ofrece al final, en otro sitio: sin ella, al restaurar una copia nadie entra con su contraseña de cifrado.
4. Copia la dirección que te da (`192.168.1.20:23650#K7QM-…`). En Folio, Ajustes › Folio Cloud › Servidor › Propio, pégala entera.
5. Invita a los tuyos desde el Resumen. Sin correo configurado, el código para entrar sale en el panel y se lo dices tú.

**Fuera de casa**, tres formas (Ajustes › Dirección): tu VPN, sin tocar nada; un nombre tuyo, con el puerto **443** del router llevado al **23650** del NAS (el
certificado se pide y se renueva solo); o un proxy o túnel que ya tengas, apuntado a `http://<NAS>:23650`. **El 23651 no se abre nunca en el router.**

**Las copias**, mejor en otro disco: cambia `./copias` por una carpeta suya en `compose.yml`. El panel avisa si están en el mismo.

**Actualizar:** en la app de Docker, o `docker compose pull && docker compose up -d`. El panel dice cuándo hay versión nueva.

**Contraseña perdida:** en la entrada del panel, «¿La has olvidado?». El código sale en el registro del contenedor, en la app de Docker.

**Pasar a otro equipo:** arranca allí uno nuevo con la carpeta de copias, y en la primera pantalla «Restaurar una copia», con la llave.

Mientras la imagen no esté en GitHub: `docker build -f deploy/docker/Dockerfile -t folio-cloud .` y `image: folio-cloud` en `compose.yml`.
