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
    if g >= 10.0 { format!("{g:.0} GB") } else { format!("{g:.1} GB").replace('.', ",") }
}

pub fn recommend(m: &Machine) -> Recommendation {
    let vram = usable_vram_mib(m);
    let default = catalog::get(catalog::DEFAULT_CHAT);
    let light = catalog::get(catalog::LIGHT_CHAT);
    let gpu_word = if m.unified_memory { "memoria para la gráfica" } else { "memoria libre en la tarjeta gráfica" };
    if vram >= DEFAULT_MIN_FREE_MIB && m.ram_mib >= DEFAULT_MIN_RAM_MIB {
        return Recommendation::Recommended { model: default, reason: format!("{} de {gpu_word}: cabe {} entero.", gb(vram), default.name) };
    }
    if vram >= LIGHT_MIN_FREE_MIB && m.ram_mib >= LIGHT_MIN_RAM_MIB {
        let why = if vram >= DEFAULT_MIN_FREE_MIB {
            format!("Con {} de memoria del equipo, mejor un modelo ligero.", gb(m.ram_mib))
        } else {
            format!("{} de {gpu_word}: no cabe {}, sí uno ligero.", gb(vram), default.name)
        };
        return Recommendation::Light { model: light, reason: why };
    }
    let no_gpu = if m.unified_memory && vram == 0 {
        format!("Con {} de memoria no queda bastante memoria para la gráfica", gb(m.ram_mib))
    } else if vram == 0 {
        "Sin tarjeta gráfica que sirva".to_string()
    } else {
        format!("Solo {} de {gpu_word}", gb(vram))
    };
    if m.avx2 == Some(false) {
        return Recommendation::Cannot { reason: format!("{no_gpu} y el procesador no tiene AVX2: el modelo iría demasiado lento.") };
    }
    if m.ram_mib >= CPU_MIN_RAM_MIB {
        return Recommendation::BackgroundOnly {
            model: light,
            reason: format!("{no_gpu}: el procesador puede encargarse de la memoria y del índice, no del chat. Para chatear usa Ollama, LM Studio o una clave."),
        };
    }
    Recommendation::Cannot { reason: format!("{no_gpu}; para usar el procesador hacen falta 16 GB de memoria (hay {}).", gb(m.ram_mib)) }
}

#[cfg(test)]
mod tests {
    use super::*;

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
