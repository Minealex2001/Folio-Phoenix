"""Synthetic voices for the diarization bench (examples/diarbench.rs, docs/INVESTIGACION_DIARIZACION.md).

Renders every sentence and interjection below with one Piper voice into `<out>/<name>/sNNN.wav` and
`iNNN.wav`. Needs `pip install piper-tts` (PyPI, official) in a virtual environment and the voice's
`.onnx` + `.onnx.json` (official Piper voices, e.g. the `vits-piper-*` archives of k2-fsa/sherpa-onnx's
`tts-models` release). Text only: no recording of anyone is involved.

    python diar_voices.py <model.onnx> <es|en> <out_dir> <name>[:<speaker id>] ...
"""

import random
import sys
import wave

from piper_tts import PiperVoice, SynthesisConfig

ES = [
    "Buenos días a todos, vamos a empezar con el repaso de la semana.",
    "El informe de ventas ya está listo, lo subí ayer por la tarde.",
    "Creo que deberíamos revisar el presupuesto antes de comprometernos con fechas.",
    "¿Alguien ha podido hablar con el proveedor sobre los retrasos?",
    "La migración de la base de datos terminó sin errores, pero tardó más de lo previsto.",
    "Me parece bien, aunque tengo dudas sobre el plazo de entrega.",
    "Si os parece, lo dejamos para la próxima reunión y avanzamos con lo urgente.",
    "El cliente pidió una demostración para el jueves a las diez.",
    "Tenemos tres incidencias abiertas en producción y dos son de prioridad alta.",
    "No estoy seguro de que el equipo pueda asumir más trabajo este mes.",
    "Lo importante es que la primera versión funcione bien, luego ya mejoraremos el diseño.",
    "He preparado una propuesta con dos alternativas, os la comparto ahora.",
    "La primera opción es más barata, pero la segunda escala mucho mejor.",
    "¿Podemos repasar los números del trimestre pasado?",
    "En marketing quieren lanzar la campaña a mediados del mes que viene.",
    "Hay que actualizar la documentación antes de entregar el proyecto.",
    "Yo me encargo de escribir el resumen y enviarlo esta tarde.",
    "El servidor de pruebas se cayó otra vez anoche, habrá que mirarlo.",
    "Estuve revisando los comentarios de los usuarios y la mayoría son positivos.",
    "La parte de los pagos sigue dando problemas con algunas tarjetas.",
    "Propongo que hagamos una revisión de código entre todos el viernes.",
    "Recordad que la semana que viene hay festivo y la oficina estará cerrada.",
    "Necesitamos a alguien que coordine con el equipo de diseño.",
    "No he tenido tiempo de mirarlo todavía, lo hago mañana a primera hora.",
    "Las cifras de este mes son mejores de lo que esperábamos.",
    "Antes de decidir, me gustaría escuchar la opinión de todos.",
    "El contrato se renueva en marzo y conviene negociar las condiciones con tiempo.",
    "Hemos reducido el tiempo de carga de la aplicación casi a la mitad.",
    "Hay una petición nueva del departamento legal sobre la privacidad de los datos.",
    "Yo lo veo factible si contamos con una persona más en el equipo.",
    "El problema es que las pruebas automáticas tardan demasiado en terminar.",
    "Podríamos dividir la tarea en partes más pequeñas y repartirla.",
    "La reunión con la dirección se ha movido al martes por la mañana.",
    "¿Quién se encarga de preparar la presentación para el cliente?",
    "Me preocupa que no tengamos un plan de contingencia si algo falla.",
    "El nuevo empleado empieza el lunes, hay que prepararle el equipo.",
    "Según los datos, la mayoría de los usuarios entra desde el móvil.",
    "Deberíamos priorizar los errores que afectan a más gente.",
    "Ya he hablado con contabilidad y aprueban el gasto.",
    "Os mando el enlace al documento compartido para que añadáis vuestras notas.",
    "La última versión corrige el fallo de sincronización que vimos la semana pasada.",
    "Tenemos que decidir hoy si seguimos con este proveedor o buscamos otro.",
    "Yo votaría por esperar un poco más hasta tener datos más claros.",
    "El equipo de soporte recibió muchas consultas sobre la nueva función.",
    "Vale, entonces quedamos así y lo revisamos dentro de dos semanas.",
]
ES_SHORT = ["Sí.", "Vale.", "Claro.", "Exacto.", "Ajá.", "Bueno.", "Perfecto.", "De acuerdo.", "No.", "Ya.", "Gracias.", "Correcto."]

EN = [
    "Good morning everyone, let's start with a quick review of the week.",
    "The sales report is ready, I uploaded it yesterday afternoon.",
    "I think we should check the budget before we commit to any dates.",
    "Has anyone managed to talk to the supplier about the delays?",
    "The database migration finished without errors, but it took longer than planned.",
    "That sounds fine to me, although I have doubts about the deadline.",
    "If you agree, let's leave that for the next meeting and move on.",
    "The client asked for a demo on Thursday at ten.",
    "We have three open incidents in production and two of them are high priority.",
    "I'm not sure the team can take on more work this month.",
    "What matters is that the first version works well, we can polish the design later.",
    "I prepared a proposal with two alternatives, let me share it now.",
    "The first option is cheaper, but the second one scales much better.",
    "Can we go over the numbers from last quarter?",
    "Marketing wants to launch the campaign in the middle of next month.",
    "We need to update the documentation before we deliver the project.",
    "I'll take care of writing the summary and sending it this afternoon.",
    "The test server went down again last night, someone should look at it.",
    "I was reading the user feedback and most of it is positive.",
    "The payments part still has problems with some cards.",
    "I suggest we all do a code review together on Friday.",
    "Remember that next week there is a holiday and the office will be closed.",
    "We need someone to coordinate with the design team.",
    "I haven't had time to look at it yet, I'll do it first thing tomorrow.",
    "This month's figures are better than we expected.",
    "Before we decide, I'd like to hear what everyone thinks.",
    "The contract renews in March and we should negotiate the terms early.",
    "We have cut the loading time of the app almost in half.",
    "There is a new request from legal about data privacy.",
    "I think it's doable if we get one more person on the team.",
    "The problem is that the automated tests take far too long to finish.",
    "We could split the task into smaller pieces and share them out.",
    "The meeting with management has moved to Tuesday morning.",
    "Who is preparing the presentation for the client?",
    "I'm worried we don't have a fallback plan if something goes wrong.",
    "The new hire starts on Monday, we need to get a laptop ready.",
    "According to the data, most users come in from their phones.",
    "We should prioritise the bugs that affect the most people.",
    "I already spoke to accounting and they approve the expense.",
    "I'll send you the link to the shared document so you can add your notes.",
    "The latest release fixes the sync bug we saw last week.",
    "We have to decide today whether we stay with this supplier or find another one.",
    "I would vote to wait a little longer until the data is clearer.",
    "The support team got a lot of questions about the new feature.",
    "Okay, so that's settled and we'll review it again in two weeks.",
]
EN_SHORT = ["Yes.", "Okay.", "Sure.", "Exactly.", "Right.", "Well.", "Perfect.", "Agreed.", "No.", "Yeah.", "Thanks.", "Correct."]


def main():
    model, lang, out = sys.argv[1], sys.argv[2], sys.argv[3]
    voice = PiperVoice.load(model)
    long_, short = (ES, ES_SHORT) if lang == "es" else (EN, EN_SHORT)
    import os

    for spec in sys.argv[4:]:
        name, _, sid = spec.partition(":")
        d = os.path.join(out, name)
        os.makedirs(d, exist_ok=True)
        rnd = random.Random(name)
        for kind, texts in (("s", long_), ("i", short)):
            for i, t in enumerate(texts):
                # a little natural variation in pace and prosody per clip
                cfg = SynthesisConfig(speaker_id=int(sid) if sid else None, length_scale=rnd.uniform(0.92, 1.1), noise_scale=rnd.uniform(0.6, 0.75), noise_w_scale=rnd.uniform(0.7, 0.9))
                with wave.open(os.path.join(d, f"{kind}{i:03}.wav"), "wb") as w:
                    voice.synthesize_wav(t, w, syn_config=cfg)
        print(name, "done", file=sys.stderr)


if __name__ == "__main__":
    main()
