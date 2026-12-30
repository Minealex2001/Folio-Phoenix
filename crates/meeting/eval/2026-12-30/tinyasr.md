# TinyASR frente a Whisper: medidas (2026-12-30)

TinyASR es el modelo de voz que publicó Telegram (32 MB, Apache-2.0, Rust sin dependencias). ¿Sirve como modelo de Folio?

**Conclusión: sí para el texto en vivo y para los equipos sin tarjeta gráfica; no en lugar de Whisper Turbo.** Con tarjeta, Turbo acierta más, sobre todo con
términos en inglés dentro del español. Y TinyASR solo escribe español, inglés, italiano y portugués: en catalán, euskera y gallego sigue Whisper.

## Precisión

Errores por palabra (WER, %; menos es mejor), con el trabajador real de Folio y su corte de frases. Ryzen 7 9700X; Turbo en una RTX 5080. «Leído»: 25 frases
de FLEURS por idioma, voces reales, con el volumen igualado (hay grabaciones casi mudas que el corte de frases de Folio ni oye).

| Audio | TinyASR | Whisper Small | Whisper Turbo |
|---|---|---|---|
| Español leído | 3,3 | 5,1 | 2,3 |
| Inglés leído | 7,7 | 4,7 | 4,3 |
| Español con ruido | 10,0 | 14,4 | 15,9 |
| Inglés con ruido | 26,3 | — | 18,8 |
| Voz sintética, español | 5,4 | 4,1 | 2,8 |
| Voz sintética, inglés | 3,3 | 3,0 | 2,3 |
| Español con términos en inglés | 21,2 | 18,6 | 10,6 |
| Español rápido y seguido | 6,4 | — | 6,1 |

Son muestras cortas (de 113 a 571 palabras): una diferencia de un punto no dice nada. Sin reuniones reales, sin italiano ni portugués.

Sin decirle el idioma, acierta igual en español y en inglés.

## Lo que hubo que rodear

- **Corta el final de una frase de vez en cuando**, según dónde empiece el audio: con el mismo trozo, medio segundo de silencio delante lo cortaba y uno
  entero no. Cada frase definitiva se escribe dos veces, con silencio alrededor y sin él, y si a una le faltan tres palabras o más vale la otra. En español leído: de
  6,0 a 3,3. Los dos casos con los que se vio están en estas mismas grabaciones.
- No se usa su modo de sesión continua: guarda en memoria todo lo que oye y puede perder las primeras palabras (dkaraush/tinyasr#30 y #127).
- Con ruido se pierden frases en los tres modelos: es el corte de frases de Folio (`vad.rs`, por volumen), no el modelo. Sin arreglar.
