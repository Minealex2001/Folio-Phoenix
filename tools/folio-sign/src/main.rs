//! `folio-sign`: the release side of Folio's updater.
//!
//! ```text
//! folio-sign keygen --secret-out <file>
//! folio-sign notebook-format
//! folio-sign index --channel nightly --version 0.1.0-nightly.202612110400 --notes-file notes.txt \
//!     --published-ms 1781150400000 --date 2026-12-11T04:00:00Z \
//!     --asset windows-x86_64=dist/Folio-setup.exe=https://github.com/.../Folio-setup.exe --out index.json
//! FOLIO_UPDATE_SIGNING_KEY=<base64> folio-sign sign --index index.json --out folio-update-nightly.json
//! FOLIO_UPDATE_SIGNING_KEY=<base64> folio-sign web --channel nightly --version 0.1.0 <folder of tools/web/build.sh>
//! folio-sign verify --public-key <base64> folio-update-nightly.json
//! ```
//!
//! The secret key is only ever read from the environment or a file, never from an argument, and
//! never printed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use folio_update::channel::Channel;
use folio_update::download::hash_file;
use folio_update::page;
use folio_update::index::{
    Asset, INDEX_FORMAT, INDEX_FORMAT_VERSION, PublicKey, ReleaseIndex, SecretKey, TrustedKeys, sign, verify,
};

const KEY_ENV: &str = "FOLIO_UPDATE_SIGNING_KEY";
const PLATFORMS: [&str; 7] =
    ["windows-x86_64", "macos-aarch64", "linux-x86_64", "android-aarch64", "cloud-linux-x86_64", "cloud-linux-aarch64", "cloud-windows-x86_64"];

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => {}
        Err(e) => {
            eprintln!("folio-sign: {e:#}");
            std::process::exit(1);
        }
    }
}

fn run(args: &[String]) -> Result<()> {
    let Some((cmd, rest)) = args.split_first() else {
        bail!("{USAGE}");
    };
    match cmd.as_str() {
        "keygen" => keygen(&Opts::parse(rest, &["--secret-out"])?),
        "notebook-format" => {
            println!("{}", folio_store::schema::latest_version());
            Ok(())
        }
        "index" => make_index(&Opts::parse(
            rest,
            &["--channel", "--version", "--notes-file", "--notebook-format", "--published-ms", "--date", "--asset", "--out"],
        )?),
        "sign" => sign_cmd(&Opts::parse(rest, &["--index", "--out", "--secret-file"])?),
        "web" => web_cmd(&Opts::parse(rest, &["--channel", "--version", "--secret-file"])?),
        "verify" => verify_cmd(&Opts::parse(rest, &["--public-key"])?),
        _ => bail!("{USAGE}"),
    }
}

const USAGE: &str = "uso: folio-sign keygen --secret-out <fichero> | notebook-format | index --channel .. --version .. \
--notes-file .. --published-ms .. --date .. --asset <plataforma>=<fichero>=<url> --out .. | sign --index .. --out .. \
[--secret-file ..] (o FOLIO_UPDATE_SIGNING_KEY) | web --channel .. --version .. <carpeta> | verify --public-key <base64> <firmado.json>";

/// `--name value` pairs (repeatable) plus positional arguments.
struct Opts {
    named: Vec<(String, String)>,
    positional: Vec<String>,
}

impl Opts {
    fn parse(args: &[String], allowed: &[&str]) -> Result<Opts> {
        let (mut named, mut positional) = (Vec::new(), Vec::new());
        let mut it = args.iter();
        while let Some(a) = it.next() {
            if a.starts_with("--") {
                if !allowed.contains(&a.as_str()) {
                    bail!("opción desconocida {a}");
                }
                let v = it.next().with_context(|| format!("falta el valor de {a}"))?;
                named.push((a.clone(), v.clone()));
            } else {
                positional.push(a.clone());
            }
        }
        Ok(Opts { named, positional })
    }

    fn all(&self, name: &str) -> Vec<&str> {
        self.named.iter().filter(|(n, _)| n == name).map(|(_, v)| v.as_str()).collect()
    }

    fn opt(&self, name: &str) -> Result<Option<&str>> {
        let v = self.all(name);
        if v.len() > 1 {
            bail!("{name} repetido");
        }
        Ok(v.first().copied())
    }

    fn req(&self, name: &str) -> Result<&str> {
        self.opt(name)?.with_context(|| format!("falta {name}"))
    }
}

// ---- keygen ----

/// The directory of a `.git` above `path`, if the path would end up inside a repository.
fn enclosing_repo(path: &Path) -> Option<PathBuf> {
    let abs = std::path::absolute(path).ok()?;
    // Resolve symlinks of the deepest existing ancestor so a link into a repo is caught too.
    let mut base = abs.parent()?.to_path_buf();
    let mut tail = PathBuf::new();
    while !base.exists() {
        tail = PathBuf::from(base.file_name()?).join(tail);
        base = base.parent()?.to_path_buf();
    }
    let real = base.canonicalize().ok()?.join(tail);
    real.ancestors().skip(1).find(|d| d.join(".git").exists()).map(Path::to_path_buf)
}

fn keygen(o: &Opts) -> Result<()> {
    let out = Path::new(o.req("--secret-out")?);
    if let Some(repo) = enclosing_repo(out) {
        bail!(
            "la clave secreta no puede guardarse dentro de un repositorio git ({}): elige una ruta fuera de él",
            repo.display()
        );
    }
    let secret = SecretKey::generate();
    write_new_secret(out, secret.to_base64().as_bytes())?;
    let public = secret.public();
    println!("public key: {}", public.to_base64());
    println!("key id: {}", public.id);
    eprintln!("Clave secreta escrita en {} (guárdala como secreto FOLIO_UPDATE_SIGNING_KEY y bórrala de aquí).", out.display());
    Ok(())
}

fn write_new_secret(path: &Path, data: &[u8]) -> Result<()> {
    use std::io::Write as _;
    let mut oo = std::fs::OpenOptions::new();
    oo.write(true).create_new(true); // refuses to overwrite
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        oo.mode(0o600);
    }
    let mut f = oo.open(path).with_context(|| format!("no se pudo crear {} (¿ya existe?)", path.display()))?;
    f.write_all(data)?;
    f.write_all(b"\n")?;
    Ok(())
}

// ---- index ----

fn make_index(o: &Opts) -> Result<()> {
    let channel = Channel::parse(o.req("--channel")?).context("canal: stable, beta o nightly")?;
    let notes = std::fs::read_to_string(o.req("--notes-file")?).context("no se pudo leer --notes-file")?;
    let notebook_format = match o.opt("--notebook-format")? {
        Some(s) => s.parse::<i64>().context("--notebook-format")?,
        None => folio_store::schema::latest_version(),
    };
    let published_ms = o.req("--published-ms")?.parse::<i64>().context("--published-ms")?;
    let mut assets = BTreeMap::new();
    for spec in o.all("--asset") {
        let mut p = spec.splitn(3, '=');
        let (Some(platform), Some(file), Some(url)) = (p.next(), p.next(), p.next()) else {
            bail!("--asset {spec}: se espera <plataforma>=<fichero>=<url>");
        };
        if !PLATFORMS.contains(&platform) {
            bail!("plataforma «{platform}» desconocida (válidas: {})", PLATFORMS.join(", "));
        }
        let (sha256, size) = hash_file(Path::new(file)).with_context(|| format!("no se pudo leer {file}"))?;
        if assets.insert(platform.to_string(), Asset { url: url.to_string(), size, sha256 }).is_some() {
            bail!("plataforma {platform} repetida");
        }
    }
    let idx = ReleaseIndex {
        format: INDEX_FORMAT.into(),
        format_version: INDEX_FORMAT_VERSION,
        channel,
        version: o.req("--version")?.to_string(),
        date: o.req("--date")?.to_string(),
        published_ms,
        notes,
        notebook_format,
        assets,
    };
    idx.validate().map_err(|e| anyhow::anyhow!("índice no válido: {e}"))?;
    std::fs::write(o.req("--out")?, idx.to_json())?;
    Ok(())
}

// ---- sign / verify ----

fn read_secret(o: &Opts) -> Result<SecretKey> {
    let text = match o.opt("--secret-file")? {
        Some(f) => std::fs::read_to_string(f).with_context(|| format!("no se pudo leer {f}"))?,
        None => std::env::var(KEY_ENV).with_context(|| format!("falta {KEY_ENV} (o --secret-file)"))?,
    };
    SecretKey::from_base64(&text).context("clave secreta ilegible (se espera base64 de 32 bytes)")
}

fn sign_cmd(o: &Opts) -> Result<()> {
    let secret = read_secret(o)?;
    let index = std::fs::read(o.req("--index")?).context("no se pudo leer --index")?;
    let signed = sign(&index, &secret).map_err(|e| anyhow::anyhow!("{e}"))?;
    std::fs::write(o.req("--out")?, signed)?;
    Ok(())
}

/// The list of the page's files, signed, among them.
fn web_cmd(o: &Opts) -> Result<()> {
    let [dir] = o.positional.as_slice() else { bail!("se espera la carpeta de la página") };
    let dir = Path::new(dir);
    let mut files = BTreeMap::new();
    let mut left = vec![dir.to_path_buf()];
    while let Some(d) = left.pop() {
        for e in std::fs::read_dir(&d).with_context(|| format!("no se pudo leer {}", d.display()))? {
            let p = e?.path();
            if p.is_dir() {
                left.push(p);
                continue;
            }
            let name = p.strip_prefix(dir)?.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/");
            // Cloudflare's options are not served, and what Android reads (`.well-known`) is not the program.
            if name != "_headers" && name != page::FILE && !name.starts_with(".well-known/") {
                files.insert(name, hash_file(&p)?.0);
            }
        }
    }
    let p = page::Page { version: o.req("--version")?.to_string(), channel: Channel::parse(o.req("--channel")?).context("canal: stable, beta o nightly")?, files };
    let signed = page::sign(&p, &read_secret(o)?).map_err(|e| anyhow::anyhow!("{e}"))?;
    std::fs::write(dir.join(page::FILE), signed)?;
    println!("{} ficheros firmados", p.files.len());
    Ok(())
}

fn verify_cmd(o: &Opts) -> Result<()> {
    let key = PublicKey::from_base64(o.req("--public-key")?).context("clave pública ilegible")?;
    let [file] = o.positional.as_slice() else {
        bail!("se espera un único fichero firmado");
    };
    let signed = std::fs::read(file).with_context(|| format!("no se pudo leer {file}"))?;
    let idx = verify(&signed, &TrustedKeys::new(vec![key])).map_err(|e| anyhow::anyhow!("verificación fallida: {e}"))?;
    println!("firma correcta (clave {})", idx_key_note(&signed));
    println!("canal: {}", idx.channel.id());
    println!("versión: {}", idx.version);
    println!("fecha: {} ({} ms)", idx.date, idx.published_ms);
    println!("formato de libreta: {}", idx.notebook_format);
    for (platform, a) in &idx.assets {
        println!("{platform}: {} ({} bytes, sha256 {})", a.url, a.size, a.sha256);
    }
    Ok(())
}

fn idx_key_note(signed: &[u8]) -> String {
    serde_json::from_slice::<serde_json::Value>(signed)
        .ok()
        .and_then(|v| v.get("key").and_then(|k| k.as_str().map(str::to_string)))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn keygen_refuses_inside_a_repository_and_over_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("sub")).unwrap();
        let inside = repo.join("sub").join("key.txt");
        let err = run(&s(&["keygen", "--secret-out", inside.to_str().unwrap()])).unwrap_err();
        assert!(err.to_string().contains("repositorio"), "{err}");
        assert!(!inside.exists());
        // Not yet created directories under a repo are caught too.
        let deeper = repo.join("nuevo").join("key.txt");
        assert!(run(&s(&["keygen", "--secret-out", deeper.to_str().unwrap()])).is_err());

        let outside = dir.path().join("key.txt");
        run(&s(&["keygen", "--secret-out", outside.to_str().unwrap()])).unwrap();
        let first = std::fs::read_to_string(&outside).unwrap();
        assert!(SecretKey::from_base64(&first).is_some());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&outside).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(run(&s(&["keygen", "--secret-out", outside.to_str().unwrap()])).is_err());
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), first);
    }

    fn build(dir: &Path) -> (String, PathBuf) {
        let secret = SecretKey::generate();
        let secret_file = dir.join("secret.txt");
        write_new_secret(&secret_file, secret.to_base64().as_bytes()).unwrap();
        let asset = dir.join("Folio.AppImage");
        std::fs::write(&asset, b"pretend appimage").unwrap();
        let notes = dir.join("notes.txt");
        std::fs::write(&notes, "Notas").unwrap();
        let index = dir.join("index.json");
        let spec = format!("linux-x86_64={}=https://example.com/Folio.AppImage", asset.display());
        run(&s(&[
            "index", "--channel", "nightly", "--version", "0.1.0-nightly.202612110400", "--notes-file",
            notes.to_str().unwrap(), "--published-ms", "1781150400000", "--date", "2026-12-11T04:00:00Z", "--asset",
            &spec, "--out", index.to_str().unwrap(),
        ]))
        .unwrap();
        let signed = dir.join("signed.json");
        run(&s(&["sign", "--index", index.to_str().unwrap(), "--out", signed.to_str().unwrap(), "--secret-file", secret_file.to_str().unwrap()]))
            .unwrap();
        (secret.public().to_base64(), signed)
    }

    #[test]
    fn index_sign_verify_round_trip_and_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let (public, signed) = build(dir.path());
        run(&s(&["verify", "--public-key", &public, signed.to_str().unwrap()])).unwrap();

        let idx = verify(&std::fs::read(&signed).unwrap(), &TrustedKeys::new(vec![PublicKey::from_base64(&public).unwrap()])).unwrap();
        assert_eq!(idx.assets["linux-x86_64"].size, 16);
        assert_eq!(idx.notebook_format, folio_store::schema::latest_version());

        // Another key does not verify.
        let other = SecretKey::generate().public().to_base64();
        assert!(run(&s(&["verify", "--public-key", &other, signed.to_str().unwrap()])).is_err());
        // A flipped byte in the signature fails.
        let text = std::fs::read_to_string(&signed).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        let mut sig = v["signature"].as_str().unwrap().to_string();
        let first = if sig.starts_with('A') { "B" } else { "A" };
        sig.replace_range(0..1, first);
        let mut tampered = v.clone();
        tampered["signature"] = sig.into();
        let bad = dir.path().join("bad.json");
        std::fs::write(&bad, serde_json::to_vec(&tampered).unwrap()).unwrap();
        assert!(run(&s(&["verify", "--public-key", &public, bad.to_str().unwrap()])).is_err());
        // A changed index (re-encoded payload) fails.
        let mut tampered = v;
        tampered["index"] = "e30=".into();
        std::fs::write(&bad, serde_json::to_vec(&tampered).unwrap()).unwrap();
        assert!(run(&s(&["verify", "--public-key", &public, bad.to_str().unwrap()])).is_err());
    }

    #[test]
    fn unknown_platform_and_missing_asset_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("n.txt");
        std::fs::write(&notes, "x").unwrap();
        let out = dir.path().join("i.json");
        let base = ["index", "--channel", "beta", "--version", "0.2.0-beta.1", "--notes-file", notes.to_str().unwrap(), "--published-ms", "1", "--date", "2026-12-11T00:00:00Z", "--out", out.to_str().unwrap()];
        assert!(run(&s(&base)).is_err()); // no assets
        let mut a = s(&base);
        a.extend(s(&["--asset", "amiga=/nonexistent=https://x/y"]));
        assert!(run(&a).is_err());
    }
}
