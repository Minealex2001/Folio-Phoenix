#!/usr/bin/env bash
# The meeting worker end to end on Linux (CPU build), speakers on, with synthetic voices only (Piper TTS,
# https://github.com/OHF-Voice/piper1-gpl; voices from huggingface.co/rhasspy/piper-voices). Guards against
# the libstdc++ ABI clash that made whisper_tokenize abort with `free(): invalid pointer` after a few dozen
# lines (crates/meeting-worker/Cargo.toml).
#
#   FOLIO_TEST_MODEL=<ggml model> FOLIO_TEST_SPEAKERS=<folder with the two sherpa .onnx>
#   [FOLIO_TEST_C1=<community-1 folder>] tools/linux/worker-e2e.sh <work dir>
#
# Needs python3, ffmpeg and network for pip and the voices the first time. Builds with the target dir in
# CARGO_TARGET_DIR (default target/worker).
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
W=$(mkdir -p "$1" && cd "$1" && pwd)
: "${FOLIO_TEST_MODEL:?}" "${FOLIO_TEST_SPEAKERS:?}"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$ROOT/target/worker}
[ -x "$W/tts/bin/piper" ] || { python3 -m venv "$W/tts" && "$W/tts/bin/pip" install -q piper-tts; }
V="$W/voices"; mkdir -p "$V"
HF=https://huggingface.co/rhasspy/piper-voices/resolve/main
for v in en/en_US/lessac/medium/en_US-lessac-medium en/en_GB/alan/medium/en_GB-alan-medium es/es_ES/davefx/medium/es_ES-davefx-medium \
         es/es_ES/sharvard/medium/es_ES-sharvard-medium es/es_MX/claude/high/es_MX-claude-high es/es_MX/ald/medium/es_MX-ald-medium; do
    n=$(basename "$v")
    [ -s "$V/$n.onnx" ] || { curl -sSfL -o "$V/$n.onnx" "$HF/$v.onnx" && curl -sSfL -o "$V/$n.onnx.json" "$HF/$v.onnx.json"; }
done
# A three-voice English call (4.5 min, 60 lines): the old build died here around line 45.
[ -s "$W/call-en.wav" ] || "$W/tts/bin/python" -I "$ROOT/tools/linux/tts_call.py" "$W/tts/bin/piper" "$V" "$W/call-en.wav"
# The clip pool speakers_on_synthetic_calls mixes into calls (four Spanish voices, 30 sentences + 10 interjections).
if [ ! -d "$W/pool/laura" ]; then
    S=("Buenos días a todos, vamos a empezar la reunión de planificación." "El objetivo de hoy es revisar el calendario del proyecto."
       "La semana pasada terminamos la primera versión del editor." "Todavía quedan algunos fallos en la sincronización de las notas."
       "Creo que deberíamos priorizar las pruebas antes de la entrega." "El equipo de diseño ha preparado una propuesta nueva para la portada."
       "Me preocupa que el plazo sea demasiado corto para todo esto." "Podemos dividir el trabajo en tres partes más pequeñas."
       "La base de datos necesita una migración antes de fin de mes." "He hablado con el cliente y está contento con el avance."
       "Sería útil tener un informe semanal con las métricas principales." "No estoy seguro de que la estimación sea realista."
       "Propongo que revisemos el presupuesto en la próxima reunión." "La documentación técnica está casi terminada."
       "Hay que decidir qué funciones entran en la versión beta." "Las pruebas de rendimiento muestran una mejora clara."
       "El servidor de pruebas se cayó ayer por la tarde durante una hora." "Vamos a necesitar más tiempo para la parte de seguridad."
       "Me parece bien, pero hay que avisar al resto del equipo." "Los usuarios piden sobre todo un modo oscuro mejor."
       "La traducción al inglés estará lista la semana que viene." "Tenemos que cerrar los detalles del contrato antes del viernes."
       "El nuevo diseño de la barra lateral funciona muy bien." "Hemos reducido el tiempo de arranque casi a la mitad."
       "Quedan dos tareas bloqueadas por falta de información." "Podemos hacer una demostración interna el jueves por la mañana."
       "La copia de seguridad automática ya funciona en todos los sistemas." "Habría que revisar los permisos de las carpetas compartidas."
       "Mañana envío un resumen con las decisiones de hoy." "Gracias a todos, nos vemos en la próxima reunión."
       "Sí." "Vale." "Claro." "Exacto." "Ajá." "Perfecto." "Bueno." "Ya." "De acuerdo." "Eso es.")
    gen() { mkdir -p "$W/pool/$1"; local k=0; for t in "${S[@]}"; do
        printf '%s' "$t" | "$W/tts/bin/piper" -m "$V/$2.onnx" ${3:+--speaker $3} -f "$(printf '%s/pool/%s/%03d.wav' "$W" "$1" $k)" > /dev/null 2>&1
        k=$((k + 1)); done; }
    gen pablo es_ES-davefx-medium ""; gen helena es_ES-sharvard-medium 1; gen zira es_MX-claude-high ""; gen laura es_MX-ald-medium ""
fi
cd "$ROOT"
T=(cargo test --release --manifest-path crates/meeting-worker/Cargo.toml --no-default-features --test real_worker -- speakers_on_synthetic_calls --nocapture --test-threads 1)
# 1) the English call, whole, through the worker (it must reach `finished`)
FOLIO_TEST_DIAR_POOL="$W/pool" FOLIO_TEST_DIAR_REAL="$W/call-en.wav" "${T[@]}"
# 2) a mixed two-voice call with its reference (labels checked)
FOLIO_TEST_DIAR_POOL="$W/pool" FOLIO_TEST_DIAR_CASES=${FOLIO_TEST_DIAR_CASES:-2:90} "${T[@]}"
