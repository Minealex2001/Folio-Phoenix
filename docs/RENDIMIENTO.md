# Rendimiento con una libreta grande

Medido el 2026-12-25 con `crates/store/examples/big_bench.rs`, que hace una libreta inventada (árbol, tareas, código, una
página de 5.000 bloques) y cronometra lo que Folio le pide. Máquina: contenedor Linux de 4 núcleos, compilación de
desarrollo (más lenta que la que se instala). Son milisegundos; mediana de varias repeticiones.

```
cargo run -p folio-store --example big_bench -- --data <carpeta temporal> --pages 10000 --blocks 20
```

| | 10.000 páginas, 208.000 bloques (111 MB) | 50.000 páginas, 620.000 bloques (340 MB) | Límite |
|---|---|---|---|
| Abrir el archivo | 8 | 21 | 100 |
| Leer el árbol entero | 30 | 230 – 330 | 400 |
| Cargar una página normal | < 0,1 | < 0,1 | 5 |
| Cargar una página de 5.000 bloques | 6 | 4 | 50 |
| Enlaces hacia una página | < 0,1 | < 0,1 | 20 |
| Buscar una palabra | 1 – 4 | 1 – 9 | 50 |
| Buscar dos, la última a medio escribir y muy corta | 66 (antes, 1.660) | 261 | 300 |
| Páginas recientes de Inicio | 22 | 170 | 200 |
| Todas las tareas abiertas | 30 | 111 | 200 |
| El grafo entero (datos, sin colocar) | 10 | 102 | 200 |
| Guardar un cambio en la página de 5.000 bloques | 0,8 (el primero, 340) | 0,8 (el primero, 480) | 20 |
| Leer el archivo entero (comprobación semanal, en segundo plano) | 260 | 1.120 | — |
| Comprobar el índice de búsqueda (semanal, en segundo plano) | 400 | 1.400 | — |

Los límites son lo que se nota: por encima, hay que mirar por qué.

En la aplicación (Linux, pantalla simulada, 10.000 páginas): la libreta está abierta 48 ms después de pedirla y 218 ms
después de lanzar Folio; una copia de seguridad entera tarda 0,9 s, y rescatar la libreta dañada, 3,6 s.

## Lo que se arregló

- La búsqueda volvía a buscar por cada extracto que enseñaba, y recorría todos los bloques en cada tecla para mirar dentro
  de lienzos y bases de datos. Ahora los extractos salen en una pasada y esos bloques tienen su índice.
- Al escribir, una palabra de dos letras que no es la última («de», «la») se busca entera, no como comienzo de otras.

## Lo que crece con la libreta

El árbol, las páginas recientes, las tareas y el grafo se leen enteros: crecen en proporción a las páginas. A 50.000 siguen
por debajo de su límite; el primero que lo pasaría es el árbol.

## Sin medir

Windows y macOS, la memoria en reposo, el árbol con miles de páginas desplegadas y libretas cifradas de este tamaño.
