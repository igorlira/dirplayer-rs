use std::collections::VecDeque;

use crate::{
    director::lingo::datum::{Datum, FlashObjectRef},
    player::{
        DatumRef, DirPlayer, ScriptError, handlers::datum_handlers::date::DateObject, reserve_player_mut, symbols::{builtin::BuiltInSymbol, symbol::Symbol}
    }
};
use wasm_bindgen::prelude::*;
use log::warn;

// JS bridge names use the `dirplayer_` prefix so this fork's globals don't
// collide with stock Ruffle if both are loaded on the same page (e.g. via a
// browser extension). Matching JS-side definitions live in
// src/services/flashPlayerManager.ts::initFlashBridge.
#[wasm_bindgen]
extern "C" {
    // Per-sprite Flash bridge — see datum_handlers/sprite.rs for the full
    // signature comment. FlashObjectRef-driven calls go through these
    // externs after resolving the host sprite from the FlashObjectRef.
    #[wasm_bindgen(js_name = "dirplayer_ruffleGetVariable", catch)]
    fn ruffle_get_variable_global(sprite_num: i32, path: &str) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_name = "dirplayer_ruffleSetVariable", catch)]
    fn ruffle_set_variable_global(sprite_num: i32, path: &str, value: &JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_name = "dirplayer_ruffleCallFunction", catch)]
    fn ruffle_call_function_global(sprite_num: i32, path: &str, args_xml: &str) -> Result<JsValue, JsValue>;

    /// Forward a Director sprite mouse event into a Flash sprite's Ruffle
    /// instance. Called from the mouseDown/mouseUp command handlers. The
    /// SWF's own AS1 button handlers don't otherwise fire because Ruffle's
    /// canvas is hidden offscreen and never receives real browser clicks.
    /// `event_type` is "down", "up", or "move"; coordinates are sprite-local
    /// (origin at the sprite's top-left in Director stage coords).
    #[wasm_bindgen(js_name = "dirplayer_ruffleDispatchMouse", catch)]
    pub fn ruffle_dispatch_mouse_event_global(
        sprite_num: i32,
        event_type: &str,
        local_x: i32,
        local_y: i32,
        // Sprite display size, so JS can rebase sprite-local coords into the SWF's
        // internal (native) coordinate space — the sprite often shows the SWF scaled
        // (e.g. a 626x468 SWF displayed in a 600x320 sprite).
        sprite_w: i32,
        sprite_h: i32,
    ) -> Result<JsValue, JsValue>;
}

/// Find the sprite number that currently displays the given Flash cast
/// member. With per-sprite Ruffle instances we need a sprite-num key for
/// the JS bridge; FlashObjectRef only carries cast_lib/cast_member, so we
/// scan the score for the first sprite that references this member.
/// Most movies have at most one sprite per Flash member; storyscramble's
/// 3-tile case shares a member but those tiles don't use FlashObjectRef
/// (they only set frame), so this lookup is fine for the existing surface.
/// Resolve the Director sprite that backs a Flash object handle. A handle
/// taken from `getVariable(sprite(N), path, 0)` carries its origin sprite (see
/// FlashObjectRef::instance_id) and dispatches straight to it; older handles
/// only know their cast member and fall back to scanning the score. Preferring
/// the bound sprite keeps `gDemoFlash.play()` working even when the member
/// wasn't resolvable at the time the handle was captured.
pub fn resolve_flash_sprite(flash_ref: &FlashObjectRef) -> Option<i32> {
    if let Some(sn) = flash_ref.bound_sprite() {
        return Some(sn);
    }
    find_sprite_for_flash_member(flash_ref.cast_lib, flash_ref.cast_member)
}

#[cfg(target_arch = "wasm32")]
fn resolve_flash_sprite_in_player(player: &DirPlayer, flash_ref: &FlashObjectRef) -> Option<i32> {
    flash_ref.bound_sprite().or_else(|| {
        player.movie.score.channels.iter().find_map(|channel| {
            let member = channel.sprite.member.as_ref()?;
            (member.cast_lib == flash_ref.cast_lib && member.cast_member == flash_ref.cast_member)
                .then_some(channel.number as i32)
        })
    })
}

pub fn find_sprite_for_flash_member(cast_lib: i32, cast_member: i32) -> Option<i32> {
    crate::player::reserve_player_ref(|player| {
        for channel in &player.movie.score.channels {
            if let Some(member_ref) = &channel.sprite.member {
                if member_ref.cast_lib == cast_lib && member_ref.cast_member == cast_member {
                    return Some(channel.number as i32);
                }
            }
        }
        None
    })
}

// Global counter for dynamic Flash objects.
thread_local! {
    pub static FLASH_OBJECT_COUNTER: std::cell::Cell<i32> = std::cell::Cell::new(0);
}

pub struct FlashObjectDatumHandlers {}

impl FlashObjectDatumHandlers {
    pub fn get_prop(obj_ref: &DatumRef, prop_name: &str) -> Result<DatumRef, ScriptError> {
        reserve_player_mut(|player| Self::get_prop_with_player(player, obj_ref, prop_name))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn get_prop_with_player(_: &mut DirPlayer, _: &DatumRef, _: &str) -> Result<DatumRef, ScriptError> {
        Err(ScriptError::new("Flash properties require the browser Ruffle runtime".into()))
    }

    #[cfg(target_arch = "wasm32")]
    pub fn get_prop_with_player(
        player: &mut DirPlayer,
        obj_ref: &DatumRef,
        prop_name: &str,
    ) -> Result<DatumRef, ScriptError> {
        let obj_datum = player.get_datum(obj_ref).clone();

        if let Datum::FlashObjectRef(flash_ref) = obj_datum {
            let full_path = format!("{}.{}", flash_ref.path, prop_name);
            let sprite_num = match resolve_flash_sprite_in_player(player, &flash_ref) {
                Some(n) => n,
                None => return Ok(player.alloc_datum(Datum::Void)),
            };

            match ruffle_get_variable_global(sprite_num, &full_path) {
                Ok(result) => {
                    if result.is_null() || result.is_undefined() {
                        Ok(player.alloc_datum(Datum::Void))
                    } else if let Some(s) = result.as_string() {
                        Ok(player.alloc_datum(Datum::String(s)))
                    } else if let Some(n) = result.as_f64() {
                        if n.fract() == 0.0 && n >= i32::MIN as f64 && n <= i32::MAX as f64 {
                            Ok(player.alloc_datum(Datum::Int(n as i32)))
                        } else {
                            Ok(player.alloc_datum(Datum::Float(n)))
                        }
                    } else if let Some(b) = result.as_bool() {
                        Ok(player.alloc_datum(Datum::Int(if b { 1 } else { 0 })))
                    } else {
                        // Carry the sprite binding onto the derived handle so
                        // chained access (gDemoFlash.foo.bar) stays bound to
                        // the same sprite.
                        let new_flash_ref = FlashObjectRef::from_path_with_sprite(&full_path, flash_ref.cast_lib, flash_ref.cast_member, flash_ref.instance_id as i32);
                        Ok(player.alloc_datum(Datum::FlashObjectRef(new_flash_ref)))
                    }
                }
                Err(_) => {
                    let new_flash_ref = FlashObjectRef::from_path_with_member(&full_path, flash_ref.cast_lib, flash_ref.cast_member);
                    Ok(player.alloc_datum(Datum::FlashObjectRef(new_flash_ref)))
                }
            }
        } else {
            Err(ScriptError::new("Expected FlashObjectRef, got different datum type".to_string()))
        }
    }

    pub fn call(
        datum: &DatumRef,
        handler_name: Symbol,
        args: &Vec<DatumRef>,
    ) -> Result<DatumRef, ScriptError> {
        reserve_player_mut(|player| {
            let flash_ref = {
                let datum_value = player.get_datum(datum);
                if let Some(flash_ref) = datum_value.as_flash_object() {
                    flash_ref.clone()
                } else {
                    return Err(ScriptError::new("Not a Flash object".to_string()));
                }
            };

            // dirplayer LocalConnection: intercept connect()/close() on a
            // Director-created LocalConnection. The synthetic
            // `__dpObj_LocalConnection_*` ref has no real AS object, so a Ruffle
            // call would just return null. Instead register the connection name
            // → this LC's path, so the Ruffle fork's forwarded AS
            // `LocalConnection.send(name, method, ...)` (local_connection_send)
            // can route to the setCallback handler bound to this LC.
            if flash_ref.path.contains("__dpObj_LocalConnection") {
                if handler_name == "connect" {
                    let name = args
                        .get(0)
                        .map(|a| player.get_datum(a).string_value().unwrap_or_default())
                        .unwrap_or_default();
                    if !name.is_empty() {
                        player
                            .flash_lc_connections
                            .insert(name, flash_ref.path.clone());
                    }
                    // AS LocalConnection.connect() returns true on success.
                    return Ok(player.alloc_datum(Datum::Int(1)));
                }
                if handler_name == "close" {
                    player
                        .flash_lc_connections
                        .retain(|_, v| v != &flash_ref.path);
                    return Ok(player.alloc_datum(Datum::Void));
                }
            }

            let method_path = format!("{}.{}", flash_ref.path, handler_name);

            // Convert Lingo arguments to a JSON array string for the bridge
            let mut js_args_parts = Vec::new();
            for arg_ref in args {
                let js_str = convert_lingo_datum_to_json_ref(player, arg_ref);
                js_args_parts.push(js_str);
            }
            let args_str = format!("[{}]", js_args_parts.join(","));

            let sprite_num = match resolve_flash_sprite(&flash_ref) {
                Some(n) => n,
                None => return Ok(player.alloc_datum(Datum::Void)),
            };
            match ruffle_call_function_global(sprite_num, &method_path, &args_str) {
                Ok(result) => {
                    // Special handling for getGatewayConnection
                    if handler_name == BuiltInSymbol::GetGatewayConnection {
                        let gateway_ref = FlashObjectRef::from_path_with_member("_level0.oGatewayConnection", flash_ref.cast_lib, flash_ref.cast_member);
                        return Ok(player.alloc_datum(Datum::FlashObjectRef(gateway_ref)));
                    }

                    convert_js_result_to_lingo_datum(player, result, &flash_ref.path, flash_ref.cast_lib, flash_ref.cast_member)
                }
                Err(e) => {
                    warn!(
                        "FlashObject.call WASM ERROR {}: {:?}", method_path, e
                    );
                    Ok(player.alloc_datum(Datum::Void))
                }
            }
        })
    }

    pub fn set_prop(
        datum: &DatumRef,
        prop_name: Symbol,
        value: &Datum,
    ) -> Result<(), ScriptError> {
        reserve_player_mut(|player| Self::set_prop_with_player(player, datum, prop_name.as_str(), value))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_prop_with_player(_: &mut DirPlayer, _: &DatumRef, _: &str, _: &Datum) -> Result<(), ScriptError> {
        Err(ScriptError::new("Flash properties require the browser Ruffle runtime".into()))
    }

    #[cfg(target_arch = "wasm32")]
    pub fn set_prop_with_player(
        player: &mut DirPlayer,
        datum: &DatumRef,
        prop_name: &str,
        value: &Datum,
    ) -> Result<(), ScriptError> {
        let flash_ref = {
            let datum_value = player.get_datum(datum);
            if let Some(flash_ref) = datum_value.as_flash_object() {
                flash_ref.clone()
            } else {
                return Err(ScriptError::new("Not a Flash object".to_string()));
            }
        };

        let prop_path = format!("{}.{}", flash_ref.path, prop_name);
        let value = FlashPropertyValue::from_datum(value)?.to_js();

        let sprite_num = match resolve_flash_sprite_in_player(player, &flash_ref) {
            Some(n) => n,
            None => return Err(ScriptError::new(format!("No sprite for Flash member {}:{}", flash_ref.cast_lib, flash_ref.cast_member))),
        };
        match ruffle_set_variable_global(sprite_num, &prop_path, &value) {
            Ok(result) if result.as_bool() == Some(false) => {
                Err(ScriptError::new(format!("Flash rejected property write to {}", prop_path)))
            }
            Ok(_) => Ok(()),
            Err(e) => {
                warn!("Failed to set Flash property {}: {:?}", prop_path, e);
                Err(ScriptError::new(format!("Failed to set Flash property {}.{}", flash_ref.path, prop_name)))
            }
        }
    }

}

/// Implicit Flash object properties retain their native scalar types. The
/// explicit `sprite.setVariable(name, string)` API keeps its string semantics.
#[cfg(any(test, target_arch = "wasm32"))]
#[derive(Debug, PartialEq)]
enum FlashPropertyValue {
    Number(f64),
    String(String),
}

#[cfg(any(test, target_arch = "wasm32"))]
impl FlashPropertyValue {
    fn from_datum(value: &Datum) -> Result<Self, ScriptError> {
        match value {
            Datum::Int(value) => Ok(Self::Number(*value as f64)),
            Datum::Float(value) => Ok(Self::Number(*value)),
            Datum::String(value) => Ok(Self::String(value.clone())),
            // Preserve the previous fallback for VOID and unsupported compound values.
            // This patch only changes numeric scalar transport.
            _ => Ok(Self::String("null".into())),
        }
    }

    #[cfg(target_arch = "wasm32")]
    fn to_js(&self) -> JsValue {
        match self {
            Self::Number(value) => JsValue::from_f64(*value),
            Self::String(value) => JsValue::from_str(value),
        }
    }
}

#[cfg(test)]
mod property_value_tests {
    use super::*;
    use crate::director::lingo::datum::datum_bool;

    pub(super) fn flash_sprite() {
        use crate::player::{
            cast_lib::{CastLib, CastLibState},
            score::SpriteChannel,
        };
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
            let member = cast
                .create_member_at(1, "flash", &mut p.bitmap_manager)
                .unwrap();
            p.movie.cast_manager.casts.push(cast);
            p.movie.score.channels = vec![SpriteChannel::new(0), SpriteChannel::new(1)];
            p.movie.score.get_sprite_mut(1).member = Some(member);
        });
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_sprite_properties_report_missing_flash_runtime() {
        use crate::player::{
            score::{sprite_get_prop, sprite_set_prop},
            symbols::symbol_table::init_symbol_table,
            testing::{TestPlayer, run_test},
        };
        init_symbol_table();
        run_test(async {
            let _player = TestPlayer::new();
            flash_sprite();
            let prop = Symbol::from_str("customFlashValue");
            let read = reserve_player_mut(|p| sprite_get_prop(p, 1, prop));
            assert!(read.err().unwrap().message.contains("browser Ruffle runtime"));
            let write = sprite_set_prop(1, prop, Datum::Int(42));
            assert!(write.unwrap_err().message.contains("browser Ruffle runtime"));
        });
    }

    #[test]
    fn numeric_awards_remain_numbers_across_repeated_assignments() {
        let mut total = 0.0;
        for award in [Datum::Int(359), Datum::Int(315), Datum::Float(-1.25)] {
            // A string here changes ActionScript's `points += score` into
            // concatenation, corrupting persisted scores after the first award.
            let FlashPropertyValue::Number(value) = FlashPropertyValue::from_datum(&award).unwrap() else {
                panic!("numeric property became a string");
            };
            total += value;
        }
        assert_eq!(total, 672.75);
    }

    #[test]
    fn numeric_looking_strings_keep_their_text_and_type() {
        for text in ["0359", "-1.25", "1e3", "true", ""] {
            assert_eq!(
                FlashPropertyValue::from_datum(&Datum::String(text.into())).unwrap(),
                FlashPropertyValue::String(text.into()),
            );
        }
    }

    #[test]
    fn booleans_remain_numeric_and_other_values_keep_the_legacy_fallback() {
        assert_eq!(FlashPropertyValue::from_datum(&datum_bool(true)).unwrap(), FlashPropertyValue::Number(1.0));
        assert_eq!(FlashPropertyValue::from_datum(&datum_bool(false)).unwrap(), FlashPropertyValue::Number(0.0));
        assert_eq!(FlashPropertyValue::from_datum(&Datum::Void).unwrap(), FlashPropertyValue::String("null".into()));
    }
}

fn convert_lingo_datum_to_json_ref(player: &crate::player::DirPlayer, datum_ref: &DatumRef) -> String {
    let datum = player.get_datum(datum_ref);
    convert_lingo_datum_to_json_inner(player, datum)
}

fn convert_lingo_datum_to_json_inner(player: &crate::player::DirPlayer, datum: &Datum) -> String {
    match datum {
        Datum::Int(i) => i.to_string(),
        Datum::Float(f) => f.to_string(),
        Datum::String(s) => {
            // JSON-escape the string
            let escaped = s.replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
                .replace('\r', "\\r")
                .replace('\t', "\\t");
            format!("\"{}\"", escaped)
        },
        Datum::Symbol(s) => format!("\"#{}\"", s),
        // Match Adobe's Flash Asset Xtra: Lingo Void crosses into AS as the
        // numeric value 0, not null. CS's outgoing AV packets need this:
        //   - dance/stand send `(VOID, VOID, VOID, VOID, "dnc")` and the
        //     server requires `d="0"` — getUpdateAvatarNode gates `d` on
        //     `iDirection != null && != "" && toString() != "NaN"`. Null gets
        //     dropped, but 0 passes (0 != null is true, 0 != "" is true under
        //     Ruffle's equality, "0" != "NaN").
        //   - faceAvatar sends `(VOID, VOID, VOID, iDir, VOID)`. With number 0
        //     for the action slot the `typeof sAction == "string"` gate fails,
        //     so we don't pollute the packet with `act="0"`.
        //   - position args have an extra `!= 0` gate that filters 0 out, so
        //     x/y/z stay omitted when no movement happened.
        Datum::Void => "0".to_string(),
        Datum::FlashObjectRef(flash_ref) => {
            format!("\"__ruffle_path:{}\"", flash_ref.path)
        },
        Datum::List(_, items, _) => {
            let parts: Vec<String> = items.iter()
                .map(|item_ref| convert_lingo_datum_to_json_ref(player, item_ref))
                .collect();
            format!("[{}]", parts.join(","))
        },
        _ => "null".to_string(),
    }
}

fn convert_js_result_to_lingo_datum(
    player: &mut crate::player::DirPlayer,
    result: JsValue,
    context_path: &str,
    cast_lib: i32,
    cast_member: i32,
) -> Result<DatumRef, ScriptError> {
    if result.is_null() || result.is_undefined() {
        return Ok(player.alloc_datum(Datum::Void));
    }

    if let Some(s) = result.as_string() {
        return Ok(player.alloc_datum(Datum::String(s)));
    }

    if let Some(n) = result.as_f64() {
        if n.fract() == 0.0 && n >= i32::MIN as f64 && n <= i32::MAX as f64 {
            return Ok(player.alloc_datum(Datum::Int(n as i32)));
        } else {
            return Ok(player.alloc_datum(Datum::Float(n)));
        }
    }

    if let Some(b) = result.as_bool() {
        return Ok(player.alloc_datum(Datum::Int(if b { 1 } else { 0 })));
    }

    // AS Date instances arrive as JS Date — materialize as a Lingo DateRef
    // so subsequent .getYear()/.getMonth()/.getDate() etc. dispatch through
    // DateDatumHandlers (case-insensitive) instead of round-tripping back into
    // Ruffle (case-sensitive AS, which would fail).
    if result.is_instance_of::<js_sys::Date>() {
        let date: js_sys::Date = result.unchecked_into();
        let ts = date.get_time() as i64;
        let date_id = player.allocator.get_free_script_instance_id();
        let date_obj = DateObject::from_timestamp(date_id, ts);
        player.date_objects.insert(date_id, date_obj);
        return Ok(player.alloc_datum(Datum::DateRef(date_id)));
    }

    // Check for arrays before generic objects (arrays are objects in JS).
    //
    // BUT: if the array is marked with `__dirplayer_stored_path` it means
    // our Ruffle fork is keeping a live AS reference for it — typically
    // because Lingo intends to push into it and pass it back to AS
    // (e.g. Coke Studios' Studio.sendSendMessage flow:
    //   faToScreenNameList = me.foRoom.getArray()
    //   faToScreenNameList.push(name)
    //   me.foRoom.sendSendMessage(msg, faToScreenNameList)).
    // Materializing it as a Lingo Datum::List severs the AS reference, so
    // .push() mutates a local list and the AS array stays empty. Keep it as
    // a FlashObjectRef instead so .push round-trips back to AS.
    if js_sys::Array::is_array(&result) {
        let stored_path = js_sys::Reflect::get(&result, &JsValue::from_str("__dirplayer_stored_path"))
            .ok()
            .and_then(|v| v.as_string());
        if let Some(path) = stored_path {
            let flash_ref = FlashObjectRef::from_path_with_member(&path, cast_lib, cast_member);
            return Ok(player.alloc_datum(Datum::FlashObjectRef(flash_ref)));
        }
        let array = js_sys::Array::from(&result);
        let mut items = VecDeque::new();
        for i in 0..array.length() {
            let item = array.get(i);
            let item_ref = convert_js_result_to_lingo_datum(player, item, context_path, cast_lib, cast_member)?;
            items.push_back(item_ref);
        }
        return Ok(player.alloc_datum(Datum::List(
            crate::director::lingo::datum::DatumType::XmlChildNodes, // 0-based indexing for Flash arrays
            items,
            false,
        )));
    }

    if result.is_object() {
        // Check if Ruffle stored the object and included the path
        let stored_path = js_sys::Reflect::get(&result, &JsValue::from_str("__dirplayer_stored_path"))
            .ok()
            .and_then(|v| v.as_string());

        if let Some(path) = stored_path {
            let flash_ref = FlashObjectRef::from_path_with_member(&path, cast_lib, cast_member);
            return Ok(player.alloc_datum(Datum::FlashObjectRef(flash_ref)));
        }

        // Fallback: generate a path (won't be resolvable in Flash)
        let instance_id = FLASH_OBJECT_COUNTER.with(|c| {
            let current = c.get();
            c.set(current + 1);
            current + 1
        });
        let object_path = format!("_level0.__dirplayer_ref_{}", instance_id);
        warn!("FlashObject: no stored path, using fallback {}", object_path);
        let flash_ref = FlashObjectRef::from_path_with_member(&object_path, cast_lib, cast_member);
        return Ok(player.alloc_datum(Datum::FlashObjectRef(flash_ref)));
    }

    Ok(player.alloc_datum(Datum::Void))
}

/// Flash object handles currently use Ruffle's path-based Get/SetVariable API.
/// Do not silently interpret delimiters in a literal subscript as nested paths.
pub fn flash_subscript_key(key: &Datum) -> Result<String, ScriptError> {
    let key = key.string_value()?;
    if key.contains(['.', ':', '/']) {
        return Err(ScriptError::new("Flash subscript keys containing '.', ':' or '/' are not supported by the path bridge".into()));
    }
    Ok(key)
}

#[cfg(all(test, target_arch = "wasm32"))]
#[path = "flash_property_tests.rs"]
mod flash_property_tests;
