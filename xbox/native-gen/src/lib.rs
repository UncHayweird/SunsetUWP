//! Compiling registry native mods into the console build. A UWP app cannot load a mod library,
//! so the build machine fetches the mods a build names, unpacks each one's source into
//! `xbox/native-mods/mods/<id>/`, points its SDK paths at this repository's Horizon, and names
//! it in the `sunset-native-mods` crate, which the game's UWP `main` hands to the mod host.
//! Each mod's package ships beside the game as `horizon-native-mods/<id>`.
//!
//! A mod that edits the game's own code (`[[native.mixin]]`, `[[native.module]]`,
//! `[[native.bridge]]`) has its edits applied to the game's source first ([`mixins`]). The
//! kinds this build can't apply yet (`[[native.state]]`, `[[native.loop]]`, `[[internals]]`)
//! are left out with the reason.
pub mod cfgs;
pub mod copies;
pub mod fixes;
pub mod mixins;

use std::fs;
use std::path::Path;

use horizon_mod_package::manifest::Manifest;
use toml_edit::{DocumentMut, Item, TableLike};

/// Where a mod's `Cargo.toml` finds the mod API on a PC (`.horizon/sdk/api/crates/…`).
pub const SDK: &str = ".horizon/sdk/api/";
/// From `xbox/native-mods/mods/<id>/` back to the repository root.
pub const ROOT_FROM_MOD: &str = "../../../../";
/// The line in `xbox/native-mods/Cargo.toml` after which the chosen mods are listed.
pub const MARK: &str = "# native-gen: mods";

/// The mod ids in a list: separated by commas, spaces or lines, `#` starting a comment.
/// Each id once, in the order first given.
pub fn ids(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        for id in line.split(|c: char| c == ',' || c.is_whitespace()) {
            if !id.is_empty() && !out.iter().any(|o| o == id) {
                out.push(id.to_owned());
            }
        }
    }
    out
}

/// The build's result for later jobs (`$GITHUB_OUTPUT`): `built=` and `left_out=` with the ids
/// separated by commas, and `summary`, the run page's summary, as a multi-line value whose end
/// marker the summary itself never holds. A mod request's answer is made from these.
pub fn github_outputs(built: &[&str], left_out: &[&str], summary: &str) -> String {
    let mut end = String::from("NATIVE_GEN_SUMMARY_END");
    while summary.contains(&end) {
        end.push('_');
    }
    let summary = summary.trim_end_matches('\n');
    format!(
        "built={}\nleft_out={}\nsummary<<{end}\n{summary}\n{end}\n",
        built.join(","),
        left_out.join(",")
    )
}

/// A mod request's build: the `horizon-native-mods/requested.txt` text (`sunset_launcher::REQUESTED`)
/// naming the mods it was requested for, the ones `built` that `xbox/mod-builds.txt`
/// (`listed`) doesn't list yet. The launcher offers each a new instance; None when there is none.
pub fn requested_text(built: &[&str], listed: &str) -> Option<String> {
    let listed = ids(listed);
    let new: Vec<&str> = built
        .iter()
        .copied()
        .filter(|id| !listed.iter().any(|l| l == id))
        .collect();
    (!new.is_empty()).then(|| {
        let mut text = String::from("# The native mods this build was requested for.\n");
        text.extend(new.iter().map(|id| format!("{id}\n")));
        text
    })
}

/// Why the mod `m` can't be compiled into the console build, from its manifest alone.
pub fn refusal(m: &Manifest) -> Option<String> {
    let Some(native) = &m.native else {
        return Some("isn't a native mod".into());
    };
    let edits = [
        (native.state.is_empty(), "[[native.state]]"),
        (native.r#loop.is_empty(), "[[native.loop]]"),
        (m.internals.is_empty(), "[[internals]]"),
    ];
    edits.iter().find(|(none, _)| !none).map(|(_, table)| {
        format!("it changes the game's own code with {table}, which this build can't do yet")
    })
}

/// Where the console gets each original Java jar `m` needs (`[[jar]]`: an asset and data layer
/// Horizon reads, never runs): Sunset's list of downloads, else Modrinth (`on_modrinth` asks it for
/// a SHA-512). Sunset's launcher downloads them at PLAY. The first jar with neither is why the mod
/// is left out: Horizon won't start a built-in mod without its jar.
pub fn jar_sources(
    m: &Manifest,
    on_modrinth: impl Fn(&str) -> bool,
) -> Result<Vec<String>, String> {
    m.jar
        .iter()
        .map(|jar| {
            let from = match sunset_launcher::jars::listed(jar.sha512()) {
                Some(listed) => listed.from.to_owned(),
                None if on_modrinth(jar.sha512()) => "Modrinth".to_owned(),
                None => {
                    return Err(format!(
                        "it needs the original `{}` {} jar, which isn't on Modrinth or in Sunset's \
                         list of downloads (xbox/sunset-launcher/src/jars.rs), and Horizon won't \
                         start without it",
                        jar.id(),
                        jar.version()
                    ));
                }
            };
            Ok(format!("`{}` {} from {from}", jar.id(), jar.version()))
        })
        .collect()
}

/// The required mods `m` names that aren't in `built`.
pub fn missing<'a>(m: &'a Manifest, built: &[&str]) -> Vec<&'a str> {
    m.dependencies
        .iter()
        .filter(|(id, d)| !d.details().optional && !built.contains(&id.as_str()))
        .map(|(id, _)| id.as_str())
        .collect()
}

/// A mod's `Cargo.toml` made to build inside this repository: its SDK paths point at Horizon
/// (`root` is the path back to the repository root), and what only a stand-alone build uses
/// (its own workspace, profiles, patches, a library type, dev-dependencies) is dropped. Returns
/// the package's name and the new text, or why the mod can't be built here.
pub fn adapt_cargo(text: &str, root: &str) -> Result<(String, String), String> {
    adapt_crate(text, root, "").map(|(name, text, _)| (name, text))
}

/// [`adapt_cargo`] for the crate in the package's folder `here` (`""` for the mod's own,
/// `src/core` for a crate of its own it ships): a path dependency may also be another crate
/// inside the package. Returns those crates' folders too, for adapting in turn.
pub fn adapt_crate(
    text: &str,
    root: &str,
    here: &str,
) -> Result<(String, String, Vec<String>), String> {
    let mut doc: DocumentMut = text.parse().map_err(|e| format!("Cargo.toml: {e}"))?;
    let mut inner = Vec::new();
    let name = doc
        .get("package")
        .and_then(|p| p.get("name"))
        .and_then(Item::as_str)
        .ok_or("Cargo.toml has no package name")?
        .to_owned();
    for key in [
        "workspace",
        "profile",
        "patch",
        "replace",
        "dev-dependencies",
    ] {
        doc.remove(key);
    }
    if let Some(lib) = doc.get_mut("lib").and_then(Item::as_table_like_mut) {
        lib.remove("crate-type");
    }
    for key in ["dependencies", "build-dependencies"] {
        if let Some(deps) = doc.get_mut(key) {
            fix_deps(deps, root, here, &mut inner)?;
        }
    }
    if let Some(targets) = doc.get_mut("target").and_then(Item::as_table_like_mut) {
        for (_, target) in targets.iter_mut() {
            if let Some(target) = target.as_table_like_mut() {
                target.remove("dev-dependencies");
                for key in ["dependencies", "build-dependencies"] {
                    if let Some(deps) = target.get_mut(key) {
                        fix_deps(deps, root, here, &mut inner)?;
                    }
                }
            }
        }
    }
    Ok((name, doc.to_string(), inner))
}

fn fix_deps(
    deps: &mut Item,
    root: &str,
    here: &str,
    inner: &mut Vec<String>,
) -> Result<(), String> {
    let Some(deps) = deps.as_table_like_mut() else {
        return Ok(());
    };
    for (name, dep) in deps.iter_mut() {
        let Some(dep) = dep.as_table_like_mut() else {
            continue;
        };
        fix_dep(name.get(), dep, root, here, inner)?;
    }
    Ok(())
}

fn fix_dep(
    name: &str,
    dep: &mut dyn TableLike,
    root: &str,
    here: &str,
    inner: &mut Vec<String>,
) -> Result<(), String> {
    if dep.contains_key("git") {
        return Err(format!(
            "it fetches {name} from git, which this build doesn't do"
        ));
    }
    let Some(path) = dep.get("path").and_then(Item::as_str) else {
        return Ok(());
    };
    // Where the path lands inside the package, `/`-separated.
    let mut at: Vec<&str> = here.split('/').filter(|p| !p.is_empty()).collect();
    if path.starts_with('/') || path.contains('\\') || path.contains(':') {
        return Err(format!(
            "it needs {name} from {path}, outside its own package"
        ));
    }
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                at.pop().ok_or_else(|| {
                    format!("it needs {name} from {path}, outside its own package")
                })?;
            }
            part => at.push(part),
        }
    }
    let at = at.join("/");
    if let Some(rest) = format!("{at}/").strip_prefix(SDK) {
        let rest = rest.trim_end_matches('/');
        dep.insert("path", toml_edit::value(format!("{root}horizon/{rest}")));
    } else if at.starts_with(".horizon/") || at.is_empty() {
        return Err(format!(
            "it needs {name} from {path}, outside Horizon's SDK"
        ));
    } else if !inner.contains(&at) {
        inner.push(at);
    }
    Ok(())
}

/// A mod compiled into the build.
#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    pub id: String,
    /// Its Cargo package name.
    pub package: String,
    pub version: String,
    /// `Client`, `Server` or `Both`, as `mod_api::Side` names it.
    pub side: String,
}

/// `xbox/native-mods/Cargo.toml` (`base`) naming `mods` after [`MARK`], as `mod_0`, `mod_1`, …,
/// then what the copies of game functions need ([`copies`]).
pub fn crate_toml(base: &str, mods: &[Built], replaced: &copies::Replaced) -> String {
    let head = base.split(MARK).next().unwrap_or(base);
    let mut out = format!("{head}{MARK}\n");
    for (n, m) in mods.iter().enumerate() {
        out += &format!(
            "mod_{n} = {{ package = {:?}, path = \"mods/{}\" }}\n",
            m.package, m.id
        );
    }
    for line in &replaced.deps {
        out += &format!("{line}\n");
    }
    out
}

/// `xbox/native-mods/src/list.rs` for `mods`, with the copies of game functions their mixins
/// changed ([`copies`]), installed as the list is first read.
pub fn list_rs(mods: &[Built], replaced: &copies::Replaced) -> String {
    let mut entries = String::new();
    let mut built = String::new();
    for (n, m) in mods.iter().enumerate() {
        entries += &format!(
            "        mod_api::ModEntry::new({:?}, mod_{n}::hooks()),\n",
            m.id
        );
        built += &format!(
            "    mod_api::__private::native::BuiltMod {{ id: {:?}, version: {:?}, side: mod_api::Side::{} }},\n",
            m.id, m.version, m.side
        );
    }
    let what = if mods.is_empty() {
        "this build compiles no native mods".to_owned()
    } else {
        format!("the {} native mods this build compiles in", mods.len())
    };
    let mut copies = String::new();
    let mut install = "";
    if !replaced.modules.is_empty() {
        install = "    replaced::install();\n";
        let uses: String = replaced
            .uses
            .iter()
            .filter_map(|(lib, id)| {
                let n = mods.iter().position(|m| m.id == *id)?;
                Some(format!("    pub use mod_{n} as {lib};\n"))
            })
            .collect();
        let mut modules = String::new();
        let mut calls = String::new();
        for (n, (from, code)) in replaced.modules.iter().enumerate() {
            // As printed: indenting it would change its multi-line strings (shaders).
            modules += &format!(
                "    /// `horizon/{from}`'s edited functions.\n    mod copy_{n} {{\n{code}}}\n\n"
            );
            calls += &format!("        copy_{n}::install();\n");
        }
        copies = format!(
            "\n/// The mods by their own crate names, for [`replaced`].\n\
             mod replaced_mods {{\n{uses}}}\n\n\
             /// Game functions the mods' mixins changed in a crate the mods use, compiled here as\n\
             /// edited and installed in its slots for them (xbox/native-gen/src/copies.rs).\n\
             #[allow(unused_imports, unused_variables, unused_mut, dead_code, clippy::all)]\n\
             mod replaced {{\n{modules}    pub(super) fn install() {{\n{calls}    }}\n}}\n"
        );
    }
    format!(
        "// Written by xbox/native-gen: {what}.\n\n\
         /// Each compiled-in mod's hooks.\n\
         pub fn entries() -> Vec<mod_api::ModEntry> {{\n{install}    vec![\n{entries}    ]\n}}\n\n\
         /// What each compiled-in mod was built as.\n\
         pub static BUILT: &[mod_api::__private::native::BuiltMod] = &[\n{built}];\n{copies}"
    )
}

/// Unpacks the mod package (a zip) `hmod` into the new folder `dest`. Refuses entries that
/// would land outside it, and links.
pub fn unpack(hmod: &Path, dest: &Path) -> Result<(), String> {
    let file = fs::File::open(hmod).map_err(|e| format!("{}: {e}", hmod.display()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("not a zip: {e}"))?;
    if dest.exists() {
        fs::remove_dir_all(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    }
    for n in 0..zip.len() {
        let mut entry = zip.by_index(n).map_err(|e| e.to_string())?;
        let label = entry.name().map(|n| n.into_owned()).unwrap_or_default();
        let Some(rel) = entry.enclosed_name() else {
            return Err(format!("{label} leaves the package"));
        };
        if entry.is_symlink() {
            return Err(format!("{label} is a link"));
        }
        let out = dest.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
            continue;
        }
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let mut to = fs::File::create(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        std::io::copy(&mut entry, &mut to).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    Ok(())
}

/// A game item this build's Horizon builds only for its tests, that a mod's code calls: its
/// file, its name and the type it belongs to, if any.
pub type Ungate = (std::path::PathBuf, String, Option<String>);

/// The game items a build made `pub`, the crates it had a game crate use and the test-only
/// items it built in, so mods' code compiles with this Horizon (each found by a round of
/// `cargo check`), kept for the next build in its cache (`horizon/target/native-fit.txt`):
/// applied all at once there, they spare it the rounds that found them. One line each,
/// tab-separated, paths from `root` with `/`.
pub fn fit_memory(
    root: &Path,
    widen: &[(std::path::PathBuf, String)],
    linked: &[(std::path::PathBuf, String, String)],
    ungate: &[Ungate],
) -> String {
    let base = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let relative = |path: &Path| -> Option<String> {
        let path = path.canonicalize().ok()?;
        let path = path
            .strip_prefix(&base)
            .ok()?
            .to_string_lossy()
            .replace('\\', "/");
        Some(path)
    };
    let plain = |text: &str| !text.contains(['\t', '\n', '\r']);
    let mut out = String::new();
    for (path, name) in widen {
        if let Some(path) = relative(path).filter(|_| plain(name)) {
            out += &format!("pub\t{path}\t{name}\n");
        }
    }
    for (cargo, name, spec) in linked {
        if let Some(cargo) = relative(cargo).filter(|_| plain(name) && plain(spec)) {
            out += &format!("use\t{cargo}\t{name}\t{spec}\n");
        }
    }
    for (path, name, owner) in ungate {
        let owner = owner.as_deref().unwrap_or("");
        if let Some(path) = relative(path).filter(|_| plain(name) && plain(owner)) {
            out += &format!("test\t{path}\t{name}\t{owner}\n");
        }
    }
    out
}

/// What [`fit_memory`] wrote, for this checkout at `root`: lines naming a file it doesn't have
/// are dropped.
#[allow(clippy::type_complexity)]
pub fn read_fit_memory(
    root: &Path,
    text: &str,
) -> (
    Vec<(std::path::PathBuf, String)>,
    Vec<(std::path::PathBuf, String, String)>,
    Vec<Ungate>,
) {
    let (mut widen, mut linked, mut ungate) = (Vec::new(), Vec::new(), Vec::new());
    for line in text.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        match parts.as_slice() {
            ["pub", path, name] if root.join(path).is_file() => {
                widen.push((root.join(path), name.to_string()));
            }
            ["use", cargo, name, spec] if root.join(cargo).is_file() => {
                linked.push((root.join(cargo), name.to_string(), spec.to_string()));
            }
            ["test", path, name, owner] if root.join(path).is_file() => {
                let owner = (!owner.is_empty()).then(|| owner.to_string());
                ungate.push((root.join(path), name.to_string(), owner));
            }
            _ => {}
        }
    }
    (widen, linked, ungate)
}

#[cfg(test)]
mod tests;
