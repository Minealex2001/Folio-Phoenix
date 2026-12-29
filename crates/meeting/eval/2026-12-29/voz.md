# «Solo mi voz» en «Oye Quill»: medidas (2026-12-29)

¿Basta la frase (menos de un segundo) para saber de quién es la voz? Código medido: `folio_meeting::wake` con `examples/voice.rs`, el mismo que usa la app.
**Solo voces sintéticas: ninguna persona lo ha probado.** Una persona cambia más de un día a otro que una voz sintética: lo real será peor.

**Conclusión: sirve como comodidad.** Al dueño casi nunca lo deja fuera; de cada 100 veces que lo dice otra persona, se abre entre 5 y 11, y no por azar: más o menos
una de cada doce voces ajenas pasa casi siempre. Una grabación del dueño también lo abre: no es seguridad.

## Cómo decide

- Huella CAM++ (`campplus-voxceleb`, 512 números, la de los hablantes de las reuniones) de la frase sola: desde 0,9 s antes de la «i» de «Quill» hasta 0,3 s después,
  sin el silencio de alrededor. Unos 25 ms de trabajo, y solo cuando se oye la frase.
- Aprender: 5 veces, y se compara con la media de las cinco. Parecido mínimo: **0,30**.
- **Con mucho ruido no se decide por la voz**: si la frase no llega a 5 veces el ruido de la sala (unos 14 dB), se abre como con cualquier voz. El dueño no se queda fuera.
  Tampoco se aprende con ese ruido.

## Cifras

Cinco frases limpias para aprender; el resto de las frases de esa voz son «dueño» y todas las de las demás voces del grupo, «otros». «EER»: donde se
equivoca lo mismo con uno que con otros. Solo cuentan las veces que se oyó la frase.

- **Ajuste:** 25 voces de Kokoro (27, menos 2 a las que no se oyó cinco veces).
- **Reservadas:** otras 26 de Kokoro (de 27), y 17 de otros dos motores, Supertonic-3 y Piper (de 20). El umbral se fijó con todas las tablas delante, aunque es el mismo que darían las de ajuste solas.

| | Ajuste: EER | dueño fuera | otros dentro | Reservadas, Kokoro: EER | dueño fuera | otros dentro | Reservadas, otros motores: EER | dueño fuera | otros dentro |
|---|---|---|---|---|---|---|---|---|---|
| Limpio | 2 % | 0 % | 9,3 % | 2 % | 0,5 % | 8,0 % | 2 % | 0 % | 10,6 % |
| Muy flojo (pico a −38 dBFS) | 3 % | 0,6 % | 6,9 % | 2 % | 0,6 % | 7,0 % | 2 % | 0 % | 10,2 % |
| Lejos (eco de sala simulado, y flojo) | 3 % | 1,2 % | 4,9 % | 2 % | 1,1 % | 4,7 % | 2 % | 0,8 % | 5,7 % |
| Otro micrófono (180–4.200 Hz) | 2 % | 0,6 % | 8,1 % | 2 % | 0,5 % | 7,0 % | 2 % | 0 % | 9,6 % |
| Voz un 6 % más aguda | 6 % | 5,6 % | 7,5 % | 5 % | 2,9 % | 6,8 % | 6 % | 3,3 % | 9,5 % |
| Voz un 6 % más grave | 3 % | 0,6 % | 7,9 % | 3 % | 0,5 % | 6,2 % | 9 % | **11,8 %** | 7,0 % |
| Ruido rosa, SNR 20 dB | 4 % | 0,9 % | 7,7 % | 2 % | 0 % | 6,6 % | 5 % | 2,6 % | 7,5 % |
| Ruido rosa, SNR 15 dB | 3 % | 1,2 % | 8,8 % | 3 % | 0 % | 5,7 % | 3 % | 1,7 % | 10,7 % |
| Ruido rosa, SNR 10 dB | 6 % | 3,8 % | **84,5 %** | 7 % | 2,9 % | **81,0 %** | 5 % | 0 % | **94,9 %** |
| Ruido rosa, SNR 5 dB | 11 % | 0 % | **95,7 %** | 10 % | 4,3 % | **95,3 %** | 6 % | 0 % | **98,6 %** |

- Con 10 dB o menos casi nunca decide la voz: por eso pasan los demás. Sin esa regla, a 10 dB el dueño se quedaría fuera hasta el 14,5 % de las veces.
- **Quién pasa** (limpio, reservadas): una mujer en el lugar de otra, 17–19 %; un hombre en el de otro, 12–15 %; un hombre en el de una mujer o al revés, 1–6 %. En
  una familia, los más parecidos (hermanos, madre e hija) pasarán más: sin medir.
- Una voz ronca o más grave (un resfriado) es lo que peor lleva. Tres voces de 68 se quedan fuera más del 10 % de las veces.
- Umbral 0,35: de los otros pasan entre 2 y 5 %, y el dueño con la voz algo más aguda se queda fuera entre el 5 y el 8 %. Se prefirió no dejarlo fuera.
- Aprender con 1, 3 o 5 frases da aquí casi lo mismo, porque una voz sintética apenas varía. Se quedan 5 pensando en personas.
- Con ruido, el detector oye la frase muchas menos veces a las voces de Kokoro y de Piper: por eso hay menos casos en esas filas.

## Un fallo que salió al medir

Con ruido, la primera medida daba un EER del 45 %. No era el modelo: sherpa-onnx cuenta los tiempos desde el último silencio largo sin decirlo, y con ruido delante el
trozo recortado no era el de la frase. Corregido en `Wake::spot`; arregla además lo que se dicta detrás de la frase, que tras un rato de ruido empezaba más de un segundo antes.

## Repetirlo

Voces, frases, ruido y tablas, en `examples/wake_voices.py` (arriba dice cómo):

```
python crates/meeting/examples/wake_voices.py make <modelos TTS> <carpeta> kokoro
python crates/meeting/examples/wake_voices.py spoil <carpeta>
cargo run --release -p folio-meeting --features diar-spike --example voice -- <modelos de Folio> <carpeta>/x
python crates/meeting/examples/wake_voices.py count <carpeta> 0.3 5
```
