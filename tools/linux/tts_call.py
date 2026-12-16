# Synthetic English three-voice call (Piper TTS, no recordings) -> one 16 kHz mono WAV (tools/linux/worker-e2e.sh).
# Usage: python -I english.py <piper-bin> <voices-dir> <out.wav>
import subprocess, sys, wave, os, tempfile, array, random
piper, vd, out = sys.argv[1:4]
voices = ["en_US-lessac-medium", "en_GB-alan-medium", "es_ES-davefx-medium"]
lines = [
 "Okay, let's get started. What's on the agenda for today?",
 "We've got three things: the budget, the remote control design, and the schedule.",
 "I'd like to start with the budget, if that's alright with everyone.",
 "Sure. We can't spend more than twelve euros fifty per unit.",
 "That's tight. The case alone costs about four euros, doesn't it?",
 "It does, but we'll save on the battery if we use a kinetic one.",
 "I'm not sure customers like that. They're used to normal batteries.",
 "Our survey says sixty five percent of people find remotes ugly.",
 "So the look matters more than we thought. That's interesting.",
 "Right. And seventy five percent say they lose the remote at least once a week.",
 "Couldn't we add a little beeper so you can find it?",
 "That'd add maybe one euro twenty. It's doable.",
 "What about voice recognition? Everyone's talking about it.",
 "It's expensive, and I don't think it'd fit in our price.",
 "Let's keep it for a later model then. Who's doing the design?",
 "I'll do the industrial design, and she'll handle the user interface.",
 "Great. When's the next meeting? Thursday at ten?",
 "Thursday works for me, but I'll be ten minutes late.",
 "No problem. I'll send the minutes this afternoon.",
 "Thanks everyone, that's all for today.",
]
tmp = tempfile.mkdtemp()
rate = 16000
pcm = array.array("h")
rnd = random.Random(3)
for _ in range(3):
    for i, t in enumerate(lines):
        v = voices[i % 3]
        f = os.path.join(tmp, "x.wav")
        subprocess.run([piper, "-m", os.path.join(vd, v + ".onnx"), "-f", f], input=t.encode(), check=True, capture_output=True)
        subprocess.run(["ffmpeg", "-y", "-loglevel", "error", "-i", f, "-ar", str(rate), "-ac", "1", f + ".16k.wav"], check=True)
        w = wave.open(f + ".16k.wav"); a = array.array("h", w.readframes(w.getnframes())); w.close()
        pcm.extend(a); pcm.extend([0] * int(rate * rnd.uniform(0.3, 1.0)))
w = wave.open(out, "wb"); w.setnchannels(1); w.setsampwidth(2); w.setframerate(rate); w.writeframes(pcm.tobytes()); w.close()
print(out, len(pcm) / rate, "s")
