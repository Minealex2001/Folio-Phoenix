//! «Este equipo puede / no puede»: which chat model the embedded engine should use here (study §6, §7).
//!
//! A pure function of what the worker's `status` reports (devices from `llama-server --list-devices`, RAM,
//! AVX2), so it is tested without hardware. The rule of the study, made concrete:
//!
//! - **Recomendado**: a dedicated GPU with ≥ 10 GB free (after what Folio must keep for other work, e.g. a
//!   Whisper model during a recording) and ≥ 16 GB of RAM → Gemma 4 12B.
//! - **Ligero**: a GPU with 6-10 GB free and ≥ 8 GB of RAM → Qwen3.5 4B.
//! - **Solo en segundo plano**: no GPU good enough, but ≥ 16 GB of RAM and a processor with AVX2 → Qwen3.5 4B on
//!   the processor for memory and the index; the chat is offered through Ollama, LM Studio or a key.
//! - **No puede**: otherwise (< 16 GB of RAM without a GPU, or no AVX2).
//!
//! Assumptions (not measured, [I] in the study's terms):
//! - Software renderers (llvmpipe, lavapipe, SwiftShader, Microsoft Basic Render) are not GPUs. Integrated
//!   GPUs are recognised by name (Intel UHD/Iris/Arc Graphics without a number, AMD "Radeon Graphics" without
//!   a model, Vega/680M/780M APUs) and treated as no GPU: their "memory" is the system's.
//! - Apple Silicon (unified memory): llama.cpp reports Metal's working-set limit (about 2/3 to 3/4 of the RAM) as
//!   the device memory. It is shared with macOS and every other app, so the usable part is taken as
//!   `min(Metal free, RAM − 8 GB)`: a 16 GB Mac gets the light model, 24 GB or more the default one, 8 GB none
//!   on the GPU. AVX2 does not apply on ARM (NEON is always there).

use crate::catalog::{self, ModelSpec};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// llama-server's id: `Vulkan0`, `MTL0`, `CUDA0`, `CPU`…
    pub id: String,
    pub name: String,
    pub total_mib: u64,
    pub free_mib: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Machine {
    pub devices: Vec<Device>,
    pub ram_mib: u64,
    /// `Some` on x86 only.
    pub avx2: Option<bool>,
    /// macOS on Apple Silicon: GPU memory is the system's.
    pub unified_memory: bool,
    /// GPU memory to leave for other work (e.g. Whisper during a recording), MiB.
    pub reserve_vram_mib: u64,
}

impl Machine {
    /// From the worker's `status` (`unified_memory` from the system the worker runs on).
    pub fn from_status(s: &crate::engine::WorkerStatus) -> Self {
        Self {
            devices: s.devices.iter().map(|d| Device { id: d.id.clone(), name: d.name.clone(), total_mib: d.total_mib, free_mib: d.free_mib }).collect(),
            ram_mib: s.ram_mib,
            avx2: s.avx2,
            unified_memory: s.os == "macos" && s.arch == "aarch64",
            reserve_vram_mib: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Recommendation {
    /// The default model, fully on the GPU.
    Recommended { model: &'static ModelSpec, reason: String },
    /// The light model on the GPU.
    Light { model: &'static ModelSpec, reason: String },
    /// Only background work (memory, index) on the processor; the chat needs another provider.
    BackgroundOnly { model: &'static ModelSpec, reason: String },
    Cannot { reason: String },
}

impl Recommendation {
    pub fn reason(&self) -> &str {
        match self {
            Self::Recommended { reason, .. } | Self::Light { reason, .. } | Self::BackgroundOnly { reason, .. } | Self::Cannot { reason } => reason,
        }
    }
    /// The chat model to load on the GPU, if any.
    pub fn chat_model(&self) -> Option<&'static ModelSpec> {
        match self {
            Self::Recommended { model, .. } | Self::Light { model, .. } => Some(model),
            _ => None,
        }
    }
}

pub const DEFAULT_MIN_FREE_MIB: u64 = 10 * 1024;
pub const LIGHT_MIN_FREE_MIB: u64 = 6 * 1024;
const DEFAULT_MIN_RAM_MIB: u64 = 16 * 1024;
const LIGHT_MIN_RAM_MIB: u64 = 8 * 1024;
const CPU_MIN_RAM_MIB: u64 = 16 * 1024;
/// What macOS and the other apps keep on a Mac with unified memory.
const UNIFIED_SYSTEM_MIB: u64 = 8 * 1024;
/// Below this a GPU is not counted (and Apple-Silicon devices too: they report the system's memory).
const MIN_GPU_MIB: u64 = 1024;

pub fn is_software(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["llvmpipe", "lavapipe", "swiftshader", "basic render", "softpipe"].iter().any(|s| n.contains(s))
}

/// Integrated GPUs by name (their memory is the system's; slow for a 12B model).
pub fn is_integrated(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    // "Intel(R) Arc(TM) Graphics" (Core Ultra) is integrated; "Intel(R) Arc(TM) A770 Graphics" is a card
    let intel = n.contains("intel") && (n.contains("uhd") || n.contains("iris") || n.contains("hd graphics") || n.trim_end().ends_with("graphics") && !n.chars().any(|c| c.is_ascii_digit()));
    let amd = n.contains("radeon")
        && (n.contains("radeon(tm) graphics") || n.contains("radeon graphics") || n.contains("vega") && !n.contains("rx") || n.contains("680m") || n.contains("780m") || n.contains("880m") || n.contains("890m"));
    intel || amd
}

/// GPU memory usable for a model: the best dedicated device's free memory minus the reserve.
pub fn usable_vram_mib(m: &Machine) -> u64 {
    let best = m
        .devices
        .iter()
        .filter(|d| d.id != "CPU" && !d.id.starts_with("BLAS") && !is_software(&d.name) && (m.unified_memory || !is_integrated(&d.name)))
        .filter(|d| d.total_mib >= MIN_GPU_MIB)
        .map(|d| d.free_mib)
        .max()
        .unwrap_or(0);
    let best = if m.unified_memory { best.min(m.ram_mib.saturating_sub(UNIFIED_SYSTEM_MIB)) } else { best };
    best.saturating_sub(m.reserve_vram_mib)
}

fn gb(mib: u64) -> String {
    let g = mib as f64 / 1024.0;
    if g >= 10.0 { format!("{g:.0} GB") } else { format!("{} GB", folio_i18n::decimal(g, 1)) }
}

/// Like [`gb`], but never rounded up: 15.6 GB is «15,6 GB», not «16 GB» (said next to a 16 GB minimum).
fn gb_down(mib: u64) -> String {
    let g = (mib as f64 / 1024.0 * 10.0).floor() / 10.0;
    if g.fract() == 0.0 { format!("{g:.0} GB") } else { format!("{} GB", folio_i18n::decimal(g, 1)) }
}

/// The recommendation for this machine; one `info` line says what was seen and what was chosen (equal lines
/// repeated by a settings refresh are folded by the log).
pub fn recommend(m: &Machine) -> Recommendation {
    let r = recommend_for(m);
    let (verdict, model) = match &r {
        Recommendation::Recommended { model, .. } => ("recommended", Some(model.id)),
        Recommendation::Light { model, .. } => ("light", Some(model.id)),
        Recommendation::BackgroundOnly { model, .. } => ("background_only", Some(model.id)),
        Recommendation::Cannot { .. } => ("cannot", None),
    };
    let gpus: Vec<String> = m.devices.iter().filter(|d| d.id != "CPU").map(|d| format!("{} {} ({} MiB, {} libres)", d.id, d.name, d.total_mib, d.free_mib)).collect();
    folio_log::info(
        "llm: machine and recommended model",
        &[
            ("ram_mib", m.ram_mib.into()),
            ("usable_vram_mib", usable_vram_mib(m).into()),
            ("gpu", folio_log::text(if gpus.is_empty() { "none".to_string() } else { gpus.join("; ") })),
            ("unified_memory", m.unified_memory.into()),
            ("avx2", m.avx2.into()),
            ("cores", std::thread::available_parallelism().map(|n| n.get()).ok().into()),
            ("verdict", verdict.into()),
            ("model", model.map(folio_log::text).into()),
        ],
    );
    r
}

fn recommend_for(m: &Machine) -> Recommendation {
    let vram = usable_vram_mib(m);
    let default = catalog::get(catalog::DEFAULT_CHAT);
    let light = catalog::get(catalog::LIGHT_CHAT);
    let gpu_word = if m.unified_memory { folio_i18n::tr!("net-llm-hw-gpu-word-unified") } else { folio_i18n::tr!("net-llm-hw-gpu-word-dedicated") };
    if vram >= DEFAULT_MIN_FREE_MIB && m.ram_mib >= DEFAULT_MIN_RAM_MIB {
        return Recommendation::Recommended { model: default, reason: folio_i18n::tr!("net-llm-hw-fits", mem = gb(vram), what = gpu_word.as_str(), model = default.name) };
    }
    if vram >= LIGHT_MIN_FREE_MIB && m.ram_mib >= LIGHT_MIN_RAM_MIB {
        // Only the fact (the owner, 2026-12-15: no «no cabe…», no explanation); the recommended model is shown below it.
        let why = if vram >= DEFAULT_MIN_FREE_MIB { folio_i18n::tr!("net-llm-hw-ram-only", mem = gb(m.ram_mib)) } else { folio_i18n::tr!("net-llm-hw-mem-of", mem = gb(vram), what = gpu_word.as_str()) };
        return Recommendation::Light { model: light, reason: why };
    }
    let no_gpu = if m.unified_memory && vram == 0 {
        folio_i18n::tr!("net-llm-hw-no-gpu-unified", mem = gb(m.ram_mib))
    } else if vram == 0 {
        folio_i18n::tr!("net-llm-hw-no-gpu")
    } else {
        folio_i18n::tr!("net-llm-hw-only", mem = gb(vram), what = gpu_word.as_str())
    };
    if m.avx2 == Some(false) {
        return Recommendation::Cannot { reason: folio_i18n::tr!("net-llm-hw-no-avx2", why = no_gpu.as_str()) };
    }
    if m.ram_mib >= CPU_MIN_RAM_MIB {
        return Recommendation::BackgroundOnly {
            model: light,
            reason: folio_i18n::tr!("net-llm-hw-background-only", why = no_gpu.as_str()),
        };
    }
    Recommendation::Cannot { reason: folio_i18n::tr!("net-llm-hw-cannot", why = no_gpu.as_str(), have = gb_down(m.ram_mib)) }
}

// ------------------------------------------------------------------ context levels (Ajustes › Quill)

/// The four context levels a local model can run with: Bajo, Medio, Alto, Ultra (mockup `contexto.html`, frame 3).
pub const CONTEXT_LEVELS: [u32; 4] = [4096, 8192, 16_384, 32_768];

/// KV cache per token assumed when the model's own numbers are unknown (a server's model, not one of the catalogue):
/// a 7-8B model with full attention in every layer and an f16 cache, e.g. Llama 3 8B: 32 layers × 8 KV heads × 128 ×
/// 2 (K and V) × 2 bytes = 128 KiB per token. Most current models use less (grouped or sliding attention), so this
/// errs on the safe side.
pub const GENERIC_KV_BYTES_PER_TOKEN: u64 = 128 * 1024;
/// Weights assumed for a server's model whose size Folio does not know (a 7-8B model at 4 bits, with margin).
pub const GENERIC_WEIGHTS_MIB: u64 = 5 * 1024;
/// Kept free on top of weights and cache (compute buffers, the system, other apps).
const LEVEL_MARGIN_MIB: u64 = 1536;
/// The cache's estimate is raised by this much for llama.cpp's compute buffers, which grow with the context.
const KV_OVERHEAD: f64 = 1.25;

/// Extra memory (MiB) a context of `ctx` tokens takes with `bytes_per_token` of KV cache, buffers included.
pub fn context_mib(bytes_per_token: u64, ctx: u32) -> u64 {
    ((bytes_per_token as f64 * ctx as f64 * KV_OVERHEAD) / (1024.0 * 1024.0)).ceil() as u64
}

/// What one level means on this computer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LevelFit {
    pub tokens: u32,
    /// Extra memory over the model's weights (MiB).
    pub extra_mib: u64,
    /// `None`: it can be chosen; otherwise why not (Spanish, for the tooltip).
    pub blocked: Option<String>,
}

/// The model whose context is being chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextModel {
    pub name: String,
    /// Longest context the model takes (0: unknown).
    pub max_ctx: u32,
    /// KV bytes per growing token (0: unknown → [`GENERIC_KV_BYTES_PER_TOKEN`]).
    pub kv_bytes_per_token: u64,
    /// Weights in memory (MiB; 0: unknown → [`GENERIC_WEIGHTS_MIB`]).
    pub weights_mib: u64,
}

impl ContextModel {
    /// A model of the catalogue.
    pub fn of(m: &ModelSpec) -> Self {
        Self { name: m.name.to_string(), max_ctx: m.max_ctx, kv_bytes_per_token: m.kv_bytes_per_token as u64, weights_mib: m.bytes / (1024 * 1024) + m.kv_fixed_mib as u64 }
    }
    fn kv(&self) -> u64 {
        if self.kv_bytes_per_token == 0 { GENERIC_KV_BYTES_PER_TOKEN } else { self.kv_bytes_per_token }
    }
    fn weights(&self) -> u64 {
        if self.weights_mib == 0 { GENERIC_WEIGHTS_MIB } else { self.weights_mib }
    }
}

/// Memory a local model can use on `m` (MiB): the GPU's usable memory if there is a GPU good for it, else the
/// system's RAM minus 4 GiB for the system and the other apps.
pub fn model_memory_mib(m: &Machine) -> u64 {
    let vram = usable_vram_mib(m);
    if vram >= LIGHT_MIN_FREE_MIB { vram } else { m.ram_mib.saturating_sub(4 * 1024) }
}

/// The four levels for `model` on `machine` (`None`: memory unknown, only the model's maximum limits them).
/// A level is blocked when it is over the model's maximum, or when weights + cache + a margin do not fit in
/// [`model_memory_mib`].
pub fn context_levels(model: &ContextModel, machine: Option<&Machine>) -> Vec<LevelFit> {
    CONTEXT_LEVELS
        .iter()
        .map(|&tokens| {
            let extra_mib = context_mib(model.kv(), tokens);
            let blocked = if model.max_ctx > 0 && tokens > model.max_ctx {
                Some(folio_i18n::tr!("net-llm-hw-level-max", model = model.name.as_str(), max = tokens_label(model.max_ctx)))
            } else if let Some(m) = machine {
                let have = model_memory_mib(m);
                (model.weights() + extra_mib + LEVEL_MARGIN_MIB > have).then(|| {
                    if usable_vram_mib(m) >= LIGHT_MIN_FREE_MIB {
                        folio_i18n::tr!("net-llm-hw-level-gpu", model = model.name.as_str())
                    } else {
                        folio_i18n::tr!("net-llm-hw-level-pc", model = model.name.as_str())
                    }
                })
            } else {
                None
            };
            LevelFit { tokens, extra_mib, blocked }
        })
        .collect()
}

/// The level Folio recommends: the largest one up to 16K whose cache takes at most a quarter of what is left once
/// the weights are loaded (more context is slower to start answering; Ultra is chosen by hand). Unknown memory:
/// 16K if the model takes it. `None` when no level fits.
pub fn recommended_level(model: &ContextModel, machine: Option<&Machine>) -> Option<u32> {
    let levels = context_levels(model, machine);
    let spare = machine.map(|m| model_memory_mib(m).saturating_sub(model.weights() + LEVEL_MARGIN_MIB));
    levels
        .iter()
        .filter(|l| l.blocked.is_none() && l.tokens <= 16_384)
        .filter(|l| spare.is_none_or(|s| l.extra_mib * 4 <= s))
        .map(|l| l.tokens)
        .max()
        .or_else(|| levels.iter().find(|l| l.blocked.is_none()).map(|l| l.tokens))
}

/// «4K», «32K», «128K», «256K».
pub fn tokens_label(t: u32) -> String {
    if t >= 1024 && t % 1024 == 0 { format!("{}K", t / 1024) } else { format!("{t}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_levels_follow_the_model_and_the_memory() {
        let gemma = ContextModel::of(catalog::get(catalog::DEFAULT_CHAT));
        // the owner's PC: 15 GB free on the card → every level, 16K recommended (Ultra only by hand)
        let big = pc(vec![dev("Vulkan0", "NVIDIA GeForce RTX 5080", 15977, 15209)], 64, true);
        let l = context_levels(&gemma, Some(&big));
        assert!(l.iter().all(|l| l.blocked.is_none()), "{l:?}");
        assert_eq!(l[0].extra_mib, 80, "4K × 16 KiB × 1.25");
        assert_eq!(l[3].extra_mib, 640);
        assert_eq!(recommended_level(&gemma, Some(&big)), Some(16_384));
        // a card that just holds the weights: the large levels are blocked, with the reason
        let tight = pc(vec![dev("Vulkan0", "NVIDIA GeForce RTX 3080", 10240, 9100)], 32, true);
        let l = context_levels(&gemma, Some(&tight));
        assert!(l[0].blocked.is_none() && l[3].blocked.is_some(), "{l:?}");
        assert!(l[3].blocked.as_deref().unwrap().contains("La tarjeta gráfica no tiene memoria"), "{:?}", l[3].blocked);
        let r = recommended_level(&gemma, Some(&tight)).unwrap();
        assert!(l.iter().find(|x| x.tokens == r).unwrap().blocked.is_none());
        // a model that only takes 8K: Alto and Ultra are over its maximum
        let small = ContextModel { name: "phi".into(), max_ctx: 8192, kv_bytes_per_token: 0, weights_mib: 2000 };
        let l = context_levels(&small, None);
        assert_eq!(l.iter().map(|l| l.blocked.is_none()).collect::<Vec<_>>(), vec![true, true, false, false]);
        assert_eq!(l[2].blocked.as_deref(), Some("phi admite hasta 8K."));
        assert_eq!(recommended_level(&small, None), Some(8192));
        // unknown model on a computer without a GPU and 12 GB: generic 128 KiB/token
        let cpu = pc(vec![], 12, true);
        let unknown = ContextModel { name: "x".into(), max_ctx: 0, kv_bytes_per_token: 0, weights_mib: 0 };
        let l = context_levels(&unknown, Some(&cpu));
        assert_eq!(l[3].extra_mib, 5120);
        assert!(l[3].blocked.as_deref().unwrap().starts_with("Tu equipo"), "{:?}", l[3].blocked);
        assert_eq!(recommended_level(&unknown, Some(&cpu)), Some(4096));
        assert_eq!(tokens_label(262_144), "256K");
    }

    fn dev(id: &str, name: &str, total: u64, free: u64) -> Device {
        Device { id: id.into(), name: name.into(), total_mib: total, free_mib: free }
    }
    fn pc(devices: Vec<Device>, ram_gb: u64, avx2: bool) -> Machine {
        Machine { devices, ram_mib: ram_gb * 1024, avx2: Some(avx2), unified_memory: false, reserve_vram_mib: 0 }
    }
    fn mac(metal_free: u64, ram_gb: u64) -> Machine {
        Machine { devices: vec![dev("MTL0", "Apple M3", metal_free, metal_free)], ram_mib: ram_gb * 1024, avx2: None, unified_memory: true, reserve_vram_mib: 0 }
    }
    fn id(r: &Recommendation) -> &'static str {
        match r {
            Recommendation::Recommended { model, .. } => model.id,
            Recommendation::Light { model, .. } => model.id,
            Recommendation::BackgroundOnly { .. } => "background",
            Recommendation::Cannot { .. } => "cannot",
        }
    }

    #[test]
    fn dedicated_gpus() {
        // the owner's PC: RTX 5080, 15.2 GB free, 64 GB
        let r = recommend(&pc(vec![dev("Vulkan0", "NVIDIA GeForce RTX 5080", 15977, 15209)], 64, true));
        assert_eq!(id(&r), catalog::DEFAULT_CHAT);
        assert!(r.reason().contains("Gemma 4 12B"), "{}", r.reason());
        assert_eq!(id(&recommend(&pc(vec![dev("Vulkan0", "NVIDIA GeForce RTX 4060", 8188, 7300)], 32, true))), catalog::LIGHT_CHAT);
        assert_eq!(id(&recommend(&pc(vec![dev("Vulkan0", "AMD Radeon RX 6600", 8176, 6000)], 16, true))), "background", "under 6 GB free");
        // enough VRAM but little RAM: light
        let r = recommend(&pc(vec![dev("Vulkan0", "NVIDIA GeForce RTX 3060", 12288, 11500)], 12, true));
        assert_eq!(id(&r), catalog::LIGHT_CHAT);
        assert!(r.reason().contains("memoria del equipo"));
        assert_eq!(r.reason(), "12 GB de memoria del equipo.");
        let r = recommend(&pc(vec![dev("Vulkan0", "NVIDIA GeForce RTX 4060", 8188, 7300)], 32, true));
        assert_eq!(r.reason(), "7,1 GB de memoria libre en la tarjeta gráfica.");
        // the best of two devices
        assert_eq!(id(&recommend(&pc(vec![dev("Vulkan0", "Intel(R) UHD Graphics 770", 16000, 16000), dev("Vulkan1", "NVIDIA GeForce RTX 4070", 12282, 11000)], 32, true))), catalog::DEFAULT_CHAT);
    }

    #[test]
    fn a_meeting_reserve_moves_down_a_model() {
        let mut m = pc(vec![dev("Vulkan0", "NVIDIA GeForce RTX 5080", 15977, 12000)], 64, true);
        assert_eq!(id(&recommend(&m)), catalog::DEFAULT_CHAT);
        m.reserve_vram_mib = 2500; // Whisper large on the GPU
        assert_eq!(id(&recommend(&m)), catalog::LIGHT_CHAT);
    }

    #[test]
    fn no_gpu() {
        assert_eq!(id(&recommend(&pc(vec![], 32, true))), "background");
        assert_eq!(id(&recommend(&pc(vec![dev("Vulkan0", "llvmpipe (LLVM 19.1.1, 256 bits)", 32000, 32000)], 32, true))), "background", "software is no GPU");
        assert_eq!(id(&recommend(&pc(vec![dev("Vulkan0", "Intel(R) Iris(R) Xe Graphics", 16000, 15000)], 16, true))), "background", "integrated is no GPU");
        assert_eq!(id(&recommend(&pc(vec![dev("Vulkan0", "AMD Radeon(TM) Graphics", 16000, 15000)], 16, true))), "background");
        let r = recommend(&pc(vec![], 8, true));
        assert_eq!(id(&r), "cannot");
        assert!(r.reason().contains("16 GB"), "{}", r.reason());
        assert_eq!(gb_down(15_974), "15,5 GB", "never «hacen falta 16 GB (hay 16 GB)»");
        assert_eq!(gb_down(8 * 1024), "8 GB");
        let r = recommend(&pc(vec![], 32, false));
        assert_eq!(id(&r), "cannot");
        assert!(r.reason().contains("AVX2"));
    }

    #[test]
    fn apple_silicon() {
        assert_eq!(id(&recommend(&mac(21845, 32))), catalog::DEFAULT_CHAT);
        assert_eq!(id(&recommend(&mac(16384, 24))), catalog::DEFAULT_CHAT);
        assert_eq!(id(&recommend(&mac(10922, 16))), catalog::LIGHT_CHAT);
        let r = recommend(&mac(5461, 8));
        assert_eq!(id(&r), "cannot");
        assert!(r.reason().contains("memoria para la gráfica"), "{}", r.reason());
    }

    #[test]
    fn names() {
        assert!(is_integrated("Intel(R) UHD Graphics 620") && is_integrated("AMD Radeon 780M Graphics") && is_integrated("Intel(R) Arc(TM) Graphics"));
        assert!(!is_integrated("Intel(R) Arc(TM) A770 Graphics") && !is_integrated("AMD Radeon RX 7900 XTX") && !is_integrated("NVIDIA GeForce RTX 5080"));
        assert!(is_software("llvmpipe (LLVM 15.0.7, 256 bits)") && !is_software("Apple M2"));
        assert_eq!(gb(15209), "15 GB");
        assert_eq!(gb(6000), "5,9 GB");
    }
}
