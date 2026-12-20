//! Horizon's mod registry from inside the game (Options > Mods > Browse mods,
//! docs/design/mod-hotload.md): the same `index.json` the launcher reads (the
//! one its verified registry list pins, `index::record`), the
//! projects this game can install, and installing one exactly as the launcher
//! does (`launcher/src/browser/horizon.rs`, `install_version`): downloaded into
//! `mod-browser/downloads/`, checked against the index (size, SHA-256, the
//! author's signature, the file's own manifest), moved into `horizon-mods/`
//! and recorded in `mod-browser.json`, so the launcher lists, updates and
//! removes it as one of its own.
//!
//! The launcher is a separate workspace, so this is the small part of it the
//! game needs. Everything here blocks: the game runs it on a worker
//! (`game/interface/mod_browser.rs`).
use crate::mod_browser::Listing;
use horizon_mod_package::index::{self, Index, Kind, Project, Trust, Version};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The Minecraft version this game is: the registry's `game`.
pub const GAME: &str = horizon_core::version::VERSION_ID;
/// The registry's pages on the website, `<SITE>/<id>`.
pub const SITE: &str = "https://playhorizon.dev/mods";
/// What the launcher's browser installed (`installed::MANIFEST`).
pub const MANIFEST: &str = "mod-browser.json";
/// Where a download waits for its checks.
const DOWNLOADS: &str = "mod-browser/downloads";
/// The game asks the registry by this name.
const AGENT: &str = concat!(
    "horizon-rust/horizon/",
    env!("CARGO_PKG_VERSION"),
    " (in-game mod browser)"
);

/// `HORIZON_MOD_INDEX` (a file or an `https://` address, for a test registry),
/// as the launcher reads it; None for Horizon's registry.
pub fn location() -> Option<String> {
    std::env::var("HORIZON_MOD_INDEX")
        .ok()
        .filter(|v| !v.is_empty())
}

/// A local test registry: its files may be `file://` paths.
fn is_local(at: &str) -> bool {
    !at.starts_with("https://")
}

/// The test registry at `at`, else the index the launcher last verified for
/// `home`: the game never fetches Horizon's registry itself.
pub fn load_index(home: &Path, at: Option<&str>) -> Result<Index, String> {
    match at {
        Some(at) if is_local(at) => Index::parse_local(&fetch_text(at)?),
        Some(at) => Index::parse(&fetch_text(at)?),
        None => Index::parse(&index::record::read(home, None)?),
    }
}

fn fetch_text(at: &str) -> Result<String, String> {
    if !at.starts_with("https://") {
        return fs::read_to_string(at).map_err(|e| format!("{at}: {e}"));
    }
    let response = ureq::get(at)
        .set("User-Agent", AGENT)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("the mod registry answered {code}"),
            ureq::Error::Transport(t) => format!("the mod registry can't be reached: {t}"),
        })?;
    let mut text = String::new();
    response
        .into_reader()
        .take(index::record::MAX_INDEX)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    Ok(text)
}

/// The version of content mod `p` this game installs: the newest for this
/// Minecraft version that wasn't taken down and has no code.
pub fn installable<'a>(index: &Index, p: &'a Project) -> Option<&'a Version> {
    if p.kind != Kind::Mod {
        return None;
    }
    index
        .installable(p, GAME)
        .filter(|v| v.capabilities.known() == [horizon_mod_package::Capability::Registries])
}

/// The registry's projects the browser offers, most downloaded first: content
/// mods this game installs, with the version installed in `home` when there is
/// one.
pub fn listings(index: &Index, home: &Path) -> Vec<Listing> {
    let installed = Installed::load(home).unwrap_or_default();
    let mut out: Vec<Listing> = index
        .projects
        .iter()
        .filter_map(|p| {
            let v = installable(index, p)?;
            Some(Listing {
                id: p.id.clone(),
                name: p.name.clone(),
                summary: p.summary.clone(),
                description: p.description.clone(),
                authors: p.authors.clone(),
                license: p.license.clone(),
                categories: p.categories.clone(),
                tags: p.tags.clone(),
                version: v.version.clone(),
                published: v.published.clone(),
                changelog: v.changelog.clone(),
                downloads: p.downloads,
                page: format!("{SITE}/{}", p.id),
                installed: installed.version_of(home, &p.id),
            })
        })
        .collect();
    out.sort_by(|a, b| b.downloads.cmp(&a.downloads).then(a.name.cmp(&b.name)));
    out
}

/// Sunset (Xbox port): the registry's native mods for this Minecraft version, most downloaded
/// first, each with whether it is built in (`built`, their ids): what the port's CI build can
/// try to compile in (the version `index.installable` picks, not taken down).
pub fn native_listings(index: &Index, built: &[String]) -> Vec<(Listing, bool)> {
    let mut out: Vec<(Listing, bool)> = index
        .projects
        .iter()
        .filter(|p| p.kind == Kind::NativeMod)
        .filter_map(|p| {
            let v = index
                .installable(p, GAME)
                .filter(|v| index.revoked(&p.id, &v.file.sha256).is_none())?;
            let listing = Listing {
                id: p.id.clone(),
                name: p.name.clone(),
                summary: p.summary.clone(),
                description: p.description.clone(),
                authors: p.authors.clone(),
                license: p.license.clone(),
                categories: p.categories.clone(),
                tags: p.tags.clone(),
                version: v.version.clone(),
                published: v.published.clone(),
                changelog: v.changelog.clone(),
                downloads: p.downloads,
                page: format!("{SITE}/{}", p.id),
                installed: None,
            };
            Some((listing, built.contains(&p.id)))
        })
        .collect();
    out.sort_by(|(a, _), (b, _)| b.downloads.cmp(&a.downloads).then(a.name.cmp(&b.name)));
    out
}

/// What [`install`] did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Done {
    pub id: String,
    pub version: String,
    /// Checked against the author's key, or unsigned (the SHA-256 still pins
    /// the reviewed file).
    pub verified: bool,
    /// Sunset (Xbox port): the package has a `[wasm]` section, a code mod that
    /// runs in the game's sandbox.
    pub code: bool,
}

/// Sunset (Xbox port): a registry file downloaded and checked, not installed
/// yet ([`check_download`]), so the player can be asked about a code mod first.
#[derive(Clone, Debug)]
pub struct Checked {
    pub id: String,
    /// Where the index has the file: an install serves `bytes` only for it.
    pub url: String,
    pub bytes: Arc<Vec<u8>>,
    pub verified: bool,
    pub code: bool,
}

/// Sunset (Xbox port): why a native mod isn't installed from the list.
fn native_refusal(name: &str) -> String {
    format!("{name} is a native mod. Native mods have to be built into Sunset: use the NATIVE tab.")
}

/// Sunset (Xbox port): why a code mod isn't installed where nobody was asked.
fn code_refusal(name: &str) -> String {
    format!(
        "{name} runs code: code mods install from BROWSE on the start page, which asks you first."
    )
}

/// Sunset (Xbox port): whether `horizon-mods/<id>.hmod` in `home` holds a
/// `mod.wasm`. Reads only the archive's file list, not the module.
pub fn installed_code(home: &Path, id: &str) -> bool {
    let path = home.join(crate::mod_list::DIR).join(format!("{id}.hmod"));
    fs::File::open(path)
        .ok()
        .and_then(|file| zip::ZipArchive::new(file).ok())
        .is_some_and(|zip| {
            zip.index_for_name(horizon_mod_package::manifest::WASM)
                .is_some()
        })
}

/// Sunset (Xbox port): downloads the newest installable version of `id` and
/// checks it as [`install`] does (size, SHA-256, signature, the package and its
/// `mod.wasm`, whose imports may only be the game's own), without installing
/// it. Native packages are refused.
pub fn check_download(
    index: &Index,
    home: &Path,
    id: &str,
    get: &dyn Fn(&str, u64) -> Result<Vec<u8>, String>,
) -> Result<Checked, String> {
    let p = index
        .project(id)
        .ok_or_else(|| format!("{id} isn't in the mod registry"))?;
    let v = installable(index, p)
        .ok_or_else(|| format!("{} has no version this game can install", p.name))?;
    let bytes = get(&v.file.url, v.file.size)?;
    let staging = home.join(DOWNLOADS);
    fs::create_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let download = staging.join(format!("{id}.check.part"));
    fs::write(&download, &bytes).map_err(|e| format!("{}: {e}", download.display()))?;
    let checked = || -> Result<_, String> {
        let trust = index::check_file(index, p, v, &download)?;
        let package = horizon_mod_package::Package::read(&download)?;
        if package.manifest.native.is_some() {
            return Err(native_refusal(&p.name));
        }
        Ok((trust, package.manifest.wasm.is_some()))
    };
    let result = checked();
    let _ = fs::remove_file(&download);
    let (trust, code) = result?;
    Ok(Checked {
        id: id.to_owned(),
        url: v.file.url.clone(),
        bytes: Arc::new(bytes),
        verified: trust == Trust::Verified,
        code,
    })
}

/// [`install`] by the index the launcher verified for `home` as it is now,
/// read again under the folder's install lock: the launcher may have moved on,
/// or cleared it, since the page was read. A test registry's `index` is used
/// as given. Also returns the index it went by: None when there is none now.
pub fn install_current(
    index: Arc<Index>,
    home: &Path,
    id: &str,
    get: &dyn Fn(&str, u64) -> Result<Vec<u8>, String>,
) -> (Result<Done, String>, Option<Arc<Index>>) {
    install_current_with(index, home, id, get, false)
}

/// Sunset (Xbox port): [`install_current`], with code (wasm) mods allowed when
/// `allow_code`: the caller asked the player first.
pub fn install_current_with(
    index: Arc<Index>,
    home: &Path,
    id: &str,
    get: &dyn Fn(&str, u64) -> Result<Vec<u8>, String>,
    allow_code: bool,
) -> (Result<Done, String>, Option<Arc<Index>>) {
    let _lock = match horizon_mod_package::install_lock::lock_home(home) {
        Ok(lock) => lock,
        Err(e) => {
            let e = format!("cannot lock mod browser in {}: {e}", home.display());
            return (Err(e), Some(index));
        }
    };
    let index = match location() {
        Some(_) => index,
        None => match load_index(home, None) {
            Ok(index) => Arc::new(index),
            Err(e) => return (Err(e), None),
        },
    };
    (install_with(&index, home, id, get, allow_code), Some(index))
}

/// Installs the newest installable version of the registry's content mod `id`
/// into the game folder `home`, as the launcher does: `horizon-mods/<id>.hmod`,
/// recorded in `mod-browser.json`. Turning it on is the caller's
/// (`horizon-mods.txt` belongs to the game's settings). `get` downloads a file
/// of at most `max` bytes (the network, or a test's files).
pub fn install(
    index: &Index,
    home: &Path,
    id: &str,
    get: &dyn Fn(&str, u64) -> Result<Vec<u8>, String>,
) -> Result<Done, String> {
    install_with(index, home, id, get, false)
}

/// Sunset (Xbox port): [`install`], with code (wasm) mods allowed when
/// `allow_code`. Native mods are always refused: they are built into the game.
pub fn install_with(
    index: &Index,
    home: &Path,
    id: &str,
    get: &dyn Fn(&str, u64) -> Result<Vec<u8>, String>,
    allow_code: bool,
) -> Result<Done, String> {
    let p = index
        .project(id)
        .ok_or_else(|| format!("{id} isn't in the mod registry"))?;
    let v = installable(index, p)
        .ok_or_else(|| format!("{} has no version this game can install", p.name))?;
    let relative = format!("{}/{id}.hmod", crate::mod_list::DIR);
    let target = home.join(&relative);
    // Share the entire read/modify/write transaction with the launcher's installers.
    let _lock = horizon_mod_package::install_lock::lock_home(home)
        .map_err(|e| format!("cannot lock mod browser in {}: {e}", home.display()))?;
    let mut list = Installed::load(home)?;
    let ours = list.position(id);
    let old_file = ours.and_then(|i| list.entries[i]["file"].as_str().map(str::to_owned));
    // A native copy of the mod: built into Sunset, not replaced from here.
    if home
        .join(crate::mod_list::NATIVE_DIR)
        .join(format!("{id}.hmod"))
        .exists()
    {
        return Err(format!(
            "{} is built into Sunset as a native mod. It can't be installed again here.",
            p.name
        ));
    }
    // A missing file does not relinquish the launcher's native pin or change its kind.
    if ours.is_some() && old_file.as_deref() != Some(relative.as_str()) {
        return Err(format!(
            "{} is already installed from another file, by a launcher. Remove that copy first.",
            p.name
        ));
    }
    let mut installed_code = false;
    if target.exists() && old_file.as_deref() == Some(relative.as_str()) {
        let package = horizon_mod_package::Package::read(&target)?;
        if package.manifest.native.is_some() {
            return Err(native_refusal(&p.name));
        }
        if package.manifest.wasm.is_some() && !allow_code {
            return Err(code_refusal(&p.name));
        }
        installed_code = package.manifest.wasm.is_some();
    }
    if let Some(i) = ours
        && list.entries[i]["version"].as_str() == Some(v.version.as_str())
        && target.exists()
    {
        return Ok(Done {
            id: id.to_owned(),
            version: v.version.clone(),
            verified: list.entries[i]["verdict"].as_str() == Some("Verified"),
            code: installed_code,
        });
    }
    // Never over a mod the player put there themselves.
    let theirs = target.exists() && old_file.as_deref() != Some(relative.as_str());
    if theirs || home.join(crate::mod_list::DIR).join(id).is_dir() {
        return Err(format!(
            "a mod with the id {id} is already in {}: move it away first",
            crate::mod_list::DIR
        ));
    }
    if let Some(other) = list.taken_by(&relative, id) {
        return Err(format!("{relative} belongs to {other}: remove it first"));
    }
    let bytes = get(&v.file.url, v.file.size)?;
    let staging = home.join(DOWNLOADS);
    fs::create_dir_all(&staging).map_err(|e| format!("{}: {e}", staging.display()))?;
    let download = staging.join(format!("{id}.hmod.part"));
    fs::write(&download, &bytes).map_err(|e| format!("{}: {e}", download.display()))?;
    let checked = || -> Result<_, String> {
        let trust = index::check_file(index, p, v, &download)?;
        // Also checks a `mod.wasm` against `[wasm]`: a valid module whose imports are only
        // the game's own (`env`, `horizon`, the linker's `GOT.*`), so no files, no network.
        let package = horizon_mod_package::Package::read(&download)?;
        if package.manifest.native.is_some() {
            return Err(native_refusal(&p.name));
        }
        let code = package.manifest.wasm.is_some();
        if code && !allow_code {
            return Err(code_refusal(&p.name));
        }
        Ok((trust, code))
    };
    let (trust, code) = checked().inspect_err(|_| {
        let _ = fs::remove_file(&download);
    })?;
    if let Some(dir) = target.parent() {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    fs::rename(&download, &target).map_err(|e| format!("{}: {e}", target.display()))?;
    let verified = trust == Trust::Verified;
    list.record(serde_json::json!({
        "source": "horizon",
        "project": p.id,
        "slug": p.id,
        "title": p.name,
        "kind": "mod",
        "version": v.version,
        "number": v.version,
        "file": relative,
        "checksum": format!("SHA-256:{}", v.file.sha256),
        "page": format!("{SITE}/{}", p.id),
        "dependency": false,
        "verdict": if verified { "Verified" } else { "Unsigned" },
    }));
    list.save(home)?;
    log::info!(
        "mod registry: installed {id} {} kind={} verdict={}",
        v.version,
        if code { "code" } else { "content" },
        if verified { "Verified" } else { "Unsigned" }
    );
    Ok(Done {
        id: id.to_owned(),
        version: v.version.clone(),
        verified,
        code,
    })
}

/// Downloads `url` (at most `max` bytes): `https://` only, or a `file://` path
/// when the index itself is a local test registry.
pub fn download(url: &str, max: u64) -> Result<Vec<u8>, String> {
    if let Some(path) = url.strip_prefix("file://") {
        if !location().is_some_and(|at| is_local(&at)) {
            return Err(format!("{url} is not an https address"));
        }
        return fs::read(path).map_err(|e| format!("{path}: {e}"));
    }
    if !url.starts_with("https://") {
        return Err(format!("{url} is not an https address"));
    }
    let response = ureq::get(url)
        .set("User-Agent", AGENT)
        .call()
        .map_err(|e| e.to_string())?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(max + 1)
        .read_to_end(&mut body)
        .map_err(|e| e.to_string())?;
    if body.len() as u64 > max {
        return Err(format!("{url} is larger than the index says"));
    }
    Ok(body)
}

/// `mod-browser.json`, kept as JSON values so the launcher's entries this
/// game doesn't model (Modrinth resource packs, ported Java mods) are written
/// back as they were.
#[derive(Debug, Default)]
struct Installed {
    entries: Vec<serde_json::Value>,
}

impl Installed {
    fn load(home: &Path) -> Result<Self, String> {
        let path = home.join(MANIFEST);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let value: serde_json::Value =
            serde_json::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
        let entries = value["entries"]
            .as_array()
            .ok_or_else(|| format!("{}: entries must be an array", path.display()))?
            .clone();
        Ok(Self { entries })
    }

    fn save(&self, home: &Path) -> Result<(), String> {
        let path = home.join(MANIFEST);
        let part = home.join(format!(".{MANIFEST}.part"));
        let text = serde_json::to_string_pretty(&serde_json::json!({ "entries": self.entries }))
            .map_err(|e| e.to_string())?;
        fs::write(&part, text).map_err(|e| format!("{}: {e}", part.display()))?;
        fs::rename(&part, &path).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The registry's entry for project `id`.
    fn position(&self, id: &str) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| e["source"] == "horizon" && e["project"] == id)
    }

    /// The title of another entry that owns `file`.
    fn taken_by(&self, file: &str, id: &str) -> Option<String> {
        self.entries
            .iter()
            .find(|e| e["file"] == file && !(e["source"] == "horizon" && e["project"] == id))
            .map(|e| e["title"].as_str().unwrap_or("another mod").to_owned())
    }

    fn record(&mut self, entry: serde_json::Value) {
        let id = entry["project"].clone();
        self.entries
            .retain(|e| !(e["source"] == "horizon" && e["project"] == id));
        self.entries.push(entry);
    }

    /// The version of `id` installed from the registry whose file is still
    /// there; for a `horizon-mods/<id>.hmod` put there another way, its
    /// manifest's version.
    fn version_of(&self, home: &Path, id: &str) -> Option<String> {
        if let Some(e) = self.position(id).map(|i| &self.entries[i])
            && let (Some(version), Some(file)) = (e["version"].as_str(), e["file"].as_str())
            && home.join(file).exists()
        {
            return Some(version.to_owned());
        }
        let path: PathBuf = home.join(crate::mod_list::DIR).join(format!("{id}.hmod"));
        horizon_mod_package::Package::read(&path)
            .ok()
            .filter(|p| p.manifest.id == id)
            .map(|p| p.manifest.version)
    }
}

#[cfg(test)]
mod tests;
