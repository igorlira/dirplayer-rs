#[cfg(all(test, not(target_arch = "wasm32")))]
mod return_command_tests {
    use vm_rust::director::lingo::datum::Datum;
    use vm_rust::player::{
        eval::eval_lingo_command,
        reserve_player_mut,
        symbols::{builtin::BuiltInSymbol, symbol::Symbol},
    };
    use vm_rust::player::{
        handlers::manager::BuiltInHandlerManager,
        symbols::symbol_table::init_symbol_table,
        testing::{TestPlayer, run_test},
    };

    #[test]
    fn return_exits_only_the_current_do_and_sets_the_result() {
        init_symbol_table();
        run_test(async {
            let _player = TestPlayer::new();
            let code = reserve_player_mut(|p| {
                p.alloc_datum(Datum::String("return 42\nneverExecuted = 99".into()))
            });
            let result = BuiltInHandlerManager::call_async_handler(
                Symbol::builtin(BuiltInSymbol::Do),
                &vec![code],
            )
            .await
            .unwrap();
            reserve_player_mut(|p| {
                assert_eq!(p.get_datum(&result).int_value().unwrap(), 42);
                assert_eq!(p.get_datum(&p.last_handler_result).int_value().unwrap(), 42);
                assert!(!p.globals.contains_key(&Symbol::from_str("neverExecuted")));
            });
            let result = eval_lingo_command("return".into()).await.unwrap();
            reserve_player_mut(|p| {
                assert!(matches!(p.get_datum(&result), Datum::Void));
                assert!(matches!(p.get_datum(&p.last_handler_result), Datum::Void));
            });
        });
    }

    #[test]
    fn inline_conditional_return_stops_following_statements() {
        init_symbol_table();
        run_test(async {
            let _player = TestPlayer::new();
            let result = eval_lingo_command(
                "if FALSE then return 7\nreturnValue = 9\nif TRUE then return returnValue + 2\nreturn 99".into(),
            ).await.unwrap();
            reserve_player_mut(|p| assert_eq!(p.get_datum(&result).int_value().unwrap(), 11));
        });
    }

    #[test]
    fn return_keeps_expression_constants_and_identifiers_distinct() {
        init_symbol_table();
        run_test(async {
            let _player = TestPlayer::new();
            let result = eval_lingo_command("return RETURN & \"text\"".into())
                .await
                .unwrap();
            reserve_player_mut(|p| {
                assert_eq!(p.get_datum(&result).string_value().unwrap(), "\r\ntext")
            });
            let result = eval_lingo_command("return swimHub".into()).await.unwrap();
            reserve_player_mut(|p| {
                assert!(
                    p.get_datum(&result)
                        .string_value()
                        .unwrap()
                        .contains("Import Xtra")
                )
            });
        });
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod media_tests {
    use vm_rust::{
        director::lingo::datum::Datum,
        player::{
            cast_lib::{CastLib, CastLibState, cast_member_ref},
            handlers::datum_handlers::cast_member_ref::CastMemberRefHandlers as Members,
            reserve_player_mut, reserve_player_ref,
            symbols::{builtin::BuiltInSymbol, symbol::Symbol, symbol_table::init_symbol_table},
            testing::{TestPlayer, run_test},
            xtra::manager::{
                call_xtra_instance_handler, create_xtra_instance, is_xtra_registered,
                try_call_xtra_static_handler,
            },
        },
    };
    fn empty_cast(number: u32) -> CastLib {
        CastLib {
            number,
            state: CastLibState::Loaded,
            name: String::new(),
            file_name: String::new(),
            is_external: false,
            lctx: None,
            members: Default::default(),
            scripts: Default::default(),
            name_symbols: vec![],
            preload_mode: 0,
            capital_x: false,
            dir_version: 0,
            palette_id_offset: 0,
            name_index: Default::default(),
            font_table: Default::default(),
        }
    }
    fn setup() -> TestPlayer {
        init_symbol_table();
        let player = TestPlayer::new();
        reserve_player_mut(|p| {
            p.movie.file_name = "first.dcr".into();
            p.movie.cast_manager.casts = vec![empty_cast(1)];
            for (slot, kind) in [(1, "field"), (2, "text"), (3, "bitmap")] {
                p.movie
                    .cast_manager
                    .get_cast_mut(1)
                    .create_member_at(slot, kind, &mut p.bitmap_manager)
                    .unwrap();
            }
        });
        player
    }
    fn run(xtra: &str, op: &str, values: Vec<Datum>) -> Datum {
        let args = reserve_player_mut(|p| values.into_iter().map(|v| p.alloc_datum(v)).collect());
        let result = if xtra.is_empty() {
            try_call_xtra_static_handler(op, &args).expect("static handler")
        } else {
            let id = create_xtra_instance(xtra, &vec![]).unwrap();
            call_xtra_instance_handler(xtra, id, op, &args)
        }
        .unwrap();
        reserve_player_ref(|p| p.get_datum(&result).clone())
    }
    fn string(s: &str) -> Datum {
        Datum::String(s.into())
    }
    fn member(slot: i32) -> Datum {
        Datum::CastMember(cast_member_ref(1, slot))
    }
    fn text(slot: i32) -> String {
        reserve_player_mut(|p| {
            Members::get_prop(
                p,
                &cast_member_ref(1, slot),
                Symbol::builtin(BuiltInSymbol::Text),
            )
            .unwrap()
            .string_value()
            .unwrap()
        })
    }
    fn set_text(slot: i32, s: &str) {
        Members::set_prop(
            &cast_member_ref(1, slot),
            Symbol::builtin(BuiltInSymbol::Text),
            string(s),
        )
        .unwrap();
    }
    fn folder() -> Datum {
        run("", "swimUniqueFolderPath", vec![string("key")])
    }
    fn export(slot: i32, name: &str) -> i32 {
        run(
            "swexport",
            "swExExportMedia",
            vec![member(slot), folder(), string(name), string("")],
        )
        .int_value()
        .unwrap()
    }
    fn import(slot: i32, name: &str) -> i32 {
        run(
            "SWImport",
            "swimImportMedia",
            vec![folder(), string(name), member(slot), string("")],
        )
        .int_value()
        .unwrap()
    }

    #[test]
    fn both_xtras_round_trip_using_real_field_and_text_members() {
        run_test(async {
            let _p = setup();
            assert!(is_xtra_registered("sWiMpOrT"));
            assert!(is_xtra_registered("SWEXPORT"));
            let original = "Alpha\rbeta\r\ncafé";
            set_text(1, original);
            assert_eq!(export(1, "Mixed.txt"), 0);
            assert_eq!(import(2, "mixed.TXT"), 0);
            assert_eq!(text(2), original);
            assert!(
                matches!(run("","swimGetContents",vec![folder()]), Datum::List(_,items,_) if items.len()==1)
            );
            assert_eq!(
                run(
                    "",
                    "swimDeleteContents",
                    vec![folder(), string("MIXED.txt")]
                )
                .int_value()
                .unwrap(),
                0
            );
            set_text(1, "keep");
            assert_eq!(import(1, "mixed.txt"), -1);
            assert_eq!(text(1), "keep");
        });
    }

    #[test]
    fn missing_arguments_unsupported_members_and_other_movies_cannot_clobber_text() {
        run_test(async {
            let _p = setup();
            set_text(1, "keep");
            assert_eq!(export(1, "x"), 0);
            assert_eq!(export(3, "x"), -1);
            assert_eq!(export(1, "../x"), -1);
            assert_eq!(import(3, "x"), -1);
            assert_eq!(
                run("SWImport", "swimImportMedia", vec![])
                    .int_value()
                    .unwrap(),
                -1
            );
            reserve_player_mut(|p| p.movie.file_name = "other.dcr".into());
            assert_eq!(import(1, "x"), -1);
            assert_eq!(text(1), "keep");
            reserve_player_mut(|p| p.movie.file_name = "first.dcr".into());
            assert_eq!(import(2, "x"), 0);
            assert_eq!(text(2), "keep");
        });
    }
}
