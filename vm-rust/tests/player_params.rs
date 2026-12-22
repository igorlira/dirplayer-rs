//! Player-object calls should use the same parameters as the global functions.
#![cfg(not(target_arch = "wasm32"))]

use vm_rust::{
    director::lingo::datum::Datum,
    player::{
        ScriptErrorCode,
        handlers::{datum_handlers::player::PlayerDatumHandlers, movie::MovieHandlers},
        reserve_player_mut, reserve_player_ref,
        symbols::{symbol::Symbol, symbol_table::init_symbol_table},
        testing::{TestPlayer, run_test},
    },
};

fn setup() -> TestPlayer {
    init_symbol_table();
    let player = TestPlayer::new();
    reserve_player_mut(|p| {
        p.external_params.insert("Mode".into(), "Demo".into());
        p.external_params.insert("1".into(), "Numeric key".into());
    });
    player
}

fn call(method: &str, arg: Option<Datum>) -> Datum {
    let args = reserve_player_mut(|p| arg.into_iter().map(|a| p.alloc_datum(a)).collect());
    let result = PlayerDatumHandlers::call(Symbol::from_str(method), &args).unwrap();
    reserve_player_ref(|p| p.get_datum(&result).clone())
}

#[test]
fn player_methods_read_parameters_by_name() {
    run_test(async {
        let _player = setup();
        assert!(matches!(call("externalParamCount", None), Datum::Int(2)));
        let key = || Some(Datum::String("mode".into()));
        assert!(matches!(call("externalParamName", key()), Datum::String(s) if s == "mode"));
        assert!(matches!(call("externalParamValue", key()), Datum::String(s) if s == "Demo"));
        for method in ["externalParamName", "externalParamValue"] {
            assert!(matches!(
                call(method, Some(Datum::String("missing".into()))),
                Datum::Void
            ));
        }
    });
}

#[test]
fn one_based_indices_are_distinct_from_numeric_string_keys() {
    run_test(async {
        let _player = setup();
        assert!(
            matches!(call("externalParamName", Some(Datum::Int(1))), Datum::String(s) if s == "Mode")
        );
        assert!(
            matches!(call("externalParamValue", Some(Datum::Int(1))), Datum::String(s) if s == "Demo")
        );
        assert!(
            matches!(call("externalParamValue", Some(Datum::String("1".into()))), Datum::String(s) if s == "Numeric key")
        );
        for index in [-1, 0, 3] {
            for method in ["externalParamName", "externalParamValue"] {
                assert!(matches!(call(method, Some(Datum::Int(index))), Datum::Void));
            }
        }
    });
}

#[test]
fn missing_selector_returns_a_script_error() {
    run_test(async {
        let _player = setup();
        for method in ["externalParamName", "externalParamValue"] {
            let err = PlayerDatumHandlers::call(Symbol::from_str(method), &vec![]).unwrap_err();
            assert_eq!(err.code, ScriptErrorCode::Generic);
        }
    });
}

#[test]
fn global_lookup_preserves_insertion_order_too() {
    run_test(async {
        let _player = setup();
        let index = reserve_player_mut(|p| p.alloc_datum(Datum::Int(2)));
        let name = MovieHandlers::external_param_name(&vec![index.clone()]).unwrap();
        let value = MovieHandlers::external_param_value(&vec![index]).unwrap();
        reserve_player_ref(|p| {
            assert!(matches!(p.get_datum(&name), Datum::String(s) if s == "1"));
            assert!(matches!(p.get_datum(&value), Datum::String(s) if s == "Numeric key"));
        });
    });
}
