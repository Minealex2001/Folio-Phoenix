"""Whisper (meeting worker) and the LLM on the same GPU at once. Synthetic TTS audio played at real time.
  python coexist.py <meeting-worker.exe> <whisper.bin> <audio.wav> <server_dir> <llm.gguf|none> <out.json>
Reports Whisper's line lag (arrival - end of the line in the audio), LLM tokens/s while transcribing, peak VRAM.
"""
import json, os, subprocess, sys, threading, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from eval import Server, vram_used, KW

worker, wmodel, wav, sdir, llm, outp = sys.argv[1:7]
peak = {"vram": 0}; stop = threading.Event()
def sampler():
    while not stop.is_set():
        peak["vram"] = max(peak["vram"], vram_used()); time.sleep(0.5)
v0 = vram_used()
threading.Thread(target=sampler, daemon=True).start()

srv = None; gen = []
if llm != "none":
    srv = Server(sdir, llm, ["-c", "8192", "-np", "1", "--jinja", "-ngl", "999"])
    def llm_loop():
        msgs = [{"role": "user", "content": "Escribe un texto largo (unas 300 palabras) sobre cómo organizar notas de reuniones."}]
        while not stop.is_set():
            r = srv.post("/v1/chat/completions", {"messages": msgs, "max_tokens": 300, "temperature": 0.7, "chat_template_kwargs": KW})
            gen.append(r["timings"]["predicted_per_second"])
    threading.Thread(target=llm_loop, daemon=True).start()

sess = os.path.join(os.path.dirname(wav), "sess-%d" % int(time.time()))
p = subprocess.Popen([worker], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True, encoding="utf-8")
p.stdin.write(json.dumps({"cmd": "start", "dir": sess, "source": {"kind": "files", "mic": wav, "system": None, "speed": 1.0},
                          "model": wmodel, "model_name": "large-v3-turbo-q8_0", "gpu": True, "language": "es", "live": True}) + "\n")
p.stdin.flush()
t0 = None; lags = []; ready = None; text = []
for line in p.stdout:
    ev = json.loads(line)
    if ev.get("ev") == "ready": ready = ev; t0 = time.time()
    if ev.get("ev") == "final" and t0:
        lags.append(round(time.time() - t0 - ev["end_ms"] / 1000, 2)); text.append(ev["text"])
    if ev.get("ev") in ("final",) and ev["end_ms"] > 120000: break
    if ev.get("ev") in ("failed",): print(ev); break
    if t0 and time.time() - t0 > 140: break
p.stdin.write('{"cmd":"stop"}\n{"cmd":"shutdown"}\n'); p.stdin.flush()
try: p.wait(30)
except Exception: p.kill()
stop.set()
if srv: srv.stop()
res = {"llm": os.path.basename(llm), "whisper_ready": ready, "lines": len(lags), "lag_median_s": sorted(lags)[len(lags) // 2] if lags else None,
       "lag_max_s": max(lags) if lags else None, "llm_gen_tps_during": [round(x, 1) for x in gen],
       "vram_peak_total_mb": peak["vram"], "vram_before_mb": v0, "text_sample": " ".join(text)[:300]}
json.dump(res, open(outp, "w", encoding="utf-8"), ensure_ascii=False, indent=1)
print(json.dumps(res, ensure_ascii=False, indent=1))
