//! The models the embedded engine offers (docs/INVESTIGACION_IA_LOCAL.md §3, §4, §7).
//!
//! Every file is the official GGUF of its publisher or of `ggml-org` on Hugging Face, pinned to a commit of
//! its repository, with the size and SHA-256 of that repository's file listing
//! (`https://huggingface.co/api/models/<repo>/tree/<commit>`, read on 2026-12-14). All are Apache-2.0.
//! EmbeddingGemma-300M is **not** here: its Gemma licence does not allow shipping it; EmbeddingGemma 2 is
//! Apache-2.0. Weights live outside every notebook (`<models dir>/llm/`, see `download.rs`).

use crate::engine::Pooling;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Chat,
    Embedding,
    /// A chat model's vision projector (`mmproj`): with it, llama-server lets that model see pictures.
    Projector,
}

/// How tools are called with this model (study §3): through llama-server's native tool calls, or as JSON
/// constrained by a grammar. Chosen per model: the grammar helps some and breaks others (gpt-oss).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallMode {
    Native,
    JsonGrammar,
}

/// Where a chat model fits (the hardware rule picks between them, `hardware.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    /// The default with a GPU of 10 GB free or more.
    Default,
    /// GPUs of 6-10 GB free, or next to a large Whisper model.
    Light,
    /// Offered only on cards of 16 GB or more and never during a recording.
    Large,
    /// Tests and computers without a GPU; not good enough to act (study §3).
    Tiny,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmbedInfo {
    pub dim: usize,
    /// Put before each question (`query = true`).
    pub query_prefix: &'static str,
    /// Put before each passage of the notebook.
    pub doc_prefix: &'static str,
    pub pooling: Option<Pooling>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModelSpec {
    /// Stable id (preferences, the embedding model id stored next to each vector).
    pub id: &'static str,
    pub name: &'static str,
    /// One line for the picker, in Spanish.
    pub label: &'static str,
    pub repo: &'static str,
    /// The repository commit the size and checksum belong to.
    pub revision: &'static str,
    pub file: &'static str,
    pub bytes: u64,
    pub sha256: &'static str,
    /// SPDX id of the weights' licence.
    pub license: &'static str,
    pub license_url: &'static str,
    pub role: Role,
    /// Context the engine loads it with. Chat models: 16k, so an answer has room after the passages (about half
    /// of it) and can go on when cut; their KV cache is small (Gemma 4 12B: 8 global layers × 1 KV head × 1 KiB
    /// per token ≈ 16 KiB/token, the rest sliding-window), so 16k costs ~130 MiB more than 8k.
    pub ctx: u32,
    /// Chat models: the longest context the model was trained for (`<arch>.context_length` in its GGUF header);
    /// the levels of Ajustes › Quill never go above it. 0 for other roles.
    pub max_ctx: u32,
    /// Chat models: KV cache bytes per token of context with llama-server's default f16 cache, counting only the
    /// layers whose cache grows with the context (full-attention layers; sliding-window and recurrent layers keep a
    /// fixed size, `kv_fixed_mib`). From each GGUF header at the pinned revision (read 2026-12-14):
    /// `2 bytes × (key_length + value_length) × head_count_kv × full layers`.
    pub kv_bytes_per_token: u32,
    /// The part of the cache that does not grow with the context (sliding-window layers), MiB. Informative.
    pub kv_fixed_mib: u32,
    /// Too slow on the processor for the chat (it may still run there for background work).
    pub needs_gpu: bool,
    /// GPU memory it took in the study with 6k tokens of prompt (MiB); 0 = not measured.
    pub vram_mib: u32,
    pub tier: Option<Tier>,
    pub call_mode: Option<CallMode>,
    pub embed: Option<EmbedInfo>,
}

impl ModelSpec {
    /// Its official address on Hugging Face.
    pub fn url(&self) -> String {
        self.url_at(HF_ENDPOINT)
    }
    /// Its address on `endpoint`: Hugging Face or a mirror with the same paths
    /// (`<endpoint>/<repo>/resolve/<revision>/<file>`), such as an organisation's Artifactory or Nexus.
    pub fn url_at(&self, endpoint: &str) -> String {
        format!("{}/{}/resolve/{}/{}", endpoint.trim_end_matches('/'), self.repo, self.revision, self.file)
    }
    /// The picker's one-line description in the interface language (the `label` field is the Spanish reference).
    pub fn label_text(&self) -> String {
        let key = if self.role == Role::Projector {
            "net-llm-model-vision-label".to_string()
        } else {
            let slug: String = self.id.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
            format!("net-llm-model-{slug}")
        };
        if folio_i18n::has(&key) { folio_i18n::tr(&key) } else { self.label.to_string() }
    }
    /// The model's name in the interface language (a vision projector is «<model> vision»).
    pub fn name_text(&self) -> String {
        match self.name.strip_prefix("Visión de ") {
            Some(base) if self.role == Role::Projector => folio_i18n::tr!("net-llm-model-vision-name", model = base),
            _ => self.name.to_string(),
        }
    }
    pub fn size_mb(&self) -> u32 {
        (self.bytes / 1_000_000) as u32
    }
}

/// Where the catalogue's files are published.
pub const HF_ENDPOINT: &str = "https://huggingface.co";

const APACHE: &str = "Apache-2.0";

pub const CHAT_MODELS: [ModelSpec; 4] = [
    ModelSpec {
        id: "gemma-4-12b-it-q4_0",
        name: "Gemma 4 12B",
        label: "El mejor con herramientas; tarjeta gráfica con 10 GB libres",
        repo: "ggml-org/gemma-4-12B-it-GGUF",
        revision: "501d13dba70e3c02b1b12c78fd9e6b08ad413960",
        file: "gemma-4-12B-it-Q4_0.gguf",
        bytes: 7_219_673_216,
        sha256: "3712b9bd32cae83a22f67ee7a4466d8d7a4f21646ac8a07d19bf9418e8767a70",
        license: APACHE,
        license_url: "https://huggingface.co/google/gemma-4-12B-it",
        role: Role::Chat,
        ctx: 16_384,
        max_ctx: 262144,
        kv_bytes_per_token: 16384,
        kv_fixed_mib: 480,
        needs_gpu: true,
        vram_mib: 7775,
        tier: Some(Tier::Default),
        call_mode: Some(CallMode::Native),
        embed: None,
    },
    ModelSpec {
        id: "qwen3.5-4b-q4_k_m",
        name: "Qwen3.5 4B",
        label: "Ligero y rápido; tarjeta gráfica con 6 GB libres",
        repo: "ggml-org/Qwen3.5-4B-GGUF",
        revision: "8d43d974efc48399cb58957ad49c8b26bf5a109c",
        file: "Qwen3.5-4B-Q4_K_M.gguf",
        bytes: 3_032_091_584,
        sha256: "217002fa8008ef4fc6d548353a3aebef055a96e6ff8e0e2c0953ef8254a89c14",
        license: APACHE,
        license_url: "https://huggingface.co/Qwen/Qwen3.5-4B/blob/main/LICENSE",
        role: Role::Chat,
        ctx: 16_384,
        max_ctx: 262144,
        kv_bytes_per_token: 32768,
        kv_fixed_mib: 0,
        needs_gpu: true,
        vram_mib: 3377,
        tier: Some(Tier::Light),
        call_mode: Some(CallMode::Native),
        embed: None,
    },
    ModelSpec {
        id: "gpt-oss-20b-mxfp4",
        name: "gpt-oss 20B",
        label: "Grande; tarjetas de 16 GB y sin grabar reuniones",
        repo: "ggml-org/gpt-oss-20b-GGUF",
        revision: "41e8a94d15d62070b36cf4553a0250717ecf46b8",
        file: "gpt-oss-20b-MXFP4.gguf",
        bytes: 12_109_566_624,
        sha256: "27cd6c432c7672cb812a92f611cf3ba7bbc35928262bb1e1253ff4ee6ae35901",
        license: APACHE,
        license_url: "https://huggingface.co/openai/gpt-oss-20b/blob/main/LICENSE",
        role: Role::Chat,
        ctx: 16_384,
        max_ctx: 131072,
        kv_bytes_per_token: 24576,
        kv_fixed_mib: 0,
        needs_gpu: true,
        vram_mib: 11214,
        tier: Some(Tier::Large),
        // with a JSON grammar it answers "done" without calling the tool (study §3)
        call_mode: Some(CallMode::Native),
        embed: None,
    },
    ModelSpec {
        id: "qwen3.5-0.8b-q8_0",
        name: "Qwen3.5 0.8B",
        label: "Mínimo, para pruebas; no sirve para actuar",
        repo: "ggml-org/Qwen3.5-0.8B-GGUF",
        revision: "1c0b5292de5ccd62235595d1557c0d70d46c3d9d",
        file: "Qwen3.5-0.8B-Q8_0.gguf",
        bytes: 833_590_240,
        sha256: "49738991d8d1441056f9048043a518bf61ff8c83bb51eed9b621358f7797da30",
        license: APACHE,
        license_url: "https://huggingface.co/Qwen/Qwen3.5-0.8B/blob/main/LICENSE",
        role: Role::Chat,
        ctx: 16_384,
        max_ctx: 262144,
        kv_bytes_per_token: 14336,
        kv_fixed_mib: 0,
        needs_gpu: false,
        vram_mib: 1013,
        tier: Some(Tier::Tiny),
        call_mode: Some(CallMode::Native),
        embed: None,
    },
];

pub const EMBED_MODELS: [ModelSpec; 2] = [
    ModelSpec {
        id: "embeddinggemma-2-q8_0",
        name: "EmbeddingGemma 2",
        label: "Búsqueda por significado (recomendado)",
        repo: "ggml-org/embeddinggemma-2-GGUF",
        revision: "6ea3e3a309d12a4779cfda98b8c19800d2d5da71",
        file: "embeddinggemma-2-Q8_0.gguf",
        bytes: 309_855_456,
        sha256: "2188ac1deca4b77dffefd603c2776a9d76d9d74ec01841392982ebb840b09135",
        license: APACHE,
        license_url: "https://huggingface.co/google/embeddinggemma-2",
        role: Role::Embedding,
        ctx: 2048,
        max_ctx: 0,
        kv_bytes_per_token: 0,
        kv_fixed_mib: 0,
        needs_gpu: false,
        vram_mib: 1525,
        tier: None,
        call_mode: None,
        // prompts of the model card (google/embeddinggemma-2, "Prompt instructions": search result)
        embed: Some(EmbedInfo { dim: 768, query_prefix: "task: search result | query: ", doc_prefix: "title: none | text: ", pooling: None }),
    },
    ModelSpec {
        id: "qwen3-embedding-0.6b-q8_0",
        name: "Qwen3 Embedding 0.6B",
        label: "Búsqueda por significado (alternativa)",
        repo: "Qwen/Qwen3-Embedding-0.6B-GGUF",
        revision: "370f27d7550e0def9b39c1f16d3fbaa13aa67728",
        file: "Qwen3-Embedding-0.6B-Q8_0.gguf",
        bytes: 639_150_592,
        sha256: "06507c7b42688469c4e7298b0a1e16deff06caf291cf0a5b278c308249c3e439",
        license: APACHE,
        license_url: "https://huggingface.co/Qwen/Qwen3-Embedding-0.6B",
        role: Role::Embedding,
        ctx: 2048,
        max_ctx: 0,
        kv_bytes_per_token: 0,
        kv_fixed_mib: 0,
        needs_gpu: false,
        vram_mib: 2016,
        tier: None,
        call_mode: None,
        // the model card: an instruction (in English) on the query side only, last-token pooling
        embed: Some(EmbedInfo {
            dim: 1024,
            query_prefix: "Instruct: Given a question, retrieve the notes that answer it\nQuery: ",
            doc_prefix: "",
            pooling: Some(Pooling::Last),
        }),
    },
];

/// The vision projectors (`mmproj`) of the chat models that see pictures, from the same `ggml-org` repository and
/// commit as the model (sizes and SHA-256 of `https://huggingface.co/api/models/<repo>/tree/<commit>`, read on
/// 2026-12-14). llama-server loads one with `--mmproj` and then takes `image_url` parts in Chat Completions
/// (<https://github.com/ggml-org/llama.cpp/blob/master/docs/multimodal.md>). Q8_0, the smaller of the two the repo
/// offers. gpt-oss 20B is text only: no projector.
pub const PROJECTORS: [(&str, ModelSpec); 3] = [
    (
        "gemma-4-12b-it-q4_0",
        ModelSpec {
            id: "mmproj-gemma-4-12b-it-q8_0",
            name: "Visión de Gemma 4 12B",
            label: "Para que el modelo vea imágenes",
            repo: "ggml-org/gemma-4-12B-it-GGUF",
            revision: "501d13dba70e3c02b1b12c78fd9e6b08ad413960",
            file: "mmproj-gemma-4-12B-it-Q8_0.gguf",
            bytes: 158_987_648,
            sha256: "6b1088334bda27d7f293dcf426c0efaf1f1f20b65415ea354b695dbed9a0d65d",
            license: APACHE,
            license_url: "https://huggingface.co/google/gemma-4-12B-it",
            role: Role::Projector,
            ctx: 0,
            max_ctx: 0,
            kv_bytes_per_token: 0,
            kv_fixed_mib: 0,
            needs_gpu: false,
            vram_mib: 0,
            tier: None,
            call_mode: None,
            embed: None,
        },
    ),
    (
        "qwen3.5-4b-q4_k_m",
        ModelSpec {
            id: "mmproj-qwen3.5-4b-q8_0",
            name: "Visión de Qwen3.5 4B",
            label: "Para que el modelo vea imágenes",
            repo: "ggml-org/Qwen3.5-4B-GGUF",
            revision: "8d43d974efc48399cb58957ad49c8b26bf5a109c",
            file: "mmproj-Qwen3.5-4B-Q8_0.gguf",
            bytes: 366_894_560,
            sha256: "5a5ba634d46f9888599963bfc52194eadf099e1efdbee46d71957d911cf62654",
            license: APACHE,
            license_url: "https://huggingface.co/Qwen/Qwen3.5-4B/blob/main/LICENSE",
            role: Role::Projector,
            ctx: 0,
            max_ctx: 0,
            kv_bytes_per_token: 0,
            kv_fixed_mib: 0,
            needs_gpu: false,
            vram_mib: 0,
            tier: None,
            call_mode: None,
            embed: None,
        },
    ),
    (
        "qwen3.5-0.8b-q8_0",
        ModelSpec {
            id: "mmproj-qwen3.5-0.8b-q8_0",
            name: "Visión de Qwen3.5 0.8B",
            label: "Para que el modelo vea imágenes",
            repo: "ggml-org/Qwen3.5-0.8B-GGUF",
            revision: "1c0b5292de5ccd62235595d1557c0d70d46c3d9d",
            file: "mmproj-Qwen3.5-0.8B-Q8_0.gguf",
            bytes: 115_923_616,
            sha256: "6c956be1be0cedf25f0c0452c0ec3d084608a5207ffca064f28ced88ace4d84d",
            license: APACHE,
            license_url: "https://huggingface.co/Qwen/Qwen3.5-0.8B/blob/main/LICENSE",
            role: Role::Projector,
            ctx: 0,
            max_ctx: 0,
            kv_bytes_per_token: 0,
            kv_fixed_mib: 0,
            needs_gpu: false,
            vram_mib: 0,
            tier: None,
            call_mode: None,
            embed: None,
        },
    ),
];

/// The vision projector of a chat model of the catalogue, if it has one (`None`: the model does not see pictures).
pub fn vision_for(chat_id: &str) -> Option<&'static ModelSpec> {
    PROJECTORS.iter().find(|(id, _)| *id == chat_id).map(|(_, p)| p)
}

pub const DEFAULT_CHAT: &str = "gemma-4-12b-it-q4_0";
pub const LIGHT_CHAT: &str = "qwen3.5-4b-q4_k_m";
pub const LARGE_CHAT: &str = "gpt-oss-20b-mxfp4";
pub const TINY_CHAT: &str = "qwen3.5-0.8b-q8_0";
pub const DEFAULT_EMBED: &str = "embeddinggemma-2-q8_0";

pub fn all() -> impl Iterator<Item = &'static ModelSpec> {
    CHAT_MODELS.iter().chain(EMBED_MODELS.iter())
}

pub fn by_id(id: &str) -> Option<&'static ModelSpec> {
    all().find(|m| m.id == id)
}

/// `by_id` for ids that are constants of this module.
pub fn get(id: &str) -> &'static ModelSpec {
    by_id(id).unwrap_or_else(|| panic!("model {id} is not in the catalogue"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalogue_is_sane() {
        let mut ids = std::collections::HashSet::new();
        for m in all() {
            assert!(ids.insert(m.id), "duplicate {}", m.id);
            assert_eq!(m.sha256.len(), 64, "{}", m.id);
            assert!(m.sha256.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
            assert_eq!(m.revision.len(), 40, "{}", m.id);
            assert!(m.file.ends_with(".gguf"));
            assert!(m.url().starts_with("https://huggingface.co/") && m.url().ends_with(m.file));
            assert_eq!(m.license, "Apache-2.0", "{}: only redistributable licences", m.id);
            assert!(!m.file.to_ascii_lowercase().contains("embeddinggemma-300m"), "Gemma licence");
            assert_eq!(m.embed.is_some(), m.role == Role::Embedding);
            assert_eq!(m.call_mode.is_some(), m.role == Role::Chat);
            assert!(m.bytes > 100_000_000);
        }
        for id in [DEFAULT_CHAT, LIGHT_CHAT, LARGE_CHAT, TINY_CHAT, DEFAULT_EMBED] {
            assert!(by_id(id).is_some(), "{id}");
        }
        assert_eq!(get(DEFAULT_CHAT).tier, Some(Tier::Default));
        for (chat, p) in &PROJECTORS {
            let m = get(chat);
            assert_eq!((p.repo, p.revision, p.role), (m.repo, m.revision, Role::Projector), "{chat}");
            assert!(p.file.starts_with("mmproj-") && p.sha256.len() == 64 && by_id(p.id).is_none());
        }
        assert!(vision_for(DEFAULT_CHAT).is_some() && vision_for(LARGE_CHAT).is_none());
        assert_eq!(get(DEFAULT_EMBED).embed.unwrap().dim, 768);
    }
}
