# Extensiones: registro y puntos de extensión

Estado: **preparación de arquitectura** (issue #23). No hay tienda, ni carga de código de terceros, ni
pantalla de extensiones. Lo que hay es el contrato y el registro, y las funciones propias de Folio ya se
registran con él igual que lo hará una extensión. La interfaz consulta el registro en vez de llevar sus
propias listas cerradas.

## Dónde está

- `crates/core/src/extensions/mod.rs` (`folio_core::extensions`): descriptores, `Registry`, errores,
  `API_VERSION`. Sin GPUI.
- `crates/core/src/extensions/builtin.rs`: lo que aporta Folio (34 tipos de bloque, 32 comandos `/`, 4
  importadores, 3 exportadores).
- `crates/app/src/registry.rs`: el registro que lee la app (hoy `extensions::builtin()`).
- Consumidores en la app:
  - Menú `/` de la página (`slash.rs`, `page_ext.rs`, `kinds.rs`): catálogo, búsqueda y recientes por id.
  - Menú `/` dentro de columnas y botones de plantilla (`composite_slash.rs`): los comandos cuyo tipo
    tiene `in_columns`.
  - Nombres de bloques y tarjeta de reserva (`block_cards.rs`), datos que prepara el anfitrión
    (`kinds.rs::needs_ui` → `host_ui`).
  - Importar y exportar (`impex_ui.rs`): formatos, textos e iconos desde los descriptores; la escritura
    sigue en `folio-interop`, elegida por id (`ExportFormat::of_exporter`).

## Qué puede aportar una extensión

Un lote (`Contributions`) con:

1. **Tipos de bloque** (`BlockTypeDesc`): id, `type_name` que se guarda en `blocks.jsonl`, nombres
   antiguos (`aliases`), etiqueta, descripción, palabras clave, capacidades (`BlockCaps`: texto editable,
   lista, tipo de contenido, creable desde `/`, necesita datos del anfitrión, cabe en columnas) y
   comportamiento de reserva (`Fallback`: tarjeta o tarjeta más el texto, solo lectura).
2. **Comandos** (`CommandDesc`): id, etiqueta, pista, palabras clave, categoría y destino (insertar un
   bloque de un tipo registrado, texto en el cursor o acción).
3. **Importadores** (`ImporterDesc`): id, etiqueta, descripción, extensiones, tipos MIME y si lee carpetas.
4. **Exportadores** (`ExporterDesc`): id, etiqueta, descripción, extensión y tipo MIME.

Fuera de este paso (vendrán después): funciones de fórmula, automatizaciones, temas y plantillas,
proveedores de calendario (ya tienen su propio registro en `folio_core::calendar`), herramientas de Quill y
bloques con interfaz declarativa.

## Reglas que hace cumplir el registro

- **Ids estables con espacio de nombres**: partes separadas por puntos, minúsculas ASCII, dígitos, `-` y
  `_` (`folio.command.insert-date`, `com.ejemplo.github.issues`). Los recientes y los ajustes guardan ids,
  nunca variantes de un `enum`.
- **Cada extensión solo registra dentro de su espacio** (`<id de la extensión>.`). El id de una extensión
  tiene al menos dos partes; `folio` y `folio.*` son de Folio.
- **Tipos de bloque de extensiones con espacio de nombres** (`com.ejemplo.github.issue`). Los de Folio
  conservan los nombres que ya hay en las libretas (sin punto), así que no pueden chocar.
- **Todo o nada**: un id repetido, ajeno, mal formado, un `type_name` en conflicto, un comando que crea un
  tipo que no existe o no es creable, u otra versión del contrato, y no se registra nada del lote.
- **Desregistrar** una extensión quita solo lo suyo. Lo de Folio no se puede quitar.
- **Un bloque de un tipo no registrado se conserva intacto** (`Block::extra` guarda todos los campos) y se
  muestra con una tarjeta honesta: «no está disponible; sus datos se conservan». Desinstalar una
  extensión nunca deja ilegible una libreta. Un tipo registrado que la app aún no dibuja dice «se abrirá
  en una versión posterior», como antes.

## Qué no debe suponer la interfaz

- Que conoce todos los tipos de bloque o comandos: pregunta al registro por capacidades
  (`host_ui`, `in_columns`, `creatable`…), no por nombres.
- Que un comando tiene acción nativa: los de Folio la tienen (`SlashAction::of_id`); uno que no la tenga y
  cree un bloque se inserta como bloque vacío de su tipo; si no, el menú se cierra sin hacer nada.
- Que un tipo tiene icono: los de Folio lo tienen; lo demás usa la pieza de puzle.
- Que un formato de importación o exportación es uno de tres: la lista sale de los descriptores.

Lo que sigue siendo nativo a propósito: los dibujos especializados de los tipos complejos de Folio
(tablero, base de datos, lienzo, columnas…), la ejecución de los comandos propios y los iconos de GPUI.

## Versiones del contrato

`API_VERSION` (hoy `1`) se sube cuando un cambio deja de ser compatible. Un lote declara la versión con la
que se escribió (`Contributions::api_version`); si no coincide se rechaza entero en lugar de entenderlo a
medias. Añadir campos con valor por defecto o tipos de contribución nuevos no la cambia.

## Decisiones pendientes antes de la tienda

- Formato de paquete y manifiesto (probablemente WebAssembly con Wasmtime y un contrato WIT/Component
  Model).
- Permisos: sin acceso a archivos, red ni secretos salvo concesión explícita.
- Límites de CPU, memoria y tiempo para que una extensión no congele el editor.
- Interfaz declarativa dibujada por Folio (la extensión no dibuja GPUI).
- Firma, revisión, revocación y actualizaciones.
- Plataformas: escritorio primero; en móvil, revisar las políticas de Apple y Google.
- Registro mutable en la app: hoy `crate::registry::registry()` devuelve el estático de Folio; con
  extensiones será un registro propio de la app que parte de `Registry::with_builtins()`.
