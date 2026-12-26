# Música: Spotify, Spotify Soloist y letras (2026-12-26)

Decidido por el dueño el 2026-12-26: conexión de verdad con Spotify y con Spotify Soloist, con pantalla para elegir música, letra,
etc., como en el Folio antiguo; como mínimo, Spotify. Maqueta `crates/ui/mockup/musica/`, aprobada el mismo día y hecha:
cómo está montada, en `docs/PLAN_MIGRACION.md`, «Música (hecho)». La letra viene encendida (dueño, 2026-12-26); cada uno la puede apagar.

## Spotify (Web API)

- Uso personal: el dueño de la aplicación de Spotify y 5 personas más; el dueño necesita Premium. Folio no puede llevar un
  identificador para todo el mundo sin una empresa verificada, así que **cada persona pone el suyo** (se crea gratis en su panel).
- Entrada con PKCE y vuelta a `http://127.0.0.1:<puerto>/…` (`localhost` no vale). El permiso dura 180 días y puede cambiar al
  renovarse: se guarda siempre el último, en el llavero.
- Hay: buscar (10 por página), listas, elementos de una lista (`/playlists/{id}/items`), canciones y álbumes guardados
  (`/me/library`), álbumes de un artista, escuchado hace poco y todo el reproductor. Ya no hay «lo mejor de un artista».

## Spotify Soloist (oficial)

- Un reproductor sin ventana para Linux, Mac con Apple Silicon y Windows x64. Sustituye al reproductor dentro de una web que
  tenía el Folio antiguo, que aquí no es posible.
- Clave propia de cada persona (panel de Spotify, con Premium): `soloist setup-api-key`, que la lee de la entrada estándar. Nunca por
  `--api-key`: se vería en la lista de procesos.
- Se empareja desde la aplicación de Spotify en la misma red, una vez.
- `soloist -n "<nombre>" -D <datos> -C <caché> --ws 127.0.0.1:0`; el puerto queda en `ws.port`, en la carpeta de datos. Mensajes en
  JSON: órdenes (`play` con `uri`, `pause`, `skip_next`, `skip_prev`, `seek`, `set_volume`, `set_shuffle`, `set_repeat_context`,
  `set_repeat_track`, `add_to_queue`, `get_state`, `get_queue`, `activate`) y avisos (`playback_state`, `track_changed`,
  `playback_changed`, `volume_changed`, `position_sync`, `queue_changed`, `auth_state`). Sin contraseña: solo en `127.0.0.1`.
- Cada versión caduca a los 90 días (código de salida 10). **No se puede redistribuir**: Folio lleva a la descarga oficial y pide
  dónde está. No consta que otra aplicación pueda descargarlo sola.

## Rutas y campos (leído el 2026-12-26, `/personal/documentation/…`)

«Development mode» se llama ahora **Personal**. Lo que usa Folio:

- **Vuelta:** el panel no admite `http://127.0.0.1/…` sin puerto; con uno cualquiera registrado, la petición puede usar otro si la ruta es la
  misma. El permiso dura 180 días desde que se entra (renovar no lo alarga). `invalid_grant`: volver a entrar.
- **`/me`** ya no dice si hay Premium. Sin Premium, las órdenes contestan 403; sin dónde sonar, 404. `429` con `reason: QUOTA_EXCEEDED`: no reintentar.
- **`/search`**: `limit` 10 como mucho (`type=track,artist,album,playlist`); en listas puede haber huecos (`null`).
- **Listas:** `/me/playlists` (50, `items.total`), `/playlists/{id}/items` (100, `items[].item`; no lo dan las editoriales de Spotify). Guardado: `/me/tracks`
  (`items[].track`), `/me/albums` (`items[].album`), `/me/following?type=artist` (`artists.cursors.after`). `/albums/{id}/tracks` (50),
  `/artists/{id}/albums` (10), `/me/player/recently-played` (50).
- **Me gusta:** `PUT`/`DELETE /me/library?uris=…` y `GET /me/library/contains?uris=…` (40), en la dirección, sin cuerpo.
- **Reproductor:** `GET /me/player`, `/devices`, `/queue`; `PUT /me/player` (`{"device_ids":[…],"play":true}`), `play` (`context_uri`, `offset`, `uris`), `pause`,
  `seek?position_ms`, `volume?volume_percent`, `repeat?state`, `shuffle?state`; `POST next`, `previous`, `queue?uri`.
- **Soloist:** hay `deactivate`; `get_queue` con `limit`; `error` y `command_result` no llevan identificador. Que salga en `/me/player/devices`, y con qué
  nombre, **no consta**: Folio lo maneja siempre por su puerto local.

## Letras y normas

- El Folio antiguo las pedía a LRCLIB (`GET https://lrclib.net/api/get`: título, artista, álbum y duración; con tiempos o sin ellos).
- Las normas de Spotify vigentes **desde el 7 de enero de 2027** prohíben un producto que junte Spotify con contenido de otro
  servicio, «including but not limited to song lyrics». Leído tal cual, afecta a las letras de LRCLIB junto a una canción de
  Spotify, venga de donde venga la letra. **Decidido por el dueño (2026-12-26): se enseña**, y cada uno la puede apagar. Además, mandar el título a LRCLIB puede contar como dar contenido de Spotify a un tercero.
- También prohíben que un asistente de IA o la voz manejen Spotify: **Quill y el asistente del teléfono no lo tocan**, y nada de Spotify
  entra en su contexto. La portada enlaza a Spotify y lleva su marca. Al desconectar se borra todo en 5 días.

Fuentes: developer.spotify.com (`/policy`, `/terms`, `/documentation/web-api/concepts/access-tiers`,
`/personal/documentation/soloist`, `/blog/2026-12-08-updates-to-spotify-for-developers`), lrclib.net/docs.
