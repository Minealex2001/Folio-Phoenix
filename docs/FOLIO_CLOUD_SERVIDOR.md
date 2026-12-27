# Poner en marcha un servidor de Folio Cloud

Con Docker. Los servicios de Linux y de Windows sin Docker vendrán en la fase C10.

**La imagen de GitHub** (`ghcr.io/minealex2001/folio-cloud`) la publica `.github/workflows/cloud-image.yml`, para x86-64 y ARM: `nightly` con cada
cambio en `master`, `beta` con cada beta y `latest` con cada versión estable. El compose de `deploy/propio` usa
`nightly` porque todavía no hay ninguna versión estable (dueño, 2026-12-27): con la primera, cambiar ahí, en `tools/ci/cloud-tar.sh` y en
`tools/windows/cloud-image.ps1` a `latest`.

**La imagen en un fichero**, para importarla a mano en un NAS: cada versión de Folio lleva `folio-cloud-docker-amd64.tar` y `-arm64.tar` (las dos imágenes, la de
casa y la pública) y un compose para cada una, `folio-cloud-docker-propio-compose.yml` y `-publico-compose.yml` (`tools/ci/cloud-tar.sh`). Se importa el `.tar`, se pega
el compose y se arranca. Para actualizar, se importa el nuevo y se vuelve a crear el contenedor. Los `folio-cloud-linux-*.tar.gz` **no son imágenes**: son para
instalarlo sin Docker.

# Tu propio servidor

1. En la app de Docker del NAS (en UGOS, Docker › Proyecto › Crear), pega `deploy/propio/compose.yml` y arráncalo. Sin app:

   ```sh
   mkdir folio && cd folio        # y dentro, el compose.yml
   docker compose up -d
   ```

2. Abre `http://<la dirección del NAS>:23651` desde casa. Elige la contraseña y sigue los pasos.
3. «Usar lo recomendado», y ya está. **Guarda la llave** cuando el panel te lo recuerde, en otro sitio: sin ella, al restaurar una copia nadie entra
   con su contraseña de cifrado.
4. En Folio, Ajustes › Folio Cloud › Servidor › Propio: lo encuentra solo. Si no, escribe la dirección del NAS. Compara el código con el del panel.
5. Invita a los tuyos desde el Resumen. Sin correo configurado, el código para entrar sale en el panel y se lo dices tú.

**Fuera de casa**, tres formas (Ajustes › Dirección): tu VPN, sin tocar nada; un nombre tuyo, con el puerto **443** del router llevado al **23650** del NAS (el
certificado se pide y se renueva solo); o un proxy o túnel que ya tengas, apuntado a `http://<NAS>:23650`. **El 23651 no se abre nunca en el router.**

**Las copias**, mejor en otro disco: cambia `./copias` por una carpeta suya en `compose.yml`. El panel avisa si están en el mismo.

**Actualizar:** en la app de Docker, o `docker compose pull && docker compose up -d`. El panel dice cuándo hay versión nueva en su canal: una Nightly mira las
Nightly; una Beta o una estable, esas dos. No se actualiza solo.

**Contraseña perdida:** en la entrada del panel, «¿La has olvidado?». El código sale en el registro del contenedor, en la app de Docker.

**Pasar a otro equipo:** arranca allí uno nuevo con la carpeta de copias, y en la primera pantalla «Restaurar una copia», con la llave.

**Si algo falla**

| Qué ves | Qué hacer |
|---|---|
| Folio dice que ahí no contesta nadie | En la app de Docker, mira que el contenedor esté encendido y que tenga el puerto 23650 |
| Folio no lo encuentra solo | El equipo está en otra red (wifi de invitados, VPN). Escribe la dirección |
| «Este servidor no es el de siempre» | Lo has reinstalado: compara el código con el del panel |
| Docker dice que el puerto está ocupado | Cambia el número de la izquierda en `compose.yml` (`23660:23650`) y escribe en Folio la dirección con `:23660` |

Mientras la imagen no esté en GitHub, en Windows `tools\windows\cloud-image.ps1` la deja en un fichero para importar, con su compose. A mano: `docker build -f deploy/docker/Dockerfile -t folio-cloud .` y `image: folio-cloud` en `compose.yml`.
