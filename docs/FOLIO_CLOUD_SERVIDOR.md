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

2. Abre `http://<la dirección del NAS>:8788` desde casa. Elige la contraseña y sigue los pasos.
3. **Guarda la llave** que ofrece al final, en otro sitio: sin ella, al restaurar una copia nadie entra con su contraseña de cifrado.
4. Copia la dirección que te da (`192.168.1.20:8787#K7QM-…`). En Folio, Ajustes › Folio Cloud › Servidor › Propio, pégala entera.
5. Invita a los tuyos desde el Resumen. Sin correo configurado, el código para entrar sale en el panel y se lo dices tú.

**Fuera de casa**, tres formas (Ajustes › Dirección): tu VPN, sin tocar nada; un nombre tuyo, con el puerto **443** del router llevado al **8787** del NAS (el
certificado se pide y se renueva solo); o un proxy o túnel que ya tengas, apuntado a `http://<NAS>:8787`. **El 8788 no se abre nunca en el router.**

**Las copias**, mejor en otro disco: cambia `./copias` por una carpeta suya en `compose.yml`. El panel avisa si están en el mismo.

**Actualizar:** en la app de Docker, o `docker compose pull && docker compose up -d`. El panel dice cuándo hay versión nueva.

**Contraseña perdida:** `docker exec folio folio-cloud home password` escribe una nueva.

**Pasar a otro equipo:** arranca allí uno nuevo con la carpeta de copias, y en la primera pantalla «Restaurar una copia», con la llave.

Mientras la imagen no esté en GitHub: `docker build -f deploy/docker/Dockerfile -t folio-cloud .` y `image: folio-cloud` en `compose.yml`.

# El servidor de Folio

## Lo que hace falta

- Un servidor Linux x86-64 o ARM64 con Docker y `docker compose` 2.24 o posterior. Para **compilar** la imagen, unos 4 GB de memoria y 6 GB de
  disco libres; para usarla sobra mucho menos.
- Un nombre (`api.folio.com.es`) que apunte a ese servidor, con los puertos **80 y 443** abiertos. Ninguno más.
- Una cuenta de correo SMTP con STARTTLS, para los códigos de acceso.

**Con Cloudflare:** el nombre tiene que ir en «Solo DNS» (nube gris). Con la nube naranja, Cloudflare corta las subidas grandes, todo
el mundo parece llegar desde sus direcciones (y los límites por dirección dejan de servir) y descifra el tráfico. Visto el
2026-12-23: `api.folio.com.es` ya existe, pasa por Cloudflare y apunta a un alojamiento anterior que contesta «Application not
found»; hay que cambiarlo al desplegar. `cloud-dev.folio.com.es` no existe todavía.

## Instalar

```sh
git clone https://github.com/Minealex2001/Folio-Phoenix.git && cd Folio-Phoenix/deploy/docker
cp .env.example .env                 # y rellenarlo
nano smtp-password.txt               # solo la contraseña del correo
chmod 644 smtp-password.txt && chmod 700 .   # la lee el usuario del contenedor; la carpeta, solo tú
docker compose up -d --build
```

Caddy pide el certificado y lo renueva solo. Para ver si va bien: `docker compose ps` (los dos, *healthy* o *running*) y
`https://<nombre>/status`.

**`FOLIO_RP_ID` es para siempre:** las passkeys van atadas a él. En el servidor de Folio es `folio.com.es`.

## En un NAS, con la imagen hecha en tu PC

Para un equipo donde no conviene compilar. Pensado para el UGREEN DXP2800 GT (Ryzen R2514, `linux/amd64`); vale para cualquiera con
Docker. Lo que se dice de los menús de UGOS sale de guías de internet (enlaces abajo), sin haberlo visto en ese NAS.

**1. En el PC (Windows).** Con [Docker Desktop](https://docs.docker.com/desktop/setup/install/windows-install/) abierto:

```powershell
pwsh -NoProfile -File tools\windows\cloud-image.ps1
```

Deja en `target\folio-cloud-nas` la imagen (`folio-cloud.tar`), `compose.yml` y lo demás. La primera vez tarda bastante y Docker necesita
unos 6 GB de disco. No sube nada. Para un NAS con ARM: `-Plataforma linux/arm64`, mucho más lento.

**2. Llevar la carpeta al NAS**, por ejemplo a `docker/folio-cloud` de una carpeta compartida, y prepararla allí:

- Copiar `.env.example` como `.env` y rellenarlo (el gestor de archivos puede ocultar los nombres que empiezan por punto). En el servidor de Folio, `FOLIO_DOMAIN=api.folio.com.es` y
  `FOLIO_RP_ID=folio.com.es` (este último es para siempre).
- Crear `smtp-password.txt`, solo con la contraseña del correo.
- `FOLIO_BACKUPS`, si puede ser, en otro disco (ver «Dos cosas que guardar aparte»).

**3. Los puertos.** El certificado necesita que internet llegue a los puertos 80 y 443. UGOS los usa para redirigir a su propia página. Hay dos
formas, y basta una:

- Liberarlos: Panel de control › Conexión del dispositivo › Configuración del portal, y desmarcar la redirección de los puertos 80 y 443.
  La página del NAS sigue en los suyos (9999 y 9443). En el router, abrir 80 y 443 hacia el NAS.
- Dejarlos: en `.env`, `HTTP_PORT=8080` y `HTTPS_PORT=8443`. En el router, mandar el 80 de fuera al 8080 del NAS y el 443 al 8443.

En el router, **solo esos dos**. Ni el 8788 (el panel) ni los del NAS. Y antes de seguir, comprobar que:

- El nombre apunta a la IP pública de casa, en «Solo DNS». Si la IP cambia, hace falta un DNS dinámico que la actualice.
- La operadora da una IP pública propia. Si la IP que enseña el router no es la misma que se ve en una página de «cuál es mi IP», hay
  CGNAT y nadie llegará desde fuera: hay que pedirle a la operadora que la quite.

**4. Importar y arrancar**, por SSH (se activa en el panel de control del NAS), desde la carpeta copiada:

```sh
sudo chmod 644 smtp-password.txt && sudo chmod 700 .
sudo docker load -i folio-cloud.tar
sudo docker compose up -d
sudo docker compose ps          # los dos, healthy o running
```

La imagen también se puede importar en la app Docker de UGOS (Imagen › Imágenes locales › Importar). Si no acepta el `.tar`, usar
`docker load`. Arrancar mejor por SSH: así se leen `.env` y los ficheros de al lado.

Si `https://<nombre>/status` responde **desde fuera de casa** (con el móvil sin wifi), está bien. Dentro de casa puede no abrirse aunque
funcione: depende del router.

**5. El administrador:** como en «El primer administrador», con `sudo docker compose exec …` y el túnel SSH al NAS. Si el túnel no
funciona, mirar si el SSH del NAS permite redirigir puertos (`AllowTcpForwarding`). No abrir el panel a la red para evitarlo: además, la
passkey solo vale en `localhost`.

**Actualizar:** `git pull`, repetir el paso 1, copiar **solo** `folio-cloud.tar` y `compose.yml`, y en el NAS
`sudo docker load -i folio-cloud.tar && sudo docker compose up -d`. Los datos están en volúmenes de Docker y no se tocan. **Nunca**
`docker compose down -v`: la `-v` los borra. Para volver a la imagen anterior, guardar el `.tar` viejo; si el servidor cambió el formato
de la base de datos, la vieja no abrirá la nueva.

**Servidor de pruebas** (`cloud-dev`): la carpeta lleva también `compose.dev.yml`; se arranca como en «Un segundo servidor para pruebas»,
sin `--build`.

Fuentes de UGOS: [importar imágenes](https://support.ugnas.com/detail/article/en-US/236),
[`docker save` e importar](https://github.com/pigeonbox/ugreen),
[puertos 80 y 443](https://mariushosting.com/how-to-install-nginx-proxy-manager-on-your-ugreen-nas/).

## El primer administrador

El panel no está en internet: solo se abre desde el propio servidor. Desde tu PC, con un túnel:

```sh
docker compose exec folio-cloud /usr/local/bin/folio-cloud admin create <tu correo> --data-dir /data   # en el servidor: da un código
ssh -L 8788:127.0.0.1:8788 <usuario>@<servidor>                                       # en tu PC
```

Con el túnel abierto, `http://localhost:8788`, escribir el código y crear la passkey. Desde ahí se invita a la gente (el registro nace
cerrado) y se prueba el correo.

## Dos cosas que guardar aparte

1. **`server-setup.key`.** Sin él, tras restaurar una copia nadie puede entrar con su contraseña. **No va en las copias, a propósito.**
   Copiarlo una vez y guardarlo en un sitio seguro que no sea el de las copias:

   ```sh
   docker compose cp folio-cloud:/data/server-setup.key .
   ```

2. **Las copias del servidor.** (No son las que cada persona sube de sus libretas: esas viven en este mismo servidor, en `/data`, y van dentro de
   estas.) Se hace una cada noche. Por defecto van a un volumen de Docker, en el mismo disco: si se rompe, se pierden con lo
   demás. Mejor en otro: `FOLIO_BACKUPS` en `.env`, con una carpeta que sea del usuario 10001 (`chown 10001:10001 <carpeta>`).

## Actualizar

```sh
git pull && docker compose up -d --build
```

Los equipos vuelven a conectarse solos. Antes de cambiar el formato de la base de datos, el servidor guarda al lado la anterior
(`folio-cloud.v<n>.db`).

## Restaurar una copia

En un servidor sin datos (o con otro nombre de proyecto: `docker compose -p prueba …`), **antes** del primer `up`:

```sh
docker compose build
docker compose run --rm --no-deps folio-cloud backup restore --backup-dir /backups --data-dir /data
docker run --rm -v folio-cloud_data:/data -v "$PWD:/k:ro" alpine install -o 10001 -g 10001 -m 600 /k/server-setup.key /data/server-setup.key
docker compose up -d
```

## Un segundo servidor para pruebas

Folio Nightly usa otro servidor, con sus propios datos (`cloud-dev.folio.com.es`). Puede ir en la misma máquina: rellenar
`FOLIO_DEV_DOMAIN` en `.env`, apuntar ese nombre al servidor y poner los dos ficheros en todas las órdenes:

```sh
docker compose -f compose.yml -f compose.dev.yml up -d --build
```

Su panel está en el puerto 8789 y sus órdenes, en `folio-cloud-dev`. No tiene copias.

## Lo que lleva

- La imagen es un solo programa, sin sistema detrás ni consola, y corre sin privilegios y con el disco en solo lectura salvo sus datos.
- `folio-cloud health` dice si el servidor responde; lo usa Docker. Al parar, el servidor termina lo que está haciendo.
- Otras órdenes, sin panel (cuentas, copias, webs): `docker compose exec folio-cloud /usr/local/bin/folio-cloud --help`.
- `tools/ci/cloud-image.sh` prueba la imagen entera con Caddy; la CI lo hace cuando cambia algo del servidor.
