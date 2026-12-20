# Instalador propio (maqueta `index.html`, 2026-12-20, pendiente de validar)

Pedido por el dueño el 2026-12-20: en Windows, dejar Inno Setup y hacer un instalador con la interfaz de Folio; en macOS,
**nada de instalador propio**, solo personalizar lo que ya es de macOS (el DMG) más un aviso dentro de Folio. Linux sigue
con el AppImage.

La maqueta es un solo fichero, sin red. Arriba, controles de la maqueta: sistema, pantalla, tema, edición (Folio o
Nightly) y «Reducir movimiento».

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

## Linux

Sin cambios: el AppImage. (Se podría ofrecer «Añadir al menú de aplicaciones» en el primer arranque; no está pedido.)
