use super::*;

#[test]
fn ids_split_on_commas_spaces_and_lines_once_each() {
    let text = "appleskin_hzn, carryon\n# a comment\nbridgingmod # why\ncarryon\n\n";
    assert_eq!(ids(text), ["appleskin_hzn", "carryon", "bridgingmod"]);
}

#[test]
fn cargo_sdk_paths_point_at_horizon() {
    let text = "[package]\nname = \"mod-x\"\nversion = \"1.0.0\"\n\
        [dependencies]\nhorizon-mod-api = { path = \".horizon/sdk/api/crates/horizon-mod-api\" }\n\
        serde = \"1\"\n\
        [target.'cfg(windows)'.dependencies.api]\npackage = \"horizon-mod-api\"\npath = \"./.horizon/sdk/api/crates/horizon-mod-api\"\n\
        [lib]\ncrate-type = [\"cdylib\"]\n[workspace]\n[dev-dependencies]\nfoo = { path = \"elsewhere\" }\n";
    let (name, out) = adapt_cargo(text, "../../../../").unwrap();
    assert_eq!(name, "mod-x");
    let doc: DocumentMut = out.parse().unwrap();
    let path = |item: &Item| item.get("path").and_then(Item::as_str).map(str::to_owned);
    assert_eq!(
        path(&doc["dependencies"]["horizon-mod-api"]).as_deref(),
        Some("../../../../horizon/crates/horizon-mod-api")
    );
    assert_eq!(
        path(&doc["target"]["cfg(windows)"]["dependencies"]["api"]).as_deref(),
        Some("../../../../horizon/crates/horizon-mod-api")
    );
    assert_eq!(doc["dependencies"]["serde"].as_str(), Some("1"));
    assert!(doc.get("workspace").is_none() && doc.get("dev-dependencies").is_none());
    assert!(doc["lib"].get("crate-type").is_none());
}

#[test]
fn cargo_paths_outside_the_sdk_are_refused() {
    for dep in [
        "x = { path = \"../other\" }",
        "x = { git = \"https://example.com/x\" }",
        "x = { path = \".horizon/sdk/api/../../secret\" }",
    ] {
        let text = format!("[package]\nname = \"m\"\nversion = \"1.0.0\"\n[dependencies]\n{dep}\n");
        assert!(adapt_cargo(&text, "../").is_err(), "{dep}");
    }
}

#[test]
fn crate_lists_each_mod_once() {
    let mods = [
        Built {
            id: "a_mod".into(),
            package: "mod-a".into(),
            version: "1.0.0".into(),
            side: "Client".into(),
        },
        Built {
            id: "b".into(),
            package: "mod-b".into(),
            version: "0.2.1".into(),
            side: "Both".into(),
        },
    ];
    let base =
        "[package]\nname = \"n\"\n[dependencies]\nmod_api = 1\n# native-gen: mods\nold = 1\n";
    let toml = crate_toml(base, &mods, &Default::default());
    assert!(toml.ends_with(
        "# native-gen: mods\nmod_0 = { package = \"mod-a\", path = \"mods/a_mod\" }\n\
         mod_1 = { package = \"mod-b\", path = \"mods/b\" }\n"
    ));
    assert!(!toml.contains("old = 1"));
    let list = list_rs(&mods, &Default::default());
    assert!(list.contains("mod_api::ModEntry::new(\"b\", mod_1::hooks()),"));
    assert!(
        list.contains(
            "BuiltMod { id: \"a_mod\", version: \"1.0.0\", side: mod_api::Side::Client },"
        )
    );
}

#[test]
fn unpack_refuses_entries_outside_the_folder() {
    let dir = tempfile::tempdir().unwrap();
    let hmod = dir.path().join("x.hmod");
    let mut zip = zip::ZipWriter::new(fs::File::create(&hmod).unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    zip.start_file("src/lib.rs", opts).unwrap();
    std::io::Write::write_all(&mut zip, b"// ok").unwrap();
    zip.start_file("../escape.rs", opts).unwrap();
    zip.finish().unwrap();
    assert!(unpack(&hmod, &dir.path().join("out")).is_err());
    assert!(!dir.path().join("escape.rs").exists());
}

#[test]
fn crates_inside_the_package_are_kept_and_adapted_in_turn() {
    let text = "[package]\nname = \"m\"\nversion = \"1.0.0\"\n[dependencies]\n\
        core = { package = \"m-core\", path = \"src/core\" }\n";
    let (_, out, inner) = adapt_crate(text, "../../../../", "").unwrap();
    assert!(out.contains("path = \"src/core\""), "{out}");
    assert_eq!(inner, ["src/core"]);
    // The inner crate reaches the SDK two folders further up, and so does its path to Horizon.
    let text = "[package]\nname = \"m-core\"\nversion = \"1.0.0\"\n[dependencies]\n\
        api = { package = \"horizon-mod-api\", path = \"../../.horizon/sdk/api/crates/horizon-mod-api\" }\n";
    let (_, out, inner) = adapt_crate(text, "../../../../../../", "src/core").unwrap();
    assert!(
        out.contains("path = \"../../../../../../horizon/crates/horizon-mod-api\""),
        "{out}"
    );
    assert!(inner.is_empty());
}

#[test]
fn port_crates_leave_an_exported_manifest() {
    let text = "[dependencies]\na = { path = \"../a\" }\n# keep: path = \"../../../xbox/x\"\n\
        sunset-launcher = { path = \"../../../xbox/sunset-launcher\" }\n";
    assert_eq!(
        mixins::without_port_crates(text),
        "[dependencies]\na = { path = \"../a\" }\n# keep: path = \"../../../xbox/x\"\n"
    );
}

#[test]
fn a_tool_error_names_its_mod_and_reason() {
    let error = "{\n  \"code\": \"E_TARGET_NOT_FOUND\",\n  \"message\": \"no source function 'a::b'\",\n  \"mod_id\": \"freecam_plus\"\n}";
    assert_eq!(mixins::failed_mod(error).as_deref(), Some("freecam_plus"));
    assert_eq!(
        mixins::reason(error),
        "its game edit doesn't fit this build (E_TARGET_NOT_FOUND: no source function 'a::b')"
    );
    assert_eq!(mixins::failed_mod("{\"code\": \"E_METADATA\"}"), None);
}

#[test]
fn an_error_is_named_by_the_items_around_it() {
    let text = "mod other {}\nmod support {\n    fn helper() {\n        let x = 1;\n        broken();\n    }\n}\n";
    assert_eq!(mixins::names_around(text, 5), ["helper", "support"]);
    let text = "impl Game<'_> {\n    fn turn_player(&mut self) {\n        fn turn(x: f64) {}\n        oops();\n";
    assert_eq!(mixins::names_around(text, 4), ["turn", "turn_player"]);
    // A function an edit put inside the one the error is in doesn't hide it.
    let text = "impl Game<'_> {\n    fn hud_layers_into(&mut self) {\n        fn on_a() {}\n        fn on_b() {}\n        fn on_c() {}\n        self.draw(batch);\n    }\n}\n";
    assert_eq!(mixins::names_around(text, 6), ["hud_layers_into"]);
}

#[test]
fn compile_errors_come_from_cargo_json() {
    let json = concat!(
        "{\"reason\":\"compiler-artifact\"}\n",
        "{\"reason\":\"compiler-message\",\"message\":{\"level\":\"warning\",\"message\":\"w\",\"spans\":[]}}\n",
        "{\"reason\":\"compiler-message\",\"message\":{\"level\":\"error\",\"message\":\"mismatched types\",",
        "\"spans\":[{\"is_primary\":false,\"file_name\":\"a.rs\",\"line_start\":1},",
        "{\"is_primary\":true,\"file_name\":\"crates/c/src/game.rs\",\"line_start\":42}]}}\n",
    );
    assert_eq!(
        mixins::errors(json),
        [mixins::Place {
            file: "crates/c/src/game.rs".into(),
            line: 42,
            message: "mismatched types".into(),
            code: String::new(),
            private: None,
            unlinked: None,
            missing: None,
        }]
    );
}

#[test]
fn a_crate_depends_on_a_mod_by_its_library_name() {
    let mod_cargo = "[package]\nname = \"mod-freecam-plus\"\nversion = \"2.0.1\"\n";
    assert_eq!(mixins::lib_name(mod_cargo).unwrap(), "mod_freecam_plus");
    let named = "[package]\nname = \"x\"\n[lib]\nname = \"mod_x\"\n";
    assert_eq!(mixins::lib_name(named).unwrap(), "mod_x");
    let out = mixins::add_dependency(
        "[package]\nname = \"horizon-client\"\n[dependencies]\nserde = \"1\"\n",
        "mod_freecam_plus",
        "mod-freecam-plus",
        "../../../xbox/native-mods/mods/freecam_plus",
    )
    .unwrap();
    assert!(out.contains(
        "mod_freecam_plus = { package = \"mod-freecam-plus\", path = \"../../../xbox/native-mods/mods/freecam_plus\" }"
    ), "{out}");
}

#[test]
fn inner_doc_comments_become_plain_comments() {
    let text = "//! About.\n  //! More.\nuse a::b;\n/// Outer stays.\nfn f() {}\n";
    assert_eq!(
        mixins::plain_docs(text),
        "// About.\n  // More.\nuse a::b;\n/// Outer stays.\nfn f() {}\n"
    );
}

#[test]
fn an_error_line_is_traced_to_the_code_a_mod_wrote() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::write(
        dir.path().join("src/helper.rs"),
        "fn turn(game: &mut Game) {\n    // why\n    let h = game\n        .hud();\n}\n",
    )
    .unwrap();
    let game = "fn turn(game: &mut Game) {\n    let h = game.hud();\n    let r = lod\n        .ready;\n    }\n";
    assert!(mixins::code_from(game, 2, dir.path()));
    assert!(!mixins::code_from(
        "fn f() {\n    let h = game.other();\n}\n",
        2,
        dir.path()
    ));
    assert!(!mixins::code_from("}\n", 1, dir.path()));
    // `.ready` alone is too short; with the line above it is the mod's `let r = lod.ready`.
    fs::write(
        dir.path().join("src/lod.rs"),
        "fn x() { let r = lod.ready; }",
    )
    .unwrap();
    assert!(mixins::code_from(game, 4, dir.path()));
}

#[test]
fn a_written_out_module_list_goes_back_to_its_include() {
    let original =
        "mod host;\ninclude!(concat!(env!(\"OUT_DIR\"), \"/game_modules.rs\"));\nfn f() {}\n";
    let staged = "mod host;\n#[path = \"game/a.rs\"]\nmod a;\n#[path = \"game/b.rs\"]\npub(crate) mod b;\nfn f() {}\n";
    let edited = "mod host;\n#[path = \"game/a.rs\"]\nmod a;\n#[path = \"game/b.rs\"]\npub(crate) mod b;\nmod support {\n    fn s() {}\n}\nfn f() {\n    g();\n}\n";
    let out = mixins::unmaterialize(original, staged, edited).unwrap();
    assert!(
        out.contains("include!(concat!(env!(\"OUT_DIR\"), \"/game_modules.rs\"));"),
        "{out}"
    );
    assert!(!out.contains("mod a;") && !out.contains("mod b;"), "{out}");
    assert!(
        out.contains("mod host;") && out.contains("mod support") && out.contains("g();"),
        "{out}"
    );
}

#[test]
fn a_game_file_keeps_its_module_headers() {
    let original = "// game-module-visibility: pub(crate)\n//! Docs.\nfn f() {}\n";
    assert_eq!(
        mixins::with_headers(original, "fn f() {\n    g();\n}\n"),
        "// game-module-visibility: pub(crate)\nfn f() {\n    g();\n}\n"
    );
}

#[test]
fn a_literal_include_is_written_out_for_the_tool_and_goes_back_to_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    let hooks = game.join("crates/game/src/hooks");
    fs::create_dir_all(hooks.join("shared")).unwrap();
    let own = "include!(concat!(env!(\"OUT_DIR\"), \"/hook_modules.rs\"));\nuse a::B;\ninclude!(\"shared.rs\");\nfn after() {}\n";
    fs::write(hooks.join("mod.rs"), own).unwrap();
    fs::write(
        hooks.join("shared.rs"),
        "//! Shared.\n#[path = \"shared/book.rs\"]\nmod book;\nfn list_native_mods() {}\n    include!(\"more.rs\");\n",
    )
    .unwrap();
    fs::write(hooks.join("more.rs"), "fn more() {}").unwrap();
    // Inner attributes can't sit mid-file: such a file stays included.
    fs::write(hooks.join("attrs.rs"), "#![allow(dead_code)]\nfn a() {}\n").unwrap();
    fs::write(
        game.join("crates/game/src/lib.rs"),
        "include!(\"hooks/attrs.rs\");\n",
    )
    .unwrap();
    let staged = dir.path().join("staged");
    mixins::copy_dir(&game, &staged).unwrap();
    mixins::inline_includes(&staged).unwrap();
    let name = "crates/game/src/hooks/mod.rs";
    let text = fs::read_to_string(staged.join(name)).unwrap();
    assert_eq!(
        text,
        "include!(concat!(env!(\"OUT_DIR\"), \"/hook_modules.rs\"));\nuse a::B;\nconst __SUNSET_INCLUDE_BEGIN_0: &str = \"shared.rs\";\n// Shared.\n#[path = \"shared/book.rs\"]\nmod book;\nfn list_native_mods() {}\nconst __SUNSET_INCLUDE_BEGIN_1: &str = \"more.rs\";\nfn more() {}\nconst __SUNSET_INCLUDE_END_1: &str = \"more.rs\";\nconst __SUNSET_INCLUDE_END_0: &str = \"shared.rs\";\nfn after() {}\n"
    );
    assert_eq!(
        fs::read_to_string(staged.join("crates/game/src/lib.rs")).unwrap(),
        "include!(\"hooks/attrs.rs\");\n"
    );
    // The tool's input has the generated list written out; its output, an edit in what
    // `shared.rs` brought.
    let text = text.replace(
        "include!(concat!(env!(\"OUT_DIR\"), \"/hook_modules.rs\"));\n",
        "#[path = \"hooks/x.rs\"]\nmod x;\n",
    );
    fs::write(staged.join(name), &text).unwrap();
    let out = dir.path().join("out");
    mixins::copy_dir(&staged, &out).unwrap();
    let edited = text.replace(
        "fn list_native_mods() {}",
        "fn list_native_mods() { row(); }",
    );
    fs::write(out.join(name), edited).unwrap();
    let mut remembered = Vec::new();
    mixins::copy_back(&[name.to_owned()], &out, &staged, &game, &mut |path| {
        remembered.push(path.to_path_buf())
    })
    .unwrap();
    // Back in the game: `mod.rs` keeps its own text; `shared.rs` has the edit, its module and
    // its own include; `more.rs` is as it was.
    assert_eq!(remembered, vec![hooks.join("shared.rs")]);
    assert_eq!(fs::read_to_string(hooks.join("mod.rs")).unwrap(), own);
    let shared = fs::read_to_string(hooks.join("shared.rs")).unwrap();
    assert!(
        shared.contains("row();")
            && shared.contains("mod book;")
            && shared.contains("include!(\"more.rs\");")
            && !shared.contains("__SUNSET")
            && !shared.contains("fn more"),
        "{shared}"
    );
    assert_eq!(
        fs::read_to_string(hooks.join("more.rs")).unwrap(),
        "fn more() {}"
    );
}

#[test]
fn a_private_item_a_mod_calls_is_found_and_made_pub() {
    let e0624 = r#"{"reason":"compiler-message","message":{"message":"method `remote_block_reacts` is private","code":{"code":"E0624"},"level":"error","spans":[{"file_name":"crates/horizon-client/src/game/place.rs","line_start":9,"is_primary":true,"label":"private method","text":[{"text":"game.remote_block_reacts(x)"}]},{"file_name":"crates/horizon-client/src/game/network/remote/mod.rs","line_start":1435,"is_primary":false,"label":"private method defined here","text":[{"text":"fn remote_block_reacts("}]}],"children":[]}}"#;
    let e0603 = r#"{"reason":"compiler-message","message":{"message":"function `totem::has_death_protection` is private","code":{"code":"E0603"},"level":"error","spans":[{"file_name":"../xbox/native-mods/mods/trinkets/src/lib.rs","line_start":3,"is_primary":true,"label":"private function","text":[{"text":"x"}]}],"children":[{"message":"the function `has_death_protection` is defined here","spans":[{"file_name":"crates/horizon-client/src/game/items/totem.rs","line_start":22,"is_primary":true}]}]}}"#;
    let e0308 = r#"{"reason":"compiler-message","message":{"message":"mismatched types","code":{"code":"E0308"},"level":"error","spans":[{"file_name":"a.rs","line_start":1,"is_primary":true,"text":[{"text":"x"}]}],"children":[]}}"#;
    let places = mixins::errors(&format!("{e0624}\n{e0603}\n{e0308}\n"));
    let private: Vec<_> = places.iter().map(|p| p.private.clone()).collect();
    assert_eq!(
        private,
        [
            Some((
                "crates/horizon-client/src/game/network/remote/mod.rs".to_owned(),
                "remote_block_reacts".to_owned()
            )),
            Some((
                "crates/horizon-client/src/game/items/totem.rs".to_owned(),
                "has_death_protection".to_owned()
            )),
            None,
        ]
    );
    let text = "impl Game<'_> {\n    fn remote_block_reacts(\n        &self,\n    ) {}\n    pub(in crate::game) const fn remote_block_reacts_too() {}\n    pub(super) fn has(&self) {}\n}\npub fn remote_block_reacts() {}\n";
    assert_eq!(
        mixins::widened(text, "remote_block_reacts").unwrap(),
        "impl Game<'_> {\n    pub fn remote_block_reacts(\n        &self,\n    ) {}\n    pub(in crate::game) const fn remote_block_reacts_too() {}\n    pub(super) fn has(&self) {}\n}\npub fn remote_block_reacts() {}\n"
    );
    assert_eq!(
        mixins::widened(text, "has").unwrap(),
        text.replace("pub(super) fn has", "pub fn has")
    );
    assert_eq!(mixins::widened(text, "missing"), None);
}

#[test]
fn a_crate_uses_only_the_mods_its_code_names() {
    assert!(mixins::mentions("fn a() { gamma::run(); }", "gamma"));
    assert!(mixins::mentions("use gamma::X;", "gamma"));
    assert!(!mixins::mentions("fn a() { my_gamma::run(); }", "gamma"));
    assert!(!mixins::mentions(
        "fn a() { crate::gamma::run(); }",
        "gamma"
    ));
    assert!(!mixins::mentions("fn gamma() {}", "gamma"));
    assert!(mixins::mentions("let x = ::gamma::run();", "gamma"));
    assert!(!mixins::mentions("<T as X>::gamma::run();", "gamma"));
    // After a keyword, as spider_man's edit to the camera writes it.
    assert!(mixins::mentions(
        "match ::gamma::view::get(yaw, pitch) { _ => {} }",
        "gamma"
    ));
    assert!(mixins::mentions("return ::gamma::run();", "gamma"));
    assert!(!mixins::mentions("let a = matched::gamma::run();", "gamma"));
}

#[test]
fn code_under_a_feature_nothing_turns_on_is_taken_out_for_the_tool() {
    let manifest = "[package]\nname = \"game\"\n[features]\ndefault = [\"sound\"]\nsound = []\ndigest = []\nbench = []\n";
    let other = "[dependencies]\ngame = { path = \"../game\", features = [\"bench\"] }\n";
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("game")).unwrap();
    fs::create_dir_all(dir.path().join("other")).unwrap();
    fs::write(dir.path().join("game/Cargo.toml"), manifest).unwrap();
    fs::write(dir.path().join("other/Cargo.toml"), other).unwrap();
    let named = cfgs::named_features(&[dir.path()], "").unwrap();
    let dead = cfgs::dead_features(manifest, &named);
    assert_eq!(dead, vec!["digest".to_owned()]);
    let dead: std::collections::BTreeSet<String> = dead.into_iter().collect();
    let text = "fn command(c: &str) -> u8 {\n    #[cfg(feature = \"digest\")]\n    if c == \"sync\" {\n        return 1;\n    }\n    #[cfg(not(feature = \"digest\"))]\n    let x = 2;\n    #[cfg(feature = \"sound\")]\n    play();\n    #[cfg(any(test, feature = \"digest\"))]\n    check();\n    x\n}\n";
    let out = cfgs::resolved(text, &dead).unwrap();
    assert!(
        !out.contains("sync") && !out.contains("check") && !out.contains("not("),
        "{out}"
    );
    assert!(
        out.contains("let x = 2;") && out.contains("#[cfg(feature = \"sound\")]"),
        "{out}"
    );
    assert_eq!(cfgs::resolved("fn a() {}", &dead), None);
}

#[test]
fn an_edited_render_place_becomes_a_copy_installed_in_its_slot() {
    let staged = "use glam::Mat4;\npub use wgpu;\npub mod sunset_replaced {\n    pub static world_drawn: () = ();\n}\n/// Docs.\n#[inline(never)]\n#[horizon_mod_api_macros::replaceable]\npub fn world_drawn(world: &mut WorldDrawn<'_>) {\n    let _ = world;\n}\npub fn other() {}\n";
    let edited = "use glam::Mat4;\npub use wgpu;\npub mod sunset_replaced {\n    pub static world_drawn: () = ();\n}\n/// Docs.\n#[inline(never)]\n#[horizon_mod_api_macros::replaceable]\npub fn world_drawn(world: &mut WorldDrawn<'_>) {\n    {\n        let shader = ::mod_nukes::sky::SHADER;\n        mod_nukes::draw(world, crate::render::needs(), super::x(), format!(\"{}\", mod_nukes::NAME));\n        let d: wgpu::Device = todo!();\n    }\n    let _ = world;\n}\npub fn other() {}\n";
    let module = vec!["mod_render".to_owned(), "render".to_owned()];
    let libs: std::collections::BTreeSet<String> = ["mod_nukes".to_owned()].into();
    let mut used = Default::default();
    let out = copies::copies(staged, edited, &module, &libs, &mut used).unwrap();
    assert!(out.contains("use mod_render::render::*;"), "{out}");
    assert!(
        out.contains("use glam::Mat4;") && !out.contains("pub use wgpu"),
        "{out}"
    );
    assert!(
        out.contains("fn world_drawn(world: &mut WorldDrawn<'_>)"),
        "{out}"
    );
    assert!(
        !out.contains("pub fn world_drawn")
            && !out.contains("replaceable")
            && !out.contains("Docs"),
        "{out}"
    );
    assert!(
        out.contains("crate::list::replaced_mods::mod_nukes::sky::SHADER"),
        "{out}"
    );
    assert!(
        out.contains("crate::list::replaced_mods::mod_nukes::draw("),
        "{out}"
    );
    // In a macro's tokens, printed with spaces.
    assert!(
        out.replace(' ', "")
            .contains("crate::list::replaced_mods::mod_nukes::NAME"),
        "{out}"
    );
    assert!(
        out.contains("mod_render::render::needs()") && out.contains("mod_render::x()"),
        "{out}"
    );
    assert!(
        out.contains("wgpu::Device") && !out.contains("fn other"),
        "{out}"
    );
    assert!(
        out.contains("let _ = mod_render::render::sunset_replaced::world_drawn.set(world_drawn);"),
        "{out}"
    );
    assert_eq!(used, ["mod_nukes".to_owned()].into());
    // Nothing changed: no copies.
    assert_eq!(
        copies::copies(staged, staged, &module, &libs, &mut Default::default()).unwrap(),
        ""
    );
    // An edit past the slotted functions is refused.
    let past = edited.replace("pub fn other() {}", "pub fn other() { x(); }");
    assert!(copies::copies(staged, &past, &module, &libs, &mut Default::default()).is_err());
    let unslotted = staged.replace("world_drawn: ()", "hand_drawn: ()");
    assert!(copies::copies(&unslotted, edited, &module, &libs, &mut Default::default()).is_err());
}

#[test]
fn a_copied_crate_gives_its_registry_dependencies() {
    let cargo = "[package]\nname = \"horizon-mod-render\"\n[lib]\nname = \"mod_render\"\n[target.'cfg(not(target_arch = \"wasm32\"))'.dependencies]\nhorizon-client-render = { path = \"../horizon-client-render\", default-features = false }\nwgpu = { version = \"30.0.1\", default-features = false, features = [\"std\"] }\nglam = \"0.30\"\n[dependencies]\nhorizon-mod-api-macros = { path = \"../horizon-mod-api-macros\" }\n";
    let deps = copies::deps(cargo, "horizon-mod-render", "mod_render").unwrap();
    assert_eq!(
        deps,
        vec![
            "mod_render = { package = \"horizon-mod-render\", path = \"../../horizon/crates/horizon-mod-render\" }".to_owned(),
            "wgpu = { version = \"30.0.1\", default-features = false, features = [\"std\"] }".to_owned(),
            "glam = \"0.30\"".to_owned(),
        ]
    );
    assert_eq!(
        copies::module_of("crates/horizon-mod-render/src/render.rs", "mod_render"),
        Some(vec!["mod_render".to_owned(), "render".to_owned()])
    );
    assert_eq!(
        copies::module_of("crates/x/src/a/mod.rs", "x"),
        Some(vec!["x".to_owned(), "a".to_owned()])
    );
    let replaced = copies::Replaced {
        modules: vec![(
            "crates/x/src/r.rs".into(),
            "pub(super) fn install() {}\n".into(),
        )],
        uses: vec![("mod_nukes".into(), "nukes".into())],
        deps: vec!["glam = \"0.30\"".into()],
    };
    let mods = vec![Built {
        id: "nukes".into(),
        package: "mod-nukes".into(),
        version: "1.0.0".into(),
        side: "Client".into(),
    }];
    let list = list_rs(&mods, &replaced);
    assert!(
        list.contains("    replaced::install();\n    vec![")
            && list.contains("pub use mod_0 as mod_nukes;"),
        "{list}"
    );
    assert!(
        list.contains("mod copy_0 {\npub(super) fn install() {}\n}")
            && list.contains("copy_0::install();"),
        "{list}"
    );
    assert!(
        crate_toml("[dependencies]\n# native-gen: mods\n", &mods, &replaced)
            .ends_with("glam = \"0.30\"\n")
    );
}

#[test]
fn a_private_field_a_mod_reads_is_made_pub() {
    let e0616 = r#"{"reason":"compiler-message","message":{"message":"field `suggestions` of struct `ChatScreen` is private","code":{"code":"E0616"},"level":"error","spans":[{"file_name":"crates/horizon-client/src/game.rs","line_start":9,"is_primary":true,"label":"private field","text":[{"text":"x"}]}],"children":[]}}"#;
    let places = mixins::errors(e0616);
    assert_eq!(
        places[0].private,
        Some((String::new(), "ChatScreen.suggestions".to_owned()))
    );
    // A struct literal that sets several private fields: one error naming them all.
    let e0451 = r#"{"reason":"compiler-message","message":{"message":"fields `pixels` and `flags` of struct `horizon_client_lib::hud::pictures::Picture` are private","code":{"code":"E0451"},"level":"error","spans":[{"file_name":"crates/horizon-client/src/game.rs","line_start":19475,"is_primary":true,"label":"private fields","text":[{"text":"pixels,"}]}],"children":[]}}"#;
    let mut fields: Vec<_> = mixins::errors(e0451)
        .into_iter()
        .map(|p| (p.line, p.private.unwrap().1))
        .collect();
    fields.sort();
    assert_eq!(
        fields,
        [
            (19475, "Picture.flags".to_owned()),
            (19475, "Picture.pixels".to_owned())
        ]
    );
    let three = r#"{"reason":"compiler-message","message":{"message":"fields `a`, `b` and `c` of struct `S` are private","code":{"code":"E0451"},"level":"error","spans":[{"file_name":"f.rs","line_start":1,"is_primary":true,"text":[{"text":"x"}]}],"children":[]}}"#;
    assert_eq!(mixins::errors(three).len(), 3);
    let text = "pub struct ChatScreen {\n    pub(crate) suggestions: Vec<String>,\n    open: bool,\n}\nstruct ChatScreenTwo {\n    suggestions: u8,\n}\n";
    let out = mixins::widened(text, "ChatScreen.suggestions").unwrap();
    assert!(
        out.contains("    pub suggestions: Vec<String>,\n    open: bool,"),
        "{out}"
    );
    assert!(
        out.contains("struct ChatScreenTwo {\n    suggestions: u8,"),
        "{out}"
    );
    assert_eq!(mixins::widened(&out, "ChatScreen.suggestions"), None);
    let out = mixins::widened(text, "ChatScreen.open").unwrap();
    assert!(out.contains("    pub open: bool,"), "{out}");
}

#[test]
fn a_crate_a_mod_names_is_added_as_horizon_names_it() {
    let e0433 = r#"{"reason":"compiler-message","message":{"message":"cannot find module or crate `cpal` in this scope","code":{"code":"E0433"},"level":"error","spans":[{"file_name":"crates/horizon-client/src/game/remote.rs","line_start":9,"is_primary":true,"label":"use of unresolved module or unlinked crate `cpal`","text":[{"text":"x"}]}],"children":[]}}"#;
    assert_eq!(mixins::errors(e0433)[0].unlinked.as_deref(), Some("cpal"));
    let render = "[package]\nname = \"r\"\n[dependencies]\ncpal = { version = \"0.16\", optional = true }\nlocal = { path = \"../x\" }\n";
    assert_eq!(
        mixins::dependency_spec(render, "cpal").as_deref(),
        Some("{ version = \"0.16\" }")
    );
    assert_eq!(mixins::dependency_spec(render, "local"), None);
    assert_eq!(
        mixins::dependency_spec(
            "[target.'cfg(windows)'.dependencies]\ncpal = \"0.16\"\n",
            "cpal"
        )
        .as_deref(),
        Some("\"0.16\"")
    );
    let client = "[package]\nname = \"c\"\n\n[dependencies]\nglam = \"0.30\"\n";
    let out = mixins::with_dependency(client, "cpal", "{ version = \"0.16\" }")
        .unwrap()
        .unwrap();
    assert!(
        out.contains("glam = \"0.30\"\ncpal = { version = \"0.16\" }\n"),
        "{out}"
    );
    assert_eq!(
        mixins::with_dependency(&out, "cpal", "\"0.16\"").unwrap(),
        None
    );
}

#[test]
fn a_test_only_method_a_mod_calls_is_built_in_with_what_it_uses() {
    let e0599 = r#"{"reason":"compiler-message","message":{"message":"no method named `hud` found for mutable reference `&mut game::Game<'_>` in the current scope","code":{"code":"E0599"},"level":"error","spans":[{"file_name":"crates/horizon-client/src/game.rs","line_start":8394,"is_primary":true,"label":"method not found","text":[{"text":"let mut hud = game.hud(size);"}]}],"children":[]}}"#;
    assert_eq!(
        mixins::errors(e0599)[0].missing,
        Some(("hud".to_owned(), Some("Game".to_owned())))
    );
    let e0425 = r#"{"reason":"compiler-message","message":{"message":"cannot find function `helper` in this scope","code":{"code":"E0425"},"level":"error","spans":[{"file_name":"crates/a/src/lib.rs","line_start":1,"is_primary":true,"text":[{"text":"x"}]}],"children":[]}}"#;
    assert_eq!(
        mixins::errors(e0425)[0].missing,
        Some(("helper".to_owned(), None))
    );
    let e0432 = r#"{"reason":"compiler-message","message":{"message":"unresolved import `crate::game::functions::Scheduled`","code":{"code":"E0432"},"level":"error","spans":[{"file_name":"crates/a/src/lib.rs","line_start":1,"is_primary":true,"label":"no `Scheduled` in `game::functions`","text":[{"text":"x"}]}],"children":[]}}"#;
    assert_eq!(
        mixins::errors(e0432)[0].missing,
        Some(("Scheduled".to_owned(), None))
    );

    let text = "\
impl Game<'_> {
    #[cfg(test)]
    fn hud(&mut self, size: [u32; 2]) -> Batch {
        self.batch_for(size)
    }
    #[cfg(test)] fn batch_for(&self, size: [u32; 2]) -> Batch { Batch::new(size) }
    fn kept(&self) {}
}
#[cfg(test)]
use crate::other::Thing;
#[cfg(test)]
mod tests {
    #[cfg(test)]
    fn hud() {}
}
impl Cache {
    #[cfg(test)]
    fn new() -> Self { Cache }
    #[cfg(not(test))]
    fn new() -> Self { Cache }
}
";
    let found = mixins::test_only(text);
    let names: Vec<(&str, Option<&str>, usize)> = found
        .iter()
        .map(|t| (t.name.as_str(), t.owner.as_deref(), t.line))
        .collect();
    assert_eq!(
        names,
        [
            ("hud", Some("Game"), 2),
            ("batch_for", Some("Game"), 6),
            ("Thing", None, 9),
            ("new", Some("Cache"), 17)
        ]
    );
    assert!(
        found[0]
            .calls
            .contains(&("batch_for".to_owned(), Some("Game".to_owned())))
    );
    assert!(
        found[1]
            .calls
            .contains(&("new".to_owned(), Some("Batch".to_owned())))
    );
    assert!(!found[0].twin && found[3].twin);
    let out = mixins::ungated(text, &[2, 6].into_iter().collect()).unwrap();
    assert!(out.starts_with("impl Game<'_> {\n    fn hud("), "{out}");
    assert!(
        out.contains("\n    fn batch_for(&self, size: [u32; 2]) -> Batch {"),
        "{out}"
    );
    assert!(
        out.contains("#[cfg(test)]\nuse crate::other::Thing;"),
        "{out}"
    );
    assert_eq!(mixins::ungated(text, &[7].into_iter().collect()), None);
}

#[test]
fn the_mods_crate_is_checked_with_horizons_patched_crates() {
    let cargo = "[workspace]\nmembers = []\n\n[patch.crates-io]\n# why\nnaga = { path = \"third_party/naga\" }\n\
        winit = { git = \"https://example.com/winit\", rev = \"abc\" }\n";
    let out = mixins::patch_configs(cargo, Path::new("/w/horizon"));
    assert_eq!(
        out,
        [
            "patch.crates-io.naga.path=\"/w/horizon/third_party/naga\"",
            "patch.crates-io.winit.git=\"https://example.com/winit\"",
            "patch.crates-io.winit.rev=\"abc\"",
        ]
    );
}

#[test]
fn a_struct_horizon_imports_under_another_name_is_found_by_it() {
    let title = "mod flat;\nmod buffet;\npub use flat::{FlatLayer, FlatSettings, State as FlatEditor};\npub use buffet::State as BuffetEditor;\n";
    assert_eq!(
        mixins::aliases(title, "FlatEditor"),
        [("flat".to_owned(), "State".to_owned())]
    );
    assert_eq!(
        mixins::aliases(title, "BuffetEditor"),
        [("buffet".to_owned(), "State".to_owned())]
    );
    assert!(mixins::defines_struct("pub struct State {\n", "State"));
    assert!(!mixins::defines_struct("pub struct StateOf {\n", "State"));
}

#[test]
fn a_private_type_a_mod_reaches_through_a_field_is_made_pub() {
    let json = r#"{"reason":"compiler-message","message":{"message":"type `horizon_client_lib::chat::SuggestionList` is private","code":null,"level":"error","spans":[{"file_name":"crates/horizon-client/src/game.rs","line_start":5,"is_primary":true,"label":"private type","text":[{"text":"x"}]}],"children":[]}}"#;
    assert_eq!(
        mixins::errors(json)[0].private,
        Some((
            String::new(),
            "horizon_client_lib::chat::SuggestionList".to_owned()
        ))
    );
}

#[test]
fn a_mod_crate_after_a_keyword_is_reached_through_the_list() {
    let libs: std::collections::BTreeSet<String> =
        ["mod_big_nukes".to_owned()].into_iter().collect();
    let mut used = std::collections::BTreeSet::new();
    let code: proc_macro2::TokenStream = "if ::mod_big_nukes::sky::needs_depth() { a::b(); }"
        .parse()
        .unwrap();
    let out = copies::paths(code, &["mod_render".to_owned()], &libs, &mut used).to_string();
    assert!(
        out.contains("if crate :: list :: replaced_mods :: mod_big_nukes :: sky"),
        "{out}"
    );
    assert!(out.contains("a :: b"), "{out}");
    assert!(used.contains("mod_big_nukes"));
}

#[test]
fn a_mod_fix_applies_whole_to_its_own_version_only() {
    let fixes = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/a.rs"), "f(a, b);\ng(a);\n").unwrap();
    std::fs::write(
        fixes.path().join("m.toml"),
        "version = \"1.0.0\"\nwhy = \"f gained c\"\n\
         [[edit]]\nfile = \"src/a.rs\"\nold = \"f(a, b)\"\nnew = \"f(a, c, b)\"\n\
         [[edit]]\nfile = \"src/a.rs\"\nold = \"g(a)\"\nnew = \"g(a, c)\"\n",
    )
    .unwrap();
    assert_eq!(
        fixes::apply(fixes.path(), "other", "1.0.0", dir.path()).unwrap(),
        fixes::Applied::None
    );
    assert_eq!(
        fixes::apply(fixes.path(), "m", "1.1.0", dir.path()).unwrap(),
        fixes::Applied::OtherVersion("1.0.0".to_owned())
    );
    assert_eq!(
        fixes::apply(fixes.path(), "m", "1.0.0", dir.path()).unwrap(),
        fixes::Applied::Done {
            why: "f gained c".to_owned(),
            manifest: false
        }
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("src/a.rs")).unwrap(),
        "f(a, c, b);\ng(a, c);\n"
    );
    // Applied again: its old texts are gone, so nothing changes.
    assert!(fixes::apply(fixes.path(), "m", "1.0.0", dir.path()).is_err());
    assert_eq!(
        std::fs::read_to_string(dir.path().join("src/a.rs")).unwrap(),
        "f(a, c, b);\ng(a, c);\n"
    );
}

#[test]
fn a_mod_fix_ignores_line_endings() {
    // A Windows checkout gives the fix file `\r\n` inside its multi-line texts.
    let fixes = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/a.rs"), "fn f() {\n    a();\n}\n").unwrap();
    std::fs::write(dir.path().join("src/b.rs"), "fn g() {\r\n    b();\r\n}\r\n").unwrap();
    std::fs::write(
        fixes.path().join("m.toml"),
        "version = \"1.0.0\"\r\nwhy = \"w\"\r\n\
         [[edit]]\r\nfile = \"src/a.rs\"\r\nold = '''\r\n    a();\r\n}'''\r\nnew = '''\r\n    a(1);\r\n}'''\r\n\
         [[edit]]\r\nfile = \"src/b.rs\"\r\nold = '''\r\n    b();\r\n}'''\r\nnew = '''\r\n    b(2);\r\n}'''\r\n",
    )
    .unwrap();
    assert!(matches!(
        fixes::apply(fixes.path(), "m", "1.0.0", dir.path()),
        Ok(fixes::Applied::Done { .. })
    ));
    let a = std::fs::read_to_string(dir.path().join("src/a.rs")).unwrap();
    let b = std::fs::read_to_string(dir.path().join("src/b.rs")).unwrap();
    assert_eq!(a, "fn f() {\n    a(1);\n}\n");
    assert_eq!(b.replace("\r\n", "\n"), "fn g() {\n    b(2);\n}\n");
}

#[test]
fn a_mod_drawing_in_the_shared_mod_image_is_noticed() {
    use crate::mixins::uses_mod_image;
    assert!(uses_mod_image(
        "draw.sprite(horizon_client::hud::MOD_IMAGE_SPRITE, src, dst);"
    ));
    assert!(uses_mod_image("const SLOT: &str = \"horizon/modimage\";"));
    assert!(uses_mod_image("host.mod_image(1024, 1024, &atlas)"));
    assert!(!uses_mod_image("fn image(&self) -> Image { todo!() }"));
}

#[test]
fn a_mod_needing_an_original_jar_is_built_in_only_when_the_console_can_get_it() {
    let base = "id = \"teacher\"\nname = \"Teacher\"\nversion = \"0.1.0\"\napi = \"0.2\"\n\
                side = \"both\"\ncapabilities = [\"registries\"]\nnamespaces = [\"teacher_de\"]\n\
                [native]\ngame = \"26.3\"\n\
                horizon = \"8f83e5c85ae3b9a117f742e8d91170c5c9080a06\"\n\
                mixins = \"e59da9094f0c2fdda6c627fe9eff22dec6a906f0\"\n";
    let manifest = |sha512: &str| {
        let text = format!(
            "{base}[[jar]]\nid = \"teacher_de\"\nversion = \"0.6.2\"\nsha512 = \"{sha512}\"\n"
        );
        horizon_mod_package::manifest::Manifest::parse(&text).unwrap()
    };
    let plain = horizon_mod_package::manifest::Manifest::parse(base).unwrap();
    assert_eq!(refusal(&plain), None);
    assert_eq!(jar_sources(&plain, |_| false), Ok(vec![]));
    // In Sunset's list: no need to ask Modrinth.
    let listed = sunset_launcher::jars::LISTED[0].sha512;
    let from = jar_sources(&manifest(listed), |_| panic!("asked Modrinth")).unwrap();
    assert_eq!(from.len(), 1);
    assert!(
        from[0].ends_with(sunset_launcher::jars::LISTED[0].from),
        "{from:?}"
    );
    // On Modrinth only.
    let other = "ab".repeat(64);
    let from = jar_sources(&manifest(&other), |sha| sha == other).unwrap();
    assert_eq!(from, vec!["`teacher_de` 0.6.2 from Modrinth".to_owned()]);
    // Nowhere: left out, naming the jar.
    let why = jar_sources(&manifest(&other), |_| false).unwrap_err();
    assert!(why.contains("`teacher_de` 0.6.2 jar"), "{why}");
}

#[test]
fn the_fit_memory_comes_back_as_it_was_kept_and_drops_what_the_checkout_lacks() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = root.join("horizon/crates/a/src/lib.rs");
    let cargo = root.join("horizon/crates/a/Cargo.toml");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "fn f() {}").unwrap();
    std::fs::write(&cargo, "[package]").unwrap();
    let widen = vec![
        (file.clone(), "Parked.tridents".to_owned()),
        (root.join("horizon/crates/gone.rs"), "x".to_owned()),
        (file.clone(), "bad\tname".to_owned()),
    ];
    let linked = vec![(
        cargo.clone(),
        "cpal".to_owned(),
        "{ version = \"0.15\" }".to_owned(),
    )];
    let ungate = vec![
        (file.clone(), "hud".to_owned(), Some("Game".to_owned())),
        (file.clone(), "free_fn".to_owned(), None),
        (root.join("horizon/crates/gone.rs"), "y".to_owned(), None),
    ];
    let text = crate::fit_memory(root, &widen, &linked, &ungate);
    assert_eq!(
        text,
        "pub\thorizon/crates/a/src/lib.rs\tParked.tridents\n\
         use\thorizon/crates/a/Cargo.toml\tcpal\t{ version = \"0.15\" }\n\
         test\thorizon/crates/a/src/lib.rs\thud\tGame\n\
         test\thorizon/crates/a/src/lib.rs\tfree_fn\t\n"
    );
    std::fs::remove_file(&cargo).unwrap();
    let (widen, linked, ungate) = crate::read_fit_memory(root, &text);
    let lib = root.join("horizon/crates/a/src/lib.rs");
    assert_eq!(widen, vec![(lib.clone(), "Parked.tridents".to_owned())]);
    assert!(linked.is_empty());
    assert_eq!(
        ungate,
        vec![
            (lib.clone(), "hud".to_owned(), Some("Game".to_owned())),
            (lib, "free_fn".to_owned(), None)
        ]
    );
}

#[test]
fn github_outputs_name_the_built_and_left_out_ids_and_carry_the_summary() {
    let summary = "## Native mods\n\n- compiled in: **a** 1.0\n- compiled in: **b** 2.0\n\
        - left out: **c**: it isn't in Horizon's registry\n";
    let out = github_outputs(&["a", "b"], &["c"], summary);
    assert_eq!(
        out,
        "built=a,b\nleft_out=c\nsummary<<NATIVE_GEN_SUMMARY_END\n## Native mods\n\n\
         - compiled in: **a** 1.0\n- compiled in: **b** 2.0\n\
         - left out: **c**: it isn't in Horizon's registry\nNATIVE_GEN_SUMMARY_END\n"
    );
    assert!(github_outputs(&[], &[], "x\n").starts_with("built=\nleft_out=\n"));
    // A summary holding the end marker gets a longer one.
    let odd = github_outputs(&[], &["d"], "- left out: **d**: NATIVE_GEN_SUMMARY_END\n");
    assert!(odd.ends_with("\nNATIVE_GEN_SUMMARY_END_\n"), "{odd}");
}

#[test]
fn a_request_build_names_the_built_mods_the_list_lacks() {
    let listed = "# Mods every request's build keeps.\naccurate_placement\nbebpm  # #12 build 70\n";
    let text = requested_text(&["accurate_placement", "carryon", "bebpm", "gyro"], listed).unwrap();
    let ids: Vec<_> = text.lines().filter(|l| !l.starts_with('#')).collect();
    assert_eq!(ids, ["carryon", "gyro"]);
    assert!(requested_text(&["bebpm"], listed).is_none());
}
