//! Raw speed check of the in-process binding (llama-cpp-2): load, prefill N tokens, generate M greedily.
//! `bench_binding <model.gguf> [prompt_tokens=6000] [gen=128] [gpu_layers=999]`
//! Prints one JSON line. Used only to compare against the bundled llama-server (same llama.cpp).

use std::num::NonZeroU32;
use std::time::Instant;

use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::LlamaModel;
use llama_cpp_2::sampling::LlamaSampler;

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let path = &a[1];
    let n_prompt: usize = a.get(2).map_or(6000, |s| s.parse().unwrap());
    let n_gen: usize = a.get(3).map_or(128, |s| s.parse().unwrap());
    let ngl: u32 = a.get(4).map_or(999, |s| s.parse().unwrap());

    let mut backend = LlamaBackend::init()?;
    if std::env::var("BENCH_LOGS").is_err() { backend.void_logs(); }
    let t = Instant::now();
    let model = LlamaModel::load_from_file(&backend, path, &LlamaModelParams::default().with_n_gpu_layers(ngl))?;
    let load_s = t.elapsed().as_secs_f64();
    let ctx_p = LlamaContextParams::default()
        .with_n_ctx(NonZeroU32::new((n_prompt + n_gen + 64) as u32))
        .with_n_batch(2048)
        .with_n_ubatch(512);
    let mut ctx = model.new_context(&backend, ctx_p)?;

    // Synthetic Spanish filler, repeated up to the token budget.
    let filler = "La reunión del equipo de producto repasó el calendario de entregas, los riesgos del proveedor y las tareas pendientes de la semana. ";
    let mut toks = model.vocab().tokenize(filler.repeat(n_prompt / 20 + 1).as_bytes(), true, false);
    toks.truncate(n_prompt);

    // Run twice: the first pass includes Vulkan pipeline creation (cold start), the second is steady state.
    for run in ["cold", "warm"] {
        ctx.clear_kv_cache();
        let t = Instant::now();
        let mut batch = LlamaBatch::new(2048, 1);
        for (ci, chunk) in toks.chunks(2048).enumerate() {
            batch.clear();
            for (i, &tk) in chunk.iter().enumerate() {
                let pos = (ci * 2048 + i) as i32;
                batch.add(tk, pos, &[0], pos as usize == toks.len() - 1)?;
            }
            ctx.decode(&mut batch)?;
        }
        let mut sampler = LlamaSampler::greedy();
        let mut tok = sampler.sample(&ctx, batch.n_tokens() - 1);
        let ttft = t.elapsed().as_secs_f64();
        let t = Instant::now();
        let mut pos = toks.len() as i32;
        for _ in 1..n_gen {
            sampler.accept(tok);
            batch.clear();
            batch.add(tok, pos, &[0], true)?;
            pos += 1;
            ctx.decode(&mut batch)?;
            tok = sampler.sample(&ctx, 0);
        }
        let gen_s = t.elapsed().as_secs_f64();
        println!(
            "{}",
            serde_json::json!({"run": run, "model": path, "load_s": load_s, "prompt_tokens": toks.len(),
                "ttft_s": ttft, "prefill_tps": toks.len() as f64 / ttft, "gen_tps": (n_gen - 1) as f64 / gen_s})
        );
    }
    Ok(())
}
