"""Synthetic voices for `voice.rs` and its figures (eval/2026-12-29/voz.md). Nobody's real voice, no microphone.

  pip install "sherpa-onnx<2" scipy
  python wake_voices.py make <tts models> <out> kokoro|supertonic|piper   (models of the `tts-models` release of k2-fsa/sherpa-onnx)
  python wake_voices.py spoil <out>        noise, distance, another microphone, another tone -> <out>/x
  voice <folio models> <out>/x             (examples/voice.rs)
  python wake_voices.py count <out> [likeness] [above the noise]   the tables

Supertonic needs sherpa-onnx 2, that reads no text for Piper and Kokoro any more.
"""
import glob, os, sys, wave
from fractions import Fraction
from math import gcd

import numpy as np

ALONE = [("Oye Quill.", 1.0), ("Oye Quill.", .9), ("Oye, Quill.", 1.0), ("Oye Quill.", 1.1), ("¡Oye Quill!", 1.0), ("Oye Quill.", .95),
         ("¡Oye, Quill!", 1.05), ("Oye Quill.", 1.15), ("¿Oye Quill?", .95), ("Oye Quill...", 1.05)]
ORDER = [("Oye Quill, pon un temporizador de diez minutos.", 1.0), ("Oye Quill, ¿qué tengo mañana por la tarde?", 1.05),
         ("Oye Quill, enciende la linterna.", .95), ("Oye Quill, llama a Marta.", 1.1)]
# Kokoro 1.0, by the names of its voices (af_, bf_… / am_, bm_…); the others, by their names and pitch
WOMEN = {*range(11), *range(20, 24), 28, 30, 31, 32, 35, *range(37, 41), 42, *range(45, 49)}
WOMEN_PIPER = {"piper-es_AR-daniela-high_00", "piper-es_ES-sharvard-medium_01"}


def read(p):
    with wave.open(p) as w:
        return np.frombuffer(w.readframes(w.getnframes()), "<i2").astype(np.float32) / 32768


def write(p, x):
    os.makedirs(os.path.dirname(p), exist_ok=True)
    with wave.open(p, "wb") as w:
        w.setnchannels(1), w.setsampwidth(2), w.setframerate(16000)
        w.writeframes((np.clip(x, -1, 1) * 32767).astype("<i2").tobytes())


def make(models, out, kind):
    import sherpa_onnx as so
    from scipy.signal import resample_poly
    M, m = so.OfflineTtsModelConfig, models + "/"

    def say(name, model, how=None):
        tts = so.OfflineTts(so.OfflineTtsConfig(model=model))
        for v in range(max(1, tts.num_speakers)):
            for i, (text, speed) in enumerate(ALONE + ORDER):
                if how:
                    g = so.GenerationConfig()
                    g.sid, g.speed, g.num_steps, g.extra = v, speed, 8, how
                    a = tts.generate(text, g)
                else:
                    a = tts.generate(text, sid=v, speed=speed)
                d = gcd(a.sample_rate, 16000)
                x = resample_poly(np.asarray(a.samples, np.float32), 16000 // d, a.sample_rate // d)
                write(f"{out}/w/{name}_{v:02d}/{'a' if i < len(ALONE) else 'c'}{i:02d}.wav", x / np.abs(x).max() * .5)

    if kind == "kokoro":
        d = m + "kokoro-multi-lang-v1_0/"
        say("kokoro", M(kokoro=so.OfflineTtsKokoroModelConfig(model=d + "model.onnx", voices=d + "voices.bin", tokens=d + "tokens.txt", data_dir=d + "espeak-ng-data", lang="es")))
    elif kind == "supertonic":
        d = m + "sherpa-onnx-supertonic-3-tts-int8-2026-05-11/"
        say("super", M(supertonic=so.OfflineTtsSupertonicModelConfig(
            duration_predictor=d + "duration_predictor.int8.onnx", text_encoder=d + "text_encoder.int8.onnx", vector_estimator=d + "vector_estimator.int8.onnx",
            vocoder=d + "vocoder.int8.onnx", tts_json=d + "tts.json", unicode_indexer=d + "unicode_indexer.bin", voice_style=d + "voice.bin")), {"lang": "es"})
    else:
        for d in sorted(glob.glob(m + "vits-piper-es*")):
            say("piper-" + d.split("piper-")[1], M(vits=so.OfflineTtsVitsModelConfig(model=glob.glob(d + "/*.onnx")[0], tokens=d + "/tokens.txt", data_dir=d + "/espeak-ng-data")))


def spoil(out):
    from scipy.signal import butter, fftconvolve, resample_poly, sosfilt
    rng = np.random.default_rng(3)

    def noise(db):
        def f(x):
            # as loud as what is spoken (not its silences), less `db`; the room sounds so from long before
            e = np.abs(x)
            loud = np.sqrt((x[e > .02 * e.max()] ** 2).mean())
            x = np.concatenate([np.zeros(64000), x, np.zeros(20000)])
            s = np.fft.rfft(rng.normal(size=len(x)))
            p = np.fft.irfft(s / np.sqrt(np.maximum(np.arange(len(s)), 1)), len(x))
            return x + p / np.sqrt((p ** 2).mean()) * loud * 10 ** (-db / 20)
        return f

    def far(x):
        t = np.arange(7200) / 16000
        h = sosfilt(butter(2, 3500, "low", fs=16000, output="sos"), rng.normal(size=len(t)) * np.exp(-6.9 * t / .45))
        h *= .9 / np.sqrt((h ** 2).sum())
        h[0] += 1
        y = fftconvolve(np.concatenate([x, np.zeros(8000)]), h)
        return y / np.abs(y).max() * .04

    def tone(s):
        f = Fraction(1 / s).limit_denominator(40)
        return lambda x: resample_poly(x, f.numerator, f.denominator)

    def mic(x):
        y = sosfilt(butter(2, [180, 4200], "band", fs=16000, output="sos"), x)
        return y / np.abs(y).max() * .4

    how = {"clean": lambda x: x, "quiet": lambda x: x * .025, "far": far, "mic": mic, "up": tone(1.06), "down": tone(.94), "n20": noise(20), "n15": noise(15), "n10": noise(10), "n5": noise(5)}
    for c, f in how.items():
        for p in sorted(glob.glob(out + "/w/*/*.wav")):
            write(f"{out}/x/{c}/{'/'.join(p.split('/')[-2:])}", f(read(p)))


def woman(v):
    if v.startswith("super"):
        return int(v[-2:]) < 5
    return int(v[-2:]) in WOMEN if v.startswith("kokoro") else v in WOMEN_PIPER


def count(out, same=None, clear=None, taught="clean", times=5):
    """`same`: least likeness; `clear`: less than this above the noise, the voice does not decide."""
    said, times = {}, int(times)
    for f in glob.glob(out + "/x/*.prints"):
        for line in open(f):
            v, clip, above, *p = line.split()
            p = np.array(p, np.float32)
            said.setdefault(os.path.basename(f)[:-7], {}).setdefault(v, {})[clip] = (float(above), p / np.linalg.norm(p))
    voices = sorted(said["clean"])
    groups = {"tuning (Kokoro, even)": [v for v in voices if v.startswith("kokoro") and int(v[-2:]) % 2 == 0],
              "held out (Kokoro, odd)": [v for v in voices if v.startswith("kokoro") and int(v[-2:]) % 2],
              "held out (Supertonic, Piper)": [v for v in voices if not v.startswith("kokoro")]}
    for name, them in groups.items():
        learnt = {}
        for v in them:
            clips = [c for c in sorted(said[taught].get(v, {})) if c[0] == "a"][:times]
            if len(clips) == times:
                m = sum(said[taught][v][c][1] for c in clips)
                learnt[v] = (m / np.linalg.norm(m), set(clips))
        print(f"\n{name}: {len(learnt)} voices")
        print("condition  own  others   EER    at | at the threshold: owner out, others in (women by women, men by men, women-men) | the voice decides")
        for c in [c for c in ["clean", "quiet", "far", "mic", "up", "down", "n20", "n15", "n10", "n5"] if c in said]:
            own, others = [], []
            for v, (m, clips) in learnt.items():
                own += [(float(m @ p), a) for k, (a, p) in said[c].get(v, {}).items() if k not in clips]
                others += [(float(m @ p), a, woman(v), woman(o)) for o in them if o != v for a, p in said[c].get(o, {}).values()]
            if len(own) < 10:
                continue
            g, i = np.array([x[0] for x in own]), np.array([x[0] for x in others])
            t = np.sort(np.concatenate([g, i]))
            fr, fa = np.searchsorted(np.sort(g), t) / len(g), 1 - np.searchsorted(np.sort(i), t) / len(i)
            k = np.argmin(abs(fr - fa))
            line = f"{c:9} {len(g):4} {len(i):7} {100 * (fr[k] + fa[k]) / 2:4.0f}% {t[k]:5.2f}"
            if same is not None:
                same, clear = float(same), float(clear or 0)
                sure = np.array([x[1] for x in own]) >= clear
                passes = lambda f: (lambda w: 100 * np.mean([x[0] >= same or x[1] < clear for x in w]) if w else float("nan"))([x for x in others if f(x)])
                line += f" | {100 * np.mean((g < same) & sure):4.1f}%  {passes(lambda x: True):4.1f}% ({passes(lambda x: x[2] and x[3]):.0f}, {passes(lambda x: not x[2] and not x[3]):.0f}, {passes(lambda x: x[2] != x[3]):.0f}) | {100 * sure.mean():.0f}%"
            else:
                line += "  above " + " ".join(f"{np.percentile([x[1] for x in own + others], q):.0f}" for q in (5, 50, 95)) + f"  5% of own under {np.percentile(g, 5):.2f}"
            print(line)


if __name__ == "__main__":
    {"make": make, "spoil": spoil, "count": count}[sys.argv[1]](*sys.argv[2:])
