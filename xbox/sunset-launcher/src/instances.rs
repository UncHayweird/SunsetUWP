//! Instances: separate game folders, each with its own mods, worlds, resource packs, shader packs
//! and options. The first is `LocalState\game` ("Main"); the others are `LocalState\instances\<name>`.
//!
//! The app starts as the launcher, in its own folder (`LocalState\launcher`), so no instance's mods
//! load there. PLAY writes `LocalState\launch.txt` (the instance's name) and restarts; the host
//! (`xbox/uwp-host`) takes that file away and starts the game in that instance's folder, at
//! Horizon's title screen. Quitting the game restarts into the launcher. `instance.txt` remembers
//! the instance the launcher has selected. The game data (`resources`) and logs (`home`) are shared.
use horizon_mod_package::mod_list::{self, ModList};
use std::fs;
use std::path::{Path, PathBuf};

/// The file in LocalState naming the instance the launcher has selected; none is Main.
pub const SELECTED: &str = "instance.txt";
/// The file in LocalState asking the host to start the game in the instance it names, once.
pub const LAUNCH: &str = "launch.txt";
/// The folder in LocalState that holds the instances other than Main.
pub const DIR: &str = "instances";
/// The first instance's name: its folder is `LocalState\game`.
pub const MAIN: &str = "Main";
/// The file in LocalState listing the built-in native mods the launcher has offered a new
/// instance for, one id per line (`#` starts a comment).
pub const OFFERED: &str = "native-mods-offered.txt";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instance {
    pub name: String,
    pub dir: PathBuf,
    /// The instance the launcher has selected.
    pub selected: bool,
    pub mods: usize,
    pub worlds: usize,
}

/// Whether `name` can name an instance's folder: letters, digits, spaces, `-` and `_`, at most 32,
/// not starting or ending with a space. The host checks the same.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name.trim() == name
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_'))
}

/// LocalState, found from the folder the game runs in (`launcher`, `game` or `instances\<name>`).
pub fn state_dir(game_dir: &Path) -> PathBuf {
    let parent = game_dir.parent().unwrap_or(game_dir);
    if parent.file_name().is_some_and(|n| n == DIR) {
        parent.parent().unwrap_or(parent).to_owned()
    } else {
        parent.to_owned()
    }
}

/// The folder of instance `name`.
pub fn dir_of(state: &Path, name: &str) -> PathBuf {
    if name == MAIN { state.join("game") } else { state.join(DIR).join(name) }
}

/// Main, then the others by name, each with what it holds.
pub fn list(state: &Path) -> Vec<Instance> {
    let selected = selected(state).unwrap_or_else(|| MAIN.to_owned());
    let mut names: Vec<String> = fs::read_dir(state.join(DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| valid_name(n) && n != MAIN)
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.insert(0, MAIN.to_owned());
    names
        .into_iter()
        .map(|name| {
            let dir = dir_of(state, &name);
            Instance {
                selected: name == selected,
                mods: count(&dir.join("horizon-mods"), |p| {
                    p.extension().is_some_and(|e| e == "hmod")
                }) + count(&dir.join("horizon-native-mods"), |p| {
                    p.extension().is_some_and(|e| e == "hmod")
                }),
                worlds: count(&dir.join("saves"), |p| p.is_dir()),
                name,
                dir,
            }
        })
        .collect()
}

fn count(dir: &Path, keep: impl Fn(&Path) -> bool) -> usize {
    fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| keep(&e.path())).count()
}

/// Makes a new instance, "Instance 2" or the next free number, with a copy of `options_from`'s
/// `options.txt` (so the controls and screen settings carry over) and no mods or worlds.
pub fn create(state: &Path, options_from: &Path) -> Result<String, String> {
    let name = (2..1000)
        .map(|n| format!("Instance {n}"))
        .find(|n| !dir_of(state, n).exists())
        .ok_or("too many instances")?;
    let dir = dir_of(state, &name);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let options = options_from.join("options.txt");
    if options.is_file() {
        fs::copy(&options, dir.join("options.txt")).map_err(|e| format!("options.txt: {e}"))?;
    }
    Ok(name)
}

/// Makes a new instance with built-in native mod `id` on and the other built-in mods in `built`
/// off, except those in `keep` (what `id` needs, [`crate::required_built_in`]), named `name` when
/// that is a valid name ("<name> 2" when taken), else "Instance N". It copies `options_from`'s
/// `options.txt` as [`create`] does. Returns the new instance's name.
pub fn create_with_mod(
    state: &Path,
    options_from: &Path,
    id: &str,
    name: &str,
    built: &[String],
    keep: &[String],
) -> Result<String, String> {
    let free =
        |n: &String| valid_name(n) && !n.eq_ignore_ascii_case(MAIN) && !dir_of(state, n).exists();
    let named = valid_name(name)
        .then(|| {
            std::iter::once(name.to_owned())
                .chain((2..1000).map(|n| format!("{name} {n}")))
                .find(|n| free(n))
        })
        .flatten();
    let name = match named {
        Some(name) => name,
        None => (2..1000)
            .map(|n| format!("Instance {n}"))
            .find(|n| free(n))
            .ok_or("too many instances")?,
    };
    let dir = dir_of(state, &name);
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let options = options_from.join("options.txt");
    if options.is_file() {
        fs::copy(&options, dir.join("options.txt")).map_err(|e| format!("options.txt: {e}"))?;
    }
    let mut mods = ModList::default();
    mods.enabled.insert(id.to_owned());
    mods.disabled.extend(built.iter().filter(|b| *b != id && !keep.contains(b)).cloned());
    let path = dir.join(mod_list::FILE);
    fs::write(&path, mods.serialize()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(name)
}

/// The ids listed in LocalState's [`OFFERED`] file; none when it isn't there or lists none.
fn offered(state: &Path) -> Option<Vec<String>> {
    let text = fs::read_to_string(state.join(OFFERED)).ok()?;
    let ids: Vec<String> = text
        .lines()
        .map(|l| l.split('#').next().unwrap_or("").trim())
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect();
    (!ids.is_empty()).then_some(ids)
}

/// The built-in native mods (`built`) not yet offered a new instance. With no record yet (the
/// first start of a build that keeps one), the mods the build was requested for (`requested`,
/// [`crate::requested_ids`]) are offered and the rest recorded as offered, as instances already
/// had them on. A build with no built-in mods leaves the record as it is.
pub fn pending_offers(state: &Path, built: &[String], requested: &[String]) -> Vec<String> {
    if built.is_empty() {
        return Vec::new();
    }
    let done = match offered(state) {
        Some(done) => done,
        None => {
            let done: Vec<String> =
                built.iter().filter(|id| !requested.contains(id)).cloned().collect();
            let mut text =
                "# Built-in native mods the launcher has offered a new instance for.\n".to_owned();
            text.extend(done.iter().map(|id| format!("{id}\n")));
            let _ = fs::write(state.join(OFFERED), text);
            done
        }
    };
    built.iter().filter(|id| !done.contains(id)).cloned().collect()
}

/// Records that built-in native mod `id` was offered, once.
pub fn mark_offered(state: &Path, id: &str) -> Result<(), String> {
    let path = state.join(OFFERED);
    let mut text = fs::read_to_string(&path).unwrap_or_default();
    if offered(state).unwrap_or_default().iter().any(|done| done == id) {
        return Ok(());
    }
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text += &format!("{id}\n");
    fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Switches built-in native mod `id` off in every instance whose folder exists and whose
/// `horizon-mods.txt` has no line for it yet, so a newly built-in mod leaves them as they were.
pub fn set_off_where_unset(state: &Path, id: &str) -> Result<(), String> {
    for instance in list(state).into_iter().filter(|i| i.dir.is_dir()) {
        let mods = ModList::load(&instance.dir);
        if mods.enabled.contains(id) || mods.disabled.contains(id) {
            continue;
        }
        crate::set_off_native(&instance.dir, id).map_err(|e| format!("{}: {e}", instance.name))?;
    }
    Ok(())
}

/// Deletes instance `name` and everything in it; Main can't go. Selected, Main is selected.
pub fn delete(state: &Path, name: &str) -> Result<(), String> {
    if name == MAIN || !valid_name(name) {
        return Err(format!("{name} can't be deleted"));
    }
    let dir = dir_of(state, name);
    fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    if selected(state).as_deref() == Some(name) {
        select(state, MAIN)?;
    }
    Ok(())
}

/// The instance `instance.txt` names, if it is a valid one.
pub fn selected(state: &Path) -> Option<String> {
    let text = fs::read_to_string(state.join(SELECTED)).ok()?;
    let name = text.trim();
    (valid_name(name) && name != MAIN).then(|| name.to_owned())
}

/// Makes `name` the launcher's selected instance.
pub fn select(state: &Path, name: &str) -> Result<(), String> {
    let path = state.join(SELECTED);
    let result = if name == MAIN {
        match fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    } else if valid_name(name) && dir_of(state, name).is_dir() {
        fs::write(&path, name)
    } else {
        return Err(format!("there is no instance {name}"));
    };
    result.map_err(|e| format!("{}: {e}", path.display()))
}

/// Selects instance `name` and asks the host to start the game in it at the next start.
pub fn launch(state: &Path, name: &str) -> Result<(), String> {
    select(state, name)?;
    let path = state.join(LAUNCH);
    fs::write(&path, name).map_err(|e| format!("{}: {e}", path.display()))
}
