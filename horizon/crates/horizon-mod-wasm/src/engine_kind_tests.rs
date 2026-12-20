//! The Xbox engine choice and the Pulley settings it applies.
use super::{EngineKind, engine_config, use_pulley, uwp_engine_kind};
use wasmtime::{Engine, Instance, Module, Store, Trap};

#[test]
fn uwp_runs_pulley_unless_the_mod_settings_or_environment_ask_for_native() {
    assert_eq!(uwp_engine_kind(None, None), EngineKind::Pulley);
    assert_eq!(
        uwp_engine_kind(Some("mod.jade:true\nwasm.memory_cap_mib:512\n"), None),
        EngineKind::Pulley
    );
    assert_eq!(
        uwp_engine_kind(Some("mod.jade:true\nwasm.engine:native\n"), None),
        EngineKind::Native
    );
    assert_eq!(
        uwp_engine_kind(Some("wasm.engine:native\nwasm.engine:pulley\n"), None),
        EngineKind::Pulley
    );
    assert_eq!(uwp_engine_kind(None, Some("native")), EngineKind::Native);
    assert_eq!(
        uwp_engine_kind(Some("wasm.engine:pulley\n"), Some("native")),
        EngineKind::Native
    );
    assert_eq!(uwp_engine_kind(None, Some("fast")), EngineKind::Pulley);
}

#[test]
fn the_pulley_engine_runs_mod_code_and_catches_a_bad_memory_access_without_signals() {
    let mut config = engine_config();
    use_pulley(&mut config);
    let engine = Engine::new(&config).expect("the Xbox engine settings are valid");
    assert!(engine.is_pulley());
    let wasm = wat::parse_str(
        r#"(module
             (memory 1)
             (func (export "add") (param i32 i32) (result i32)
               (i32.add (local.get 0) (local.get 1)))
             (func (export "past_end") (result i32)
               (i32.load (i32.const 65536))))"#,
    )
    .unwrap();
    let module =
        Module::new(&engine, wasm).expect("Cranelift compiles the module to Pulley bytecode");
    let mut store = Store::new(&engine, ());
    store.set_epoch_deadline(1_000_000);
    let instance = Instance::new(&mut store, &module, &[]).unwrap();
    let add = instance
        .get_typed_func::<(i32, i32), i32>(&mut store, "add")
        .unwrap();
    assert_eq!(add.call(&mut store, (40, 2)).unwrap(), 42);
    let past_end = instance
        .get_typed_func::<(), i32>(&mut store, "past_end")
        .unwrap();
    let error = past_end.call(&mut store, ()).unwrap_err();
    assert_eq!(error.downcast_ref::<Trap>(), Some(&Trap::MemoryOutOfBounds));
}
