//! Sunset's launcher logic (unofficial personal port of Horizon to Xbox). On a PC, Horizon's own
//! launcher chooses which mods run before the game starts; the console has no such launcher, so
//! the game's first page does it. This crate holds the parts that need no drawing:
//!
//! - [`check`]: every package in `horizon-mods/` and `horizon-native-mods/`, what kind it is,
//!   whether it is on, and whether it can run in this build, with the reason when it can't; and
//!   the native mods compiled into this build (`horizon-native-mods/` beside the executable).
//! - [`play_blocker`]: the reason the game would refuse the switched-on mods at its next start
//!   (Horizon's loader then quits at once), so the launcher can say so before that happens.
//! - [`needed_jars`]: the original Java jars the mods need that the game's jar folder lacks,
//!   which PLAY downloads before the game starts ([`jars`]).
//! - [`set_on`]: switch a mod on or off in `horizon-mods.txt`; [`set_off_native`] switches a
//!   built-in mod off.
//! - [`qr_modules`]: a QR code's squares, which the launcher draws for the phone to scan.
//! - [`restart`]: start the game again, as mods are read only at start-up.
//! - [`account`]: Microsoft sign-in, kept sealed, and the session PLAY hands the game.
//! - [`first_start`]: on a console with no game files, make them (Java builds only).
//! - [`safe_graphics`]: after an early graphics device loss, restart with safe graphics.
pub mod account;
pub mod first_start;
pub mod instances;
pub mod jars;
#[cfg(target_vendor = "uwp")]
pub mod java_vm;
pub mod mojang;
pub mod packs;
pub mod probe;
pub mod registry;
pub mod safe_graphics;

use horizon_mod_package::{
    Package,
    dependencies::{self, Overrides},
    find,
    manifest::Side,
    mod_list::{DIR, ModList, NATIVE_DIR},
};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

/// The Horizon commit Sunset is built from (`horizon/` in the port repository).
pub const HORIZON_BASE: &str = "0d80655";
/// The wasm standard library member, beside the exe. The game refuses every code mod without it.
pub const WASM_STD: &str = "horizon-wasm-std.wasm";

/// What a package holds, which decides whether the console can run it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// Data and assets only: read by the game itself.
    Content,
    /// WebAssembly code, run by the game's interpreter.
    Wasm,
    /// Rust code compiled into the game: it has to be built into Sunset in CI.
    Native,
    /// The file could not be read as a mod.
    Unreadable,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Content => "Content mod",
            Kind::Wasm => "WebAssembly mod",
            Kind::Native => "Native mod",
            Kind::Unreadable => "Not a readable mod",
        }
    }
}

/// Whether a package can run in this build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Status {
    /// It can run: it does once it is on and the game has started again.
    Ready,
    /// It can't run in this build, for this reason.
    Blocked(String),
    /// A native mod compiled into this build: on unless switched off in the instance
    /// (`mod.<id>:false`), and on in every instance if it edits the game
    /// ([`ModCheck::edits_game`]).
    BuiltIn,
}

/// One installed package, as the launcher's Mods tab shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModCheck {
    /// The manifest's id, else the file's name without `.hmod`.
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: Kind,
    /// Switched on in `horizon-mods.txt` (a built-in mod: not switched off there).
    pub on: bool,
    pub status: Status,
    /// A built-in mod whose game edits are compiled into the game's own code: it can't be
    /// switched off, so it is on in every instance ([`edits_game`]).
    pub edits_game: bool,
    pub path: PathBuf,
}

impl ModCheck {
    /// Whether the launcher may switch it on.
    pub fn can_turn_on(&self) -> bool {
        self.status == Status::Ready
    }
    /// Whether the launcher may switch this built-in mod on and off in an instance.
    pub fn can_switch_built_in(&self) -> bool {
        self.status == Status::BuiltIn && !self.edits_game
    }
    /// Its second line: kind and version.
    pub fn detail(&self) -> String {
        if self.version.is_empty() {
            self.kind.label().to_owned()
        } else {
            format!("{} · {}", self.kind.label(), self.version)
        }
    }
}

/// The packages in the game folder's two mod folders and the native mods built into this
/// executable, sorted by name.
pub fn check(game_dir: &Path) -> Vec<ModCheck> {
    let built_dir = std::env::current_exe().map(|exe| exe.with_file_name(NATIVE_DIR));
    check_with(game_dir, built_dir.as_deref().ok())
}

/// [`check`] with the built-in mods' folder given (`None`: no built-in mods). That folder is
/// beside the exe, so [`WASM_STD`] is looked for beside it: code mods are ready only with it.
pub fn check_with(game_dir: &Path, built_dir: Option<&Path>) -> Vec<ModCheck> {
    let list = ModList::load(game_dir);
    let built = built_dir.map(|dir| built_in(dir, &list)).unwrap_or_default();
    let wasm_std = built_dir.is_some_and(|dir| dir.with_file_name(WASM_STD).is_file());
    let mut paths = find(&game_dir.join(DIR));
    paths.extend(find(&game_dir.join(NATIVE_DIR)));
    let mut checks: Vec<ModCheck> =
        paths.into_iter().map(|path| check_one(&list, path, wasm_std)).collect();
    for c in checks.iter_mut().filter(|c| built.iter().any(|b| b.id == c.id)) {
        c.status =
            Status::Blocked("Built into this build already: this copy isn't used.".to_owned());
    }
    // Two files with one id: the loader refuses both, so say so on both.
    let mut seen = BTreeSet::new();
    let duplicates: BTreeSet<String> =
        checks.iter().filter(|c| !seen.insert(c.id.clone())).map(|c| c.id.clone()).collect();
    for c in checks.iter_mut().filter(|c| duplicates.contains(&c.id)) {
        c.status = Status::Blocked(format!(
            "Two files in the mods folder have the id {}: delete one of them.",
            c.id
        ));
    }
    checks.extend(built);
    checks.sort_by(|a, b| {
        a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.path.cmp(&b.path))
    });
    checks
}

/// The ids of the native mods compiled into this build (`horizon-native-mods/` beside the
/// executable).
pub fn built_in_ids() -> Vec<String> {
    let dir = std::env::current_exe().map(|exe| exe.with_file_name(NATIVE_DIR));
    dir.map(|dir| built_in(&dir, &ModList::default()).into_iter().map(|c| c.id).collect())
        .unwrap_or_default()
}

/// The file in `horizon-native-mods/` beside the executable naming, one id per line, the
/// built-in native mods a mod request's build was made for (xbox/native-gen writes it). The
/// launcher offers those a new instance on the build's first start.
pub const REQUESTED: &str = "requested.txt";

/// The ids in this build's [`REQUESTED`] file; none when it isn't there.
pub fn requested_ids() -> Vec<String> {
    let path = std::env::current_exe().map(|exe| exe.with_file_name(NATIVE_DIR).join(REQUESTED));
    path.and_then(std::fs::read_to_string)
        .map(|text| {
            text.lines()
                .map(|l| l.split('#').next().unwrap_or("").trim().to_owned())
                .filter(|id| !id.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// The built-in mods in `checks` that built-in mod `id` needs on the client, directly or through
/// another one (required dependencies only), so an instance made for `id` keeps them on.
pub fn required_built_in(checks: &[ModCheck], id: &str) -> Vec<String> {
    let built: Vec<&ModCheck> = checks.iter().filter(|c| c.status == Status::BuiltIn).collect();
    let mut needed: Vec<String> = Vec::new();
    let mut todo = vec![id.to_owned()];
    while let Some(next) = todo.pop() {
        let Some(package) =
            built.iter().find(|c| c.id == next).and_then(|c| Package::read(&c.path).ok())
        else {
            continue;
        };
        for (dep, value) in &package.manifest.dependencies {
            let details = value.details();
            let client = details.side == Side::Both || details.side == Side::Client;
            let known = built.iter().any(|c| c.id == *dep);
            if !details.optional && client && known && dep != id && !needed.contains(dep) {
                needed.push(dep.clone());
                todo.push(dep.clone());
            }
        }
    }
    needed
}

/// Whether native mod `m` edits the game (mixins, modules or bridges): CI compiles those edits
/// into the game's own code, so the mod can't be switched off in one instance only.
pub fn edits_game(m: &horizon_mod_package::Manifest) -> bool {
    m.native
        .as_ref()
        .is_some_and(|n| !n.mixin.is_empty() || !n.module.is_empty() || !n.bridge.is_empty())
}

/// The native mods compiled into this build: their packages in `dir`, each named by its id, on
/// unless `list` switches them off.
fn built_in(dir: &Path, list: &ModList) -> Vec<ModCheck> {
    let mut paths: Vec<PathBuf> =
        std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|path| {
            let m = Package::read(&path).ok()?.manifest;
            let edits_game = edits_game(&m);
            Some(ModCheck {
                name: if m.name.is_empty() { m.id.clone() } else { m.name.clone() },
                on: edits_game || !list.disabled.contains(&m.id),
                id: m.id,
                version: m.version,
                kind: Kind::Native,
                status: Status::BuiltIn,
                edits_game,
                path,
            })
        })
        .collect()
}

fn check_one(list: &ModList, path: PathBuf, wasm_std: bool) -> ModCheck {
    let file_id = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    match Package::read(&path) {
        Ok(package) => {
            let m = &package.manifest;
            let (kind, status) = if m.native.is_some() {
                (
                    Kind::Native,
                    Status::Blocked(
                        "Native mod. The console can't compile it: it has to be built into Sunset. Use INSTALL in BROWSE > NATIVE to ask for a build with it.".to_owned(),
                    ),
                )
            } else if m.wasm.is_some() {
                let status = if wasm_std {
                    Status::Ready
                } else {
                    Status::Blocked(
                        "This build can't run code mods (a runtime file is missing).".to_owned(),
                    )
                };
                (Kind::Wasm, status)
            } else {
                (Kind::Content, Status::Ready)
            };
            ModCheck {
                id: m.id.clone(),
                name: if m.name.is_empty() { m.id.clone() } else { m.name.clone() },
                version: m.version.clone(),
                kind,
                on: list.enabled.contains(&m.id),
                status,
                edits_game: false,
                path,
            }
        }
        Err(why) => ModCheck {
            on: list.enabled.contains(&file_id),
            id: file_id.clone(),
            name: file_id,
            version: String::new(),
            kind: Kind::Unreadable,
            status: Status::Blocked(explain(&why)),
            edits_game: false,
            path,
        },
    }
}

/// A read error in words for the player: the API line says which version the mod was made for.
fn explain(why: &str) -> String {
    if why.starts_with("unsupported content API") {
        format!("Made for a different game version ({why}).")
    } else {
        format!("Can't be read: {why}")
    }
}

/// Why the game would refuse the mods switched on now, at its next start; none when they load.
/// Horizon's loader quits the game when the switched-on mods' rules don't hold (a missing
/// dependency, a wrong version, two incompatible mods), so the launcher checks first.
pub fn play_blocker(checks: &[ModCheck], game_dir: &Path) -> Option<String> {
    // A native mod that isn't built in is skipped by the loader, not refused: no blocker.
    if let Some(c) = checks.iter().find(|c| c.on && c.kind != Kind::Native && !c.can_turn_on()) {
        let Status::Blocked(why) = &c.status else { unreachable!() };
        return Some(format!("{} is on but can't run: {why}", c.name));
    }
    // Built-in mods load unless switched off, so the others' rules count them.
    let packages: Vec<Package> = checks
        .iter()
        .filter(|c| c.on && (c.kind != Kind::Native || c.status == Status::BuiltIn))
        .filter_map(|c| Package::read(&c.path).ok())
        .collect();
    let manifests: Vec<_> = packages.iter().map(|p| &p.manifest).collect();
    let overrides = match Overrides::read(&game_dir.join(DIR)) {
        Ok(overrides) => overrides,
        Err(why) => return Some(why),
    };
    dependencies::resolve_manifests(&manifests, Side::Client, &overrides)
        .err()
        .map(|error| error.to_string())
}

/// The original jars the built-in and switched-on mods need that `store` (the game's jar
/// folder, `<home>/jars`) doesn't hold: Horizon won't start without a built-in mod's.
pub fn needed_jars(checks: &[ModCheck], store: &Path) -> Vec<jars::Needed> {
    let packages: Vec<(String, Package, bool)> = checks
        .iter()
        .filter(|c| {
            c.on && ((c.kind != Kind::Native && c.can_turn_on()) || c.status == Status::BuiltIn)
        })
        .filter_map(|c| {
            let built_in = c.status == Status::BuiltIn;
            Package::read(&c.path).ok().map(|p| (c.name.clone(), p, built_in))
        })
        .collect();
    jars::missing(
        store,
        packages.iter().map(|(name, p, built_in)| (name.as_str(), &p.manifest, *built_in)),
    )
}

/// Switch mod `id` on or off in the game folder's `horizon-mods.txt`, keeping its other lines.
pub fn set_on(game_dir: &Path, id: &str, on: bool) -> std::io::Result<()> {
    let mut list = ModList::load(game_dir);
    if on {
        list.disabled.remove(id);
        list.enabled.insert(id.to_owned());
    } else {
        list.enabled.remove(id);
    }
    std::fs::write(game_dir.join(horizon_mod_package::mod_list::FILE), list.serialize())
}

/// Switch built-in native mod `id` off in the game folder's `horizon-mods.txt` (`mod.<id>:false`),
/// keeping its other lines; [`set_on`] switches it on again.
pub fn set_off_native(game_dir: &Path, id: &str) -> std::io::Result<()> {
    let mut list = ModList::load(game_dir);
    list.enabled.remove(id);
    list.disabled.insert(id.to_owned());
    std::fs::write(game_dir.join(horizon_mod_package::mod_list::FILE), list.serialize())
}

/// The squares of a QR code holding `text` (error correction M, or better when it fits the same
/// size): the side's length and the squares row by row, `true` dark. None when it is too long.
pub fn qr_modules(text: &str) -> Option<(usize, Vec<bool>)> {
    let qr = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let side = qr.size();
    let modules = (0..side).flat_map(|y| (0..side).map(move |x| (x, y)));
    Some((side as usize, modules.map(|(x, y)| qr.get_module(x, y)).collect()))
}

/// The switched-on mods' ids, to compare with the ones the game loaded at its start.
pub fn enabled_ids(game_dir: &Path) -> BTreeSet<String> {
    ModList::load(game_dir).enabled
}

/// Why the last [`restart`] didn't happen, once it is known.
static RESTART_FAILED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Ask the system to start the game again (UWP's `CoreApplication.RequestRestartAsync`). It
/// runs on a thread of its own, so the game's thread never waits on it; when the system accepts,
/// the game ends and starts again. A refusal shows up in [`restart_failure`].
pub fn restart() {
    std::thread::spawn(|| {
        if let Err(why) = request_restart() {
            *RESTART_FAILED.lock().unwrap_or_else(|e| e.into_inner()) = Some(why);
        }
    });
}

/// Why the last [`restart`] was refused, once (then the player closes and opens the game).
pub fn restart_failure() -> Option<String> {
    RESTART_FAILED.lock().unwrap_or_else(|e| e.into_inner()).take()
}

fn request_restart() -> Result<(), String> {
    #[cfg(target_vendor = "uwp")]
    {
        use windows::ApplicationModel::Core::{AppRestartFailureReason, CoreApplication};
        // The console host's run state (`SUNSET_RUN_STATE`): a run ended by its own restart is no
        // crash, so the next start doesn't keep its output as a crashed run's.
        let mark = |state: &str| {
            if let Some(path) = std::env::var_os("SUNSET_RUN_STATE") {
                let _ = std::fs::write(path, state);
            }
        };
        mark("restarting");
        let reason = CoreApplication::RequestRestartAsync(&windows::core::HSTRING::new())
            .and_then(|op| op.join())
            .map_err(|e| {
                mark("running");
                e.to_string()
            })?;
        if reason == AppRestartFailureReason::RestartPending {
            return Ok(());
        }
        mark("running");
        Err(format!("the system refused the restart ({})", reason.0))
    }
    #[cfg(not(target_vendor = "uwp"))]
    Err("restarting is only built for the console".into())
}

#[cfg(test)]
mod tests;
