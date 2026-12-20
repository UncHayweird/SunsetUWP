use super::*;
use std::fs;

fn package(game: &Path, folder: &str, id: &str, extra: &str) -> PathBuf {
    let dir = game.join(folder).join(id);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("horizon-mod.toml"),
        format!(
            "id = \"{id}\"\nname = \"Mod {id}\"\nversion = \"1.0.0\"\napi = \"0.2\"\nside = \"both\"\ncapabilities = [\"registries\"]\n{extra}"
        ),
    )
    .unwrap();
    dir
}

#[test]
fn content_mods_are_ready_and_off_until_switched_on() {
    let game = tempfile::tempdir().unwrap();
    package(game.path(), DIR, "day_counter", "");
    let checks = check(game.path());
    assert_eq!(checks.len(), 1);
    let c = &checks[0];
    assert_eq!((c.id.as_str(), c.kind, c.on), ("day_counter", Kind::Content, false));
    assert_eq!(c.status, Status::Ready);
    assert_eq!(c.detail(), "Content mod · 1.0.0");

    set_on(game.path(), "day_counter", true).unwrap();
    assert!(check(game.path())[0].on);
    assert_eq!(
        fs::read_to_string(game.path().join("horizon-mods.txt")).unwrap(),
        "mod.day_counter:true\n"
    );
    assert_eq!(play_blocker(&check(game.path()), game.path()), None);

    set_on(game.path(), "day_counter", false).unwrap();
    assert!(!check(game.path())[0].on);
}

#[test]
fn a_mod_for_another_api_is_blocked_with_the_reason() {
    let game = tempfile::tempdir().unwrap();
    let dir = package(game.path(), DIR, "old", "");
    let toml = dir.join("horizon-mod.toml");
    let text = fs::read_to_string(&toml).unwrap().replace("api = \"0.2\"", "api = \"0.1\"");
    fs::write(&toml, text).unwrap();
    let c = &check(game.path())[0];
    assert_eq!(c.kind, Kind::Unreadable);
    assert!(!c.can_turn_on());
    let Status::Blocked(why) = &c.status else { panic!() };
    assert!(why.starts_with("Made for a different game version"), "{why}");
}

#[test]
fn a_broken_file_is_listed_not_skipped() {
    let game = tempfile::tempdir().unwrap();
    fs::create_dir_all(game.path().join(DIR)).unwrap();
    fs::write(game.path().join(DIR).join("broken.hmod"), b"not a zip").unwrap();
    let c = &check(game.path())[0];
    assert_eq!((c.id.as_str(), c.kind), ("broken", Kind::Unreadable));
    assert!(!c.can_turn_on());
}

#[test]
fn switching_on_a_mod_with_a_missing_dependency_is_caught_before_play() {
    let game = tempfile::tempdir().unwrap();
    package(game.path(), DIR, "needs_lib", "[dependencies]\nsome_lib = \"1\"\n");
    set_on(game.path(), "needs_lib", true).unwrap();
    let checks = check(game.path());
    let why = play_blocker(&checks, game.path()).expect("the loader would refuse it");
    assert!(why.contains("some_lib"), "{why}");
}

#[test]
fn a_switched_on_mod_that_cannot_run_blocks_play() {
    let game = tempfile::tempdir().unwrap();
    fs::create_dir_all(game.path().join(DIR)).unwrap();
    fs::write(game.path().join(DIR).join("broken.hmod"), b"not a zip").unwrap();
    set_on(game.path(), "broken", true).unwrap();
    let why = play_blocker(&check(game.path()), game.path()).unwrap();
    assert!(why.starts_with("broken is on but can't run"), "{why}");
}

#[test]
fn set_on_keeps_the_files_other_lines() {
    let game = tempfile::tempdir().unwrap();
    fs::write(
        game.path().join("horizon-mods.txt"),
        "mod.a:true\nkey.a.zoom:key.keyboard.c\nwasm.memory_cap_mib:256\n",
    )
    .unwrap();
    set_on(game.path(), "b", true).unwrap();
    let text = fs::read_to_string(game.path().join("horizon-mods.txt")).unwrap();
    assert_eq!(
        text,
        "mod.a:true\nmod.b:true\nkey.a.zoom:key.keyboard.c\nwasm.memory_cap_mib:256\n"
    );
}

#[test]
fn instances_are_made_selected_launched_and_deleted() {
    use crate::instances::{self, MAIN};
    let state = tempfile::tempdir().unwrap();
    let main = state.path().join("game");
    fs::create_dir_all(main.join("saves").join("World")).unwrap();
    fs::write(main.join("options.txt"), "guiScale:4\n").unwrap();
    assert_eq!(instances::state_dir(&state.path().join("launcher")), state.path());

    let made = instances::create(state.path(), &main).unwrap();
    assert_eq!(made, "Instance 2");
    let dir = state.path().join("instances").join("Instance 2");
    assert_eq!(fs::read_to_string(dir.join("options.txt")).unwrap(), "guiScale:4\n");
    assert_eq!(instances::state_dir(&dir), state.path());

    let list = instances::list(state.path());
    let names: Vec<_> = list.iter().map(|i| (i.name.as_str(), i.selected, i.worlds)).collect();
    assert_eq!(names, [(MAIN, true, 1), ("Instance 2", false, 0)]);

    instances::launch(state.path(), "Instance 2").unwrap();
    assert_eq!(instances::selected(state.path()).as_deref(), Some("Instance 2"));
    assert_eq!(fs::read_to_string(state.path().join(instances::LAUNCH)).unwrap(), "Instance 2");
    assert!(instances::list(state.path())[1].selected);
    assert!(instances::select(state.path(), "Nope").is_err());
    assert!(instances::delete(state.path(), MAIN).is_err());
    instances::delete(state.path(), "Instance 2").unwrap();
    assert!(!dir.exists());
    assert_eq!(instances::selected(state.path()), None);
}

#[test]
fn instance_names_cannot_leave_the_folder() {
    use crate::instances::valid_name;
    assert!(valid_name("Instance 2"));
    for bad in ["", "..", "a/b", "a\\b", " x", "C:", &"x".repeat(33)] {
        assert!(!valid_name(bad), "{bad}");
    }
}

#[test]
fn packs_are_listed_and_removed_by_plain_names_only() {
    use crate::packs::{self, Folder};
    let game = tempfile::tempdir().unwrap();
    let dir = game.path().join("resourcepacks");
    fs::create_dir_all(dir.join("Unpacked")).unwrap();
    fs::write(dir.join("b.zip"), "x").unwrap();
    fs::write(dir.join(".b.zip.part"), "x").unwrap();
    assert_eq!(packs::installed(game.path(), Folder::Resource), ["b.zip", "Unpacked"]);
    assert!(packs::remove(game.path(), Folder::Resource, "../resourcepacks").is_err());
    packs::remove(game.path(), Folder::Resource, "Unpacked").unwrap();
    packs::remove(game.path(), Folder::Resource, "b.zip").unwrap();
    assert!(packs::installed(game.path(), Folder::Resource).is_empty());
    assert!(packs::installed(game.path(), Folder::Shader).is_empty());
}

#[test]
fn built_in_native_mods_are_always_on_and_an_instance_copy_is_unused() {
    let game = tempfile::tempdir().unwrap();
    let exe = tempfile::tempdir().unwrap();
    let native = "[native]\ngame = \"26.3\"\nhorizon = \"f00125f61f794aaa3d4e950d301f353b35b6ee3d\"\nmixins = \"e59da9094f0c2fdda6c627fe9eff22dec6a906f0\"\n";
    for root in [exe.path(), game.path()] {
        let dir = package(root, NATIVE_DIR, "carryon", native);
        fs::write(
            dir.join("Cargo.toml"),
            "[package]\nname = \"mod-carryon\"\nversion = \"1.0.0\"\n",
        )
        .unwrap();
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/lib.rs"), "").unwrap();
    }
    let checks = check_with(game.path(), Some(&exe.path().join(NATIVE_DIR)));
    assert_eq!(checks.len(), 2);
    let built = checks.iter().find(|c| c.status == Status::BuiltIn).unwrap();
    assert!(built.on && !built.can_turn_on());
    let copy = checks.iter().find(|c| c.status != Status::BuiltIn).unwrap();
    let Status::Blocked(why) = &copy.status else { panic!() };
    assert!(why.starts_with("Built into this build already"), "{why}");
}

/// SHA-512 of `abc` (FIPS 180-2's example).
const ABC: &str = "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f";

fn jar_entry(id: &str, sha512: &str) -> String {
    format!("[[jar]]\nid = \"{id}\"\nversion = \"1.0\"\nsha512 = \"{sha512}\"\n")
}

#[test]
fn the_jars_switched_on_and_built_in_mods_need_are_listed_once_until_saved() {
    let game = tempfile::tempdir().unwrap();
    let built = tempfile::tempdir().unwrap();
    let store = game.path().join("jars");
    package(game.path(), DIR, "voices", &jar_entry("pack_de", ABC));
    package(game.path(), DIR, "unused", &jar_entry("other_de", &"cd".repeat(64)));
    let native = format!(
        "[native]\ngame = \"26.3\"\nhorizon = \"{}\"\nmixins = \"{}\"\n{}",
        "8f".repeat(20),
        "e5".repeat(20),
        jar_entry("pack_de", ABC)
    );
    let teacher = package(built.path(), "", "teacher", &native);
    fs::write(
        teacher.join("Cargo.toml"),
        "[package]\nname = \"mod-teacher\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::create_dir_all(teacher.join("src")).unwrap();
    fs::write(teacher.join("src/lib.rs"), "").unwrap();
    set_on(game.path(), "voices", true).unwrap();
    let checks = check_with(game.path(), Some(built.path()));
    let needed = needed_jars(&checks, &store);
    assert_eq!(needed.len(), 1, "{needed:?}");
    assert_eq!(needed[0].sha512, ABC);
    assert_eq!(needed[0].owners.len(), 2);
    assert!(needed[0].required, "a built-in mod needs it");
    fs::create_dir_all(&store).unwrap();
    fs::write(store.join(format!("{ABC}.jar")), b"abc").unwrap();
    assert!(needed_jars(&checks, &store).is_empty());
}

#[test]
fn modrinth_answers_give_the_file_with_the_asked_hash() {
    let other = "ab".repeat(64);
    let answer = format!(
        r#"{{"{ABC}": {{"files": [
            {{"hashes": {{"sha512": "{other}"}}, "url": "https://cdn.example/sources.jar"}},
            {{"hashes": {{"sha512": "{ABC}"}}, "url": "https://cdn.example/mod.jar"}}]}},
          "{other}": {{"files": [{{"hashes": {{"sha512": "{other}"}}, "url": "http://cdn.example/plain.jar"}}]}}}}"#
    );
    let urls = jars::modrinth_urls(&answer).unwrap();
    assert_eq!(urls.get(ABC).map(String::as_str), Some("https://cdn.example/mod.jar"));
    // Only https addresses are kept.
    assert_eq!(urls.len(), 1);
}

fn need(sha512: &str, owner: &str, required: bool) -> jars::Needed {
    jars::Needed {
        id: "x".into(),
        version: "1".into(),
        sha512: sha512.into(),
        owners: vec![owner.into()],
        required,
    }
}

#[test]
fn listed_jars_skip_modrinth_and_the_others_without_a_source_are_listed() {
    let lod = jars::LISTED[0].sha512;
    let asked = std::cell::Cell::new(0);
    let (found, missed) = jars::sources(&[need(lod, "Teacher", true)], |_, _| {
        asked.set(asked.get() + 1);
        Err("offline".into())
    });
    assert_eq!(asked.get(), 0);
    assert!(missed.is_empty());
    assert_eq!(found[0].1, jars::LISTED[0].url);
    let answer = format!(
        r#"{{"{ABC}": {{"files": [{{"hashes": {{"sha512": "{ABC}"}}, "url": "https://cdn.example/a.jar"}}]}}}}"#
    );
    let lonely = "cd".repeat(64);
    let (found, missed) = jars::sources(
        &[need(lod, "Teacher", true), need(ABC, "Voices", false), need(&lonely, "Lonely", false)],
        |url, body| {
            assert_eq!(url, jars::MODRINTH);
            assert!(body.contains(ABC) && !body.contains(lod));
            Ok(answer.clone())
        },
    );
    assert_eq!(found.len(), 2);
    assert_eq!(found[1].1, "https://cdn.example/a.jar");
    assert_eq!(missed.len(), 1);
    assert!(missed[0].to_string().contains("x 1 jar Lonely needs: it isn't on Modrinth"));
    // Modrinth unreachable: the listed jar still has its source.
    let (found, missed) =
        jars::sources(&[need(lod, "Teacher", true), need(ABC, "Voices", false)], |_, _| {
            Err("No connection: offline".into())
        });
    assert_eq!(found.len(), 1);
    assert_eq!(missed[0].needed.owners, ["Voices"]);
    assert!(missed[0].why.contains("Modrinth couldn't be asked: No connection"));
}

#[test]
fn a_jar_is_kept_only_when_its_hash_matches() {
    let store = tempfile::tempdir().unwrap();
    let progress = jars::Progress::default();
    let saved = jars::save_checked(&b"abc"[..], ABC, store.path(), &progress).unwrap();
    assert_eq!(fs::read(&saved).unwrap(), b"abc");
    assert_eq!(saved.file_name().unwrap().to_string_lossy(), format!("{ABC}.jar"));
    assert_eq!(progress.done.load(std::sync::atomic::Ordering::Relaxed), 3);
    let wrong = "ab".repeat(64);
    assert!(jars::save_checked(&b"abd"[..], &wrong, store.path(), &progress).is_err());
    let left: Vec<_> =
        fs::read_dir(store.path()).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left.len(), 1, "only the checked jar stays: {left:?}");
}

#[test]
fn only_a_built_in_mods_jar_must_be_had() {
    let store = tempfile::tempdir().unwrap();
    let progress = jars::Progress::default();
    let lonely = "cd".repeat(64);
    let no_modrinth = |_: &str, _: &str| Ok::<_, String>("{}".to_owned());
    let opened = std::cell::RefCell::new(Vec::new());
    let open = |url: &str| {
        opened.borrow_mut().push(url.to_owned());
        match url {
            "https://cdn.example/a.jar" => Ok((std::io::Cursor::new(b"abc".to_vec()), Some(3))),
            _ => Err("No connection: offline".to_owned()),
        }
    };
    // A switched-on mod's jar with no source doesn't stop the built-in one's download.
    let answer = format!(
        r#"{{"{ABC}": {{"files": [{{"hashes": {{"sha512": "{ABC}"}}, "url": "https://cdn.example/a.jar"}}]}}}}"#
    );
    let missed = jars::get(
        &[need(&lonely, "Lonely", false), need(ABC, "Teacher", true)],
        store.path(),
        &progress,
        |_, _| Ok(answer.clone()),
        open,
    )
    .unwrap();
    assert_eq!(missed.len(), 1);
    assert_eq!(missed[0].needed.owners, ["Lonely"]);
    assert!(store.path().join(format!("{ABC}.jar")).is_file());
    assert_eq!(progress.line(), "Getting the file Teacher needs: 0 of 0 MB");
    // A built-in mod's jar with no source stops it before anything is downloaded.
    opened.borrow_mut().clear();
    let failed = jars::get(
        &[need(ABC, "Voices", false), need(&lonely, "Teacher", true)],
        store.path(),
        &progress,
        no_modrinth,
        open,
    );
    assert_eq!(failed.unwrap_err().needed.owners, ["Teacher"]);
    assert!(opened.borrow().is_empty());
    // A built-in mod's download that fails stops it; another mod's is listed and it goes on.
    let sources = [
        (need(&lonely, "Voices", false), "https://cdn.example/gone.jar".to_owned()),
        (need(ABC, "Pack", false), "https://cdn.example/a.jar".to_owned()),
    ];
    let missed = jars::fetch(&sources, store.path(), &progress, open).unwrap();
    assert_eq!(missed.len(), 1);
    assert!(missed[0].to_string().contains("Voices needs: No connection"));
    let required = [(need(&lonely, "Teacher", true), "https://cdn.example/gone.jar".to_owned())];
    let failed = jars::fetch(&required, store.path(), &progress, open).unwrap_err();
    assert_eq!(failed.needed.owners, ["Teacher"]);
}

/// A staging folder that looks prepared, in LocalState `state`.
fn staged(state: &Path) -> PathBuf {
    let staging = first_start::staging(state);
    fs::create_dir_all(staging.join("assets")).unwrap();
    fs::write(staging.join("horizon-resources.json"), "{}").unwrap();
    fs::write(staging.join("assets").join("a.json"), "{}").unwrap();
    staging
}

#[test]
fn first_start_is_needed_without_the_manifest_only() {
    let state = tempfile::tempdir().unwrap();
    let resources = state.path().join("resources");
    fs::create_dir_all(&resources).unwrap();
    assert!(first_start::needed(&resources));
    assert!(first_start::needed(&state.path().join("missing")));
    fs::write(resources.join("horizon-resources.json"), "{}").unwrap();
    assert!(!first_start::needed(&resources));
}

#[test]
fn checked_files_replace_the_empty_resources_folder() {
    let state = tempfile::tempdir().unwrap();
    let staging = staged(state.path());
    let target = state.path().join("resources");
    fs::create_dir_all(&target).unwrap();
    first_start::put_in_place(&staging, &target, &|| Ok(Vec::new())).unwrap();
    assert!(!staging.exists());
    assert!(!first_start::needed(&target));
    assert!(target.join("assets").join("a.json").is_file());

    // No resources folder at all: the files are simply moved there.
    let state = tempfile::tempdir().unwrap();
    let staging = staged(state.path());
    let target = state.path().join("resources");
    first_start::put_in_place(&staging, &target, &|| Ok(Vec::new())).unwrap();
    assert!(!first_start::needed(&target));
}

#[test]
fn a_resources_folder_with_files_is_left_alone() {
    let state = tempfile::tempdir().unwrap();
    let staging = staged(state.path());
    let target = state.path().join("resources");
    fs::create_dir_all(&target).unwrap();
    fs::write(target.join("mine.txt"), "keep").unwrap();
    let why = first_start::put_in_place(&staging, &target, &|| Ok(Vec::new())).unwrap_err();
    assert!(why.contains("holds files"), "{why}");
    assert_eq!(fs::read_to_string(target.join("mine.txt")).unwrap(), "keep");
    assert!(staging.join("horizon-resources.json").is_file());
    // Found before anything is made, too.
    assert!(first_start::free(&target).unwrap_err().contains("holds files"));
    assert!(first_start::free(&state.path().join("missing")).is_ok());
    fs::remove_file(target.join("mine.txt")).unwrap();
    assert!(first_start::free(&target).is_ok());
}

#[test]
fn files_that_fail_the_check_are_not_put_in_place() {
    let state = tempfile::tempdir().unwrap();
    let staging = staged(state.path());
    let target = state.path().join("resources");
    fs::create_dir_all(&target).unwrap();
    let lacking = || Ok(vec!["sounds missing: horizon-prepare sounds".to_owned()]);
    let why = first_start::put_in_place(&staging, &target, &lacking).unwrap_err();
    assert!(why.contains("Some game files are missing"), "{why}");
    assert!(!why.contains("horizon-prepare"), "{why}");
    assert!(target.is_dir() && first_start::needed(&target));
    assert!(staging.join("horizon-resources.json").is_file());
    let unreadable = || Err("no research-lock.json".to_owned());
    assert!(first_start::put_in_place(&staging, &target, &unreadable).is_err());
    assert!(first_start::needed(&target));
}

fn ids(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_first_start_offers_only_the_requested_mods_and_records_the_rest() {
    use crate::instances::{OFFERED, pending_offers};
    let state = tempfile::tempdir().unwrap();
    assert_eq!(pending_offers(state.path(), &ids(&["a", "b", "c"]), &ids(&["c"])), ["c"]);
    let text = fs::read_to_string(state.path().join(OFFERED)).unwrap();
    let lines: Vec<_> = text.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(lines, ["a", "b"]);
    // Still unanswered at the next start.
    assert_eq!(pending_offers(state.path(), &ids(&["a", "b", "c"]), &[]), ["c"]);
}

#[test]
fn a_build_without_built_in_mods_keeps_no_record() {
    use crate::instances::{OFFERED, pending_offers};
    let state = tempfile::tempdir().unwrap();
    assert!(pending_offers(state.path(), &[], &[]).is_empty());
    assert!(!state.path().join(OFFERED).exists());
    // A record with no ids counts as none: the next build's listed mods aren't all new.
    fs::write(state.path().join(OFFERED), "# offered\n").unwrap();
    assert!(pending_offers(state.path(), &ids(&["a", "b"]), &[]).is_empty());
}

#[test]
fn a_newly_built_in_mod_is_offered_until_marked() {
    use crate::instances::{OFFERED, mark_offered, pending_offers};
    let state = tempfile::tempdir().unwrap();
    fs::write(state.path().join(OFFERED), "# offered\n\na  # build 60\n").unwrap();
    assert_eq!(pending_offers(state.path(), &ids(&["a", "b"]), &[]), ["b"]);
    mark_offered(state.path(), "b").unwrap();
    assert!(pending_offers(state.path(), &ids(&["a", "b"]), &[]).is_empty());
}

#[test]
fn marking_an_offer_twice_writes_it_once() {
    use crate::instances::{OFFERED, mark_offered};
    let state = tempfile::tempdir().unwrap();
    mark_offered(state.path(), "b").unwrap();
    mark_offered(state.path(), "b").unwrap();
    assert_eq!(fs::read_to_string(state.path().join(OFFERED)).unwrap(), "b\n");
}

#[test]
fn an_instance_made_for_a_mod_has_it_on_and_the_other_built_in_mods_off() {
    use crate::instances::{self, MAIN};
    let state = tempfile::tempdir().unwrap();
    let main = state.path().join("game");
    fs::create_dir_all(&main).unwrap();
    fs::write(main.join("options.txt"), "guiScale:4\n").unwrap();
    let built = ids(&["carryon", "appleskin_hzn", "bridgingmod", "trinkets"]);
    let keep = ids(&["trinkets"]);
    let name =
        instances::create_with_mod(state.path(), &main, "carryon", "Carry On", &built, &keep)
            .unwrap();
    assert_eq!(name, "Carry On");
    let dir = state.path().join("instances").join("Carry On");
    assert_eq!(fs::read_to_string(dir.join("options.txt")).unwrap(), "guiScale:4\n");
    let list = ModList::load(&dir);
    assert_eq!(list.enabled.into_iter().collect::<Vec<_>>(), ["carryon"]);
    assert_eq!(list.disabled.into_iter().collect::<Vec<_>>(), ["appleskin_hzn", "bridgingmod"]);
    let names: Vec<_> = instances::list(state.path()).into_iter().map(|i| i.name).collect();
    assert_eq!(names, [MAIN, "Carry On"]);
}

#[test]
fn an_instance_for_a_mod_takes_a_free_valid_name() {
    use crate::instances;
    let state = tempfile::tempdir().unwrap();
    let main = state.path().join("game");
    fs::create_dir_all(state.path().join("instances").join("Carry On")).unwrap();
    let made = |name: &str| instances::create_with_mod(state.path(), &main, "x", name, &[], &[]);
    assert_eq!(made("Carry On").unwrap(), "Carry On 2");
    assert_eq!(made("Minimap, Worldmap & Waypoints").unwrap(), "Instance 2");
    assert_eq!(made("Main").unwrap(), "Main 2");
}

#[test]
fn a_built_in_mod_switched_off_reads_back_off_and_keeps_the_other_lines() {
    let game = tempfile::tempdir().unwrap();
    fs::write(
        game.path().join("horizon-mods.txt"),
        "mod.carryon:true\nkey.a.zoom:key.keyboard.c\n",
    )
    .unwrap();
    set_off_native(game.path(), "carryon").unwrap();
    assert_eq!(
        fs::read_to_string(game.path().join("horizon-mods.txt")).unwrap(),
        "mod.carryon:false\nkey.a.zoom:key.keyboard.c\n"
    );
    set_on(game.path(), "carryon", true).unwrap();
    let list = ModList::load(game.path());
    assert!(list.enabled.contains("carryon") && list.disabled.is_empty());
}

#[test]
fn a_built_in_mod_is_off_where_switched_off_unless_it_edits_the_game() {
    let game = tempfile::tempdir().unwrap();
    let exe = tempfile::tempdir().unwrap();
    let native = "[native]\ngame = \"26.3\"\nhorizon = \"f00125f61f794aaa3d4e950d301f353b35b6ee3d\"\nmixins = \"e59da9094f0c2fdda6c627fe9eff22dec6a906f0\"\n";
    let module =
        "[[native.module]]\nid = \"m\"\nfile = \"game.rs\"\nname = \"m\"\nsource = \"src/m.rs\"\n";
    for (id, extra) in [("carryon", String::new()), ("edits", module.to_owned())] {
        let dir = package(exe.path(), NATIVE_DIR, id, &format!("{native}{extra}"));
        let cargo = format!("[package]\nname = \"mod-{id}\"\nversion = \"1.0.0\"\n");
        fs::write(dir.join("Cargo.toml"), cargo).unwrap();
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/lib.rs"), "").unwrap();
        fs::write(dir.join("src/m.rs"), "").unwrap();
    }
    set_off_native(game.path(), "carryon").unwrap();
    set_off_native(game.path(), "edits").unwrap();
    let checks = check_with(game.path(), Some(&exe.path().join(NATIVE_DIR)));
    let on: Vec<_> =
        checks.iter().map(|c| (c.id.as_str(), c.on, c.can_switch_built_in())).collect();
    assert_eq!(on, [("carryon", false, true), ("edits", true, false)]);
}

#[test]
fn the_install_link_fits_a_qr_code_the_tv_can_show() {
    let id = "minimap_worldmap_waypoints_reworked";
    let url = format!(
        "https://github.com/UncHayweird/SunsetUWP/issues/new?template=mod-install.yml&title=Install%20{id}&mod={id}"
    );
    let (side, modules) = qr_modules(&url).unwrap();
    // Version 10 or smaller: 57 squares a side, 5 px each in a 300 px panel.
    assert!(side <= 57, "{side}");
    assert_eq!(modules.len(), side * side);
    // The three finder patterns' corners are dark.
    assert!(modules[0] && modules[side - 1] && modules[(side - 1) * side]);
}

#[test]
fn a_new_built_in_mod_is_switched_off_only_where_the_instance_has_no_line_for_it() {
    use crate::instances;
    let state = tempfile::tempdir().unwrap();
    let main = state.path().join("game");
    let other = state.path().join("instances").join("Other");
    fs::create_dir_all(&main).unwrap();
    fs::create_dir_all(&other).unwrap();
    set_on(&other, "carryon", true).unwrap();
    instances::set_off_where_unset(state.path(), "carryon").unwrap();
    assert!(ModList::load(&main).disabled.contains("carryon"));
    assert!(ModList::load(&other).enabled.contains("carryon"));
}

#[test]
fn an_instance_for_a_mod_keeps_what_it_needs_on() {
    let game = tempfile::tempdir().unwrap();
    let exe = tempfile::tempdir().unwrap();
    let native = "[native]\ngame = \"26.3\"\nhorizon = \"f00125f61f794aaa3d4e950d301f353b35b6ee3d\"\nmixins = \"e59da9094f0c2fdda6c627fe9eff22dec6a906f0\"\n";
    let mods = [
        (
            "wanted",
            "[dependencies]\nmiddle = \"*\"\nextra = { version = \"*\", optional = true }\n",
        ),
        ("middle", "[dependencies]\nbase = \"*\"\n"),
        ("base", ""),
        ("extra", ""),
        ("other", ""),
    ];
    for (id, deps) in mods {
        let dir = package(exe.path(), NATIVE_DIR, id, &format!("{deps}{native}"));
        let cargo = format!("[package]\nname = \"mod-{id}\"\nversion = \"1.0.0\"\n");
        fs::write(dir.join("Cargo.toml"), cargo).unwrap();
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("src/lib.rs"), "").unwrap();
    }
    let checks = check_with(game.path(), Some(&exe.path().join(NATIVE_DIR)));
    assert_eq!(checks.len(), 5);
    let mut needed = required_built_in(&checks, "wanted");
    needed.sort();
    assert_eq!(needed, ["base", "middle"]);
}

/// The smallest valid group member: a `dylink.0` section and the three guest exports, as in
/// `(module (@custom "dylink.0" "\01\04\00\00\00\00") (func (export "horizon_layout"))
/// (func (export "horizon_in")) (func (export "horizon_hook")))`.
fn member_wasm() -> Vec<u8> {
    let mut bytes = b"\0asm\x01\0\0\0".to_vec();
    bytes.extend([0, 15, 8]);
    bytes.extend(b"dylink.0");
    bytes.extend([1, 4, 0, 0, 0, 0]);
    bytes.extend([1, 4, 1, 0x60, 0, 0]);
    bytes.extend([3, 4, 3, 0, 0, 0]);
    bytes.extend([7, 46, 3]);
    for (index, name) in ["horizon_layout", "horizon_in", "horizon_hook"].into_iter().enumerate() {
        bytes.push(name.len() as u8);
        bytes.extend(name.as_bytes());
        bytes.extend([0, index as u8]);
    }
    bytes.extend([10, 10, 3, 2, 0, 0x0b, 2, 0, 0x0b, 2, 0, 0x0b]);
    bytes
}

/// A code (wasm) mod in the mods folder, with a minimal `mod.wasm` its `[wasm]` names.
fn wasm_mod(game: &Path, id: &str) {
    let bytes = &member_wasm();
    let sha512 = horizon_mod_package::manifest::sha512_of(bytes);
    let dir =
        package(game, DIR, id, &format!("[wasm]\nsha512 = \"{sha512}\"\ntoolchain = \"1.99.1\"\n"));
    fs::write(dir.join("mod.wasm"), bytes).unwrap();
    fs::write(
        dir.join("Cargo.toml"),
        format!("[package]\nname = \"mod-{id}\"\nversion = \"1.0.0\"\n"),
    )
    .unwrap();
    fs::create_dir_all(dir.join("src")).unwrap();
    fs::write(dir.join("src/lib.rs"), "").unwrap();
}

#[test]
fn a_code_mod_is_ready_only_when_the_wasm_runtime_file_is_beside_the_exe() {
    let game = tempfile::tempdir().unwrap();
    let exe = tempfile::tempdir().unwrap();
    wasm_mod(game.path(), "jade");
    let built = exe.path().join(NATIVE_DIR);
    let c = check_with(game.path(), Some(&built)).remove(0);
    assert_eq!(c.kind, Kind::Wasm);
    assert!(!c.can_turn_on());
    assert_eq!(
        c.status,
        Status::Blocked("This build can't run code mods (a runtime file is missing).".to_owned())
    );

    fs::write(exe.path().join(WASM_STD), b"\0asm\x01\0\0\0").unwrap();
    let c = check_with(game.path(), Some(&built)).remove(0);
    assert_eq!((c.kind, c.status.clone()), (Kind::Wasm, Status::Ready));
    assert!(c.can_turn_on());
}
