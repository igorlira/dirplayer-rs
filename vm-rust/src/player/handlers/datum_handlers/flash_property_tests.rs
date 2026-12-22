//! Tests the real WASM bridge and VM dispatch against a small JS object fixture.
//! This isolates Director-side transport; it does not emulate a Flash runtime.
use super::property_value_tests::flash_sprite;
use super::*;
use crate::player::{
    DirPlayer,
    allocator::ScriptInstanceAllocatorTrait,
    cast_lib::CastMemberRef,
    handlers::types::TypeUtils,
    score::{sprite_get_prop, sprite_set_prop},
    script::ScriptInstance,
    symbols::symbol_table::init_symbol_table,
};
use wasm_bindgen_test::*;

#[wasm_bindgen(inline_js = "
let root;
import {registerVmCallbacks} from 'dirplayer-js-api';
let audioContext;
export function installFlashPropertyFixture() {
  registerVmCallbacks({onFrameChanged() {}, onScopeListChanged() {}, onScriptErrorCleared() {}, onGlobalListChanged() {}});
  // DirPlayer constructs its sound manager even when the fixture plays no audio.
  globalThis.getAudioContext = () => audioContext ||= new AudioContext();
  root = {points: 0, score: 0, cars: [11, 22], names: {Name: 'upper', name: 'lower'}};
  globalThis.dirplayer_ruffleGetVariable = (sprite, path) => {
    if (sprite !== 1) throw new Error('wrong sprite');
    return path.split('.').slice(1).reduce((obj, key) => obj[key], root);
  };
  globalThis.dirplayer_ruffleSetVariable = (sprite, path, value) => {
    if (sprite !== 1) throw new Error('wrong sprite');
    if (path.endsWith('.rejected')) return false;
    const keys = path.split('.').slice(1);
    const last = keys.pop();
    keys.reduce((obj, key) => obj[key], root)[last] = value;
    return true;
  };
}
export function fixtureValue(key) {return root[key];}
export function awardFixtureScore() {root.points += root.score; return root.points;}
")]
extern "C" {
    #[wasm_bindgen(js_name = installFlashPropertyFixture)]
    fn install_fixture();
    #[wasm_bindgen(js_name = fixtureValue)]
    fn fixture_value(key: &str) -> JsValue;
    #[wasm_bindgen(js_name = awardFixtureScore)]
    fn award_score() -> JsValue;
}

fn setup() {
    init_symbol_table();
    install_fixture();
    crate::install_browser_test_player();
}

fn object(player: &mut DirPlayer, path: &str) -> DatumRef {
    player.alloc_datum(Datum::FlashObjectRef(
        FlashObjectRef::from_path_with_sprite(path, 1, 1, 1),
    ))
}

#[wasm_bindgen_test]
fn numeric_assignments_cross_wasm_as_numbers_while_strings_stay_strings() {
    setup();
    let root = reserve_player_mut(|p| object(p, "_level0"));
    for (score, expected) in [(359, 359.0), (315, 674.0)] {
        FlashObjectDatumHandlers::set_prop(&root, Symbol::from_str("score"), &Datum::Int(score))
            .unwrap();
        assert_eq!(award_score().as_f64(), Some(expected));
    }
    FlashObjectDatumHandlers::set_prop(&root, Symbol::from_str("score"), &Datum::Float(-1.25))
        .unwrap();
    assert_eq!(award_score().as_f64(), Some(672.75));
    FlashObjectDatumHandlers::set_prop(
        &root,
        Symbol::from_str("score"),
        &Datum::String("00359".into()),
    )
    .unwrap();
    assert_eq!(fixture_value("score").as_string().as_deref(), Some("00359"));
    FlashObjectDatumHandlers::set_prop(&root, Symbol::from_str("score"), &Datum::Void).unwrap();
    assert_eq!(fixture_value("score").as_string().as_deref(), Some("null"));
}

#[wasm_bindgen_test]
fn flash_subscripts_are_zero_based_and_preserve_literal_key_case() {
    setup();
    reserve_player_mut(|p| {
        let cars = object(p, "_level0.cars");
        for (index, expected) in [(0, 11), (1, 22)] {
            let index = p.alloc_datum(Datum::Int(index));
            let result = TypeUtils::get_sub_prop(&cars, &index, p).unwrap();
            assert_eq!(p.get_datum(&result).int_value().unwrap(), expected);
        }
        let zero = p.alloc_datum(Datum::Int(0));
        let value = p.alloc_datum(Datum::Int(99));
        TypeUtils::set_sub_prop(&cars, &zero, &value, p).unwrap();
        let result = TypeUtils::get_sub_prop(&cars, &zero, p).unwrap();
        assert_eq!(p.get_datum(&result).int_value().unwrap(), 99);
        let names = object(p, "_level0.names");
        for (key, expected) in [("Name", "upper"), ("name", "lower")] {
            let key = p.alloc_datum(Datum::String(key.into()));
            let result = TypeUtils::get_sub_prop(&names, &key, p).unwrap();
            assert_eq!(p.get_datum(&result).string_value().unwrap(), expected);
            TypeUtils::set_sub_prop(&names, &key, &value, p).unwrap();
            let result = TypeUtils::get_sub_prop(&names, &key, p).unwrap();
            assert_eq!(p.get_datum(&result).int_value().unwrap(), 99);
        }
        let invalid = p.alloc_datum(Datum::String("foo.bar".into()));
        assert!(TypeUtils::get_sub_prop(&names, &invalid, p).is_err());
        // Ordinary Lingo lists retain their existing one-based indexing.
        let list = p.alloc_datum(Datum::List(
            crate::director::lingo::datum::DatumType::List,
            vec![value].into(),
            false,
        ));
        assert!(TypeUtils::get_sub_prop(&list, &zero, p).is_err());
    });
}

#[wasm_bindgen_test]
fn unknown_flash_sprite_properties_reach_the_root_but_declared_behavior_properties_win() {
    setup();
    flash_sprite();
    let score = Symbol::from_str("score");
    sprite_set_prop(1, score, Datum::Int(359)).unwrap();
    assert_eq!(fixture_value("score").as_f64(), Some(359.0));
    reserve_player_mut(|p| {
        assert_eq!(
            sprite_get_prop(p, 1, score).unwrap().int_value().unwrap(),
            359
        );
        let initial = p.alloc_datum(Datum::Int(7));
        let behavior = p.allocator.alloc_script_instance(ScriptInstance {
            instance_id: 1,
            script: CastMemberRef {
                cast_lib: 1,
                cast_member: 2,
            },
            ancestor: None,
            properties: [(score, initial)].into_iter().collect(),
            begin_sprite_called: false,
        });
        p.movie
            .score
            .get_sprite_mut(1)
            .script_instance_list
            .push(behavior);
    });
    sprite_set_prop(1, score, Datum::Int(123)).unwrap();
    assert_eq!(fixture_value("score").as_f64(), Some(359.0));
    reserve_player_mut(|p| {
        assert_eq!(
            sprite_get_prop(p, 1, score).unwrap().int_value().unwrap(),
            123
        )
    });
}

#[wasm_bindgen_test]
async fn text_evaluator_reads_and_writes_flash_array_indices() {
    use crate::player::eval::{eval_lingo_command, eval_lingo_expr_runtime};
    setup();
    reserve_player_mut(|p| {
        let cars = object(p, "_level0.cars");
        p.globals.insert(Symbol::from_str("cars"), cars);
    });
    let result = eval_lingo_expr_runtime("cars[0]".into()).await.unwrap();
    reserve_player_mut(|p| assert_eq!(p.get_datum(&result).int_value().unwrap(), 11));
    eval_lingo_command("cars[0] = 99".into()).await.unwrap();
    let result = eval_lingo_expr_runtime("cars[0]".into()).await.unwrap();
    reserve_player_mut(|p| assert_eq!(p.get_datum(&result).int_value().unwrap(), 99));
}

#[wasm_bindgen_test]
fn explicitly_rejected_property_write_is_reported() {
    setup();
    flash_sprite();
    let error = sprite_set_prop(1, Symbol::from_str("rejected"), Datum::Int(12)).unwrap_err();
    assert!(error.message.contains("rejected"));
    assert!(fixture_value("rejected").is_undefined());
}

#[wasm_bindgen_test]
fn runtime_attached_behavior_takes_priority_on_reads_and_writes() {
    use crate::director::lingo::datum::DatumType;
    setup();
    flash_sprite();
    let score = Symbol::from_str("score");
    reserve_player_mut(|p| {
        let initial = p.alloc_datum(Datum::Int(7));
        let behavior = p.allocator.alloc_script_instance(ScriptInstance {
            instance_id: 1,
            script: CastMemberRef {
                cast_lib: 1,
                cast_member: 2,
            },
            ancestor: None,
            properties: [(score, initial)].into_iter().collect(),
            begin_sprite_called: false,
        });
        let item = p.alloc_datum(Datum::ScriptInstanceRef(behavior));
        let list = p.alloc_datum(Datum::List(DatumType::List, [item].into(), false));
        p.cache_script_instance_list(1, list.clone(), vec![]);
        p.note_script_instance_list_mutation(&list);
        assert!(
            p.movie
                .score
                .get_sprite(1)
                .unwrap()
                .script_instance_list
                .is_empty()
        );
        assert_eq!(
            sprite_get_prop(p, 1, score).unwrap().int_value().unwrap(),
            7
        );
    });
    sprite_set_prop(1, score, Datum::Int(99)).unwrap();
    assert_eq!(fixture_value("score").as_f64(), Some(0.0));
    reserve_player_mut(|p| {
        assert_eq!(
            sprite_get_prop(p, 1, score).unwrap().int_value().unwrap(),
            99
        )
    });
}

#[wasm_bindgen_test]
fn replacing_browser_fixture_discards_cached_refs_before_the_next_movie() {
    setup();
    reserve_player_mut(|p| {
        let cached = p.alloc_datum(Datum::String("previous movie".into()));
        p.last_sprite_prop_ref = Some(cached);
    });
    setup();
    reserve_player_mut(|p| {
        assert!(p.last_sprite_prop_ref.is_none());
        let value = p.alloc_datum(Datum::String("new movie".into()));
        assert_eq!(p.get_datum(&value).string_value().unwrap(), "new movie");
    });
}
