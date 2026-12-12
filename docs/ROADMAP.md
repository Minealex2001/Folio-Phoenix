# Hoja de ruta de Folio

Este documento tiene dos partes. La primera es el texto pensado para la web. La segunda es la lista
interna de lo que falta para poder abrir el acceso anticipado; no es para publicar.

No hay fechas. Cada etapa se abre cuando se cumple su criterio, no cuando llega un día del calendario.

---

## Parte 1. Para la web

### Dónde estamos

Folio se está reescribiendo desde cero para escritorio, en Rust, para que sea rápido, funcione sin
conexión y los datos se queden en tu equipo. Hoy se usa a diario en desarrollo y todavía no hay
versión pública.

**Ya funciona**

- Páginas hechas de bloques, con enlaces entre páginas y vista de grafo.
- Tareas y tableros Kanban dentro de las propias páginas.
- Calendario, con suscripción a calendarios externos.
- Reuniones: graba el micrófono y el audio del equipo, transcribe en tu ordenador y separa quién habla.
  El audio y el texto no salen del equipo.
- Libretas cifradas con contraseña.
- Folio en segundo plano, en la bandeja del sistema o la barra de menús.

### Etapa 1. Acceso anticipado

Para un grupo pequeño de personas que quieren probarlo pronto y aceptan asperezas. Gratuito; al principio puede ir con lista de espera. En Windows, macOS y Linux desde el primer día.

**Objetivo:** que alguien pueda instalar Folio, usarlo como su aplicación de notas de cada día y no
perder nada.

- Instalador y actualizaciones automáticas.
- Tus notas no se pierden: copias de seguridad automáticas, restaurar una copia, historial de cada
  página y papelera.
- Traer lo que ya tienes: importar desde Markdown, desde Notion y, con una migración guiada, desde el Folio anterior.
- Llevarte lo tuyo: exportar páginas y libretas a Markdown, HTML y PDF.
- Primer arranque guiado: crear la libreta, elegir si va cifrada, guardar la clave de recuperación.
- Búsqueda en toda la libreta.
- Un sitio donde avisar de fallos y pedir cosas, y una lista pública de lo que se ha arreglado.

**Se abre cuando:** una persona nueva puede instalarlo, importar sus notas y trabajar una semana sin
ayuda nuestra y sin perder datos.

### Etapa 2. Beta abierta

Para cualquiera que quiera usarlo.

- **Quill, el asistente que conoce tu libreta.** Le preguntas y responde citando tus páginas. Funciona
  con un modelo que se ejecuta en tu ordenador, sin instalar nada más, o con tu propia clave de OpenAI,
  Claude o Gemini. Siempre te dice si algo ha salido de tu equipo.
- Memoria de Quill: recuerda lo importante de tus notas, chats y reuniones; la puedes ver, corregir y
  borrar.
- Quill puede actuar: crear páginas y tareas, preparar una reunión, resumirla. Antes de cambiar nada,
  pregunta.
- Resumen y acciones de cada reunión, escritos por Quill.
- Plantillas de página.
- Sincronización entre tus ordenadores.
- Tema claro y accesibilidad repasados de arriba abajo.

**Se abre cuando:** el acceso anticipado lleva un mes sin fallos que pierdan datos y Quill responde
bien en un ordenador corriente.

### Etapa 3. Versión 1.0

- Conexiones con las herramientas de trabajo: Outlook y Google Calendar, Jira, y las que más se pidan.
- Folio avisa cuando empieza una llamada y ofrece grabarla.
- Quill te ayuda durante la reunión con lo que ya hay en tu libreta.
- Bases de datos dentro de las páginas (tablas con vistas).
- Folio Cloud opcional: copias y sincronización en la nube, y Quill sin configurar nada.

### Más adelante

- Colaboración en tiempo real y libretas compartidas.
- Aplicación para móvil.
- Extensiones hechas por la comunidad.

### Lo que no va a cambiar

- **Tus datos son tuyos.** Viven en tu equipo, en un formato que puedes exportar entero.
- **Funciona sin conexión.** La nube será siempre opcional.
- **La inteligencia artificial es elección tuya:** local, con tu clave o ninguna.
- **Nada sale de tu equipo sin que lo veas.**

---

## Parte 2. Interna: qué falta para abrir el acceso anticipado

Estado a 2026-12-10. «Hecho» significa en `master`; lo que aún no ha probado el dueño se indica.

| Necesario | Estado | Notas |
|---|---|---|
| Editor, tareas, Kanban, calendario, grafo | Hecho | Pendientes menores en `CLAUDE.md` |
| Reuniones con transcripción y hablantes | Hecho | Falta probar con llamadas reales largas |
| Libretas cifradas | Hecho | |
| Folio en la bandeja, instancia única | Hecho | Icono provisional |
| **Instalador y actualizador** | Sin empezar | Tres canales (Estable, Beta, Nightly aparte con sus datos); Windows, macOS y AppImage; actualizaciones firmadas con clave propia; firma de código preparada, sin certificados aún |
| **Icono y nombre definitivos de la app** | Sin empezar | Hoy el icono de la bandeja se dibuja por código |
| **Copias de seguridad y restaurar** | Hecho | `.foliobackup` (ZIP + índice con SHA-256), automáticas por libreta, restaurar siempre como libreta nueva, asociación del archivo en Windows |
| **Papelera de libretas** | Hecho | 30 días; en el selector de libretas y en Ajustes › Copias de seguridad |
| Historial de página | Hecho | Lista de versiones y restaurar; repasarlo en el uso diario |
| **Importar** (Markdown, Notion, Folio anterior) | Parcial | Markdown, Obsidian y Notion hechos (Notion sin probar con una exportación real). El Folio anterior se importa sin tocar el original, pero falta abrir sus libretas cifradas |
| **Exportar** (Markdown, HTML, PDF) | Hecho | El PDF no enlaza entre páginas ni parte palabras; vale así para el acceso anticipado |
| **Primer arranque guiado** | Mockup aprobado, sin construir | `crates/ui/mockup/onboarding/`: 8 pantallas en el primer uso; «Nueva \| Importar» al crear otra libreta |
| **Búsqueda** | Por revisar | Existe «Buscar o crear»; comprobar que cubre todo el contenido |
| **Avisos de fallo** | Hecho (PR #6) | Registro local sin datos privados, informe tras un fallo que se ofrece una vez con «Informes de fallo» encendido (apagado por defecto), copiar/guardar/abrir un aviso en GitHub; plantillas de avisos y peticiones |
| **Web**: descarga, novedades, canal de avisos | Sin empezar | La web actual es la de la app anterior |
| **Privacidad y condiciones** | Sin empezar | Los textos los pone el dueño. Código visible, licencia propietaria |
| **Licencias de terceros** | Hecho | Inventario, avisos y pantalla «Acerca de»; ver `docs/LICENCIAS.md` |
| **macOS y Linux** | En curso | Compilan y arrancan en GitHub («probado en CI»); falta probar en un Mac de verdad |
| Rendimiento con una libreta grande | Sin medir | Probar con miles de páginas |
| Repaso de calidad pantalla por pantalla | En curso | Hecho en Reuniones; falta en el resto |

### Orden propuesto

1. **No perder datos:** copias de seguridad, restaurar una copia, papelera de libretas.
2. **Entrar y salir:** importar Markdown y Notion (el Folio anterior ya entra); exportar a Markdown y PDF.
3. **Distribuir:** icono, instalador, actualizador, firma.
4. **Recibir a la gente:** primer arranque, avisos de fallo, web con descarga y novedades.
5. Repaso de calidad de las pantallas que no son Reuniones, y prueba con una libreta grande.

Quill queda fuera del acceso anticipado a propósito: es lo más vistoso, pero nadie puede adoptar una
aplicación de notas que no instala, no importa lo que ya tiene o puede perder lo que escribe.

### Decisiones del dueño (2026-12-10)

- El acceso anticipado es gratuito, quizá con lista de espera al principio.
- El código es visible (repositorio público) con licencia propietaria: el dueño conserva todos los derechos.
- A los usuarios de la app anterior se les ofrece una migración guiada.
- Quill no entra en el acceso anticipado; en el primer uso aparece como «Próximamente».
- macOS y Linux, desde el acceso anticipado.