#![cfg(not(target_arch = "wasm32"))]

use vm_rust::director::static_datum::StaticDatum;
use vm_rust::player::{
    symbols::symbol_table::init_symbol_table,
    testing::{TestHarness, TestPlayer, run_test},
    testing_shared::TestConfig,
};

/// An in-memory movie whose startMovie unconditionally resets launchCount to 2.
/// This guards against accidentally evaluating both commands before startMovie.
fn install_start_handler() {
    use std::rc::Rc;
    use vm_rust::director::{
        chunks::{
            handler::{Bytecode, HandlerDef},
            script::ScriptChunk,
        },
        enums::ScriptType,
        lingo::opcode::OpCode,
    };
    use vm_rust::player::{
        cast_lib::{CastLib, CastLibState, CastMemberRef},
        reserve_player_mut,
        script::Script,
        symbols::symbol::Symbol,
    };
    let start = Symbol::from_str("startMovie");
    let handler = HandlerDef {
        name_id: 0,
        bytecode_array: vec![
            Bytecode::new(OpCode::PushInt8, 2, 0),
            Bytecode::new(OpCode::SetGlobal, 1, 2),
            Bytecode::new(OpCode::Ret, 0, 4),
        ],
        bytecode_index_map: Default::default(),
        argument_name_ids: vec![],
        local_name_ids: vec![],
        global_name_ids: vec![1],
        compiled_ir: Default::default(),
    };
    let script = Script {
        member_ref: CastMemberRef {
            cast_lib: 1,
            cast_member: 1,
        },
        name: "Startup".into(),
        chunk: ScriptChunk {
            script_number: 1,
            literals: vec![],
            handlers: vec![],
            property_name_ids: vec![],
            property_defaults: Default::default(),
        },
        script_type: ScriptType::Movie,
        handlers: [(start, Rc::new(handler))].into_iter().collect(),
        handler_names_raw: vec!["startMovie".into()],
        handler_names: vec![start],
        properties: Default::default(),
    };
    reserve_player_mut(|p| {
        p.movie.cast_manager.casts.push(CastLib {
            number: 1,
            state: CastLibState::Loaded,
            name: "Internal".into(),
            file_name: String::new(),
            is_external: false,
            lctx: None,
            members: Default::default(),
            scripts: [(1, Rc::new(script))].into_iter().collect(),
            name_symbols: vec![start, Symbol::from_str("launchCount")],
            preload_mode: 0,
            capital_x: false,
            dir_version: 0,
            palette_id_offset: 0,
            name_index: Default::default(),
            font_table: Default::default(),
        });
    });
}

#[test]
fn runs_after_the_movie_resets_its_global_and_only_on_first_start() {
    run_test(async {
        let mut player = TestPlayer::new();
        init_symbol_table();
        install_start_handler();
        let cfg = TestConfig::from_toml(
            r#"
            [movie]
            path = "fixture.dcr"
            startup_do = "launchCount = 1"
            startup_do_after = "launchCount = launchCount + 3"
        "#,
        );
        cfg.apply_startup_do();
        player.init_movie().await;
        assert_eq!(
            StaticDatum::from(&player.get_global_ref("launchCount").unwrap()),
            StaticDatum::Int(5)
        );
        player.init_movie().await;
        assert_eq!(
            StaticDatum::from(&player.get_global_ref("launchCount").unwrap()),
            StaticDatum::Int(2)
        );
    });
}

#[test]
fn replacing_or_clearing_a_pending_command_does_not_run_stale_code() {
    use vm_rust::player::commands::{PlayerVMCommand::SetStartupDoAfter, run_player_command};

    run_test(async {
        let mut player = TestPlayer::new();
        init_symbol_table();
        for code in ["stale = 1", "replacement = 7"] {
            run_player_command(SetStartupDoAfter(code.into()))
                .await
                .unwrap();
        }
        player.init_movie().await;
        assert!(player.get_global_ref("stale").is_none());
        assert_eq!(
            StaticDatum::from(&player.get_global_ref("replacement").unwrap()),
            StaticDatum::Int(7)
        );

        for code in ["stale = 1", ""] {
            run_player_command(SetStartupDoAfter(code.into()))
                .await
                .unwrap();
        }
        player.init_movie().await;
        assert!(player.get_global_ref("stale").is_none());
    });
}
