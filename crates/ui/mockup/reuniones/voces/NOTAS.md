# Voces conocidas: notas de la maqueta

Maqueta de «Voces conocidas» (plan aprobado el 2026-12-16): Folio reconoce por la voz a las personas que ya
nombraste en otras reuniones, para acercarse a Teams, que pone el nombre de cada uno. Abre `index.html` en un
navegador. Funciona sin conexión: las fuentes van incluidas, y el CSS y los iconos salen de la maqueta aprobada de
Reuniones (`../index.html`). La barra lateral es la de la maqueta aprobada de la ventana (`../../ventana/`).

En el riel de la izquierda se cambia el tema, el acento y «Reducir movimiento», y «Reiniciar» deja la demo como al
principio. Las capturas `captura-*.png` están hechas a 2× con Playwright (Chromium).

## Lo que hay hoy en Folio y en la app antigua

- **Folio (Rust):** al detener, el audio del sistema se separa en «Hablante 1..N» (`crates/meeting/src/speakers.rs`).
  El micrófono es «Tú». Al pulsar un hablante sale «Renombrar «X»», con «Fusionar con» y los «Asistentes del evento»
  (`meeting_page.rs`). Quill puede proponer nombres («Quill sugiere», `quill/meeting.rs`). Se puede cambiar el
  hablante de una línea. No queda nada guardado entre reuniones.
- **App antigua (Flutter, `docs/referencia/reuniones.md`):** «Speaker N», «Renombrar hablante», «Fusionar hablante» y
  «Refinar hablantes con IA». Los perfiles de voz duraban solo lo que duraba una grabación. La app se describía como
  «sin biometría».
- **Decisión anterior:** en `docs/referencia/reuniones-motor.md` §4 pone «El propietario decidió: sin perfiles de voz
  persistentes entre reuniones». Este plan la cambia. Hay que actualizar ese documento y el plan cuando se apruebe.

## Pantallas

1. **Primera reunión (nadie conocido).** La página de la reunión recién detenida. Encima de la transcripción aparece
   la tarjeta **«Voces»**, con una fila por voz del audio del sistema. Cada fila lleva:
   - la etiqueta;
   - ▶ para oír unos 5 s de esa voz, sacados del audio de la reunión, con un anillo de avance y unas barras;
   - qué parte de la reunión habló;
   - los asistentes del evento a un clic (con el nombre de pila; el nombre completo sale al pasar el ratón) y «Otro…».

   Al pie va la casilla «Recordar las voces que nombre», **marcada por defecto**, con «Solo en esta libreta, cifradas»
   debajo, y «Pedir nombres a Quill».

   El menú de siempre (pulsar un hablante en la transcripción, en la cabecera o en una acción) gana la casilla
   «Recordar esta voz», que es la misma opción que la de la tarjeta.

   Al nombrar, el nombre cambia en toda la página, línea a línea, y sale un aviso con «Deshacer». Cuando todas las voces
   tienen nombre, la tarjeta se pliega sola a una línea con sus nombres.
2. **Una reunión después.** Hay cuatro estados de hablante:
   - **reconocida**: sale el nombre, como en Teams, con «Reconocida por la voz» en la tarjeta;
   - **por confirmar**: «¿Marta Gil?», con borde y sin relleno, y en la tarjeta «¿Es Marta Gil?» con «Sí / No» y
     el porqué;
   - **sin nombre**: «Hablante N», «Voz nueva», con los asistentes que quedan libres;
   - **Tú**: el micrófono, que no se reconoce.

   En las reconocidas, «⋯ › No es Ana» la devuelve a «Hablante N» y la tarjeta ofrece otros nombres.

   «Sí» y nombrar a mano añaden la muestra a la voz guardada. «No» y «No es…» no la tocan.

   El botón «Ver cómo llegan los nombres» repite la llegada: primero «Reconociendo voces conocidas…» y luego cada
   nombre entra con un fundido corto.
3. **En vivo y al detener.** En la ventana flotante el audio del sistema sigue siendo «Otros», con una línea que avisa
   de que los nombres llegan al detener. Al lado está el procesado con el paso nuevo, «Reconocer voces conocidas»,
   que dice quién se reconoció, cuántas quedan por confirmar y cuántas voces son nuevas.

   **No se reconoce en vivo** porque la separación de voces corre solo al terminar (bloques de 20 min); hacerlo en
   directo sería otra obra. No hay que descargar nada más: se usa la misma huella de voz que «Separar hablantes»
   (CAM++).
4. **Ajustes › Reuniones › Voces conocidas** va debajo de «Hablantes» y tiene:
   - tres interruptores: «Reconocer voces conocidas» (encendido por defecto, con su chip), «Ofrecer recordar una voz
     al nombrarla» y «Buscar primero entre los asistentes del evento»;
   - la lista de voces de la libreta abierta: nombre, «Aprendiendo» si aún hay pocas muestras, reuniones, minutos de
     voz, última vez oída, ▶ y un menú;
   - renombrar con doble clic o desde el menú;
   - «Fusionar»: aparecen casillas, eliges dos, decides qué nombre se queda, y se juntan las muestras;
   - olvidar una voz, con confirmación en la propia fila y «Deshacer»;
   - «Olvidar todas», con confirmación y sin deshacer;
   - debajo, el texto de privacidad.

   Apagar «Separar hablantes» atenúa toda la sección y explica por qué.
5. **Vacíos, bloqueos y apagados:**
   - libreta sin voces;
   - libreta bloqueada: la lista no se ve hasta desbloquearla;
   - reconocimiento apagado: una línea con «Activar»;
   - separación apagada: la fila se atenúa y dice por qué;
   - reunión en otra libreta: no conoce las voces de «Trabajo»;
   - audio ya borrado: ▶ apagado, aunque la voz se sigue reconociendo.

## Animaciones (todas respetan «Reducir movimiento»)

- **Llegada de los nombres:** cada etiqueta cambia con un fundido, subida y desenfoque de 400 ms y un halo de su
  color, una línea tras otra (45 ms entre líneas). La línea de la transcripción parpadea en el acento.
- **Confirmar o descartar:** la fila de la tarjeta se pliega (altura y opacidad) y vuelve a entrar con su nuevo estado.
- **La tarjeta:** se pliega y se despliega con la altura. Las filas entran escalonadas.
- **Lista de Ajustes:** al olvidar o fusionar, la fila se pliega; al deshacer o fusionar, la que queda vuelve a
  entrar. Las casillas de fusionar entran deslizándose. La confirmación de olvidar aparece con un fundido.
- **Menús:** entran y salen igual que en la maqueta de Reuniones. Escuchar: anillo de avance y barras.
- **Con «Reducir movimiento»:** solo quedan fundidos de 90 ms. Las barras y el anillo se quedan quietos y los nombres
  cambian de golpe.

## Decisiones para el dueño

1. **Dato biométrico y consentimiento (la más importante).** Una huella de voz que sirve para identificar a alguien es
   un dato biométrico (RGPD, art. 9). Guardar la de compañeros puede pedir su consentimiento explícito. La maqueta lo
   dice en Ajustes («recuerda solo a personas que estén de acuerdo»), pero no lo pide. Además, la app antigua se
   presentaba como «sin biometría» (riesgo «limitado» en la Ley de IA de la UE) y esto lo cambia. Opciones:
   - a) dejarlo como está: casilla marcada y un aviso;
   - b) **casilla sin marcar por defecto**;
   - c) un aviso de una sola vez la primera vez que se recuerda una voz.

   Conviene que lo revise quien lleve los textos legales.
2. **¿Encendido por defecto?** La maqueta propone el reconocimiento encendido y «Recordar esta voz» marcado. Si se
   elige 1b, el reconocimiento puede seguir encendido: sin voces guardadas no hace nada.
3. **Cuándo se pone el nombre solo.** Se propone ponerlo solo cuando la voz es muy parecida y no hay otra guardada
   cerca, y preguntar si se parece «un poco». En pantalla no se muestran porcentajes. Los umbrales se ajustarían con
   el banco de pruebas (`examples/diarbench.rs`), pero solo hay voz sintética: con voz real lo tiene que probar el
   dueño.
4. **Tu voz por el audio del sistema** (si hablas desde otro dispositivo de la llamada): no está en la maqueta. Se
   puede añadir después como una entrada «Tú» en la lista.
5. **Renombrar en Ajustes** cambia el nombre solo en las reuniones siguientes; las pasadas conservan el que tenían.
   ¿Ofrecer «Cambiarlo también en las N reuniones anteriores»?
6. **Copias de seguridad:** las huellas van dentro de la libreta y por tanto en sus copias (cifradas). No van en las
   exportaciones a Markdown, HTML ni PDF. ¿Correcto?
7. **«Escuchar» una voz en Ajustes** usa el audio de su última reunión mientras se conserve, sin guardar audio aparte
   (si se borró, el botón se apaga). La otra opción sería guardar un clip de unos segundos, que es peor para la
   privacidad.
8. **Quill y las voces:** cuando se aceptan los nombres que propone Quill («Quill sugiere»), ¿se recuerdan las voces
   según la misma casilla? La maqueta da por hecho que sí, pero no lo dibuja.
9. **El micrófono se llama «Tú»**, como en la app. El encargo decía «Yo»; se ha mantenido «Tú».

## Pendiente o fuera de la maqueta

- **Atajos:** sin atajos de teclado. **Ventana flotante plegada (píldora):** sin cambios, no se ha dibujado.
- **Recompilar el worker:** el motor necesitará el protocolo del worker para devolver las huellas por hablante
  (hoy solo devuelve etiquetas). Habrá que recompilarlo con `./x.ps1 worker`.
- **Lista de voces:** sin buscador. Con muchas voces (más de 30) habrá que añadirlo.
