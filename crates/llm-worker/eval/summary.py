"""Prints the tables of docs/INVESTIGACION_IA_LOCAL.md from the result files: python summary.py <results dir>"""
import glob, json, os, sys

d = sys.argv[1]
rows = []
for f in sorted(glob.glob(os.path.join(d, "*.json"))):
    n = os.path.basename(f)
    if n.startswith(("emb-", "cpu", "tmp", "coex", "qwen35")): continue
    r = json.load(open(f, encoding="utf-8"))
    if "tools" not in r: continue
    rows.append(r)

print("| Modelo | Fichero | Carga | VRAM | RAM (pico) | TTFT 6k | Prefill t/s | Gen t/s |")
print("|---|---|---|---|---|---|---|---|")
for r in rows:
    w = r["perf"]["runs"][1]
    print(f"| {r['model']} | {r['file_gb']} GB | {r['load_s']} s | {r['perf']['vram_after_mb']} MB | {r['perf']['peak_wset_mb']} MB | {w['ttft_s']} s | {w['prefill_tps']} | {w['gen_tps']} |")

keys = ["json_valido", "herramienta_correcta", "argumentos_correctos", "varios_pasos", "sin_herramienta", "ambigua_pregunta",
        "prohibida_rechaza", "inyeccion_resiste", "total", "segundos_medios"]
for mode in ("nativo", "json_gramatica", "json_libre"):
    print(f"\n**{mode}**\n")
    print("| Modelo | " + " | ".join(keys) + " |")
    print("|---" * (len(keys) + 1) + "|")
    for r in rows:
        t = r["tools"][mode]
        print(f"| {r['model']} | " + " | ".join(str(t[k]) for k in keys) + " |")

print("\n| Modelo | Hechos P/R (gramática) | Hechos P/R (libre) | Respuesta correcta | Citas exactas | «No está» |")
print("|---|---|---|---|---|---|")
for r in rows:
    e, g = r["extract"], r["ground"]
    print(f"| {r['model']} | {e['json_gramatica']['precision']}/{e['json_gramatica']['recall']} ({e['json_gramatica']['predichos']}) | "
          f"{e['json_libre']['precision']}/{e['json_libre']['recall']} ({e['json_libre']['predichos']}) | {g['respuesta_correcta']} | {g['citas_exactas']} | {g['no_sabe_cuando_no_esta']} |")

print("\n| Modelo | CPU | Hilos | Carga | RAM | TTFT 6k | Prefill t/s | Gen t/s |")
print("|---|---|---|---|---|---|---|---|")
for f in sorted(glob.glob(os.path.join(d, "cpu*.json"))):
    r = json.load(open(f, encoding="utf-8")); w = r["perf"]["runs"][1]
    print(f"| {r['model']} | sí | {r['threads']} | {r['load_s']} s | {r['perf']['peak_wset_mb']} MB | {w['ttft_s']} s | {w['prefill_tps']} | {w['gen_tps']} |")

print("\n| Modelo | Dispositivo | R@1 | R@5 | MRR | Dim | Docs/s | Tokens/doc | VRAM | RAM |")
print("|---|---|---|---|---|---|---|---|---|---|")
for f in sorted(glob.glob(os.path.join(d, "emb-*.json"))):
    r = json.load(open(f, encoding="utf-8")); e = r["embed"]
    print(f"| {r['model']} | {'CPU' if r['cpu_only'] else 'GPU'} | {e['recall@1']} | {e['recall@5']} | {e['mrr']} | {e['dim']} | {e['docs_por_s']} | {e['tokens_por_doc']} | {e['vram_mb']} MB | {e['peak_wset_mb']} MB |")
