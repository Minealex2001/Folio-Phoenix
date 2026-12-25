# Sin ventanas que tapan la app: notas de la maqueta (2026-12-24)

**Aprobada por el dueño el 2026-12-24** («me gusta muchísimo más»); Ajustes, en pestaña y «Enlaces», al pie de «Esquema» (dueño, 2026-12-25). El dueño (2026-12-24): «estamos sobreusando ya estos pop-ups… como que bloquea el uso de la aplicación». Sobre capturas de la
app de ese día. Sirve para todo lo nuevo y para ir cambiando lo que ya hay (unas 80 ventanas).

| Qué es | Dónde va |
|---|---|
| Un sitio al que se va: Libretas y Ajustes | Una **pestaña**, como una página. En el teléfono, una pantalla con «atrás» |
| Algo de la libreta o la página abierta: Compartir | El **panel derecho**, donde Esquema e Historial |
| Añadir algo a una lista | Una **fila** en la misma lista |
| Se puede deshacer: eliminar una libreta | Se hace, y un aviso con **«Deshacer»** |
| No se puede deshacer: quitar a alguien | Se pregunta en **su propia fila** |
| Contraseñas, permisos de Quill y borrados de la nube | Lo único que sigue en una ventana, porque hay que contestar antes de seguir |

Abajo, una sola palabra: «Sincronizado» si la libreta está en la nube y «Guardado» si solo está en el equipo.

## Estado

- Hecho (2026-12-24): Libretas (con su papelera dentro), Compartir en el panel derecho, eliminar una libreta con «Deshacer».
- Hecho (2026-12-25): una página, una carpeta vacía o una sección vacía va a la papelera sin preguntar, con «Deshacer». Solo se pregunta cuando hay que
  elegir qué pasa con lo de dentro.
- Hecho (2026-12-25): Ajustes en una pestaña; «Enlaces» plegado al pie de «Esquema», sin icono propio.
- Hecho (2026-12-25): «Añadir desde la libreta» de Drive, junto al puntero.
- Durante el primer uso no hay pestañas: allí «En Folio Cloud» y la papelera de libretas siguen siendo ventanas.
- Hecho (2026-12-25), el resto:
  - Preguntan en su propia fila (`ask::ask_row`): papelera, conversaciones y conexiones de Quill, audio de una reunión,
    calendario propio.
  - Se hacen, con «Deshacer»: borrar una reunión, archivos de Drive, desconectar una cuenta de calendario.
  - Junto al puntero (`Dialog::beside`): eliminar una carpeta o una sección, «Mover a…», alcance de una repetición,
    «Descargar Folio», preguntas cortas de Folio Cloud.
  - En la columna derecha, con la app usable detrás (`ask::aside`, `Dialog::side`): evento, nueva reunión, conectar
    calendarios, importar y exportar, restaurar una copia, conexión de Quill, importar memoria, espacio y «Tus datos».
    Solo hay una a la vez (`ask::Flow`) y Esc la cierra.
- Siguen en una ventana: contraseñas y cuenta, permisos de Quill, borrados de la nube, invitación a una libreta y
  avisos de fallo.
