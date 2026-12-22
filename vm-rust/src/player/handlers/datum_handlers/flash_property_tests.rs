//! Tests the real WASM bridge and VM dispatch against a small JS object fixture.
//! This isolates Director-side transport; it does not emulate a Flash runtime.
use super::*;
use crate::player::{
    DirPlayer, PLAYER_OPT,
    allocator::ScriptInstanceAllocatorTrait,
    cast_lib::CastMemberRef,
    cast_lib::{CastLib, CastLibState},
    cast_member::{CastMember, CastMemberType, FlashMember},
    handlers::types::TypeUtils,
    score::{SpriteChannel, sprite_get_prop, sprite_set_prop},
    script::ScriptInstance,
    symbols::symbol_table::init_symbol_table,
};
use wasm_bindgen_test::*;
wasm_bindgen_test_configure!(run_in_browser);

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
    let (tx, _) = async_std::channel::unbounded();
    unsafe {
        PLAYER_OPT = Some(DirPlayer::new(tx));
    }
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

fn flash_sprite() {
    reserve_player_mut(|p| {
        let mut cast = CastLib {
            name: String::new(),
            file_name: String::new(),
            number: 1,
            is_external: false,
            state: CastLibState::Loaded,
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
        };
        cast.insert_member(
            1,
            CastMember::new(
                1,
                CastMemberType::Flash(FlashMember {
                    data: vec![],
                    reg_point: (0, 0),
                    flash_info: None,
                }),
            ),
        );
        p.movie.cast_manager.casts.push(cast);
        p.movie.score.channels = vec![SpriteChannel::new(0), SpriteChannel::new(1)];
        p.movie.score.get_sprite_mut(1).member = Some(CastMemberRef {
            cast_lib: 1,
            cast_member: 1,
        });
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
