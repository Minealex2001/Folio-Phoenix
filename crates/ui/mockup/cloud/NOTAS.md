# Folio Cloud en el escritorio: notas de la maqueta (2026-12-21, segunda versión)

Maqueta: `index.html` con `fonts.css` al lado. No usa la red y todos los datos son falsos (`yo@ejemplo.com`,
`ana@ejemplo.com`). Los códigos y las claves de recuperación se generan al azar en cada pasada. Para verla, abre la
carpeta con un servidor local (`python -m http.server`): con `file://` no cargan las fuentes. Sirve para validar el
diseño antes de construir nada (`docs/PLAN_FOLIO_CLOUD.md` § 8.1, fase C3).

**Por qué hay una segunda versión.** La primera no se parecía a la app: sacaba el aspecto de maquetas antiguas e
inventaba un diseño de Ajustes. Esta copia la app de verdad:

- **Capturas de referencia:** los PNG de `ref/` (`app-main`, `ajustes-*`, `dialogo-cifrar`…).
- **Medidas y colores, sacados del código:**
  - `tokens.rs` (colores del tema oscuro con el acento musgo, duraciones y curvas);
  - `settings_view.rs` (tarjeta de 980×700, lado de 240, filas de 36, subpáginas);
  - `primitives.rs`, `forms.rs`, `overlays.rs` y `surfaces.rs` (interruptor, selector segmentado, botones, campo con
    ojo, medidor, menú, popover, diálogo de 476);
  - `chrome.rs` (barra de estado, `render_status`) y `notebook_prefs.rs` (la marca «Solo esta libreta»);
  - `sec_dialogs.rs` y `recovery_ui.rs` (diálogos de contraseña y clave).
- **Textos:** los que ya existen salen tal cual de `crates/i18n/locales/es/`.

Arriba hay una tira propia de la maqueta (no es Folio) con:

- las nueve pantallas;
- **Equipo** (solo en «Recuperar»): Nuevo o Con sesión, los dos lados del mismo flujo;
- **Estado**: sincronizado, sincronizando, sin conexión, error o conflictos;
- **Passkey con PRF**: sí o no;
- «Reducir movimiento».

Las pistas con borde discontinuo («maqueta: …») tampoco son de Folio.

## Pantallas y dónde viven en la app

1. **Sin cuenta: Ajustes › Folio Cloud.**
   - Entrada nueva del menú de Ajustes, justo después de «Copias de seguridad».
   - Muestra la fila «Cuenta» (Sin sesión, «Entrar…», «Crear cuenta…») y la fila «Servidor», un selector segmentado
     Folio / Propio.
   - Con «Propio» aparece el campo de URL con «Probar».
   - Copia la página de Ajustes de `settings_view.rs`: sección con etiqueta, tarjeta con filas separadas por líneas finas.
2. **Crear cuenta.** Diálogo de cinco pasos, con el mismo aspecto que «Cifrar esta libreta» (`dialogo-cifrar.png`,
   `sec_dialogs.rs`): baldosa con icono, título con serifa, «Paso N de 5» abajo y el alto animado entre pasos.
   - **Correo.**
   - **Código de 6 cifras:** se puede pegar; «Reenviar» tiene cuenta atrás; `000000` da error.
   - **Passkey:** el diálogo del sistema está simulado; «Este equipo no tiene passkeys» salta este paso.
   - **Contraseña de cifrado:** obligatoria. Tiene ojo y medidor de cuatro segmentos, que son los de `forms.rs`, y el
     aviso «Folio no puede recuperar esta contraseña».
   - **Clave de recuperación:** la rejilla de `recovery_ui.rs` (8 grupos de 4), con «Guardar PDF», «Copiar» y la
     casilla «La he guardado».
     - «Seguir sin clave» abre el aviso serio «Volver y guardarla / Seguir sin clave», el mismo patrón que la
       recuperación de las libretas.
     - La línea sobre perder el acceso está aquí, encima de «Crear cuenta».
   - Al final, una barra de progreso y luego «Cuenta creada».
3. **Con cuenta: Ajustes › Folio Cloud con subpáginas** Cuenta / Dispositivos / Seguridad / Servidor. Es el mismo
   submenú que tiene Reuniones (`MeetingsPage`).
   - **Cuenta:** correo, plan, espacio y «Cerrar sesión», que avisa de que quita las claves de este equipo.
   - **Dispositivos:**
     - Passkeys y dispositivos con «Quitar»: pide confirmar y la fila se pliega. Este equipo lleva la marca «Este
       equipo» y no se puede quitar.
     - No hay «Añadir otro dispositivo» (decisión del dueño, 2026-12-21): un equipo nuevo se añade entrando con correo
       y passkey o con la contraseña de cifrado. El código entre equipos solo existe como recuperación (punto 4).
   - **Seguridad:**
     - Contraseña de cifrado «Cambiar…».
     - Clave de recuperación «Generar una nueva…», con el texto real «Creada el … Si generas otra, esta deja de valer.».
     - «Sincronizar con la libreta bloqueada», apagado.
   - **Servidor:** cuál es y su estado; no se cambia con la sesión abierta.
4. **Equipo nuevo: entrar.** El correo y luego la passkey (pantalla «Equipo nuevo»).
   - Con PRF, entra directamente.
   - Sin PRF (o si la passkey falla) sale «Abre tus claves». La contraseña de cifrado es el camino normal: un solo
     campo, con intentos que bajan (escribe «mal» para verlo).
   - Debajo, el enlace «¿No puedes entrar?» despliega las salidas de recuperación:
     - **clave de recuperación**, que se formatea sola en grupos y sustituye al campo de la contraseña;
     - **«Usar un equipo con sesión»**.
   - Después se abre «En Folio Cloud».
   - **Recuperar con un equipo con sesión** (pantalla «Recuperar»; la tira cambia entre los dos equipos). Lo empieza
     el equipo nuevo, que pide permiso:
     - **Equipo nuevo:** «Pide el código en tu otro equipo», «Esperando el código…» y el campo del código (4 + 8
       caracteres). Un código erróneo dice «Código incorrecto o caducado.».
     - **Equipo con sesión:** le llega un aviso con el aspecto de los avisos de Folio, «Un equipo nuevo quiere entrar ·
       Mostrar código». Es el `Toast` de `folio-ui` (380 de ancho, abajo a la derecha, encima de Quill; entra desde la
       derecha). «Mostrar código» abre un diálogo con el código y la cuenta atrás de 5:00, y la frase «Si no lo has
       pedido tú, cancela.». Cuando el equipo nuevo termina, el diálogo pasa a «Listo» y el equipo aparece en
       Dispositivos.
     - **Por qué solo es recuperación:** entrar con el correo y la passkey, o con la contraseña de cifrado, ya basta
       para un equipo nuevo, sin depender de tener otro a mano (el dueño, 2026-12-21). Queda para quien no puede
       abrir sus claves: ni la passkey las abre, ni recuerda la contraseña, ni tiene la clave.
5. **En Folio Cloud.** Un diálogo con las libretas de la cuenta.
   - Se llega desde el selector de libretas, con la entrada nueva «En Folio Cloud…» bajo «Nueva libreta» (es el menú
     de libretas de la barra lateral, con sus entradas reales), y también al terminar de entrar.
   - «Añadir» descarga con barra de progreso.
   - «Trabajo» tiene contraseña propia y la pide antes, o deja usar su clave de recuperación.
   - Al terminar, la libreta aparece en el selector.
6. **Por libreta: «Sincronizar esta libreta».** Lleva la marca real «Solo esta libreta» (`notebook_prefs::chip`) y está
   en Ajustes › Libreta y seguridad, que es donde viven las opciones por libreta, en una sección «Folio Cloud».
7. **Estado en la barra inferior:** a la izquierda, al lado de «Guardado» y como un elemento más de la barra de estado.
   Es el mismo patrón que el aviso de copias de seguridad (`backup_status_items`).
   - Tiene icono y texto para cada estado: Sincronizado, Sincronizando…, Sin conexión, Error al sincronizar y
     N conflictos.
   - Un clic abre un popover con el estado de cada libreta, «Sincronizar ahora» o «Reintentar», «Ajustes» y la lista de
     conflictos con «Ver».
8. **Conflicto en una página.**
   - Una tarjeta de aviso (Callout de `surfaces.rs`) dice «Este bloque se borró en el portátil.», con «Conservar» y
     «Borrar».
   - La variante editar contra editar es para la fecha de una tarea: «Aquí 23 dic / Portátil 27 dic».
   - Al resolver, la tarjeta se pliega y el contador baja; con el último conflicto el estado vuelve a «Sincronizado».
9. **Compartir (más adelante, baja fidelidad).** Se abre desde «Compartir…» en el menú «⋯» de la página. En el selector
   de libretas aparece desactivado, con la marca «Más adelante».
   - Muestra los miembros con su rol (Lector / Editor) y su huella corta.
   - Debajo, para invitar: el correo y «Copiar enlace».

**Movimiento.** Usa las duraciones y curvas de `tokens.rs`:

- **Diálogos y menús:** entran con un fundido y una subida de 6 px; salen más rápido, con ease-in.
- **Pasos del diálogo:** se deslizan y el alto se anima.
- **Ajustes:** la pastilla del menú se desliza a la entrada elegida.
- **Interruptor y botones:** el interruptor se mueve; los botones animan el paso del ratón y la pulsación.
- **Filas y tarjetas:** las filas se pliegan al quitarlas y las tarjetas de conflicto también.
- **Clave de recuperación:** los grupos entran escalonados.

Con «Reducir movimiento» (en la tira o en Ajustes › Apariencia) todo pasa a 90 ms y solo cambia la opacidad.

## Qué no se ha podido igualar

- **Diálogo de la passkey:** es un sustituto genérico con aspecto de Windows; el de verdad lo pone el sistema (o el
  navegador, en C3). En macOS y Linux será otro.
- **Ajustes:** solo General, Apariencia y Libreta y seguridad tienen contenido parecido al real; las demás categorías
  muestran un relleno.
- **Iconos nuevos** de Lucide que no están en `crates/ui/assets/icons`: `cloud-check` (Folio Cloud), `mail`,
  `smartphone`, `laptop` y `server`. El resto son los SVG del repositorio.
- **Texto:** el navegador no dibuja como GPUI (grosor y espaciado); las medidas son las del código.
- **Quill:** la mascota del botón está simplificada.

## Qué cambia respecto a la app antigua

Referencia: `docs/referencia/cloud-y-cuenta.md`. El servidor Spring, con correo y contraseña, no se migra.

- **Se conserva:**
  - Folio Cloud como capa opcional;
  - el servidor propio configurable;
  - la cuenta con correo verificado;
  - la lista de dispositivos;
  - al cerrar sesión, la libreta queda en el equipo;
  - el plan y el espacio en Ajustes.
- **Cambia:**
  - **Passkey en vez de contraseña de acceso.** La contraseña que queda es de **cifrado**, y es obligatoria.
  - **Clave de recuperación de la cuenta**, que es nueva: la antigua no cifraba de extremo a extremo.
  - **Sin QR y sin «añadir dispositivo»:** un equipo nuevo entra solo con la cuenta. El código entre equipos queda como
    recuperación. El correo ya no devuelve nada que abra los datos.
  - **Sincronización por libreta** en lugar de las copias en la nube como paquete: la lista «En Folio Cloud» y el
    estado por libreta sustituyen a las copias. Las copias en la nube del plan (§ 7.7) no están en esta maqueta.
  - **Ajustes:** una sola entrada con subpáginas, en lugar de las pestañas «Cuenta / Plan y sync / Estado».
  - **Estado:** va en la barra inferior, no en el punto de 10 px del pie de la barra lateral.
  - **Una sola cuenta**: la antigua permitía varias.
  - **Fuera de esta maqueta:** tinta, pagos, familia, privacidad (descargar mis datos, borrar cuenta), publicar y las
    copias en la nube.

## Decidido al empezar C3c (2026-12-22)

El dueño aceptó estas propuestas al decir «Empieza C3c»:

- Al terminar de crear la cuenta, Folio pregunta si sincroniza la libreta abierta.
- La passkey se recomienda y se puede saltar; entonces se entra con la contraseña de cifrado.
- «Cerrar sesión» deja las libretas en el equipo; solo dejan de sincronizarse.
- Contraseña equivocada: 10 intentos y luego 15 minutos de espera. Nunca se borra nada.
- Conflictos: se pregunta al borrar algo que otro editó y cuando dos personas ponen valores distintos (dos fechas). El
  texto se junta solo.
- Quien entra en una libreta compartida ve también lo escrito antes. Presencia, más adelante.

Cambia respecto a la maqueta, por cómo funciona por dentro:

- **La passkey es el último paso**, no el tercero: guarda una llave de la cuenta, y la cuenta no existe hasta tener contraseña.
- **El código del correo tiene 8 cifras**, no 6.

El resto queda como en la maqueta: icono `cloud-check`, «Cerrar sesión» en Cuenta y «Sincronizar esta libreta» en Libreta
y seguridad. Compartir se decide en C7.

## Tu cuenta y tus datos (2026-12-22, aprobada por el dueño)

Pantallas 9 a 13, para lo que falta de la C3d. Todo sale de Ajustes › Folio Cloud › Cuenta, sección nueva «Tus datos».

- **Cambiar el correo:** correo nuevo y contraseña de cifrado; código al correo nuevo; aviso al anterior.
- **Descargar mis datos:** una carpeta con un `.foliobackup` por libreta propia y un resumen de la cuenta. Las cifradas siguen
  cifradas. Las que otros comparten contigo no van.
- **Borrar la cuenta:** si compartes libretas, antes hay que pasar cada una (decidido por el dueño el 2026-12-22). Luego dice qué se
  pierde y qué se queda, avisa de las libretas que no están en este equipo y pide la contraseña. Durante 30 días se cancela entrando.
- **Pasar una libreta:** se elige a la persona y se escribe la contraseña. La misma ventana servirá en «Compartir».
- **Espacio:** la barra cambia de color al 80 %; lleno, lo dice la barra de estado y Ajustes. Los cambios se quedan en el equipo.
- **Primer uso** (`../onboarding/quill.html`): paso «Folio Cloud» después de «En tu equipo», con «Solo en este equipo» elegido. En
  «¿Qué quieres traer?», la primera opción es entrar en Folio Cloud, para quien estrena un segundo equipo.

## Ampliación de la C4: espacio, copias e historial (2026-12-23, aprobada por el dueño el mismo día)

Pantallas 15 a 18, hechas a partir de la app real (Ajustes › Copias de seguridad y el panel Historial). Tamaños, días y límites son ejemplos.

- **Qué ocupa (15).** «Ver qué ocupa» sale siempre en Ajustes › Folio Cloud › Cuenta, no solo al 80 %. Reparte el espacio en Páginas, Adjuntos,
  Audio de reuniones, Historial y Copias, y por libreta. Dentro de cada una: «Liberar» lo que ya no está en ninguna página, quitar el audio
  de la nube, vaciar el historial de la nube y ver las copias. Lo de los equipos no se toca.
- **Copias en la nube (16).** En Ajustes › Copias de seguridad, por libreta. Propuesta: una al día si hubo cambios. Cada copia dice hasta cuándo está
  protegida; mientras, no se puede borrar (ni nadie con la sesión robada). Restaurar crea siempre una libreta nueva.
- **Plan Gratis (17).** El interruptor sale apagado y lo dice. Sin precios ni botón de compra.
- **Historial (18).** El panel de siempre. Una versión hecha en otro equipo lleva una nube y el nombre del equipo; lo demás es igual.

Qué hacía la app antigua (`docs/referencia/`, K4): copias cifradas en la nube como un paquete incremental, incluidas en la cuenta gratuita (500 MiB),
con una lista para importarlas y borrarlas. El plan nuevo (9.2) deja las copias fuera de Gratis: es un cambio, por eso se pregunta.

Decidido por el dueño (2026-12-23): las copias se guardan en el propio servidor, no en otro sitio; la beta (plan Gratis, 1 GB) las tiene;
7 últimas por libreta y 14 días sin poder borrarse. Hecha en `crates/app/src/cloud/{copies,space_dialog}.rs` e `history_view.rs`.
