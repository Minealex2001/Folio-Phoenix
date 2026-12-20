# Instalador propio (maqueta `index.html`, 2026-12-20, pendiente de validar)

Pedido por el dueño el 2026-12-20: en Windows, dejar Inno Setup y hacer un instalador con la interfaz de Folio; en macOS,
**nada de instalador propio**, solo personalizar lo que ya es de macOS (el DMG) más un aviso dentro de Folio. Linux sigue
con el AppImage.

La maqueta es un solo fichero, sin red. Arriba, controles de la maqueta: sistema, pantalla, tema, edición (Folio o
Nightly) y «Reducir movimiento».

## Idiomas (dueño, 2026-12-20)

Todo el instalador, en español e inglés, en los tres sistemas, como Folio (rama `claude/jolly-curie-h3qnhv`,
`folio-i18n` con Fluent).

- **Idioma de partida:** el del sistema; inglés si no es español (`Lang::from_code`, el mismo criterio que Folio).
- **Windows:** selector de idioma en la barra del instalador; al cambiarlo, Quill lo comenta. Los textos salen de
  `folio-i18n` (un área nueva, `installer.ftl`, en `es` y `en`). Al terminar una instalación nueva, el idioma elegido
  se deja como idioma inicial de Folio (`settings.json`, `language`) si Folio aún no tenía uno, para que el primer uso
  empiece en ese idioma. Al actualizar o desinstalar, el instalador usa el idioma que ya tiene Folio. Los detalles
  técnicos de un error van en inglés, como el registro.
- **macOS:** el fondo del DMG es una sola imagen para todos (Finder no cambia el fondo por idioma), así que lleva la
  frase en los dos idiomas. El nombre de la carpeta Aplicaciones y la ventana de copia los traduce macOS.
  «Mover a Aplicaciones» va en el idioma de Folio. `Info.plist` declara `es` y `en` (`CFBundleLocalizations`).
- **Linux:** el `.desktop` lleva `Name`/`Comment` en inglés y `Comment[es]` en español, y la ficha de
  `folio.metainfo.xml` igual. «Añadir a las aplicaciones» va en el idioma de Folio.

## Windows: `folio-setup`

Un ejecutable con GPUI y `folio-ui`, con lo que se instala comprimido dentro. El mismo programa instala, actualiza y
desinstala.

- **Pantallas:** Bienvenida (un clic: «Instalar»; «Opciones» y la licencia en una hoja) · Bienvenida si ya está
  instalado («Actualizar», 0.1.0 → 0.2.0) · Opciones (carpeta, menú Inicio, escritorio, abrir al terminar) · Folio está
  abierto · Instalando (por bytes, con pasos) · Listo · Error (el porqué en una frase, «Reintentar», detalles plegados) ·
  Desinstalar · Desinstalando · Desinstalado.
- **Ventana:** 780×480, sin marco del sistema, barra propia. El paisaje de Inicio ocupa toda la ventana y las pantallas
  van en una tarjeta a la derecha, como en el primer uso. El sol sube con el progreso. Sigue el tema del sistema. Con
  «Reducir movimiento», sin desplazamientos ni brillo en la barra.
- **Quill de guía** (dueño, 2026-12-20: «como en el onboarding»): la misma mascota y los mismos gestos que
  `onboarding/quill.html`, de pie en la colina, con un bocadillo en cada paso. Frases escritas, ningún modelo en marcha.
  Duerme al abrir y se despierta saludando; comenta los interruptores de Opciones; escribe con la pluma mientras copia,
  busca con la lupa mientras instala los motores; «oops» si Folio está abierto o si falla; salta de contento al terminar
  y dice que sigue dentro para crear la primera libreta (el primer uso empieza donde acaba el instalador). Al desinstalar
  recuerda que las libretas se quedan y se duerme al final.
- **Hace lo mismo que `tools/windows/folio.iss`:** para el usuario y sin administrador
  (`%LOCALAPPDATA%\Programs\Folio`), menú Inicio y escritorio opcional, entrada en Aplicaciones de Windows
  (`HKCU\…\Uninstall`), cerrar Folio antes de copiar (por la instancia única; si está grabando una reunión, espera), al
  desinstalar quitar la asociación `.foliobackup` y el arranque solo si apuntan a esta instalación, y nunca tocar las
  libretas. Folio y Folio Nightly se instalan uno al lado del otro.
- **Actualizador:** modo silencioso sin ventana (sustituye a `/VERYSILENT … /FOLIORELAUNCH=1` en
  `crates/update/src/apply.rs`). `InstallKind` deja de buscar `unins000.exe`.
- **Paso desde Inno Setup:** si encuentra una instalación de Inno, la retira (ficheros, `unins000.exe`, clave `_is1`) y
  conserva los datos.
- **Nada a medias:** cancelar o fallar deshace lo copiado.
- **Riesgos:** sin firma, SmartScreen y los antivirus miran peor un autoextraíble propio que uno de Inno (`docs/FIRMA.md`);
  el desinstalador tiene que borrarse a sí mismo; la CI (`release.yml`) cambia su comprobación de instalar, arrancar y
  desinstalar a la del nuevo programa.

## macOS: DMG con diseño y «Mover a Aplicaciones»

- **DMG:** la ventana es de Finder. Se diseñan el fondo (imagen fija a 1× y 2×, no sigue el tema y no tiene enlaces), la
  posición y el tamaño de los iconos, el tamaño de la ventana y el icono del disco. Fondo: el paisaje de noche con la
  flecha discontinua. `LICENSE` y `THIRD-PARTY-NOTICES.md`, fuera de la vista (ya van dentro de `Folio.app`).
- **Dentro de Folio, en el primer arranque:** si se abre desde el DMG (`/Volumes/…`), desde Descargas o trasladado por
  macOS (App Translocation), ofrece «Mover a Aplicaciones». Copia con el mismo cambio atómico del actualizador, vuelve a
  abrirse desde Aplicaciones y expulsa el disco. Si ya hay uno más antiguo: «Sustituir y abrir»; si el de Aplicaciones
  es más nuevo: «Abrir el de Aplicaciones». «Ahora no» se recuerda por versión y avisa de que desde ahí no se actualiza
  solo; Ajustes › Actualizaciones lo vuelve a ofrecer.
- Todo esto, «solo compila» hasta que el dueño lo pruebe en su Mac.

## macOS y Linux con Quill (dueño, 2026-12-20: «falta Quill, falta esa ayuda»)

Windows queda aprobado. macOS y Linux pasan a tener la misma presencia de Quill:

- **DMG:** Quill dibujado en la colina, quieto (el fondo es una imagen), con su bocadillo en los dos idiomas: «Arrastra
  Folio a Aplicaciones y nos vemos dentro». Los iconos suben para dejarle sitio.
- **Primer arranque de Folio fuera de su sitio** (macOS desde el DMG o Descargas; Linux, AppImage suelto): la misma
  escena que el instalador de Windows (paisaje a toda la ventana, Quill en la colina con bocadillos y gestos, tarjeta a
  la derecha, selector de idioma en la barra). Quill duerme y se despierta, escribe mientras se mueve o se añade al
  menú, sube el sol, salta al terminar y «Empezar» lleva al primer uso. «Ahora no»: gesto de «uy» y aviso de que se lo
  recordará en Ajustes. Pantallas: macOS Mover · Ya hay uno · Moviendo · Listo · Ahora no; Linux Añadir · Añadiendo ·
  Añadido · Ahora no.

## Linux: AppImage y «Añadir a las aplicaciones»

El AppImage no tiene instalador. Propuesta (2026-12-20, para que Linux tenga su parte en los dos idiomas): en el primer
arranque desde un AppImage suelto, Folio ofrece guardarse en `~/Applications` y aparecer en el menú (`.desktop`, icono
y tipo `.foliobackup`, que ya registra hoy al arrancar). «Ahora no» se recuerda por versión y Ajustes › Actualizaciones
lo vuelve a ofrecer. «Solo compila» hasta probarlo en un escritorio real.
