# Accesibilidad en Folio Phoenix

Estado: propuesta. Este documento no implementa accesibilidad; define qué hay que auditar, en qué orden y con qué criterios de aceptación antes de la beta.

## Por qué ahora

Folio Phoenix usa GPUI. El plan de migración ya señala como riesgo que GPUI no ofrece accesibilidad oficial completa. Si la accesibilidad se deja para el final, el editor por bloques, los menús flotantes, el Kanban, el calendario y Quill pueden quedar difíciles de corregir sin rehacer componentes.

La accesibilidad debe tratarse como parte del sistema de diseño (`crates/ui`) y del modelo de interacción, no como pulido visual.

## Principios

1. **Todo lo que se puede hacer con ratón debe poder hacerse con teclado.**
2. **El foco siempre debe ser visible** y moverse en un orden predecible.
3. **Ningún significado debe depender solo del color, el icono o la posición.**
4. **Las animaciones deben respetar reducir movimiento** del sistema operativo y un ajuste propio de Folio.
5. **El lector de pantalla debe recibir nombre, rol, estado y valor** de cada control interactivo.
6. **Los errores deben explicarse en texto**, no solo con borde rojo o icono.
7. **La escala de texto y el zoom no deben romper el editor** ni ocultar acciones.

## Auditoría inicial

Crear una matriz por superficie y sistema operativo:

| Superficie | Teclado | Foco visible | Lector de pantalla | Contraste | Movimiento reducido | Zoom/escala |
|---|---:|---:|---:|---:|---:|---:|
| Onboarding y desbloqueo de libreta | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| Barra lateral y navegación | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| Editor de bloques | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| Menú `/`, menciones `@` y comandos | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| Tareas y Kanban | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| Calendario | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| Reuniones y transcripción | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| Grafo | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| Quill y proveedores IA | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| Ajustes, copias y restauración | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |
| Diálogos, menús, toasts y hojas | ☐ | ☐ | ☐ | ☐ | ☐ | ☐ |

Sistemas a probar:

- Windows 11: Narrator, teclado, contraste alto, escala 125 %, 150 % y 200 %.
- macOS: VoiceOver, navegación completa por teclado, reducir movimiento y transparencia.
- Linux: Orca cuando sea viable, teclado y escala del compositor.

## Trabajo por capas

### 1. Sistema de diseño (`crates/ui`)

- Definir tokens de foco visibles en tema claro, oscuro y contraste alto.
- Cada componente interactivo debe declarar: nombre accesible, rol, estado, valor cuando aplique y atajo si existe.
- Botones de solo icono: etiqueta obligatoria y tooltip que no sea la única fuente del nombre.
- Estados deshabilitado, seleccionado, expandido, marcado y error deben exponerse semánticamente.
- Tamaño mínimo de objetivo interactivo y separación suficiente.
- Revisar contraste de texto, iconos, bordes de foco, placeholders y texto atenuado.

### 2. Navegación y foco

- Orden de tabulación lógico por pantalla.
- Atajos para saltar a barra lateral, editor, búsqueda, tareas, calendario y Quill.
- Al abrir un diálogo, el foco entra en él; al cerrarlo, vuelve al control que lo abrió.
- Menús y popups: flechas, `Enter`, `Esc`, `Home`, `End` y búsqueda por tecleo cuando aplique.
- Ninguna trampa de foco fuera de diálogos modales reales.
- Indicador de foco que no desaparezca al usar teclado.

### 3. Editor de bloques

Este es el punto más delicado.

- Navegación por bloques con teclado sin perder el cursor de texto.
- Anunciar tipo de bloque, nivel de encabezado, estado de tarea, enlace, mención y bloque plegado/desplegado.
- Menú `/` y menciones `@` completamente operables con flechas y lector de pantalla.
- Arrastrar bloques debe tener alternativa: mover arriba/abajo, indentar/desindentar y mover a otra página con comandos.
- Tablas, Kanban, canvas y grafo necesitan vista alternativa lineal o lista accesible.
- Imágenes y adjuntos: texto alternativo editable y nombre de archivo accesible.
- Fórmulas y código: lectura comprensible y copia en texto plano.

### 4. Movimiento, color y escala

- Respetar `prefers-reduced-motion` equivalente del sistema y ajuste manual en Folio.
- Evitar animaciones que desplacen el foco o cambien el orden visual mientras se navega.
- No usar solo color para estado de tarea, prioridad, error, sincronización o proveedor IA.
- Probar tema claro, oscuro, contraste alto y escala de texto del sistema.
- El editor debe seguir usable con ventana estrecha y zoom alto.

### 5. Lector de pantalla y APIs de plataforma

Investigar y documentar qué ofrece GPUI en cada plataforma y qué falta:

- Windows: UI Automation.
- macOS: NSAccessibility / VoiceOver.
- Linux: AT-SPI.

Si GPUI no expone árbol accesible suficiente, decidir entre:

- Contribuir o parchear GPUI.
- Añadir una capa propia de semántica en `folio-ui`.
- Usar `accesskit` u otra biblioteca si encaja con GPUI y el rendimiento.
- Limitar la promesa pública hasta tener soporte real.

No anunciar “accesible” en la web hasta verificarlo con lectores de pantalla reales.

## Criterios de aceptación para beta

- Se puede crear, editar, buscar y borrar una página solo con teclado.
- Se puede completar onboarding y desbloquear una libreta solo con teclado.
- Narrator y VoiceOver anuncian correctamente navegación, botones, diálogos y editor básico.
- El foco es visible en todas las superficies principales.
- Reducir movimiento desactiva animaciones no esenciales.
- Contraste de texto principal y controles cumple WCAG 2.2 AA en tema claro y oscuro.
- Ninguna acción crítica depende solo de arrastrar y soltar.
- Errores de copia/restauración, proveedor IA y sincronización se anuncian en texto.
- Hay una página de ajustes de accesibilidad con: reducir movimiento, escala de interfaz, foco reforzado y atajos.

## Orden sugerido

1. Auditoría de teclado y foco en navegación, diálogos y ajustes.
2. Semántica de componentes base en `folio-ui`.
3. Editor: navegación por bloques y menús `/`/`@`.
4. Kanban, calendario, grafo y canvas con alternativas lineales.
5. Lector de pantalla por plataforma y decisión sobre GPUI/AccessKit.
6. Contraste, escala, movimiento reducido y pruebas con usuarios.

## Fuera de alcance de esta propuesta

- Implementar la capa accesible completa.
- Prometer conformidad WCAG antes de auditar.
- Rehacer el editor solo por accesibilidad sin medir antes dónde falla.

La meta no es marcar una casilla: es que Folio se pueda usar sin ratón, sin ver bien el color, con zoom alto o con lector de pantalla, sin perder la velocidad que busca el proyecto.
