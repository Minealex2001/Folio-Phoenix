//! Notebooks of the old Flutter app («Folio anterior»), encrypted or not, read-only.
//!
//! What follows is the format as the old app's code defines it (FolioApp, read-only reference):
//!
//! * A notebook is a folder `<support>/folio_vaults/<id>/` (`lib/data/vault_paths.dart`), where
//!   `<support>` is path_provider's application support folder: `%APPDATA%\Folio` on Windows,
//!   `~/.local/share/com.example.folio` (or `folio`) on Linux, and on macOS
//!   `~/Library/Containers/com.minealexgames.folio.macos/Data/Library/Application Support/
//!   com.minealexgames.folio.macos` (sandboxed) or `~/Library/Application Support/<bundle id>`.
//!   Very old installs kept one notebook in `<support>/folio_vault/`. Display names live in the
//!   app's preferences (`shared_preferences.json`, key `flutter.folio_vault_registry_v1`; on macOS
//!   the same key in its defaults file `<Library>/Preferences/<bundle id>.plist`).
//! * `vault.mode`: `plain` or `encrypted` (missing = encrypted; `VaultRepository.isPlaintextVault`).
//! * `vault.keys` (`VaultCrypto.wrapDek`, `lib/crypto/vault_crypto.dart`): the 32-byte data key
//!   (DEK) wrapped with a password key: `[version 1][salt 16][nonce 12][AES-256-GCM(DEK) 32][tag 16]`
//!   = 77 bytes, version 1 «Balanceado» Argon2id m=47104 KiB t=3 p=1, version 2 «Reforzado»
//!   m=65536 KiB t=4 p=1. Blobs from before versioning have no version byte (76 bytes) and use
//!   m=19456 KiB t=2 p=1. Argon2id (v0x13) over the password's raw UTF-8 bytes (no normalisation),
//!   salt = the 16 bytes, 32-byte output; no secret, no associated data.
//! * Format 0 («v0», monolithic): `vault.bin` = `[nonce 12][AES-256-GCM(JSON) …][tag 16]` with the
//!   DEK, no associated data (`VaultCrypto.encryptPayload`), the whole `VaultPayload` as one JSON
//!   document (`lib/data/vault_payload.dart`, schema versions 1..16); plain notebooks keep the JSON
//!   itself. One AEAD message: it can only be authenticated whole, so it is decrypted in memory.
//! * Format 1 («v1», `vault.format` = `1`, or a `repo/tree.json`): the old app migrated every
//!   notebook it opened (`VaultSession._ensureV1AndLoad`, `VaultMigrationTool.migrateVault`) into
//!   the `repo/` tree that [`Store::import_v1`] reads, and from then on writes only that tree —
//!   **in clear, also for encrypted notebooks** (`VaultLocalStorage.decomposeAndStoreAt`).
//!   `vault.keys` stays; `vault.bin` stays as a stale copy. The password is still checked here.
//! * Attachments: `<vault>/attachments/<name>`, never encrypted by the old app.
//! * `.bak` copies (`AtomicFileWriter.backupPathFor`) of `vault.keys` / `vault.bin` are tried when
//!   the main file fails, as the old app does. Password change rewraps the same DEK; there is no
//!   recovery key for local notebooks.

use crate::roles::Action;
use folio_i18n::tr;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use web_time::Instant;

use aes_gcm::aead::{AeadInOut, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use anyhow::{Result, anyhow};
use folio_core::{Block, PageMeta, canonicalize_json_line};
use serde_json::{Map, Value};
use zeroize::Zeroizing;

use crate::store::Store;
use crate::v1io::{
    Cancelled, ImportReport, V1Source, left_ai_chats, left_comments, left_history, left_integrations, left_profiles,
    left_templates,
};

const SALT: usize = 16;
const NONCE: usize = 12;
const TAG: usize = 16;
const LEGACY_WRAP: usize = SALT + NONCE + 32 + TAG;

/// How the old notebook is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OldFormat {
    /// `vault.bin`, one JSON document (format 0).
    Monolithic,
    /// The `repo/` tree (format 1).
    Tree,
}

/// One old notebook, as seen without its password (only file names, sizes and headers).
#[derive(Debug, Clone)]
pub struct OldVault {
    pub dir: PathBuf,
    pub id: String,
    /// From the old app's list of notebooks, if it could be read.
    pub name: Option<String>,
    pub encrypted: bool,
    /// Argon2id profile of `vault.keys`: 0 old (no version byte), 1 «Balanceado», 2 «Reforzado».
    pub kdf: Option<u8>,
    pub format: OldFormat,
    /// Last change of its content files (ms since the epoch).
    pub modified_ms: Option<i64>,
    /// Size of the notebook folder, attachments included.
    pub bytes: u64,
}

impl OldVault {
    /// The name to show: the old app's one, or a neutral one from the folder.
    pub fn label(&self) -> String {
        match &self.name {
            Some(n) if !n.trim().is_empty() => n.trim().to_string(),
            _ => tr!("store-oldvault-label", id = self.id.chars().take(8).collect::<String>()),
        }
    }
}

/// Why an old notebook could not be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OldVaultError {
    /// The password does not open `vault.keys` (or `vault.keys` is damaged: AES-GCM cannot tell).
    WrongPassword,
    /// The files are missing or damaged; the text says which.
    Damaged(String),
}

impl std::fmt::Display for OldVaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongPassword => f.write_str(&tr!("store-oldvault-wrong-password")),
            Self::Damaged(s) => f.write_str(&tr!("store-oldvault-damaged", detail = s.as_str())),
        }
    }
}

impl std::error::Error for OldVaultError {}

/// The data key of an unlocked old notebook (wiped when dropped).
pub struct OldKey(Zeroizing<[u8; 32]>);

/// Stages reported by [`Store::import_old_vault`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OldStage {
    /// Decrypting and reading `vault.bin` (no measurable progress).
    Reading,
    /// Pages: (done, total).
    Pages,
    /// Attachments (no measurable progress).
    Attachments,
}

/// Progress callback: stage, done, total; return false to cancel.
pub type OldProgress<'a> = &'a mut dyn FnMut(OldStage, usize, usize) -> bool;

// ------------------------------------------------------------------------------- discovery

/// The old app's support folders that exist on this machine (see the module docs).
pub fn old_app_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        // path_provider_windows: RoamingAppData \ [CompanyName \] ProductName; the app's
        // CompanyName is empty, ProductName «Folio».
        v.extend(dirs::config_dir().map(|d| d.join("Folio")));
    } else if cfg!(target_os = "macos") {
        let id = "com.minealexgames.folio.macos";
        if let Some(h) = dirs::home_dir() {
            v.push(h.join("Library/Containers").join(id).join("Data/Library/Application Support").join(id));
            v.push(h.join("Library/Application Support").join(id));
        }
    } else if let Some(d) = dirs::data_dir() {
        // path_provider_linux: $XDG_DATA_HOME/<application id>, or the executable name.
        v.push(d.join("com.example.folio"));
        v.push(d.join("folio"));
    }
    v.retain(|d| d.is_dir());
    v
}

/// Old notebooks under `dir`: an old-app support folder, its `folio_vaults`, or one notebook
/// folder. Reads no content: only `vault.mode`, `vault.format`, the size and first byte of
/// `vault.keys`, whether `repo/tree.json` exists, and the names list of the old app.
pub fn find_old_vaults(dir: &Path) -> Vec<OldVault> {
    if is_vault_dir(dir) {
        return probe_old_vault(dir).into_iter().collect();
    }
    let (support, container) = if dir.file_name().is_some_and(|n| n == "folio_vaults") {
        (dir.parent().map(Path::to_path_buf), dir.to_path_buf())
    } else {
        (Some(dir.to_path_buf()), dir.join("folio_vaults"))
    };
    let names = support.as_deref().map(registry_names).unwrap_or_default();
    let mut dirs: Vec<PathBuf> = fs::read_dir(&container)
        .map(|rd| rd.flatten().map(|e| e.path()).filter(|p| is_vault_dir(p)).collect())
        .unwrap_or_default();
    dirs.sort();
    if let Some(s) = &support {
        let legacy = s.join("folio_vault");
        if is_vault_dir(&legacy) {
            dirs.push(legacy);
        }
    }
    let mut out: Vec<OldVault> = dirs.iter().filter_map(|d| probe_old_vault(d).ok()).collect();
    for v in &mut out {
        v.name = names.get(&v.id).cloned();
    }
    out.sort_by(|a, b| b.modified_ms.cmp(&a.modified_ms));
    out
}

fn is_vault_dir(d: &Path) -> bool {
    d.join("vault.bin").is_file() || d.join("vault.keys").is_file() || d.join("repo").join("tree.json").is_file()
}

/// The old app's preferences key that lists its notebooks (`VaultRegistry._vaultsJsonKey` with the
/// `flutter.` prefix the legacy `SharedPreferences` adds).
const REGISTRY_KEY: &str = "flutter.folio_vault_registry_v1";

/// `id -> display name` from the old app's preferences, if readable: `shared_preferences.json` in
/// its support folder (Windows, Linux), or on macOS its defaults `.plist`
/// (`UserDefaults.standard`: `<Library>/Preferences/<bundle id>.plist`, the support folder being
/// `<Library>/Application Support/<bundle id>`, inside the app's container when sandboxed).
fn registry_names(support: &Path) -> HashMap<String, String> {
    let list = registry_json(support).or_else(|| registry_plist(support));
    let mut out = HashMap::new();
    if let Some(Ok(Value::Array(entries))) = list.map(|l| serde_json::from_str::<Value>(&l)) {
        for e in entries {
            if let (Some(id), Some(name)) = (e.get("id").and_then(Value::as_str), e.get("displayName").and_then(Value::as_str)) {
                // a notebook moved to the old app's bin is still listed, with its name
                out.insert(id.to_string(), name.to_string());
            }
        }
    }
    out
}

fn registry_json(support: &Path) -> Option<String> {
    let bytes = fs::read(support.join("shared_preferences.json")).ok()?;
    let Ok(Value::Object(prefs)) = serde_json::from_slice::<Value>(&bytes) else { return None };
    prefs.get(REGISTRY_KEY)?.as_str().map(str::to_string)
}

/// macOS may hold recent changes in memory for a few seconds before writing the file; a missing
/// or unreadable one only means the neutral names.
fn registry_plist(support: &Path) -> Option<String> {
    let id = support.file_name()?.to_str()?;
    let file = support.parent()?.parent()?.join("Preferences").join(format!("{id}.plist"));
    let md = fs::metadata(&file).ok()?;
    // a preferences file is small; refuse anything absurd before parsing it
    if !md.is_file() || md.len() > 16 * 1024 * 1024 {
        return None;
    }
    let v = plist::Value::from_file(&file).ok()?;
    v.as_dictionary()?.get(REGISTRY_KEY)?.as_string().map(str::to_string)
}

/// Look at one old notebook folder without its password.
pub fn probe_old_vault(dir: &Path) -> Result<OldVault, OldVaultError> {
    if !is_vault_dir(dir) {
        return Err(OldVaultError::Damaged(tr!("store-oldvault-d-not-folder")));
    }
    let mode = fs::read_to_string(dir.join("vault.mode")).unwrap_or_default();
    let encrypted = mode.trim().to_lowercase() != "plain";
    // VaultMigrationTool.readTreeFormatVersion: the marker, else «is there a tree».
    let tree = dir.join("repo").join("tree.json").is_file();
    let format = match fs::read_to_string(dir.join("vault.format")).ok().and_then(|s| s.trim().parse::<i64>().ok()) {
        Some(1) => OldFormat::Tree,
        Some(_) => OldFormat::Monolithic,
        None if tree => OldFormat::Tree,
        None => OldFormat::Monolithic,
    };
    let kdf = if encrypted {
        let keys = read_first(dir, "vault.keys").ok_or_else(|| OldVaultError::Damaged(tr!("store-oldvault-d-no-keys")))?;
        Some(wrap_version(&keys)?)
    } else {
        None
    };
    let (mut bytes, mut modified) = (0u64, None::<i64>);
    walk(dir, &mut |p, md| {
        bytes += md.len();
        let content = p.file_name().is_some_and(|n| n == "vault.bin" || n == "meta.json" || n == "blocks.jsonl" || n == "tree.json");
        if content && let Some(ms) = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()) {
            modified = modified.max(Some(ms.as_millis() as i64));
        }
    });
    Ok(OldVault {
        dir: dir.to_path_buf(),
        id: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        name: None,
        encrypted,
        kdf,
        format,
        modified_ms: modified,
        bytes,
    })
}

fn walk(dir: &Path, f: &mut dyn FnMut(&Path, &fs::Metadata)) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(md) = e.metadata() else { continue };
        if md.is_dir() {
            walk(&e.path(), f);
        } else {
            f(&e.path(), &md);
        }
    }
}

/// The file, or its `.bak` copy if the file is missing.
fn read_first(dir: &Path, name: &str) -> Option<Vec<u8>> {
    fs::read(dir.join(name)).ok().or_else(|| fs::read(dir.join(format!("{name}.bak"))).ok())
}

/// `VaultCrypto.wrapVersion`: by length, then the version byte.
fn wrap_version(w: &[u8]) -> Result<u8, OldVaultError> {
    match w.len() {
        LEGACY_WRAP => Ok(0),
        n if n == LEGACY_WRAP + 1 && (1..=2).contains(&w[0]) => Ok(w[0]),
        _ => Err(OldVaultError::Damaged(tr!("store-oldvault-d-keys"))),
    }
}

// ---------------------------------------------------------------------------------- unlock

/// `(m KiB, t)` of the Argon2id profiles, p = 1 (`VaultCrypto._argon2Legacy/_argon2V1/_argon2V2`).
fn kdf_params(version: u8) -> (u32, u32) {
    match version {
        2 => (65536, 4),
        1 => (47104, 3),
        _ => (19456, 2),
    }
}

fn open_aes_gcm(key: &[u8; 32], nonce: &[u8], ct_and_tag: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    if ct_and_tag.len() < TAG || nonce.len() != NONCE {
        return None;
    }
    let cipher = Aes256Gcm::new(key.into());
    let mut buf = Zeroizing::new(ct_and_tag.to_vec());
    cipher.decrypt_in_place(&Nonce::from(<[u8; NONCE]>::try_from(nonce).ok()?), b"", &mut *buf).ok()?;
    Some(buf)
}

fn unwrap_dek(wrapped: &[u8], password: &str) -> Result<OldKey, OldVaultError> {
    let version = wrap_version(wrapped)?;
    let body = if version == 0 { wrapped } else { &wrapped[1..] };
    let (m, t) = kdf_params(version);
    let params = argon2::Params::new(m, t, 1, Some(32)).map_err(|e| OldVaultError::Damaged(e.to_string()))?;
    let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut kek = Zeroizing::new([0u8; 32]);
    a.hash_password_into(password.as_bytes(), &body[..SALT], &mut *kek).map_err(|e| OldVaultError::Damaged(e.to_string()))?;
    let dek = open_aes_gcm(&kek, &body[SALT..SALT + NONCE], &body[SALT + NONCE..]).ok_or(OldVaultError::WrongPassword)?;
    let key: [u8; 32] = dek.as_slice().try_into().map_err(|_| OldVaultError::Damaged(tr!("store-oldvault-d-key-size")))?;
    Ok(OldKey(Zeroizing::new(key)))
}

/// Check `password` against the notebook's `vault.keys` (then its `.bak`, if different, as
/// `VaultRepository.unlockWithPassword` does). Takes one Argon2id derivation, up to a second.
pub fn unlock_old_vault(v: &OldVault, password: &str) -> Result<OldKey, OldVaultError> {
    let main = fs::read(v.dir.join("vault.keys")).ok();
    let bak = fs::read(v.dir.join("vault.keys.bak")).ok();
    let Some(first) = main.as_ref().or(bak.as_ref()) else {
        return Err(OldVaultError::Damaged(tr!("store-oldvault-d-no-keys")));
    };
    match unwrap_dek(first, password) {
        Ok(k) => Ok(k),
        Err(e) => match (&main, &bak) {
            (Some(m), Some(b)) if m != b => unwrap_dek(b, password).map_err(|_| e),
            _ => Err(e),
        },
    }
}

/// Decrypt one `vault.bin` blob: `[nonce 12][ciphertext][tag 16]`.
fn decrypt_payload(blob: &[u8], key: &OldKey) -> Option<Zeroizing<Vec<u8>>> {
    if blob.len() < NONCE + TAG {
        return None;
    }
    open_aes_gcm(&key.0, &blob[..NONCE], &blob[NONCE..])
}

// ------------------------------------------------------------------------- vault.bin source

/// A monolithic `VaultPayload` turned into what `VaultPayloadToTree.decompose` would write
/// (`lib/git/vault_payload_converters.dart`), kept in memory only.
struct PayloadSource {
    metas: Vec<PageMeta>,
    blocks: HashMap<String, Vec<Block>>,
    tree: HashMap<String, HashMap<String, usize>>,
    vault_meta: Vec<u8>,
    templates: Vec<Value>,
    left_behind: Vec<(&'static str, usize)>,
}

impl V1Source for PayloadSource {
    fn metas(&self) -> Vec<PageMeta> {
        self.metas.clone()
    }
    fn tree_order(&self) -> (HashMap<String, HashMap<String, usize>>, bool) {
        (self.tree.clone(), true)
    }
    fn blocks(&self, page_id: &str) -> Result<Vec<Block>> {
        Ok(self.blocks.get(page_id).cloned().unwrap_or_default())
    }
    fn vault_meta_json(&self) -> Option<Vec<u8>> {
        Some(self.vault_meta.clone())
    }
}

fn non_empty_str(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

fn count(v: Option<&Value>) -> usize {
    match v {
        Some(Value::Array(a)) => a.len(),
        Some(Value::Object(o)) => o.len(),
        _ => 0,
    }
}

/// `VaultPayload.fromJson` + `migrateVaultPayload` + `decompose`, for what the import uses.
fn payload_source(json: &[u8]) -> Result<PayloadSource> {
    let mut root: Map<String, Value> = match serde_json::from_slice(json)? {
        Value::Object(m) => m,
        _ => return Err(anyhow!("{}", tr!("store-oldvault-d-not-object"))),
    };
    let version = root.get("version").and_then(Value::as_i64).unwrap_or(1);
    let pages = match root.remove("pages") {
        Some(Value::Array(a)) => a,
        _ => Vec::new(),
    };
    let mut metas = Vec::with_capacity(pages.len());
    let mut blocks = HashMap::with_capacity(pages.len());
    let mut default_order: HashMap<String, Vec<String>> = HashMap::new();
    for (n, page) in pages.into_iter().enumerate() {
        let Value::Object(mut p) = page else { continue };
        // FolioPage.fromJson
        let id = match p.get("id") {
            Some(Value::String(s)) if !s.is_empty() => s.clone(),
            Some(v) if !v.is_null() && v.to_string() != "\"\"" => v.to_string(),
            _ => format!("page_fallback_{n}"),
        };
        let mut meta = Map::new();
        meta.insert("id".into(), Value::String(id.clone()));
        let title = p.get("title").and_then(Value::as_str).unwrap_or("Untitled").to_string();
        meta.insert("title".into(), Value::String(title));
        if let Some(e) = non_empty_str(p.get("emoji")) {
            meta.insert("emoji".into(), Value::String(e));
        }
        let parent = p.get("parentId").and_then(Value::as_str).map(str::to_string);
        if let Some(pid) = &parent {
            meta.insert("parentId".into(), Value::String(pid.clone()));
        }
        if p.get("isFolder").and_then(Value::as_bool) == Some(true) {
            meta.insert("isFolder".into(), Value::Bool(true));
        }
        match p.get("trashedAt") {
            Some(Value::String(s)) if !s.trim().is_empty() => {
                meta.insert("trashedAt".into(), Value::String(s.trim().to_string()));
            }
            Some(Value::Number(n)) => {
                let ms = n.as_f64().unwrap_or(0.0) as i64;
                meta.insert("trashedAt".into(), Value::String(crate::store::iso8601_from_ms(ms)));
            }
            _ => {}
        }
        if let Some(r) = non_empty_str(p.get("collabRoomId")) {
            meta.insert("collabRoomId".into(), Value::String(r));
        }
        for key in ["lastImportInfo", "properties", "tags"] {
            match p.remove(key) {
                Some(v @ Value::Object(_)) if key == "lastImportInfo" => {
                    meta.insert(key.into(), v);
                }
                Some(Value::Array(a)) if !a.is_empty() && key != "lastImportInfo" => {
                    meta.insert(key.into(), Value::Array(a));
                }
                _ => {}
            }
        }
        let mut list: Vec<Block> = match p.remove("blocks") {
            Some(Value::Array(a)) => a.into_iter().filter_map(|b| serde_json::from_value(b).ok()).collect(),
            _ => Vec::new(),
        };
        if list.is_empty() {
            // FolioPage's constructor: a page always has one block
            list.push(serde_json::from_value(serde_json::json!({"id": format!("{id}_b0"), "type": "paragraph", "text": ""}))?);
        }
        default_order.entry(parent.unwrap_or_default()).or_default().push(id.clone());
        metas.push(serde_json::from_value::<PageMeta>(Value::Object(meta))?);
        blocks.insert(id, list);
    }
    // migrateVaultPayload: payloads older than schema 6 had no stored order.
    let mut order: HashMap<String, Vec<String>> = match root.get("pageOrderByParent") {
        Some(Value::Object(o)) => o
            .iter()
            .filter_map(|(k, v)| v.as_array().map(|a| (k.clone(), a.iter().map(|x| x.as_str().map(str::to_string).unwrap_or_else(|| x.to_string())).collect())))
            .collect(),
        _ => HashMap::new(),
    };
    if version < 6 && order.is_empty() {
        order = default_order;
    }
    let tree = order
        .into_iter()
        .map(|(k, ids)| {
            let mut pos = HashMap::new();
            for (i, id) in ids.into_iter().enumerate() {
                pos.entry(id).or_insert(i);
            }
            (k, pos)
        })
        .collect();
    // _writeVaultDir's meta.json
    let mut vm = Map::new();
    vm.insert("displayName".into(), Value::String(root.get("displayName").and_then(Value::as_str).unwrap_or("").trim().to_string()));
    vm.insert("aiActiveChatIndex".into(), root.get("aiActiveChatIndex").cloned().unwrap_or(Value::from(0)));
    vm.insert("syncClock".into(), root.get("syncClock").cloned().unwrap_or(Value::from(0)));
    if count(root.get("pageTombstones")) > 0 {
        vm.insert("pageTombstones".into(), root["pageTombstones"].clone());
    }
    if let Some(Value::Array(ids)) = root.get("mcpReadablePageIds")
        && !ids.is_empty()
    {
        let mut ids = ids.clone();
        ids.sort_by(|a, b| a.as_str().cmp(&b.as_str()));
        vm.insert("mcpReadablePageIds".into(), Value::Array(ids));
    }
    let vault_meta = canonicalize_json_line(&Value::Object(vm).to_string())?.into_bytes();
    let integrations = ["jira", "youtrack", "trello", "github", "gitlab", "slack", "teams", "spotify", "ytMusic", "discord"]
        .iter()
        .filter(|k| root.get(**k).is_some_and(|v| !v.is_null()))
        .count();
    let revisions = match root.get("pageRevisions") {
        Some(Value::Object(o)) => o.values().map(|v| count(Some(v))).sum(),
        _ => 0,
    };
    let left_behind = [
        (left_comments(), count(root.get("comments"))),
        (left_templates(), count(root.get("pageTemplates"))),
        (left_ai_chats(), count(root.get("aiChatThreads"))),
        (left_integrations(), integrations),
        (left_profiles(), count(root.get("localProfiles"))),
        (left_history(), revisions),
    ]
    .into_iter()
    .filter(|(_, n)| *n > 0)
    .collect();
    let templates = root.get("pageTemplates").and_then(Value::as_array).cloned().unwrap_or_default();
    Ok(PayloadSource { metas, blocks, tree, vault_meta, templates, left_behind })
}

// ---------------------------------------------------------------------------------- import

impl Store {
    /// Import an old-app notebook into this (empty) store. `key`: from [`unlock_old_vault`]
    /// (required for an encrypted notebook, also in the tree format, where it proves the
    /// password). The old folder is only read; decrypted data goes nowhere but this store.
    /// A cancel returns [`Cancelled`] (pages rolled back); the caller removes the new notebook.
    pub fn import_old_vault(&mut self, v: &OldVault, key: Option<&OldKey>, progress: OldProgress) -> Result<ImportReport> {
        self.require(Action::Edit)?;
        let t0 = Instant::now();
        folio_log::info("import: old-app notebook", &[("source", v.dir.as_path().into()), ("encrypted", v.encrypted.into()), ("format", folio_log::text(format!("{:?}", v.format)))]);
        let r = self.import_old_vault_inner(v, key, progress);
        match &r {
            Ok(rep) => folio_log::info("import: old-app notebook finished", &[("pages", rep.pages.into()), ("blocks", rep.blocks.into()), ("ms", folio_log::since(t0))]),
            Err(e) if e.downcast_ref::<Cancelled>().is_some() => folio_log::info("import: cancelled", &[("ms", folio_log::since(t0))]),
            Err(e) => folio_log::error("import: old-app notebook failed", &[("source", v.dir.as_path().into()), ("error", folio_log::err(e)), ("ms", folio_log::since(t0))]),
        }
        r
    }

    /// The old app's imported icons (`custom_icon:<id>`): their files are in its own folder
    /// (`custom_icons/<id>.<ext>`), beside the notebooks. Those found become attachments; the others go,
    /// for an icon without its picture says nothing.
    fn bring_icons(&mut self, vault: &Path) -> Result<()> {
        const OLD: &str = "custom_icon:";
        let mut icons: Vec<String> = self
            .conn
            .prepare("SELECT emoji FROM pages WHERE emoji LIKE 'custom_icon:%' UNION SELECT json_extract(extra, '$.icon') FROM blocks WHERE json_extract(extra, '$.icon') LIKE 'custom_icon:%'")?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        icons.sort();
        for icon in icons {
            let id = icon.trim_start_matches(OLD).trim();
            let named = |p: &PathBuf| p.file_stem().is_some_and(|s| s == id);
            let file = vault
                .ancestors()
                .skip(1)
                .take(2)
                .filter_map(|d| fs::read_dir(d.join("custom_icons")).ok())
                .flat_map(|rd| rd.flatten().map(|e| e.path()).filter(named).collect::<Vec<_>>())
                .next();
            let new = file.and_then(|f| match self.add_attachment_file(&f) {
                Ok(a) => Some(a.v1_relative_path()),
                Err(e) => {
                    folio_log::warn("import: an old-app icon could not be read", &[("error", folio_log::err(&e))]);
                    None
                }
            });
            let tx = self.conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            tx.execute("UPDATE pages SET emoji = ?1 WHERE emoji = ?2", rusqlite::params![new, icon])?;
            tx.execute(
                "UPDATE blocks SET extra = CASE WHEN ?1 IS NULL THEN json_remove(extra, '$.icon') ELSE json_set(extra, '$.icon', ?1) END WHERE json_extract(extra, '$.icon') = ?2",
                rusqlite::params![new, icon],
            )?;
            crate::crdt::commit(tx, &mut self.crdt)?;
        }
        Ok(())
    }

    fn import_old_vault_inner(&mut self, v: &OldVault, key: Option<&OldKey>, progress: OldProgress) -> Result<ImportReport> {
        let t0 = Instant::now();
        if v.encrypted && key.is_none() {
            return Err(OldVaultError::WrongPassword.into());
        }
        let repo = v.dir.join("repo");
        let mut rep = match v.format {
            OldFormat::Tree => {
                if !repo.join("tree.json").is_file() {
                    return Err(OldVaultError::Damaged(tr!("store-oldvault-d-no-tree")).into());
                }
                self.import_v1_with(&repo, &mut |d, n| progress(OldStage::Pages, d, n))?
            }
            OldFormat::Monolithic => {
                if !progress(OldStage::Reading, 0, 0) {
                    return Err(Cancelled.into());
                }
                let src = read_monolithic(v, key)?;
                if !progress(OldStage::Reading, 1, 1) {
                    return Err(Cancelled.into());
                }
                let mut rep = self.import_from(&src, &mut |d, n| progress(OldStage::Pages, d, n))?;
                rep.left_behind = src.left_behind.clone();
                self.bring_templates(&src.templates, &mut rep);
                drop(src);
                if !progress(OldStage::Attachments, 0, 0) {
                    return Err(Cancelled.into());
                }
                // `<vault>/attachments` (the path need not exist: only its parent is used)
                self.finish_v1_attachments(&repo, &mut rep);
                rep
            }
        };
        self.bring_icons(&v.dir)?;
        rep.elapsed = t0.elapsed();
        Ok(rep)
    }
}

/// `vault.bin` (or its `.bak` if the main one fails), decrypted and parsed in memory.
fn read_monolithic(v: &OldVault, key: Option<&OldKey>) -> Result<PayloadSource> {
    let mut last: Option<anyhow::Error> = None;
    for name in ["vault.bin", "vault.bin.bak"] {
        let Ok(blob) = fs::read(v.dir.join(name)) else { continue };
        let clear: Zeroizing<Vec<u8>> = match key {
            Some(k) => match decrypt_payload(&blob, k) {
                Some(c) => c,
                None => {
                    last = Some(OldVaultError::Damaged(tr!("store-oldvault-d-decrypt", name = name.to_string())).into());
                    continue;
                }
            },
            None => Zeroizing::new(blob),
        };
        match payload_source(&clear) {
            Ok(s) => return Ok(s),
            Err(e) => last = Some(OldVaultError::Damaged(tr!("store-oldvault-d-unreadable", name = name.to_string(), error = e.to_string())).into()),
        }
    }
    Err(last.unwrap_or_else(|| OldVaultError::Damaged(tr!("store-oldvault-d-no-bin")).into()))
}
