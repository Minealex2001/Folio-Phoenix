# Apariencia y personalización

Fuente: FEATURES.md §32 (l. 1609-1650), §33 (1651-1696), §46 (2172-2200), §47 (2201-2232). Código: `lib\app\app_settings.dart`, `folio_theme.dart`, `ui_tokens.dart`, `settings_page_section_personalization.dart`, `lib\theme_engine`, `lib\layout_engine`, `lib\visual_packs`, `lib\visual_editor`.

## A1. Tema (modo)

- **Qué hace**: elige el aspecto claro/oscuro.
- **Opciones y valores por defecto**: `FolioThemeMode`: Sistema (**defecto**) / Claro / Oscuro / OLED. OLED es modo de primer nivel (superficies en negro puro, conserva acento). El antiguo `oledThemeEnabled` se migra a OLED al cargar. Global; entra en el perfil de ajustes de la nube.
- **Dónde aparece**: Ajustes > Apariencia (segmentado), onboarding («Hazlo tuyo»), tarjeta rápida de búsqueda de ajustes.
- **Reglas y casos límite**: cambio con transición animada.
- **Dependencias**: modo del SO para «Sistema».
- **Fuente**: §32 l. 1611-1616.
- **En la reescritura**: «Tokens, tema claro/oscuro/OLED» F2 («contraste alto/OLED como modo de primer nivel»).

## A2. Color de acento

- **Opciones y valores por defecto**: `FolioAccentColorMode`: `followSystem` (**defecto**; color dinámico del SO; el segmento lleva el nombre de la plataforma), `folioDefault` («Folio»: paleta de marca explícita, no derivada de semilla), `custom` («Personalizado»: tile «Elegir color predefinido» con selector de muestras; `customAccentArgb`, defecto el color de marca). Global.
- **Dónde aparece**: Ajustes > Apariencia, onboarding.
- **Reglas y casos límite**: con OLED las superficies se fuerzan a negro y se conserva primary/secondary/tertiary.
- **Dependencias**: acento del sistema (`SystemTheme`; tolera fallos).
- **Fuente**: §32 l. 1617-1626.
- **En la reescritura**: «Color de acento» F2 («marca, personalizado; seguir al sistema si GPUI lo permite»). La paleta de la app antigua (cian neón) difiere de las maquetas nuevas (verde oliva).

## A3. Escala de interfaz y tipografía

- **Opciones y valores por defecto**: `uiScale` 0,85-1,60, defecto 1,0, pasos de 0,05, botón «Restablecer»; `uiScaleMode`: manual (**defecto**) o «Seguir escala de Windows» (solo Windows). Atajos `Ctrl+=`, `Ctrl+-`, `Ctrl+0` (cambian a manual). Fuente principal: Outfit. Tokens `FolioRadius`, `FolioSpace`, `FolioMotion`.
- **Dónde aparece**: Ajustes > Apariencia («Zoom de la interfaz»).
- **Reglas y casos límite**: el árbol de escala debe mantenerse estable al cruzar 1,0 (asertión de foco).
- **Dependencias**: Windows para seguir la escala del SO.
- **Fuente**: §32 l. 1631-1644.
- **En la reescritura**: «Escala de interfaz» F2.

## A4. Idioma

- **Opciones y valores por defecto**: «Usar idioma del sistema» (**defecto**), Español, Inglés, Portugués (Brasil), Catalán/Valenciano, Gallego, Euskera (`ca, en, es, eu, gl, pt`). Plantilla es (4.437 claves; en 4.440; resto 4.431). No hay selector de idioma en el onboarding. Global (`folio_locale_code`).
- **Dónde aparece**: Ajustes > Apariencia.
- **Reglas y casos límite**: **sin resolución personalizada: si el idioma del sistema no está soportado, Flutter toma el primer de la lista, el catalán**, no español ni inglés. La tarjeta rápida de búsqueda de ajustes solo ofrece sistema/es/en. Los nombres de atajos y el rótulo de versión de formato están escritos a mano en el código.
- **Dependencias**: ninguna.
- **Fuente**: no figura en FEATURES.md (§ «Localización incremental» l. 2554); código.
- **En la reescritura**: «Internacionalización (6 idiomas)» F3; formato por decidir.

## A5. Iconos de página y personalizados

- **Qué hace**: elegir un emoji o icono importado para una página o callout.
- **Opciones y valores por defecto**: selector con tres pestañas: «Recientes / Rápidos» (emojis predefinidos), «Importados» (SVG/PNG del usuario) y «Todos los emojis»; texto libre/emoji único; opción «Quitar». Ajustes > Apariencia > «Iconos personalizados»: importar por nombre y fuente (pegar o «Desde portapapeles»), explorador Iconify (búsqueda con debounce, colecciones Lucide, Tabler, Material Design, Phosphor, Remix, Carbon, Iconoir, Fluent UI, Solar o todas; rejilla, «Cargar más»), biblioteca con «Copiar token» (`custom_icon:{uuid}`) y borrar. Los iconos se sincronizan con el perfil de la nube.
- **Dónde aparece**: menú ⋯ de la página («Icono de el folio»), callout, Ajustes.
- **Reglas y casos límite**: Iconify necesita internet solo para buscar/descargar; con atribución visible. Las integraciones tienen catálogos de iconos propios (`integrationCustomIconsByApp`).
- **Dependencias**: API pública de Iconify.
- **Fuente**: §33.
- **En la reescritura**: «Iconos de página y emojis» F3; «Iconos personalizados e Iconify» F2.

## A6. Ajustes de espacio de trabajo y editor (apariencia)

- **Opciones y valores por defecto**: «Ancho del contenido» 840-1400 (1080); «Enter crea un bloque nuevo» (true); «Mostrar panel al acercar al borde» (`workspaceSidebarAutoReveal`, false); «Abrir en inicio» (false); «Reproductor Now Playing completo» (false). Ancho del sidebar 300-480 (320); sidebar plegado (false); sección «Recientes» visible (true) y plegada (true).
- **Dónde aparece**: Ajustes > Apariencia > Editor / Espacio de trabajo.
- **Fuente**: código.
- **En la reescritura**: no figura en el plan como lista; ver `ajustes.md`.

## A7. Personalización avanzada: motores, paquetes visuales, editor visual

- **Qué hace**: «Personalización (beta)» en Ajustes agrupa: motor de paneles (bloquear panel lateral, ancho actual, «Restablecer layout de paneles»); motor de tema (sliders «Redondez de esquinas» 0-2, «Densidad de espaciado» 0,6-1,6, «Velocidad de movimiento» 0,4-2,5, «Opacidad de superficies» 0,5-1; «Restablecer tema»); plantillas de dashboard (6); **11 paquetes visuales** (cozy, cyberpunk, glass, macos, material3 (pack activo en `visualPackId`; pack por defecto no documentado), minealex_games, minimal, notion, obsidian, paper, retro) con importación/exportación `.foliopack` o JSON (`VisualPackInstaller`, `VisualPackExport`); editor visual en vivo (botón «Editar inicio (beta)»: selección de paneles y widgets e inspector de tamaño/posición, radio, color y opacidad).
- **Dónde aparece**: Ajustes > Personalización (beta); botón de la barra superior (solo escritorio ≥900 px).
- **Reglas y casos límite**: los cuatro motores están cableados en la app (no son código muerto). La configuración de motores va a `ConfigStore`, no a `AppSettings`.
- **Dependencias**: ninguna.
- **Fuente**: §46-§47.
- **En la reescritura**: «Paquetes visuales» F6; «Editor visual en vivo y motor de layout» se decide más adelante (plan); decisión abierta §7.
