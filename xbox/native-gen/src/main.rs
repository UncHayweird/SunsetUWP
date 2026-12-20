//! `sunset-native-gen <repository root> [mod ids…]`: compiles the native mods named in
//! `xbox/native-mods.txt` and on the command line into the console build (see the library).
//! Mods it can't build are left out with the reason; the build goes on without them. Prints a
//! summary, also to the CI run's page, and the number compiled in as `count` for later steps.
//!
//! Mods that edit the game's code are applied to `horizon/` itself, which the build then
//! compiles: run it on a fresh checkout. `SUNSET_MIXINS_TOOL` may name a horizon-mixins already
//! built with both patches; otherwise it is built once into `xbox/native-mods/mixins-tool/`.
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use horizon_mod_package::index::{self, Index, Kind};
use sunset_launcher::registry;
use sunset_native_gen::{
    Built, ROOT_FROM_MOD, Ungate, adapt_crate, copies, crate_toml, fit_memory, fixes,
    github_outputs, ids, jar_sources, list_rs, missing, mixins, read_fit_memory, refusal,
    requested_text, unpack,
};

const GAME: &str = "26.3";
/// Where horizon-mixins comes from (`mixins_tool::REV` names the commit).
const MIXINS_GIT: &str = "https://github.com/horizon-rust/horizon-mixins";
/// From a Horizon crate's folder (`horizon/crates/<name>/`) to `xbox/native-mods/mods/`.
const MODS_FROM_CRATE: &str = "../../../xbox/native-mods/mods/";

struct Fetched {
    built: Built,
    manifest: horizon_mod_package::manifest::Manifest,
    hmod: PathBuf,
}

/// Run as `--materialize <dir>` by [`edit_game`]: Horizon's function prints a build script's
/// lines for every file it reads, which a child keeps out of the log.
const MATERIALIZE: &str = "--materialize";

fn main() {
    let mut args = std::env::args().skip(1);
    let first = args.next().expect("give the repository root");
    if first == MATERIALIZE {
        let dir = PathBuf::from(args.next().expect("give the folder"));
        if let Err(why) = horizon_mod_api_gen::materialize_game_modules(&dir) {
            eprintln!("{why}");
            std::process::exit(1);
        }
        return;
    }
    let root = PathBuf::from(first);
    let mut text = fs::read_to_string(root.join("xbox/native-mods.txt")).unwrap_or_default();
    for arg in args {
        text = text + "\n" + &arg;
    }
    let wanted = ids(&text);
    let crate_dir = root.join("xbox/native-mods");
    let mods_dir = crate_dir.join("mods");
    let work = mods_dir.join(".work");
    let package = crate_dir.join("package/horizon-native-mods");
    for dir in [&mods_dir, &package] {
        let _ = fs::remove_dir_all(dir);
    }
    fs::create_dir_all(&work).expect("make xbox/native-mods/mods/.work");
    fs::create_dir_all(&package).expect("make xbox/native-mods/package");

    let mut left_out: Vec<(String, String)> = Vec::new();
    let mut fetched: Vec<Fetched> = Vec::new();
    if !wanted.is_empty() {
        match registry_index(&work) {
            Ok(index) => {
                for id in &wanted {
                    match fetch(&index, id, &work) {
                        Ok(f) => fetched.push(f),
                        Err(why) => left_out.push((id.clone(), why)),
                    }
                }
            }
            Err(why) => left_out.extend(wanted.iter().map(|id| (id.clone(), why.clone()))),
        }
    }
    prune(&mut fetched, &mut left_out);
    let mut ready = Vec::new();
    for mut f in fetched {
        match place(&f, &mods_dir) {
            Ok(package_name) => {
                f.built.package = package_name;
                fix(&root, &mods_dir, &mut f);
                ready.push(f);
            }
            Err(why) => left_out.push((f.built.id, why)),
        }
    }
    prune(&mut ready, &mut left_out);
    // Apply the game edits and check the game compiles; mods it fails on are left out and the
    // rest tried again.
    let mut stage = None;
    let skip = std::env::var("SUNSET_SKIP_CHECK").is_ok_and(|v| v == "1");
    let mut edited: Vec<PathBuf> = Vec::new();
    // Game items a mod's code calls that this build's Horizon keeps private (a newer Horizon
    // than the mod's): made `pub` after each round's edits.
    // Crates a mod's code names in a game crate that this build's Horizon doesn't have it use
    // (Horizon moved it to another crate since): added after each round's edits.
    // Both start with what the last build found (its cache keeps them), which spares the rounds
    // that found them; if the game then fails in a way they don't explain, they are dropped
    // once and found again.
    let memory = root.join("horizon/target/native-fit.txt");
    // Game items a mod's code calls that this build's Horizon builds only for its tests: built
    // in before each round's edits (and the tool's copy of Horizon made again when they change),
    // with the mods that called them (not known for the ones remembered).
    let (mut widen, mut linked, mut ungate) =
        read_fit_memory(&root, &fs::read_to_string(&memory).unwrap_or_default());
    let mut remembered = (widen.len(), linked.len(), ungate.len());
    if remembered != (0, 0, 0) {
        println!(
            "check: from the last build: {} game items made pub, {} crates added, {} test-only \
             items built in",
            remembered.0, remembered.1, remembered.2
        );
    }
    let mut ungated_by: Vec<String> = Vec::new();
    let mut replaced = copies::Replaced::default();
    // Mods that add the same game modules as another mod still in: each waits for that one to
    // be left out ([`module_rival`]).
    let mut held: Vec<(Fetched, String)> = Vec::new();
    for round in 1.. {
        let back: Vec<usize> = (0..held.len())
            .filter(|&i| !ready.iter().any(|f| f.built.id == held[i].1))
            .collect();
        for i in back.into_iter().rev() {
            let (f, rival) = held.remove(i);
            println!(
                "game edits: {rival} was left out, so {} is tried again",
                f.built.id
            );
            left_out.retain(|(id, _)| *id != f.built.id);
            ready.push(f);
        }
        let mut originals = Originals::new();
        if !ready.is_empty() {
            apply_ungate(&ungate, &mut originals);
        }
        let (edits, copied, retry) = edit_game(
            &root,
            &mut stage,
            &mut ready,
            &mut left_out,
            &ungate,
            &mut held,
        );
        originals.extend(edits);
        // The check adds the mods to Horizon's lock file: put it back with the rest, or a build
        // left with no mods (run with --locked) can't start.
        remember(&mut originals, root.join("horizon/Cargo.lock"));
        replaced = copied;
        if retry {
            restore(originals);
            continue;
        }
        // With no mods left, Horizon stays as it is.
        if ready.is_empty() {
            restore(std::mem::take(&mut originals));
        }
        for (path, name) in widen.iter().filter(|_| !ready.is_empty()) {
            remember(&mut originals, path.clone());
            if let Some(text) = fs::read_to_string(path)
                .ok()
                .and_then(|t| mixins::widened(&t, name))
            {
                let _ = fs::write(path, text);
            }
        }
        for (cargo, name, spec) in linked.iter().filter(|_| !ready.is_empty()) {
            remember(&mut originals, cargo.clone());
            if let Ok(Some(text)) = fs::read_to_string(cargo)
                .map_err(|e| e.to_string())
                .and_then(|t| mixins::with_dependency(&t, name, spec))
            {
                let _ = fs::write(cargo, text);
            }
        }
        let chosen: Vec<Built> = ready.iter().map(|f| f.built.clone()).collect();
        write_crate(&crate_dir, &chosen, &replaced);
        // A held mod's rival was left out in this round's edits: try again with it.
        if held
            .iter()
            .any(|(_, rival)| !ready.iter().any(|f| f.built.id == *rival))
        {
            restore(originals);
            continue;
        }
        if ready.is_empty() || skip {
            edited = originals.into_iter().map(|(p, _)| p).collect();
            break;
        }
        let errors = match check(&root) {
            Ok(()) => {
                edited = originals.into_iter().map(|(p, _)| p).collect();
                break;
            }
            Err(errors) => errors,
        };
        // Private, moved and test-only items first: that's this build's Horizon, not the mod.
        if let Ok(places) = &errors
            && round < 16
        {
            let private = private_items(&root, places, &widen);
            for (path, name) in &private {
                let shown = path
                    .strip_prefix(&root)
                    .unwrap_or(path)
                    .display()
                    .to_string();
                println!("check: `{name}` ({shown}) is private; a mod's code calls it: made pub");
            }
            let unlinked = unlinked_crates(&root, places, &linked);
            for (cargo, name, _) in &unlinked {
                let shown = cargo
                    .parent()
                    .and_then(|d| d.file_name())
                    .unwrap_or_default();
                println!(
                    "check: {} doesn't use `{name}`; a mod's code does: added",
                    shown.to_string_lossy()
                );
            }
            let tests = test_only_items(&root, places, &ungate, &originals);
            for (path, name, _) in &tests {
                let shown = path
                    .strip_prefix(&root)
                    .unwrap_or(path)
                    .display()
                    .to_string();
                println!(
                    "check: `{name}` ({shown}) is built only for Horizon's tests; a mod's code \
                     calls it: built in"
                );
            }
            if !tests.is_empty() {
                let calls: Vec<mixins::Place> = places
                    .iter()
                    .filter(|p| p.missing.is_some())
                    .cloned()
                    .collect();
                for (id, _) in culprits(&root, &mut stage, &ready, &calls).unwrap_or_default() {
                    if !ungated_by.contains(&id) {
                        ungated_by.push(id);
                    }
                }
            }
            if !private.is_empty() || !unlinked.is_empty() || !tests.is_empty() {
                widen.extend(private);
                linked.extend(unlinked);
                if !tests.is_empty() {
                    ungate.extend(tests);
                    // The tool's copy of Horizon has to have them too.
                    stage = None;
                }
                restore(originals);
                continue;
            }
        }
        // Before any mod is blamed: the remembered edits may be what fails now.
        if remembered != (0, 0, 0) {
            println!(
                "check: the game didn't compile with the edits remembered from the last build: \
                 trying again without them"
            );
            widen.drain(..remembered.0);
            linked.drain(..remembered.1);
            if remembered.2 != 0 {
                ungate.drain(..remembered.2);
                // The tool's copy of Horizon has them built in: made again without.
                stage = None;
            }
            remembered = (0, 0, 0);
            restore(originals);
            continue;
        }
        // Blame first: it reads the edited files at the lines the errors name.
        let blamed = match &errors {
            Ok(places) if round < 16 => culprits(&root, &mut stage, &ready, places),
            // Cargo itself refused (a mod's crate needs a newer Rust, a dependency it can't
            // resolve…): the mods whose packages its message names.
            Err(text) if round < 16 => {
                let named: Vec<(String, String)> = ready
                    .iter()
                    .filter(|f| {
                        let p = &f.built.package;
                        text.contains(&format!("{p}@")) || text.contains(&format!("`{p}`"))
                    })
                    .map(|f| (f.built.id.clone(), last_line(text)))
                    .collect();
                (!named.is_empty()).then_some(named)
            }
            _ => None,
        };
        // An error in a file whose test-only items were built in, that no mod's code explains:
        // those items don't compile in this build, so the mods that called them are left out.
        let blamed = match (blamed, &errors) {
            (None, Ok(places)) if !ungate.is_empty() && !ungated_by.is_empty() => {
                let files: Vec<PathBuf> = ungate
                    .iter()
                    .filter_map(|(p, _, _)| p.canonicalize().ok())
                    .collect();
                let inside = places.iter().any(|p| {
                    let path = Path::new(&p.file);
                    let path = if path.is_absolute() {
                        path.to_path_buf()
                    } else {
                        root.join("horizon").join(path)
                    };
                    path.canonicalize().is_ok_and(|p| files.contains(&p))
                });
                if inside {
                    let why = places
                        .first()
                        .map(|p| p.message.clone())
                        .unwrap_or_default();
                    let blamed: Vec<(String, String)> = ungated_by
                        .drain(..)
                        .map(|id| (id, format!("the test-only game code it calls: {why}")))
                        .collect();
                    ungate.clear();
                    stage = None;
                    Some(blamed)
                } else {
                    None
                }
            }
            (blamed, _) => blamed,
        };
        restore(originals);
        match blamed {
            Some(blamed) => {
                for (id, error) in blamed {
                    let why = format!("it doesn't compile with this build's Horizon: {error}");
                    leave_out(&mut ready, &mut left_out, |f| f.built.id == id, &why);
                }
            }
            None => {
                let why = match errors {
                    Ok(places) => format!(
                        "the game didn't compile with the chosen mods: {}",
                        places.first().map(|p| p.message.as_str()).unwrap_or("")
                    ),
                    Err(text) => format!("cargo check failed: {}", last_line(&text)),
                };
                leave_out(&mut ready, &mut left_out, |_| true, &why);
            }
        }
    }
    let mut built = Vec::new();
    for f in ready {
        // The game reads it again at start, by this name (`runtime::Runtime::load`).
        let shipped = package.join(&f.built.id);
        match fs::copy(&f.hmod, &shipped)
            .map_err(|e| format!("package: {e}"))
            .and_then(|_| {
                horizon_mod_package::packages::read_native(&shipped).map_err(|e| e.to_string())
            }) {
            Ok(_) => built.push(f.built),
            Err(why) => left_out.push((f.built.id, why)),
        }
    }

    write_crate(&crate_dir, &built, &replaced);
    // The build cache's timestamps would hide these edits from cargo in a later build that
    // doesn't make them (xbox/tools/ci_mtimes.py reads this list and has them rebuilt).
    edited.push(crate_dir.join("Cargo.toml"));
    edited.push(crate_dir.join("src/list.rs"));
    let list: String = edited
        .iter()
        .filter_map(|p| p.strip_prefix(&root).ok())
        .map(|p| format!("{}\n", p.to_string_lossy().replace('\\', "/")))
        .collect();
    let marker = root.join("horizon/target/native-edited.txt");
    if fs::create_dir_all(root.join("horizon/target")).is_ok() {
        let _ = fs::write(marker, list);
        // Kept only from a build that checked them; a build without mods leaves the last one's.
        if !built.is_empty() && !skip {
            let _ = fs::write(&memory, fit_memory(&root, &widen, &linked, &ungate));
        }
    }

    // Horizon has one mod image slot for all mods together; a second mod's picture replaces
    // the first's. Said in the summary when more than one built-in mod draws into it.
    let sharing: Vec<String> = built
        .iter()
        .filter(|b| {
            rust_files_in(&root.join("xbox/native-mods/mods").join(&b.id))
                .iter()
                .any(|p| fs::read_to_string(p).is_ok_and(|t| mixins::uses_mod_image(&t)))
        })
        .map(|b| b.id.clone())
        .collect();
    let summary = summary(&built, &left_out, &sharing);
    print!("{summary}");
    append_env("GITHUB_STEP_SUMMARY", &summary);
    append_env("GITHUB_OUTPUT", &format!("count={}\n", built.len()));
    let built_ids: Vec<&str> = built.iter().map(|b| b.id.as_str()).collect();
    let left_ids: Vec<&str> = left_out.iter().map(|(id, _)| id.as_str()).collect();
    append_env(
        "GITHUB_OUTPUT",
        &github_outputs(&built_ids, &left_ids, &summary),
    );
    // A mod request's build (MOD_REQUEST, the issue number) names the mods it was made for, so
    // the launcher offers them a new instance.
    if std::env::var("MOD_REQUEST").is_ok_and(|n| !n.trim().is_empty()) {
        let listed = fs::read_to_string(root.join("xbox/mod-builds.txt")).unwrap_or_default();
        if let Some(text) = requested_text(&built_ids, &listed) {
            let _ = fs::write(package.join(sunset_launcher::REQUESTED), text);
        }
    }
}

/// The line of cargo's `text` that says what went wrong: its first error, else its last line.
fn last_line(text: &str) -> String {
    let says = |l: &&str| l.starts_with("error") && !l.contains("could not compile");
    let line = text
        .lines()
        .find(says)
        .or_else(|| text.lines().rev().find(|l| !l.trim().is_empty()))
        .unwrap_or("");
    line.trim().trim_start_matches("error: ").to_owned()
}

/// `xbox/native-mods` naming the mods `built`.
fn write_crate(crate_dir: &Path, built: &[Built], replaced: &copies::Replaced) {
    let base =
        fs::read_to_string(crate_dir.join("Cargo.toml")).expect("read xbox/native-mods/Cargo.toml");
    fs::write(
        crate_dir.join("Cargo.toml"),
        crate_toml(&base, built, replaced),
    )
    .expect("write Cargo.toml");
    fs::write(crate_dir.join("src/list.rs"), list_rs(built, replaced)).expect("write src/list.rs");
}

/// Downloads `url` with curl (on the build machines, and it uses the system's certificates),
/// refusing more than `max` bytes.
fn get(url: &str, max: u64) -> Result<Vec<u8>, String> {
    let out = std::process::Command::new("curl")
        .args([
            "-sSfL",
            "--retry",
            "3",
            "--max-filesize",
            &max.to_string(),
            url,
        ])
        .output()
        .map_err(|e| format!("curl: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{url}: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

/// Horizon's registry list, checked with its signature (the launcher's own sync).
fn registry_index(work: &Path) -> Result<Index, String> {
    let (dist, game) = (work.join("dist"), work.join("game"));
    registry::sync_with(&dist, &game, &get)
        .map_err(|e| format!("Horizon's registry couldn't be read: {e}"))?;
    let text = index::record::read(&game, None).map_err(|e| format!("registry: {e}"))?;
    Index::parse(&text).map_err(|e| format!("registry: {e}"))
}

/// Downloads and checks the newest version of native mod `id` that this game can load.
fn fetch(index: &Index, id: &str, work: &Path) -> Result<Fetched, String> {
    let p = index.project(id).ok_or("it isn't in Horizon's registry")?;
    if p.kind != Kind::NativeMod {
        return Err(format!(
            "{} isn't a native mod (install it from the launcher)",
            p.name
        ));
    }
    let v = index
        .installable(p, GAME)
        .filter(|v| index.revoked(&p.id, &v.file.sha256).is_none())
        .ok_or_else(|| format!("{} has no version for {GAME}", p.name))?;
    let hmod = work.join(format!("{id}.hmod"));
    let bytes = get(&v.file.url, v.file.size)?;
    fs::write(&hmod, bytes).map_err(|e| format!("{}: {e}", hmod.display()))?;
    index::check_file(index, p, v, &hmod)?;
    let manifest = horizon_mod_package::packages::read_native(&hmod)
        .map_err(|e| e.to_string())?
        .manifest;
    if manifest.id != id {
        return Err(format!("its package is named {}", manifest.id));
    }
    if let Some(why) = refusal(&manifest) {
        return Err(why);
    }
    let modrinth = |sha512: &str| {
        let url = format!("https://api.modrinth.com/v2/version_file/{sha512}?algorithm=sha512");
        get(&url, 1 << 20).is_ok()
    };
    for jar in jar_sources(&manifest, modrinth)? {
        println!("jars: {id} needs the original {jar}: Sunset's launcher downloads it at PLAY");
    }
    let built = Built {
        id: id.to_owned(),
        package: String::new(),
        version: manifest.version.clone(),
        side: format!("{:?}", manifest.side),
    };
    Ok(Fetched {
        built,
        manifest,
        hmod,
    })
}

/// Leaves out each mod whose required mods are left out: it can't start either.
fn prune(mods: &mut Vec<Fetched>, left_out: &mut Vec<(String, String)>) {
    loop {
        let ids: Vec<String> = mods.iter().map(|f| f.built.id.clone()).collect();
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let Some(n) = mods
            .iter()
            .position(|f| !missing(&f.manifest, &ids).is_empty())
        else {
            break;
        };
        let f = mods.remove(n);
        let needs = missing(&f.manifest, &ids).join(", ");
        left_out.push((f.built.id, format!("it needs {needs}: add it to the list")));
    }
}

/// What a round of [`edit_game`] wrote into the checkout: each file as it was before (`None`:
/// it was new), so the next round starts from Horizon's own source again.
/// The private items `places` name that Horizon's own sources define (and `widen` doesn't
/// hold yet), with the file each is in.
fn private_items(
    root: &Path,
    places: &[mixins::Place],
    widen: &[(PathBuf, String)],
) -> Vec<(PathBuf, String)> {
    let crates = root.join("horizon/crates");
    let mut out: Vec<(PathBuf, String)> = Vec::new();
    for (file, name) in places.iter().filter_map(|p| p.private.clone()) {
        // A type by its path: the files of its module that define it.
        if file.is_empty() && !name.contains('.') {
            let parts: Vec<&str> = name.split("::").collect();
            let Some((ident, path)) = parts.split_last() else {
                continue;
            };
            let module = path.last();
            for path in rust_files(&crates) {
                let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned());
                let parent = path
                    .parent()
                    .and_then(|d| d.file_name())
                    .map(|d| d.to_string_lossy().into_owned());
                let in_module = module.is_none_or(|m| {
                    stem.as_deref() == Some(m)
                        || (stem.as_deref() == Some("mod") && parent.as_deref() == Some(m))
                });
                if !in_module {
                    continue;
                }
                let item = (path, ident.to_string());
                let found = fs::read_to_string(&item.0)
                    .ok()
                    .filter(|text| {
                        mixins::defines_struct(text, ident)
                            || text.contains(&format!("enum {ident}"))
                    })
                    .and_then(|text| mixins::widened(&text, ident));
                if found.is_some() && !widen.contains(&item) && !out.contains(&item) {
                    out.push(item);
                }
            }
            continue;
        }
        // A field: the files that define its struct.
        if file.is_empty() {
            let files = rust_files(&crates);
            let mut any = false;
            for path in &files {
                let item = (path.clone(), name.clone());
                let text = fs::read_to_string(path).unwrap_or_default();
                if text.contains("struct") {
                    any |= mixins::defines_struct(&text, name.split('.').next().unwrap_or(""));
                }
                let found = mixins::widened(&text, &name);
                if found.is_some() && !widen.contains(&item) && !out.contains(&item) {
                    out.push(item);
                }
            }
            // A struct the error names by another name Horizon gives it (`pub use
            // flat::State as FlatEditor`): the files of that module.
            if !any && let Some((strukt, field)) = name.split_once('.') {
                for path in &files {
                    let text = fs::read_to_string(path).unwrap_or_default();
                    if !text.contains(&format!("as {strukt}")) {
                        continue;
                    }
                    // Its crate's `crates/<crate>/src` folder, by the path's parts (Windows
                    // writes `\`).
                    let Some(src) = path
                        .ancestors()
                        .find(|a| {
                            a.file_name().is_some_and(|n| n == "src")
                                && a.parent()
                                    .and_then(Path::parent)
                                    .and_then(Path::file_name)
                                    .is_some_and(|n| n == "crates")
                        })
                        .map(Path::to_path_buf)
                    else {
                        continue;
                    };
                    for (module, original) in mixins::aliases(&text, strukt) {
                        let named = format!("{original}.{field}");
                        for candidate in files.iter().filter(|f| {
                            f.starts_with(&src)
                                && (f.file_stem().is_some_and(|s| *s == *module)
                                    || (f.file_stem().is_some_and(|s| s == "mod")
                                        && f.parent()
                                            .and_then(|d| d.file_name())
                                            .is_some_and(|d| *d == *module)))
                        }) {
                            let item = (candidate.clone(), named.clone());
                            let found = fs::read_to_string(candidate)
                                .ok()
                                .and_then(|text| mixins::widened(&text, &named));
                            if found.is_some() && !widen.contains(&item) && !out.contains(&item) {
                                out.push(item);
                            }
                        }
                    }
                }
            }
            continue;
        }
        // Cargo names a workspace file from the workspace's folder.
        let path = Path::new(&file);
        let path = if path.is_absolute() {
            path.to_path_buf()
        } else {
            root.join("horizon").join(path)
        };
        let Ok(path) = path.canonicalize() else {
            continue;
        };
        let inside = crates.canonicalize().is_ok_and(|c| path.starts_with(c));
        let item = (path, name);
        if inside && !widen.contains(&item) && !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// Takes `#[cfg(test)]` off the items of `ungate` (file, name, the type of its `impl`), from
/// the files as they are before a round's edits.
fn apply_ungate(ungate: &[Ungate], originals: &mut Originals) {
    let files: BTreeSet<&PathBuf> = ungate.iter().map(|(p, _, _)| p).collect();
    for path in files {
        let Ok(text) = fs::read_to_string(path) else {
            continue;
        };
        let lines: BTreeSet<usize> = mixins::test_only(&text)
            .into_iter()
            .filter(|t| {
                ungate
                    .iter()
                    .any(|(p, name, owner)| p == path && *name == t.name && *owner == t.owner)
            })
            .map(|t| t.line)
            .collect();
        if let Some(text) = mixins::ungated(&text, &lines) {
            remember(originals, path.clone());
            let _ = fs::write(path, text);
        }
    }
}

/// The items the check's errors say the code can't find that Horizon builds only for its
/// tests (each as file, name, the type of its `impl`), and the test-only items their code uses
/// in turn; none already in `ungate`. Read from the files as they were before the round's
/// edits (`originals`).
fn test_only_items(
    root: &Path,
    places: &[mixins::Place],
    ungate: &[Ungate],
    originals: &Originals,
) -> Vec<Ungate> {
    let crates = root.join("horizon/crates");
    let mut out = Vec::new();
    for place in places {
        let Some((name, owner)) = &place.missing else {
            continue;
        };
        // The crate the error is in; a mod's own crate may call into any.
        let file = place.file.replace('\\', "/");
        let dirs: Vec<PathBuf> = match file.find("crates/") {
            Some(at) if !file.contains("native-mods/") => {
                let rest = &file[at + "crates/".len()..];
                match rest.split('/').next() {
                    Some(name) => vec![crates.join(name)],
                    None => continue,
                }
            }
            _ => all_crates(&crates),
        };
        for item in test_only_named(&dirs, name, owner.as_deref(), ungate, originals) {
            if !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out
}

/// The folders of Horizon's crates.
fn all_crates(crates: &Path) -> Vec<PathBuf> {
    fs::read_dir(crates)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("Cargo.toml").exists())
        .collect()
}

/// The test-only items named `name` (of an `impl` of `owner`, if given) in the crates `dirs`,
/// and the test-only items of the same crate their code uses in turn; none already in
/// `ungate`. Read from the files as they were before the round's edits (`originals`).
fn test_only_named(
    dirs: &[PathBuf],
    name: &str,
    owner: Option<&str>,
    ungate: &[Ungate],
    originals: &Originals,
) -> Vec<Ungate> {
    let read = |path: &Path| -> Option<String> {
        match originals.iter().find(|(p, _)| p == path) {
            Some((_, Some(bytes))) => String::from_utf8(bytes.clone()).ok(),
            Some((_, None)) => None,
            None => fs::read_to_string(path).ok(),
        }
    };
    let mut out: Vec<Ungate> = Vec::new();
    for dir in dirs {
        let mut items: Vec<(PathBuf, mixins::TestOnly)> = Vec::new();
        for path in rust_files_in(&dir.join("src")) {
            let Some(text) = read(&path) else { continue };
            if text.contains("cfg(test)") {
                items.extend(
                    mixins::test_only(&text)
                        .into_iter()
                        .map(|t| (path.clone(), t)),
                );
            }
        }
        let mut queue: Vec<&(PathBuf, mixins::TestOnly)> = items
            .iter()
            .filter(|(_, t)| t.name == name && (owner.is_none() || t.owner.as_deref() == owner))
            .collect();
        while let Some((path, item)) = queue.pop() {
            let entry = (path.clone(), item.name.clone(), item.owner.clone());
            // One with a twin for the game's own build would then be defined twice.
            if item.twin || ungate.contains(&entry) || out.contains(&entry) {
                continue;
            }
            out.push(entry);
            // The test-only items its own code calls are needed too: its type's by that name,
            // another type's it names, or a plain one of its own file.
            queue.extend(items.iter().filter(|(p, t)| {
                item.calls.iter().any(|(name, owner)| {
                    t.name == *name
                        && match owner {
                            Some(owner) => t.owner.as_ref() == Some(owner),
                            None => t.owner.is_none() && p == path,
                        }
                })
            }));
        }
    }
    out
}

/// The test-only items a tool error says it can't find as a target (`E_TARGET_NOT_FOUND`: "no
/// source function 'horizon_client::game::Game::hud_layers'"), as [`test_only_named`] finds
/// them in the crate the path starts with.
fn test_only_target(
    root: &Path,
    error: &str,
    ungate: &[Ungate],
    originals: &Originals,
) -> Vec<Ungate> {
    if !error.contains("E_TARGET_NOT_FOUND") {
        return Vec::new();
    }
    let Some((_, rest)) = error.split_once("no source function '") else {
        return Vec::new();
    };
    let Some(path) = rest.split('\'').next() else {
        return Vec::new();
    };
    let mut parts: Vec<String> = path
        .split("::")
        .map(|p| p.split('<').next().unwrap_or(p).trim().to_owned())
        .collect();
    let Some(name) = parts.pop() else {
        return Vec::new();
    };
    let owner = parts
        .last()
        .filter(|p| p.starts_with(|c: char| c.is_uppercase()))
        .cloned();
    let Some(lib) = parts.first() else {
        return Vec::new();
    };
    let crates = root.join("horizon/crates");
    let dirs: Vec<PathBuf> = all_crates(&crates)
        .into_iter()
        .filter(|dir| {
            fs::read_to_string(dir.join("Cargo.toml"))
                .ok()
                .and_then(|text| mixins::lib_name(&text).ok())
                .is_some_and(|l| l == *lib)
        })
        .collect();
    test_only_named(&dirs, &name, owner.as_deref(), ungate, originals)
}

/// The `.rs` files under `dir`.
fn rust_files_in(dir: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, &mut out);
    out
}

/// The `.rs` files under `crates/*/src/` of `dir` (Horizon's `crates` folder).
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        out.extend(rust_files_in(&entry.path().join("src")));
    }
    out
}

/// The crates a mod's code names in a game crate that the crate doesn't use (`unlinked`), each
/// as (that crate's manifest, name, how another Horizon crate names it). One no Horizon crate
/// uses can't be added.
fn unlinked_crates(
    root: &Path,
    places: &[mixins::Place],
    linked: &[(PathBuf, String, String)],
) -> Vec<(PathBuf, String, String)> {
    let horizon = root.join("horizon");
    let crates = horizon.join("crates");
    let mut out: Vec<(PathBuf, String, String)> = Vec::new();
    for place in places {
        let Some(name) = &place.unlinked else {
            continue;
        };
        let file = place.file.replace('\\', "/");
        let Some(at) = file.find("crates/") else {
            continue;
        };
        let file = &file[at..];
        let spec = fs::read_dir(&crates)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| fs::read_to_string(e.path().join("Cargo.toml")).ok())
            .find_map(|text| mixins::dependency_spec(&text, name));
        let Some(spec) = spec else {
            continue;
        };
        for dir in mixins::crates_of(&horizon, file) {
            let cargo = crates.join(&dir).join("Cargo.toml");
            let item = (cargo, name.clone(), spec.clone());
            if !linked.contains(&item) && !out.contains(&item) {
                out.push(item);
            }
        }
    }
    out
}

type Originals = Vec<(PathBuf, Option<Vec<u8>>)>;

fn restore(originals: Originals) {
    for (path, bytes) in originals.into_iter().rev() {
        let _ = match bytes {
            Some(bytes) => fs::write(&path, bytes),
            None => fs::remove_file(&path),
        };
    }
}

fn remember(originals: &mut Originals, path: PathBuf) {
    if !originals.iter().any(|(p, _)| *p == path) {
        let bytes = fs::read(&path).ok();
        originals.push((path, bytes));
    }
}

/// The game-edit tool and its folders, made once per run.
struct Stage {
    tool: PathBuf,
    export: PathBuf,
    bundles: PathBuf,
    out: PathBuf,
    /// Each mod's edits alone, as [`Stage::alone`] found them: the files they change.
    alone: std::collections::HashMap<String, Vec<String>>,
    /// The Horizon files whose edits the last round compiled as copies ([`copies`]).
    copied: Vec<String>,
}

impl Stage {
    fn new(root: &Path, work: &Path) -> Result<Self, String> {
        let tool =
            tool(root).map_err(|why| format!("the game-edit tool couldn't be built: {why}"))?;
        let stage = work.join("mixins");
        let export = stage.join("src/horizon");
        mixins::export(&root.join("horizon"), &export, |dir| {
            let me = std::env::current_exe().map_err(|e| e.to_string())?;
            run(Command::new(me)
                .arg(MATERIALIZE)
                .arg(dir)
                .stdout(std::process::Stdio::null()))
        })
        .map_err(|why| format!("Horizon's source couldn't be staged: {why}"))?;
        Ok(Self {
            tool,
            export,
            bundles: stage.join("mods"),
            out: stage.join("out"),
            alone: Default::default(),
            copied: Vec::new(),
        })
    }

    /// The files mod `id`'s edits change when applied alone (its bundle is already written).
    fn alone(&mut self, id: &str) -> Vec<String> {
        if let Some(files) = self.alone.get(id) {
            return files.clone();
        }
        let one = self.out.with_file_name("one");
        let _ = fs::remove_dir_all(&one);
        let files = mixins::copy_dir(&self.bundles.join(id), &one.join("mods").join(id))
            .and_then(|()| {
                apply(
                    &self.tool,
                    &self.export,
                    &one.join("mods"),
                    &one.join("out"),
                )
            })
            .and_then(|()| mixins::changed(&self.export, &one.join("out")))
            .unwrap_or_default();
        self.alone.insert(id.to_owned(), files.clone());
        files
    }
}

/// Applies the game edits of the mods in `ready` that make any to `horizon/`, and makes the
/// changed crates depend on those mods. A mod whose edits don't apply is left out (with the
/// mods that need it) and the rest are applied again without it. Returns what it overwrote,
/// the copies of edited functions ([`copies`]), and whether to start again (a mod was left
/// out after the edits were made).
fn edit_game(
    root: &Path,
    stage: &mut Option<Result<Stage, String>>,
    ready: &mut Vec<Fetched>,
    left_out: &mut Vec<(String, String)>,
    ungate: &[Ungate],
    held: &mut Vec<(Fetched, String)>,
) -> (Originals, copies::Replaced, bool) {
    let mut originals = Originals::new();
    if !ready.iter().any(|f| mixins::edits_code(&f.manifest)) {
        return (originals, Default::default(), false);
    }
    let stage = match stage
        .get_or_insert_with(|| Stage::new(root, &root.join("xbox/native-mods/mods/.work")))
    {
        Ok(stage) => stage,
        Err(why) => {
            leave_out(ready, left_out, |f| mixins::edits_code(&f.manifest), why);
            return (originals, Default::default(), false);
        }
    };
    let mods_dir = root.join("xbox/native-mods/mods");
    let horizon = root.join("horizon");
    let out = stage.out.join("horizon");
    let changed = loop {
        let code: Vec<&Fetched> = ready
            .iter()
            .filter(|f| mixins::edits_code(&f.manifest))
            .collect();
        if code.is_empty() {
            return (originals, Default::default(), false);
        }
        let _ = fs::remove_dir_all(&stage.bundles);
        let _ = fs::remove_dir_all(&stage.out);
        let mut failed = None;
        for f in &code {
            let unpacked = mods_dir.join(&f.built.id);
            if let Err(why) =
                mixins::bundle(&f.manifest, &unpacked, &stage.bundles.join(&f.built.id))
            {
                failed = Some((f.built.id.clone(), why));
                break;
            }
        }
        if failed.is_none() {
            match apply(&stage.tool, &stage.export, &stage.bundles, &out) {
                Ok(()) => match mixins::changed(&stage.export, &out) {
                    Ok(changed) => break changed,
                    Err(why) => {
                        leave_out(ready, left_out, |f| mixins::edits_code(&f.manifest), &why);
                        return (originals, Default::default(), false);
                    }
                },
                Err(error) => match mixins::failed_mod(&tool_said(&error)) {
                    // A target Horizon now builds only for its tests: nothing in the game calls
                    // it, so the edit would never run (a mod fix can point it at what the game
                    // calls instead, `mod-fixes/`).
                    Some(id)
                        if code.iter().any(|f| f.built.id == id)
                            && !test_only_target(root, &error, ungate, &originals).is_empty() =>
                    {
                        let items = test_only_target(root, &error, ungate, &originals);
                        failed = Some((
                            id,
                            format!(
                                "its edit targets `{}`, which Horizon now builds only for its \
                                 tests: the game never runs it",
                                items[0].1
                            ),
                        ));
                    }
                    Some(id) if code.iter().any(|f| f.built.id == id) => {
                        failed = Some((id, mixins::reason(&error)));
                    }
                    _ => {
                        let why = mixins::reason(&error);
                        leave_out(ready, left_out, |f| mixins::edits_code(&f.manifest), &why);
                        return (originals, Default::default(), false);
                    }
                },
            }
        }
        if let Some((id, why)) = failed {
            // Another mod adds game modules by the same names (one is a fork of the other):
            // only one of them can be built in. This one waits until that one is left out.
            let rival = why
                .contains("E_MODULE_CONFLICT")
                .then(|| module_rival(ready, &id))
                .flatten();
            match rival {
                Some(rival) => {
                    if let Some(n) = ready.iter().position(|f| f.built.id == id) {
                        let f = ready.remove(n);
                        println!(
                            "game edits: {id} adds the same game modules as {rival}; tried \
                             again if {rival} is left out"
                        );
                        left_out.push((
                            id.clone(),
                            format!(
                                "it adds the same game modules as {rival}: only one of them can \
                                 be built in"
                            ),
                        ));
                        held.push((f, rival));
                        prune(ready, left_out);
                    }
                }
                None => leave_out(ready, left_out, |f| f.built.id == id, &why),
            }
        }
    };
    let code: Vec<&Fetched> = ready
        .iter()
        .filter(|f| mixins::edits_code(&f.manifest))
        .collect();
    let mut libs: Vec<(String, &Fetched)> = Vec::new();
    for f in &code {
        let mod_cargo = mods_dir.join(&f.built.id).join("Cargo.toml");
        match fs::read_to_string(&mod_cargo)
            .map_err(|e| e.to_string())
            .and_then(|text| mixins::lib_name(&text))
        {
            Ok(lib) => libs.push((lib, *f)),
            Err(why) => {
                let id = f.built.id.clone();
                leave_out(ready, left_out, |f| f.built.id == id, &why);
                return (originals, Default::default(), true);
            }
        }
    }
    // A file of a crate the mods use keeps the tool's edits as copies ([`copies`]).
    let names: BTreeSet<String> = libs.iter().map(|(lib, _)| lib.clone()).collect();
    let mut replaced = copies::Replaced::default();
    let mut used = BTreeSet::new();
    let mut in_place = Vec::new();
    stage.copied.clear();
    for name in &changed {
        let staged = fs::read_to_string(stage.export.join(name)).unwrap_or_default();
        if !copies::is_copied(&staged) {
            in_place.push(name.clone());
            continue;
        }
        stage.copied.push(name.clone());
        let made = (|| {
            let dir = copies::crate_dir(name).ok_or("not a crate's file")?;
            let cargo = fs::read_to_string(horizon.join("crates").join(dir).join("Cargo.toml"))
                .map_err(|e| e.to_string())?;
            let lib = mixins::lib_name(&cargo)?;
            let module = copies::module_of(name, &lib).ok_or("not a crate's source")?;
            let edited = fs::read_to_string(out.join(name)).map_err(|e| e.to_string())?;
            let code = copies::copies(&staged, &edited, &module, &names, &mut used)?;
            Ok::<_, String>((code, copies::deps(&cargo, dir, &lib)?))
        })();
        match made {
            Ok((text, deps)) => {
                if !text.is_empty() {
                    println!("game edits: horizon/{name}: its edited functions compile as copies");
                    replaced.modules.push((name.clone(), text));
                    for line in deps {
                        if !replaced.deps.contains(&line) {
                            replaced.deps.push(line);
                        }
                    }
                }
            }
            Err(why) => {
                let mut ids: Vec<String> = code.iter().map(|f| f.built.id.clone()).collect();
                ids.retain(|id| stage.alone(id).contains(name));
                let why = format!("its game edit doesn't fit this build ({name}: {why})");
                if ids.is_empty() {
                    leave_out(ready, left_out, |f| mixins::edits_code(&f.manifest), &why);
                } else {
                    leave_out(ready, left_out, |f| ids.contains(&f.built.id), &why);
                }
                return (originals, Default::default(), true);
            }
        }
    }
    replaced.uses = libs
        .iter()
        .filter(|(lib, _)| used.contains(lib))
        .map(|(lib, f)| (lib.clone(), f.built.id.clone()))
        .collect();
    let changed = in_place;
    for file in &changed {
        remember(&mut originals, horizon.join(file));
    }
    let copied = mixins::copy_back(&changed, &out, &stage.export, &horizon, &mut |path| {
        remember(&mut originals, path.to_path_buf())
    });
    let result = copied.and_then(|()| {
        let mut crates: Vec<String> = changed
            .iter()
            .flat_map(|file| mixins::crates_of(&stage.export, file))
            .collect();
        crates.sort();
        crates.dedup();
        for name in &crates {
            // Only the mods the crate's edited files call: a mod that uses a game crate which
            // uses this one would otherwise close a loop.
            let texts: Vec<String> = changed
                .iter()
                .filter(|file| mixins::crates_of(&stage.export, file).contains(name))
                .filter_map(|file| fs::read_to_string(out.join(file)).ok())
                .collect();
            let used: Vec<&(String, &Fetched)> = libs
                .iter()
                .filter(|(lib, _)| texts.iter().any(|text| mixins::mentions(text, lib)))
                .collect();
            if used.is_empty() {
                continue;
            }
            let cargo = horizon.join("crates").join(name).join("Cargo.toml");
            remember(&mut originals, cargo.clone());
            let mut text =
                fs::read_to_string(&cargo).map_err(|e| format!("{}: {e}", cargo.display()))?;
            for (lib, f) in &used {
                let path = format!("{MODS_FROM_CRATE}{}", f.built.id);
                text = mixins::add_dependency(&text, lib, &f.built.package, &path)?;
            }
            fs::write(&cargo, text).map_err(|e| format!("{}: {e}", cargo.display()))?;
            println!("game edits: {name} now uses {} mod crates", used.len());
        }
        for file in &changed {
            println!("game edits: changed horizon/{file}");
        }
        println!("game edits: {} files changed", changed.len());
        Ok(())
    });
    if let Err(why) = result {
        restore(std::mem::take(&mut originals));
        leave_out(
            ready,
            left_out,
            |f| mixins::edits_code(&f.manifest),
            &format!("its game edits couldn't be copied in: {why}"),
        );
        return (originals, Default::default(), false);
    }
    (originals, replaced, false)
}

/// Applies Sunset's fix for mod `f` ([`fixes`]) to its unpacked source, and reads its manifest
/// again if the fix changed it. A fix that doesn't apply leaves the mod as it is.
fn fix(root: &Path, mods_dir: &Path, f: &mut Fetched) {
    let id = f.built.id.clone();
    let dir = mods_dir.join(&id);
    match fixes::apply(
        &root.join("xbox/native-gen/mod-fixes"),
        &id,
        &f.built.version,
        &dir,
    ) {
        Ok(fixes::Applied::None) => {}
        Ok(fixes::Applied::OtherVersion(v)) => println!(
            "mod fixes: {id}: Sunset's fix is for its version {v}, not {}: not applied",
            f.built.version
        ),
        Ok(fixes::Applied::Done { why, manifest }) => {
            println!("mod fixes: {id}: Sunset's fix applied ({why})");
            if manifest {
                match fs::read_to_string(dir.join("horizon-mod.toml"))
                    .map_err(|e| e.to_string())
                    .and_then(|t| horizon_mod_package::manifest::Manifest::parse(&t))
                {
                    Ok(manifest) => f.manifest = manifest,
                    Err(why) => println!("mod fixes: {id}: its fixed manifest: {why}"),
                }
            }
        }
        Err(why) => println!("mod fixes: {id}: {why}: not applied"),
    }
}

/// The mod in `ready` that adds a game module (same file, same name) that mod `id` adds too.
fn module_rival(ready: &[Fetched], id: &str) -> Option<String> {
    let modules = |f: &Fetched| -> Vec<(String, String)> {
        f.manifest
            .native
            .iter()
            .flat_map(|n| &n.module)
            .map(|m| (m.file.clone(), m.name.clone()))
            .collect()
    };
    let mine = modules(ready.iter().find(|f| f.built.id == id)?);
    ready
        .iter()
        .filter(|f| f.built.id != id)
        .find(|f| modules(f).iter().any(|m| mine.contains(m)))
        .map(|f| f.built.id.clone())
}

/// Leaves out the mods in `ready` that `pick` picks, saying `why`, and the mods that need them.
fn leave_out(
    ready: &mut Vec<Fetched>,
    left_out: &mut Vec<(String, String)>,
    pick: impl Fn(&Fetched) -> bool,
    why: &str,
) {
    let (out, kept): (Vec<_>, Vec<_>) = ready.drain(..).partition(|f| pick(f));
    *ready = kept;
    left_out.extend(out.into_iter().map(|f| (f.built.id, why.to_owned())));
    prune(ready, left_out);
}

/// `cargo check` of the game with the chosen mods, as the build will compile it (on the build
/// machine's own target, which is quicker and fails the same way). `SUNSET_CHECK_FEATURES`
/// names the game's features (CI: the build's); `SUNSET_SKIP_CHECK=1` skips it.
/// `Ok` when it compiles; otherwise each error's place (file, line) and its message, or why
/// the check couldn't run at all.
fn check(root: &Path) -> Result<(), Result<Vec<mixins::Place>, String>> {
    let mut cmd = Command::new("cargo");
    cmd.args([
        "check",
        "--message-format=json",
        "-p",
        "horizon-game",
        "--no-default-features",
    ]);
    if let Ok(features) = std::env::var("SUNSET_CHECK_FEATURES")
        && !features.trim().is_empty()
    {
        cmd.args(["--features", features.trim()]);
    }
    cmd.arg("--manifest-path")
        .arg(root.join("horizon/Cargo.toml"));
    println!("checking that the game compiles with the chosen mods");
    let out = cmd.output().map_err(|e| Err(format!("cargo check: {e}")))?;
    let out = if out.status.success() {
        // The mods the console reaches only through xbox/native-mods (a UWP-only dependency of
        // the game, so not in the check above), sharing its build folder.
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("horizon/target"));
        let mut cmd = Command::new("cargo");
        cmd.args(["check", "--message-format=json", "--manifest-path"])
            .arg(root.join("xbox/native-mods/Cargo.toml"))
            .arg("--target-dir")
            .arg(target);
        // As the build compiles it: with Horizon's patched crates (its GLSL front end for the
        // render crate's shaders) and the versions Horizon's lock file picks.
        let horizon = root.join("horizon");
        let manifest = fs::read_to_string(horizon.join("Cargo.toml")).unwrap_or_default();
        for setting in mixins::patch_configs(&manifest, &horizon) {
            cmd.arg("--config").arg(setting);
        }
        let _ = fs::copy(
            horizon.join("Cargo.lock"),
            root.join("xbox/native-mods/Cargo.lock"),
        );
        let out = cmd.output().map_err(|e| Err(format!("cargo check: {e}")))?;
        if out.status.success() {
            return Ok(());
        }
        out
    } else {
        out
    };
    let errors = mixins::errors(&String::from_utf8_lossy(&out.stdout));
    if errors.is_empty() {
        return Err(Err(String::from_utf8_lossy(&out.stderr).into_owned()));
    }
    Err(Ok(errors))
}

/// The mods in `ready` that the check's `errors` come from, each with the first error it
/// caused; `None` when an error can't be put down to any of them.
fn culprits(
    root: &Path,
    stage: &mut Option<Result<Stage, String>>,
    ready: &[Fetched],
    errors: &[mixins::Place],
) -> Option<Vec<(String, String)>> {
    let mut out: Vec<(String, String)> = Vec::new();
    for error in errors {
        let mut found: Vec<String> = ready
            .iter()
            .filter(|f| {
                error
                    .file
                    .contains(&format!("native-mods/mods/{}/", f.built.id))
            })
            .map(|f| f.built.id.clone())
            .collect();
        if found.is_empty()
            && let Some(Ok(stage)) = stage.as_mut()
        {
            let file = error.file.replace('\\', "/");
            // The copies of edited functions sit in `sunset-native-mods` ([`copies`]).
            let copy = copies::in_copies(&file);
            let file = file.split("horizon/").last().unwrap_or(&file).to_owned();
            let text = if copy {
                fs::read_to_string(root.join("xbox/native-mods/src/list.rs"))
            } else {
                fs::read_to_string(root.join("horizon").join(&file))
            }
            .unwrap_or_default();
            // The mods whose own code the line is: the surest sign.
            let written: Vec<&Fetched> = ready
                .iter()
                .filter(|f| mixins::edits_code(&f.manifest))
                .filter(|f| mixins::code_from(&text, error.line, &stage.bundles.join(&f.built.id)))
                .collect();
            let touched: Vec<&Fetched> = if written.is_empty() {
                ready
                    .iter()
                    .filter(|f| mixins::edits_code(&f.manifest))
                    .filter(|f| {
                        let alone = stage.alone(&f.built.id);
                        if copy {
                            stage.copied.iter().any(|c| alone.contains(c))
                        } else {
                            alone.contains(&file)
                        }
                    })
                    .collect()
            } else {
                written
            };
            let names = mixins::names_around(&text, error.line);
            let named: Vec<&&Fetched> = touched
                .iter()
                .filter(|f| mixins::names_any(&f.manifest, &names))
                .collect();
            found = if named.is_empty() {
                touched.iter().collect::<Vec<_>>()
            } else {
                named
            }
            .into_iter()
            .map(|f| f.built.id.clone())
            .collect();
        }
        println!(
            "check: {}:{}: {} [{}] -> {}",
            error.file,
            error.line,
            error.message,
            error.code.trim(),
            if found.is_empty() {
                "no mod".to_owned()
            } else {
                found.join(", ")
            }
        );
        if found.is_empty() {
            return None;
        }
        for id in found {
            if !out.iter().any(|(o, _)| *o == id) {
                out.push((id, error.message.clone()));
            }
        }
    }
    Some(out)
}

/// The tool's whole answer, printed on one line for whoever reads the log, and handed back.
fn tool_said(error: &str) -> String {
    let line = error.split_whitespace().collect::<Vec<_>>().join(" ");
    let cut = line.char_indices().nth(2000).map_or(line.len(), |(i, _)| i);
    println!("game edits: horizon-mixins said: {}", &line[..cut]);
    error.to_owned()
}

/// `horizon-mixins apply`: the bundles in `mods` applied to `export`, staged into `out`.
fn apply(tool: &Path, export: &Path, mods: &Path, out: &Path) -> Result<(), String> {
    let run = Command::new(tool)
        .arg("apply")
        .arg("--workspace")
        .arg(export)
        .arg("--mods")
        .arg(mods)
        .arg("--out")
        .arg(out)
        .output()
        .map_err(|e| format!("horizon-mixins: {e}"))?;
    if run.status.success() {
        return Ok(());
    }
    Err(format!(
        "{}\n{}",
        String::from_utf8_lossy(&run.stderr),
        String::from_utf8_lossy(&run.stdout)
    ))
}

/// horizon-mixins with Horizon's patch and Sunset's: `SUNSET_MIXINS_TOOL`, or built from its
/// pinned commit once into `xbox/native-mods/mixins-tool/`.
fn tool(root: &Path) -> Result<PathBuf, String> {
    if let Some(tool) = std::env::var_os("SUNSET_MIXINS_TOOL") {
        return Ok(PathBuf::from(tool));
    }
    use horizon_mod_package::mixins_tool::{PATCH, REV};
    let ours = fs::read_to_string(root.join("xbox/native-gen/mixins-sunset.patch"))
        .map_err(|e| format!("mixins-sunset.patch: {e}"))?;
    let dir = root.join("xbox/native-mods/mixins-tool");
    let exe = dir.join("target/release").join(if cfg!(windows) {
        "horizon-mixins.exe"
    } else {
        "horizon-mixins"
    });
    let made = dir.join(".made");
    let pin = format!(
        "{REV}\n{}\n{}",
        PATCH.replace('\r', ""),
        ours.replace('\r', "")
    );
    if exe.is_file() && fs::read_to_string(&made).is_ok_and(|m| m == pin) {
        return Ok(exe);
    }
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let git = |args: &[&str]| {
        run(Command::new("git")
            .args(["-c", "core.autocrlf=false", "-C"])
            .arg(&dir)
            .args(args))
    };
    git(&["init", "-q"])?;
    git(&["fetch", "-q", "--depth", "1", MIXINS_GIT, REV])?;
    git(&["checkout", "-q", "FETCH_HEAD"])?;
    for patch in [PATCH.replace('\r', ""), ours.replace('\r', "")] {
        horizon_mod_package::mixins_tool::apply(&dir, &patch)?;
    }
    println!("building horizon-mixins ({})", &REV[..12]);
    run(Command::new("cargo")
        .args([
            "build",
            "--release",
            "--locked",
            "-p",
            "horizon-mixins-cli",
            "--manifest-path",
        ])
        .arg(dir.join("Cargo.toml"))
        .arg("--target-dir")
        .arg(dir.join("target")))?;
    fs::write(&made, pin).map_err(|e| e.to_string())?;
    Ok(exe)
}

fn run(cmd: &mut Command) -> Result<(), String> {
    let out = cmd.output().map_err(|e| format!("{cmd:?}: {e}"))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!(
        "{cmd:?}: {}",
        String::from_utf8_lossy(&out.stderr).trim()
    ))
}

/// Unpacks a mod's source for the build. Returns its Cargo name.
fn place(f: &Fetched, mods_dir: &Path) -> Result<String, String> {
    let dir = mods_dir.join(&f.built.id);
    unpack(&f.hmod, &dir)?;
    let cargo = dir.join("Cargo.toml");
    let text =
        fs::read_to_string(&cargo).map_err(|_| "its package has no Cargo.toml".to_owned())?;
    let (name, text, mut inner) = adapt_crate(&text, ROOT_FROM_MOD, "")?;
    fs::write(&cargo, text).map_err(|e| format!("{}: {e}", cargo.display()))?;
    let _ = fs::remove_file(dir.join("Cargo.lock"));
    // Crates of its own the mod ships inside its package, adapted the same way.
    let mut done: Vec<String> = Vec::new();
    while let Some(here) = inner.pop() {
        if done.contains(&here) {
            continue;
        }
        let cargo = dir.join(&here).join("Cargo.toml");
        let text = fs::read_to_string(&cargo)
            .map_err(|_| format!("its package has no {here}/Cargo.toml"))?;
        let root = format!("{ROOT_FROM_MOD}{}", "../".repeat(here.split('/').count()));
        let (_, text, more) = adapt_crate(&text, &root, &here)?;
        fs::write(&cargo, text).map_err(|e| format!("{}: {e}", cargo.display()))?;
        let _ = fs::remove_file(dir.join(&here).join("Cargo.lock"));
        inner.extend(more);
        done.push(here);
    }
    Ok(name)
}

fn summary(built: &[Built], left_out: &[(String, String)], sharing: &[String]) -> String {
    let mut out = String::from("## Native mods\n\n");
    if built.is_empty() && left_out.is_empty() {
        return out + "None named: this build compiles no native mods.\n";
    }
    for b in built {
        out += &format!("- compiled in: **{}** {}\n", b.id, b.version);
    }
    for (id, why) in left_out {
        out += &format!("- left out: **{id}**: {why}\n");
    }
    if sharing.len() > 1 {
        out += &format!(
            "\nNote: {} all draw their pictures in Horizon's one mod image \
             (`horizon/modimage`), which every mod shares: the last to draw replaces the others' \
             (as on a PC). Use one of them at a time.\n",
            sharing.join(", ")
        );
    }
    out
}

fn append_env(var: &str, text: &str) {
    let Some(path) = std::env::var_os(var) else {
        return;
    };
    if let Ok(mut file) = fs::OpenOptions::new().append(true).create(true).open(path) {
        let _ = file.write_all(text.as_bytes());
    }
}
