//! Folio's third-party licence inventory, notices and check.
//!
//! `./x.ps1 licenses` (or, on any system, `cargo run -p folio-licenses`) writes:
//! - `THIRD-PARTY-NOTICES.md`: every licence text Folio's binaries need, grouped by licence;
//! - `crates/app/assets/third_party.json`: the same, embedded in the app («Acerca de Folio»);
//! - `licenses/INVENTARIO.md`: what is compiled into each binary per system, and what is not distributed.
//!
//! `--check` builds the same in memory and fails if a committed file is stale. Either way it fails when a
//! crate's licence is not in `about.toml` `accepted` (cargo-about does that check) or a non-crate component
//! (`licenses/extra.json`) has a licence outside the allow-lists or is tied to a crate version that changed.
//!
//! Crates and their licence texts come from cargo-about (`cargo install --locked cargo-about --features cli`);
//! which crate goes into which binary on which system comes from `cargo metadata --filter-platform`, and the
//! two are cross-checked.

use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

struct Bin {
    name: &'static str,
    /// What cargo-about scans (the binary's package).
    about_manifest: &'static str,
    /// The workspace for `cargo metadata` and its lock file.
    workspace: &'static str,
    lock: &'static str,
    root: &'static str,
}

const BINS: [Bin; 4] = [
    Bin { name: "folio", about_manifest: "crates/app/Cargo.toml", workspace: "Cargo.toml", lock: "Cargo.lock", root: "folio-app" },
    Bin {
        name: "folio-meeting-worker",
        about_manifest: "crates/meeting-worker/Cargo.toml",
        workspace: "crates/meeting-worker/Cargo.toml",
        lock: "crates/meeting-worker/Cargo.lock",
        root: "folio-meeting-worker",
    },
    // Quill's engine worker (it starts the bundled llama-server, listed in licenses/extra.json)
    Bin {
        name: "folio-llm-worker",
        about_manifest: "crates/llm-worker/Cargo.toml",
        workspace: "Cargo.toml",
        lock: "Cargo.lock",
        root: "folio-llm-worker",
    },
    // The core of the Android app (what is written in Kotlin, in licenses/extra.json)
    Bin { name: ANDROID, about_manifest: "crates/mobile/Cargo.toml", workspace: "Cargo.toml", lock: "Cargo.lock", root: "folio-mobile" },
];

const ANDROID: &str = "folio-android";

const OUT_NOTICES: &str = "THIRD-PARTY-NOTICES.md";
const OUT_DATA: &str = "crates/app/assets/third_party.json";
const OUT_INVENTORY: &str = "licenses/INVENTARIO.md";

fn main() {
    let check = std::env::args().any(|a| a == "--check");
    match run(check) {
        Ok(()) => {}
        Err(e) => {
            eprintln!("licenses: {e:#}");
            std::process::exit(1);
        }
    }
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("repository root")
}

fn run(check: bool) -> Result<()> {
    let root = repo();
    let about_toml = std::fs::read_to_string(root.join("about.toml")).context("about.toml")?;
    let accepted = string_array(&about_toml, "accepted");
    let targets = string_array(&about_toml, "targets");
    if accepted.is_empty() || targets.is_empty() {
        bail!("about.toml: `accepted` and `targets` must not be empty");
    }
    let extra: Value = serde_json::from_str(&std::fs::read_to_string(root.join("licenses/extra.json")).context("licenses/extra.json")?)?;
    let mut allowed: BTreeSet<String> = accepted.iter().map(|a| a.split(" WITH ").next().unwrap().to_string()).collect();
    allowed.extend(extra["accepted_assets"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)));

    let mut inv = Inventory::default();
    for bin in &BINS {
        eprintln!("licenses: {} ...", bin.name);
        let about = cargo_about(&root, bin)?;
        let pkgs = packages(&cargo_metadata(&root, bin.workspace)?)?;
        let mut shipped_all = BTreeSet::new();
        // The browser only gets the app, and a phone its own.
        for t in targets.iter().filter(|t| match os_of(t) {
            "web" => bin.name == "folio",
            os => (os == "android") == (bin.name == ANDROID),
        }) {
            let os = os_of(t);
            // cargo tree applies the real feature resolution per target (cargo metadata's resolve and
            // cargo-about both over-include optional dependencies)
            let shipped = cargo_tree(&root, bin.workspace, &["-p", bin.root], t, "normal")?;
            let built = cargo_tree(&root, bin.workspace, &["-p", bin.root], t, "normal,build")?;
            let all = cargo_tree(&root, bin.workspace, &["--workspace"], t, "all")?;
            for key in &all {
                let Some(p) = pkgs.get(key) else { continue };
                if p.local {
                    continue;
                }
                let class = if shipped.contains(key) {
                    shipped_all.insert(key.clone());
                    Class::Shipped
                } else if built.contains(key) {
                    Class::Build
                } else {
                    Class::Dev
                };
                if class != Class::Dev {
                    inv.built.insert(key.clone(), p.manifest.clone());
                }
                inv.seen(bin.name, os, key.clone(), class, p);
            }
        }
        inv.absorb_about(bin.name, &about, &shipped_all)?;
        inv.locks.insert(bin.name.to_string(), lock_packages(&std::fs::read_to_string(root.join(bin.lock)).context(bin.lock)?));
    }
    let crate_texts: Value = serde_json::from_str(&std::fs::read_to_string(root.join("licenses/crate-texts.json")).context("licenses/crate-texts.json")?)?;
    inv.add_notice_files(&root, &crate_texts)?;
    inv.add_extras(&root, &extra, &allowed)?;

    let outputs = [(OUT_NOTICES, inv.notices()), (OUT_DATA, inv.data()), (OUT_INVENTORY, inv.inventory(&targets))];
    if check {
        let stale: Vec<&str> = outputs
            .iter()
            .filter(|(p, s)| std::fs::read_to_string(root.join(p)).map(|old| old.replace("\r\n", "\n") != *s).unwrap_or(true))
            .map(|(p, _)| *p)
            .collect();
        if !stale.is_empty() {
            bail!("out of date, run `./x.ps1 licenses` (or `cargo run -p folio-licenses`) and commit: {}", stale.join(", "));
        }
        eprintln!("licenses: up to date ({} components)", inv.comps.len());
    } else {
        for (p, s) in &outputs {
            std::fs::write(root.join(p), s).with_context(|| p.to_string())?;
        }
        eprintln!("licenses: wrote {} components to {}", inv.comps.len(), outputs.map(|o| o.0).join(", "));
    }
    Ok(())
}

// ---------------------------------------------------------------- external tools

fn cargo_about(root: &Path, bin: &Bin) -> Result<Value> {
    let exe = std::env::var("CARGO_ABOUT").unwrap_or_else(|_| "cargo-about".into());
    // to a file: cargo-about refuses to write to a redirected stdout under PowerShell
    let file = std::env::temp_dir().join(format!("folio-licenses-{}-{}.json", bin.name, std::process::id()));
    let out = Command::new(&exe)
        .current_dir(root)
        .env("CARGO", std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
        .args(["generate", "--format", "json", "--locked", "--fail", "-c", "about.toml", "-m", bin.about_manifest, "-o"])
        .arg(&file)
        .output()
        .with_context(|| format!("cannot run {exe}: install it with `cargo install --locked cargo-about --features cli`"))?;
    let json = std::fs::read(&file);
    let _ = std::fs::remove_file(&file);
    if !out.status.success() {
        bail!("cargo-about failed for {} (a licence outside about.toml `accepted`, or an unknown one):\n{}", bin.name, String::from_utf8_lossy(&out.stderr));
    }
    Ok(serde_json::from_slice(&json.context("cargo-about output")?)?)
}

fn cargo(root: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let out = Command::new(cargo).current_dir(root).args(args).output()?;
    if !out.status.success() {
        bail!("cargo {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr));
    }
    Ok(out.stdout)
}

fn cargo_metadata(root: &Path, manifest: &str) -> Result<Value> {
    Ok(serde_json::from_slice(&cargo(root, &["metadata", "--format-version", "1", "--locked", "--manifest-path", manifest])?)?)
}

/// (name, version) of every package `cargo tree` prints for `sel` on `target` following `edges`.
fn cargo_tree(root: &Path, manifest: &str, sel: &[&str], target: &str, edges: &str) -> Result<BTreeSet<(String, String)>> {
    let mut args = vec!["tree", "--locked", "--manifest-path", manifest, "--target", target, "-e", edges, "--prefix", "none", "-f", "{p}"];
    args.extend_from_slice(sel);
    Ok(tree_packages(&String::from_utf8_lossy(&cargo(root, &args)?)))
}

fn tree_packages(out: &str) -> BTreeSet<(String, String)> {
    out.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let (n, v) = (w.next()?, w.next()?.strip_prefix('v')?);
            Some((n.to_string(), v.to_string()))
        })
        .collect()
}

fn packages(meta: &Value) -> Result<HashMap<(String, String), Pkg>> {
    let mut out = HashMap::new();
    for p in meta["packages"].as_array().context("packages")? {
        let s = |k: &str| p[k].as_str().unwrap_or("").to_string();
        out.insert((s("name"), s("version")), Pkg { local: p["source"].is_null() && !is_vendored(&s("manifest_path")), license: s("license"), manifest: s("manifest_path") });
    }
    Ok(out)
}

fn os_of(triple: &str) -> &'static str {
    if triple.contains("windows") {
        "windows"
    } else if triple.contains("apple") {
        "macos"
    } else if triple.contains("wasm") {
        "web"
    } else if triple.contains("android") {
        "android"
    } else {
        "linux"
    }
}

/// The strings of `key = [ "a", "b" ]` in a TOML file (enough for about.toml; comments allowed).
fn string_array(toml: &str, key: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in toml.lines() {
        let l = line.split('#').next().unwrap_or("").trim();
        if !inside {
            if let Some(rest) = l.strip_prefix(key).map(str::trim_start).and_then(|r| r.strip_prefix('=')) {
                inside = true;
                collect_strings(rest, &mut out);
                if rest.contains(']') {
                    break;
                }
            }
        } else {
            collect_strings(l, &mut out);
            if l.contains(']') {
                break;
            }
        }
    }
    out
}

fn collect_strings(s: &str, out: &mut Vec<String>) {
    let mut parts = s.split('"');
    parts.next();
    while let (Some(v), _) = (parts.next(), parts.next()) {
        out.push(v.to_string());
    }
}

/// `name version` of every package that comes from a registry or git (not Folio's own crates).
fn lock_packages(lock: &str) -> Vec<String> {
    let mut out = BTreeSet::new();
    for block in lock.split("[[package]]").skip(1) {
        let field = |k: &str| block.lines().find_map(|l| l.strip_prefix(k).and_then(|r| r.trim().strip_prefix('=')).map(|v| v.trim().trim_matches('"').to_string()));
        if let (Some(n), Some(v)) = (field("name "), field("version ")) {
            if field("source ").is_some() || vendored_names().contains(&n) {
                out.insert(format!("{n} {v}"));
            }
        }
    }
    out.into_iter().collect()
}

/// A third-party crate copied into `vendor/` and used with `[patch]` (see vendor/*/FOLIO.md): still
/// third-party, although it has no registry source.
fn is_vendored(manifest: &str) -> bool {
    let m = manifest.replace('\\', "/");
    m.contains("/vendor/") && !m.contains("/crates/")
}

/// Names of the crates in `vendor/` at the workspace root.
fn vendored_names() -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor");
    std::fs::read_dir(root).map(|d| d.flatten().filter(|e| e.path().join("Cargo.toml").is_file()).map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default()
}

struct Pkg {
    local: bool,
    license: String,
    manifest: String,
}

// ---------------------------------------------------------------- inventory

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Class {
    Shipped,
    Build,
    Dev,
}

#[derive(Default)]
struct Comp {
    name: String,
    version: String,
    license: String,
    kind: String,
    url: String,
    note: String,
    bins: BTreeSet<String>,
    os: BTreeSet<String>,
    texts: BTreeSet<usize>,
    manifest: String,
}

struct Text {
    license: String,
    title: String,
    body: String,
}

#[derive(Default)]
struct Inventory {
    comps: BTreeMap<(String, String), Comp>,
    /// Crates not distributed: (bin, class, name, version) -> (licence, systems)
    other: BTreeMap<(String, Class, String, String), (String, BTreeSet<String>)>,
    texts: Vec<Text>,
    text_ix: HashMap<(String, String), usize>,
    locks: BTreeMap<String, Vec<String>>,
    /// Listed by cargo-about (optional dependencies) but not compiled: (bin, name, version)
    not_compiled: BTreeSet<(String, String, String)>,
    /// Every crate compiled for a binary (shipped or build-time, e.g. a vendored C library): its manifest
    built: BTreeMap<(String, String), String>,
}

impl Inventory {
    fn seen(&mut self, bin: &str, os: &str, key: (String, String), class: Class, p: &Pkg) {
        if class == Class::Shipped {
            let c = self.comps.entry(key.clone()).or_default();
            c.name = key.0;
            c.version = key.1;
            c.kind = "crate".into();
            c.license = p.license.clone();
            c.manifest = p.manifest.clone();
            c.bins.insert(bin.into());
            c.os.insert(os.into());
        } else {
            self.other.entry((bin.into(), class, key.0, key.1)).or_insert_with(|| (p.license.clone(), BTreeSet::new())).1.insert(os.into());
        }
    }

    fn text(&mut self, license: &str, title: &str, body: &str) -> usize {
        let body = body.replace("\r\n", "\n").trim_end().to_string();
        let key = (license.to_string(), body.clone());
        if let Some(i) = self.text_ix.get(&key) {
            return *i;
        }
        self.texts.push(Text { license: license.into(), title: title.into(), body });
        self.text_ix.insert(key, self.texts.len() - 1);
        self.texts.len() - 1
    }

    fn absorb_about(&mut self, bin: &str, about: &Value, shipped: &BTreeSet<(String, String)>) -> Result<()> {
        let mut listed = BTreeSet::new();
        for c in about["crates"].as_array().context("cargo-about crates")? {
            let p = &c["package"];
            let key = (p["name"].as_str().unwrap_or("").to_string(), p["version"].as_str().unwrap_or("").to_string());
            if p["source"].is_null() && !is_vendored(p["manifest_path"].as_str().unwrap_or("")) {
                continue;
            }
            let url = ["repository", "homepage"].iter().find_map(|k| p[*k].as_str().filter(|s| !s.is_empty()).map(String::from));
            if let Some(comp) = self.comps.get_mut(&key) {
                comp.url = url.unwrap_or_else(|| format!("https://crates.io/crates/{}/{}", key.0, key.1));
                if let Some(l) = c["license"].as_str() {
                    comp.license = l.to_string();
                }
            }
            listed.insert(key);
        }
        // Everything compiled must have been checked and resolved by cargo-about. cargo-about also lists
        // optional dependencies that are never enabled: checked against the policy, but left out of the notices.
        let missing: Vec<_> = shipped.difference(&listed).map(|(n, v)| format!("{n} {v}")).collect();
        if !missing.is_empty() {
            bail!("{bin}: compiled but not seen by cargo-about: {missing:?}");
        }
        for (n, v) in listed.difference(shipped) {
            self.not_compiled.insert((bin.to_string(), n.clone(), v.clone()));
        }
        for l in about["licenses"].as_array().context("cargo-about licenses")? {
            let id = l["id"].as_str().unwrap_or("");
            let users: Vec<(String, String)> = l["used_by"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|u| (u["crate"]["name"].as_str().unwrap_or("").to_string(), u["crate"]["version"].as_str().unwrap_or("").to_string()))
                .filter(|k| self.comps.contains_key(k))
                .collect();
            if users.is_empty() {
                continue;
            }
            let i = self.text(id, l["name"].as_str().unwrap_or(id), l["text"].as_str().unwrap_or(""));
            for k in users {
                self.comps.get_mut(&k).unwrap().texts.insert(i);
            }
        }
        if let Some(c) = self.comps.values().find(|c| c.kind == "crate" && c.bins.contains(bin) && c.texts.is_empty()) {
            bail!("{} {}: no licence text", c.name, c.version);
        }
        Ok(())
    }

    /// A crate's NOTICE file (Apache-2.0 §4(d)) and its third-party licence file (code it took from other
    /// projects: svg2pdf's NOTICE, for one, says some of its functions are MPL-2.0) go along, whatever
    /// licence was chosen for the crate itself: they cover code its own licence does not.
    fn add_notice_files(&mut self, root: &Path, crate_texts: &Value) -> Result<()> {
        // licenses/crate-texts.json: the real copyright line of crates whose package has no licence file (checked
        // against upstream, kept in licenses/texts/crates). Entries are per name and version and must still be
        // needed, so a crate that gets its own file or changes version makes the generator say so.
        let mut wanted: BTreeMap<(String, String), &Value> = BTreeMap::new();
        for e in crate_texts["crates"].as_array().context("crate-texts.json crates")? {
            let (n, v) = (e["crate"].as_str().context("crate")?, e["version"].as_str().context("version")?);
            wanted.insert((n.to_string(), v.to_string()), e);
        }
        let keys: Vec<_> = self.comps.keys().cloned().collect();
        for k in keys {
            let c = &self.comps[&k];
            let dir = Path::new(&c.manifest).parent().map(Path::to_path_buf).unwrap_or_default();
            let mut found = Vec::new();
            let mut own = Vec::new();
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                let up = n.to_ascii_uppercase().replace('_', "-");
                if !e.path().is_file() {
                    continue;
                }
                if up.starts_with("NOTICE") || up.contains("THIRD-PARTY") {
                    found.push((n, std::fs::read_to_string(e.path())?));
                } else if ["LICENSE", "LICENCE", "COPYING", "UNLICENSE"].iter().any(|p| up.starts_with(p)) {
                    own.push((up, n, std::fs::read_to_string(e.path())?));
                }
            }
            found.sort();
            own.sort();
            // cargo-about falls back to the bare SPDX template («Copyright (c) <year> <copyright holders>») when it
            // does not recognise a crate's licence file, losing the copyright line the licence says to keep. Use
            // the crate's own files instead (those naming the chosen licence, if any do); with none, say so.
            if c.texts.iter().any(|i| is_template(&self.texts[*i].body)) {
                let lic = c.license.clone();
                let tag = lic.split(['-', ' ']).next().unwrap_or("").to_ascii_uppercase();
                let named: Vec<_> = own.iter().filter(|(up, ..)| !tag.is_empty() && up.contains(&tag)).cloned().collect();
                let pick = if named.is_empty() { own } else { named };
                let comp = self.comps.get_mut(&k).unwrap();
                if pick.is_empty() {
                    if let Some(e) = wanted.remove(&k) {
                        let license = e["license"].as_str().context("crate-texts.json: license")?.to_string();
                        let mut set = Vec::new();
                        for f in e["files"].as_array().context("crate-texts.json: files")? {
                            // a file name (the entry's licence applies) or {file, license} for another licence
                            let (f, lic) = match f.as_str() {
                                Some(f) => (f, license.as_str()),
                                None => (f["file"].as_str().context("file")?, f["license"].as_str().context("license")?),
                            };
                            let body = std::fs::read_to_string(root.join("licenses/texts/crates").join(f)).with_context(|| format!("crate-texts.json: {} {}: {f}", k.0, k.1))?;
                            if is_template(&body) {
                                bail!("crate-texts.json: {} {}: {f} still has the bare SPDX placeholder, not a real copyright line", k.0, k.1);
                            }
                            set.push((lic.to_string(), f.to_string(), body));
                        }
                        let templates: Vec<usize> = self.comps[&k].texts.iter().copied().filter(|i| is_template(&self.texts[*i].body)).collect();
                        for i in templates {
                            self.comps.get_mut(&k).unwrap().texts.remove(&i);
                        }
                        for (lic, f, body) in set {
                            // the licence's own name (as cargo-about titles it) so a group is not headed by one crate's file
                            let title = match lic.as_str() {
                                "MIT" => "MIT License".to_string(),
                                "BSD-3-Clause" => "BSD 3-Clause \"New\" or \"Revised\" License".to_string(),
                                _ => format!("{f} ({} {})", k.0, k.1),
                            };
                            let i = self.text(&lic, &title, &body);
                            self.comps.get_mut(&k).unwrap().texts.insert(i);
                        }
                    } else {
                        comp.note = "El paquete no trae fichero de licencia: texto genérico de SPDX, sin línea de copyright".into();
                    }
                } else {
                    let templates: Vec<usize> = comp.texts.iter().copied().filter(|i| is_template(&self.texts[*i].body)).collect();
                    for i in templates {
                        self.comps.get_mut(&k).unwrap().texts.remove(&i);
                    }
                    for (_, n, body) in pick {
                        let i = self.text(&lic, &format!("{n} ({} {})", k.0, k.1), &body);
                        self.comps.get_mut(&k).unwrap().texts.insert(i);
                    }
                }
            }
            for (n, body) in found {
                let i = self.text("NOTICE", &format!("{n} ({} {})", k.0, k.1), &body);
                self.comps.get_mut(&k).unwrap().texts.insert(i);
            }
        }
        if let Some(((n, v), _)) = wanted.into_iter().next() {
            bail!("licenses/crate-texts.json: {n} {v} no longer needs an entry (version changed, not compiled, or its package now has a licence file): update or remove it");
        }
        Ok(())
    }

    fn add_extras(&mut self, root: &Path, extra: &Value, allowed: &BTreeSet<String>) -> Result<()> {
        for e in extra["components"].as_array().context("extra.json components")? {
            let s = |k: &str| e[k].as_str().unwrap_or("").to_string();
            let name = s("name");
            let license = s("license");
            for t in license_terms(&license) {
                if !allowed.contains(&t) {
                    bail!("licenses/extra.json: {name}: licence {t} is not accepted (about.toml `accepted` or extra.json `accepted_assets`)");
                }
            }
            if let Some(w) = e["with_crate"].as_str() {
                let (n, v) = w.split_once(' ').context("with_crate is `name version`")?;
                if !self.built.contains_key(&(n.to_string(), v.to_string())) {
                    bail!("licenses/extra.json: {name} is tied to {w}, which is no longer shipped: check its version, licence and texts, then update `with_crate`");
                }
            }
            let mut texts = BTreeSet::new();
            for t in e["texts"].as_array().context("texts")? {
                let (path, title) = if let Some(f) = t["file"].as_str() {
                    (root.join(f), f.rsplit('/').next().unwrap_or(f).to_string())
                } else {
                    let krate = t["crate"].as_str().context("text needs `file` or `crate`")?;
                    let rel = t["path"].as_str().context("text `path`")?;
                    let m = self.built.iter().find(|((n, _), _)| n == krate).map(|(_, m)| m).with_context(|| format!("{name}: crate {krate} not compiled"))?;
                    (Path::new(m).parent().unwrap().join(rel), format!("{krate}/{rel}"))
                };
                let body = std::fs::read_to_string(&path).with_context(|| format!("{name}: {}", path.display()))?;
                let body = match t["lines"].as_array() {
                    Some(r) => lines(&body, r[0].as_u64().unwrap_or(1) as usize, r[1].as_u64().unwrap_or(0) as usize).with_context(|| format!("{name}: lines of {title}"))?,
                    None => body,
                };
                texts.insert(self.text(&license, &title, &body));
            }
            let set = |k: &str| e[k].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect::<BTreeSet<_>>();
            let key = (name.clone(), s("version"));
            if self.comps.contains_key(&key) {
                bail!("licenses/extra.json: {name} duplicates a crate");
            }
            self.comps.insert(key, Comp { name, version: s("version"), license, kind: s("kind"), url: s("url"), note: s("note"), bins: set("bins"), os: set("os"), texts, manifest: String::new() });
        }
        Ok(())
    }

    fn sorted(&self) -> Vec<&Comp> {
        let mut v: Vec<&Comp> = self.comps.values().collect();
        v.sort_by_key(|c| (kind_order(&c.kind), c.name.to_lowercase(), c.version.clone()));
        v
    }

    // ------------------------------------------------------------ outputs

    fn data(&self) -> String {
        let comps: Vec<Value> = self
            .sorted()
            .iter()
            .map(|c| {
                let mut o = json!({ "name": c.name, "version": c.version, "license": c.license, "kind": c.kind, "url": c.url,
                    "bins": c.bins, "os": c.os, "texts": c.texts });
                if !c.note.is_empty() {
                    o["note"] = json!(c.note);
                }
                o
            })
            .collect();
        let texts: Vec<Value> = self.texts.iter().map(|t| json!({ "license": t.license, "title": t.title, "text": t.body })).collect();
        let v = json!({ "format": 1, "generator": "tools/licenses (./x.ps1 licenses)", "locks": self.locks, "components": comps, "texts": texts });
        serde_json::to_string(&v).unwrap() + "\n"
    }

    fn notices(&self) -> String {
        // Markdown, so GitHub shows headings and links; every licence text goes verbatim in a code fence.
        fn fenced(body: &str) -> String {
            let mut longest = 0;
            let mut run = 0;
            for ch in body.chars() {
                run = if ch == '`' { run + 1 } else { 0 };
                longest = longest.max(run);
            }
            let fence = "`".repeat(longest.max(2) + 1);
            format!("\n{fence}text\n{}\n{fence}\n", body.trim_end_matches('\n'))
        }
        let mut o = String::new();
        o += "# Folio: third-party notices\n\n";
        o += "Folio includes or downloads the third-party software listed below. Each component is provided under\n";
        o += "its own licence, reproduced here. Generated by tools/licenses (`./x.ps1 licenses`) from Cargo.lock and\n";
        o += "licenses/extra.json; do not edit by hand. The same notices are in the app: Ajustes > Acerca de Folio.\n";

        o += "\n## 1. Rust crates, grouped by licence\n";
        let crates: Vec<&Comp> = self.sorted().into_iter().filter(|c| c.kind == "crate").collect();
        let mut by_text: BTreeMap<usize, Vec<&Comp>> = BTreeMap::new();
        for c in &crates {
            for i in &c.texts {
                by_text.entry(*i).or_default().push(c);
            }
        }
        let mut order: Vec<usize> = by_text.keys().copied().filter(|i| self.texts[*i].license != "NOTICE").collect();
        order.sort_by_key(|i| (self.texts[*i].license.clone(), std::cmp::Reverse(by_text[i].len()), *i));
        let mut last = String::new();
        for i in order {
            let t = &self.texts[i];
            if t.license != last {
                o += &format!("\n### {} ({})\n", t.title, t.license);
                last = t.license.clone();
            }
            o += "\nUsed by:\n\n";
            for c in &by_text[&i] {
                o += &format!("- {} {} (<{}>)\n", c.name, c.version, c.url);
            }
            o += &fenced(&t.body);
        }
        let notices: Vec<usize> = by_text.keys().copied().filter(|i| self.texts[*i].license == "NOTICE").collect();
        if !notices.is_empty() {
            o += "\n## 2. NOTICE and third-party files of Rust crates (code they took from other projects)\n";
            for i in notices {
                o += &format!("\n### {}\n{}", self.texts[i].title, fenced(&self.texts[i].body));
            }
        }
        for (n, (kind, title)) in KINDS.iter().skip(1).enumerate() {
            let list: Vec<&Comp> = self.sorted().into_iter().filter(|c| c.kind == *kind).collect();
            if list.is_empty() {
                continue;
            }
            o += &format!("\n## {}. {title}\n", n + 3);
            for c in list {
                o += &format!("\n### {} {}\n\n- Licence: {}\n- Source: <{}>\n- In: {}\n", c.name, c.version, c.license, c.url, c.bins.iter().cloned().collect::<Vec<_>>().join(", "));
                for i in &c.texts {
                    o += &format!("\n**{}**\n{}", self.texts[*i].title, fenced(&self.texts[*i].body));
                }
            }
        }
        o
    }
    fn inventory(&self, targets: &[String]) -> String {
        let mut o = String::from("# Inventario de terceros (generado)\n\n");
        o += "Generado por `tools/licenses` (`./x.ps1 licenses`); no se edita a mano. Lo que se distribuye es lo que se\n";
        o += "compila en cada binario con las funciones activas (dependencias normales, incluidas las macros de\n";
        o += "procedimiento); las de compilación y las de pruebas van aparte porque no se distribuyen.\n\n";
        o += &format!("Sistemas: {}.\n\n", targets.join(", "));
        o += "## Recuento\n\n| Binario | Windows | macOS | Linux | Web | Android |\n|---|---|---|---|---|---|\n";
        for b in &BINS {
            let n = |os: &str| self.comps.values().filter(|c| c.kind == "crate" && c.bins.contains(b.name) && c.os.contains(os)).count();
            // each binary only where it runs, although they share crates
            let cell = |os: &str| {
                let runs = match os {
                    "web" => b.name == "folio",
                    os => (os == "android") == (b.name == ANDROID),
                };
                if runs { n(os).to_string() } else { "—".into() }
            };
            o += &format!("| {} | {} |\n", b.name, ["windows", "macos", "linux", "web", "android"].map(cell).join(" | "));
        }
        let crates: Vec<&Comp> = self.sorted().into_iter().filter(|c| c.kind == "crate").collect();
        o += &format!("| total (sin repetir) | | | | | {} crates |\n\n", crates.len());
        o += "## Licencias elegidas (crates)\n\nLa que se aplica cuando el crate ofrece varias (orden de `about.toml`).\n\n| Licencia | Crates |\n|---|---|\n";
        let mut fam: BTreeMap<String, usize> = BTreeMap::new();
        for c in &crates {
            let ids: BTreeSet<&str> = c.texts.iter().map(|i| self.texts[*i].license.as_str()).filter(|l| *l != "NOTICE").collect();
            for l in ids {
                *fam.entry(l.to_string()).or_default() += 1;
            }
        }
        for (l, n) in &fam {
            o += &format!("| {l} | {n} |\n");
        }
        o += "\n## Crates distribuidos\n\n| Crate | Versión | Licencia (SPDX) | Sistemas | Binarios | Fuente |\n|---|---|---|---|---|---|\n";
        for c in &crates {
            o += &format!("| {} | {} | {} | {} | {} | {} |\n", c.name, c.version, c.license, os_cell(&c.os), c.bins.iter().cloned().collect::<Vec<_>>().join(", "), c.url);
        }
        o += "\n## Fuera de los crates\n\n| Componente | Versión | Tipo | Licencia | Binarios | Fuente | Nota |\n|---|---|---|---|---|---|---|\n";
        for c in self.sorted().into_iter().filter(|c| c.kind != "crate") {
            o += &format!("| {} | {} | {} | {} | {} | {} | {} |\n", c.name, c.version, kind_label(&c.kind), c.license, c.bins.iter().cloned().collect::<Vec<_>>().join(", "), c.url, c.note);
        }
        for (class, title) in [(Class::Build, "Solo para compilar (no se distribuyen)"), (Class::Dev, "Solo para pruebas o herramientas (no se distribuyen)")] {
            o += &format!("\n## {title}\n\n| Binario | Crate | Versión | Licencia | Sistemas |\n|---|---|---|---|---|\n");
            for ((bin, cl, n, v), (l, os)) in &self.other {
                if *cl == class && !self.comps.contains_key(&(n.clone(), v.clone())) {
                    o += &format!("| {bin} | {n} | {v} | {l} | {} |\n", os_cell(os));
                }
            }
        }
        o += "\n## Dependencias opcionales que no se compilan\n\ncargo-about las ve (y comprueba su licencia), pero ninguna función activa las compila en estos sistemas.\n\n| Binario | Crate | Versión |\n|---|---|---|\n";
        for (bin, n, v) in &self.not_compiled {
            o += &format!("| {bin} | {n} | {v} |\n");
        }
        o
    }
}

const KINDS: [(&str, &str); 7] = [
    ("crate", "RUST CRATES"),
    ("c", "C/C++ LIBRARIES COMPILED INTO FOLIO'S BINARIES"),
    ("binary", "PREBUILT LIBRARIES SHIPPED NEXT TO FOLIO-MEETING-WORKER (AND WHAT THEY CONTAIN)"),
    ("font", "FONTS"),
    ("data", "DATA"),
    ("icons", "ICONS"),
    ("model", "MODELS DOWNLOADED AT RUN TIME (NOT IN THE INSTALLER)"),
];

/// The bare SPDX template of MIT, BSD or ISC (Apache's «[yyyy]» is only in its appendix, so it does not count).
fn is_template(body: &str) -> bool {
    body.contains("<year>")
}

fn kind_order(k: &str) -> usize {
    KINDS.iter().position(|(x, _)| *x == k).unwrap_or(KINDS.len())
}

fn kind_label(k: &str) -> &'static str {
    match k {
        "c" => "biblioteca C/C++ compilada dentro",
        "binary" => "biblioteca precompilada junto al worker",
        "font" => "tipografía",
        "data" => "datos",
        "icons" => "iconos",
        "model" => "modelo descargado",
        _ => "crate",
    }
}

fn os_cell(os: &BTreeSet<String>) -> String {
    if os.len() == 5 { "todos".into() } else { os.iter().cloned().collect::<Vec<_>>().join(", ") }
}

/// The licence identifiers of an SPDX expression (`WITH` exceptions dropped).
fn license_terms(expr: &str) -> Vec<String> {
    let cleaned = expr.replace(['(', ')'], " ");
    let mut out = Vec::new();
    let mut skip = false;
    for w in cleaned.split_whitespace() {
        if skip {
            skip = false;
        } else if w == "WITH" {
            skip = true;
        } else if w != "AND" && w != "OR" {
            out.push(w.to_string());
        }
    }
    out
}

/// Lines `from..=to` (1-based) of `s`.
fn lines(s: &str, from: usize, to: usize) -> Option<String> {
    let v: Vec<&str> = s.lines().collect();
    if from == 0 || to < from || to > v.len() {
        return None;
    }
    Some(v[from - 1..to].join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_allow_list_and_targets_of_about_toml() {
        let t = "# c\naccepted = [\n  \"MIT\", # x\n  \"Apache-2.0 WITH LLVM-exception\",\n]\ntargets = [\"a\", \"b\"]\nworkarounds = [\"ring\"]\n";
        assert_eq!(string_array(t, "accepted"), ["MIT", "Apache-2.0 WITH LLVM-exception"]);
        assert_eq!(string_array(t, "targets"), ["a", "b"]);
        assert!(string_array(t, "nothing").is_empty());
        // the real file parses and contains the basics
        let real = std::fs::read_to_string(repo().join("about.toml")).unwrap();
        assert!(string_array(&real, "accepted").contains(&"MIT".to_string()));
        assert_eq!(string_array(&real, "targets").iter().map(|t| os_of(t)).collect::<BTreeSet<_>>().len(), 5);
    }

    #[test]
    fn splits_spdx_expressions_into_licences() {
        assert_eq!(license_terms("(MIT OR Apache-2.0) AND Unicode-3.0"), ["MIT", "Apache-2.0", "Unicode-3.0"]);
        assert_eq!(license_terms("Apache-2.0 WITH LLVM-exception OR MIT"), ["Apache-2.0", "MIT"]);
    }

    #[test]
    fn reads_cargo_tree_lines() {
        let out = "folio-app v0.1.0 (E:\\x\\crates\\app)\nserde v1.0.228\nserde_derive v1.0.228 (proc-macro)\nlibc v0.2.191 (*)\n\n";
        let got: Vec<String> = tree_packages(out).into_iter().map(|(n, v)| format!("{n}@{v}")).collect();
        assert_eq!(got, ["folio-app@0.1.0", "libc@0.2.191", "serde@1.0.228", "serde_derive@1.0.228"]);
    }

    #[test]
    fn lock_files_and_line_ranges() {
        let lock = "version = 4\n\n[[package]]\nname = \"folio-app\"\nversion = \"0.1.0\"\n\n[[package]]\nname = \"serde\"\nversion = \"1.0.1\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"x\"\n";
        assert_eq!(lock_packages(lock), ["serde 1.0.1"]);
        assert_eq!(lines("a\nb\nc\nd", 2, 3).as_deref(), Some("b\nc"));
        assert_eq!(lines("a\nb", 2, 3), None);
    }

    #[test]
    fn spots_bare_spdx_templates() {
        assert!(is_template("Copyright (c) <year> <copyright holders>\n\nPermission is hereby granted"));
        assert!(!is_template("Copyright (c) Microsoft Corporation.\n\nPermission is hereby granted"));
        assert!(!is_template("APPENDIX: Copyright [yyyy] [name of copyright owner]"));
    }

    #[test]
    fn texts_are_shared_and_grouped_by_licence() {
        let mut inv = Inventory::default();
        let a = inv.text("MIT", "MIT License", "Copyright X\r\nbody\n");
        let b = inv.text("MIT", "MIT License", "Copyright X\nbody");
        let c = inv.text("Apache-2.0", "Apache License 2.0", "Copyright X\nbody");
        assert_eq!(a, b, "the same text after line endings is kept once");
        assert_ne!(a, c, "the same words under another licence are another entry");
        for (n, t) in [("z", a), ("y", c), ("x", a)] {
            let comp = inv.comps.entry((n.into(), "1".into())).or_default();
            comp.name = n.into();
            comp.version = "1".into();
            comp.kind = "crate".into();
            comp.texts.insert(t);
        }
        let txt = inv.notices();
        let apache = txt.find("(Apache-2.0)").unwrap();
        let mit = txt.find("(MIT)").unwrap();
        assert!(apache < mit, "licences in order");
        assert_eq!(txt.matches("Copyright X\nbody").count(), 2, "each text once per licence");
        assert!(txt[mit..].contains("- x 1 (<>)\n- z 1 (<>)"), "crates of a text listed by name");
        let data: Value = serde_json::from_str(&inv.data()).unwrap();
        assert_eq!(data["components"][0]["name"], "x");
        assert_eq!(data["texts"].as_array().unwrap().len(), 2);
    }
}
