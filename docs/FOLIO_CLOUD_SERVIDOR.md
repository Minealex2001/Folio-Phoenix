# Poner en marcha un servidor de Folio Cloud

Con Docker, en un servidor Linux. Los servicios de Linux y de Windows sin Docker vendrán en la fase C10.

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
