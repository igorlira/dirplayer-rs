#![allow(static_mut_refs)]
#![allow(unknown_lints, async_fn_in_trait)]
pub mod cursor;
pub mod io;
pub mod js_api;
pub mod player;
pub mod rendering;
pub mod rendering_text;
pub mod rendering_gpu;
pub mod utils;

use log::{debug, warn};
use js_api::JsApi;
use num::ToPrimitive;
use utils::set_panic_hook;
use wasm_bindgen::prelude::*;

#[macro_use]
extern crate pest_derive;

pub mod director;

use player::{
    cast_lib::{cast_member_ref, CastMemberRef},
    cast_member::CastMemberType,
    commands::{player_dispatch, PlayerVMCommand},
    datum_ref::DatumId,
    eval::eval_lingo_command,
    init_player, reserve_player_mut, reserve_player_ref,
    score::get_sprite_at,
    PLAYER_OPT,
};

use crate::{player::symbols::symbol::Symbol};

#[wasm_bindgen]
extern "C" {
    fn alert(s: &str);
}

#[wasm_bindgen]
pub fn set_external_params(params: js_sys::Object) {
    // IndexMap: `Object::keys` yields the object's own string keys in
    // insertion order, and Director's indexed `externalParamName(n)` /
    // `externalParamValue(n)` expose that order to the movie.
    let mut external_params = indexmap::IndexMap::new();
    let keys = js_sys::Object::keys(&params);
    for key in keys.iter() {
        let key_str = key.as_string().unwrap();
        let value = js_sys::Reflect::get(&params, &key)
            .unwrap()
            .as_string()
            .unwrap();
        external_params.insert(key_str, value);
    }

    player_dispatch(PlayerVMCommand::SetExternalParams(external_params));
}

#[wasm_bindgen]
pub fn set_base_path(path: String) {
    player_dispatch(PlayerVMCommand::SetBasePath(path));
}

/// The Shockwave projector's `--do` launch argument: Lingo evaluated once,
/// immediately before the launched movie's `prepareMovie`.
///
/// Archived titles are often launched through a wrapper movie that the
/// projector has to seed first — Agent Free Ride's Flashpoint entry is
/// `"…/wrapper_silentbaystudios.dcr" --do "member('gameUrl').text = '…'"`,
/// and the wrapper cannot redirect without it because the member ships empty.
///
/// Call before `load_movie_*`. Single-quoted strings in the payload are
/// accepted as the launcher writes them (see `normalize_startup_do_quotes`).
#[wasm_bindgen]
pub fn set_startup_do(code: String) {
    player_dispatch(PlayerVMCommand::SetStartupDo(code));
}

/// The projector's `--doBefore`: Lingo evaluated once BEFORE the movie loads.
#[wasm_bindgen]
pub fn set_startup_do_before(code: String) {
    player_dispatch(PlayerVMCommand::SetStartupDoBefore(code));
}

/// The projector's `--go N`: jump to frame `N` once the movie has started.
/// Pass 0 to clear.
#[wasm_bindgen]
pub fn set_startup_go(frame: u32) {
    player_dispatch(PlayerVMCommand::SetStartupGo(frame));
}

#[wasm_bindgen]
pub fn set_movie_path_override(path: String) {
    player_dispatch(PlayerVMCommand::SetMoviePathOverride(path));
}

/// Like `set_movie_path_override` but does NOT register the path with the
/// net manager for URL rewriting. The given path becomes what `the
/// moviePath` / `the movieName` return; URLs the script builds from it
/// (e.g. `postNetText(the moviePath & "x.aspx")`) go out unchanged for
/// the JS-side fetch interceptor / proxy to handle.
///
/// Use this when you've already wired up host-based proxying on the
/// JS/dev-server side (see `flashPlayerManager.ts::applyFetchRewrite`)
/// and you only want to advertise a "real" path to the movie without
/// dirplayer rewriting any URLs that result.
#[wasm_bindgen]
pub fn set_movie_path_label(path: String) {
    player_dispatch(PlayerVMCommand::SetMoviePathLabel(path));
}

#[wasm_bindgen]
pub fn set_system_font_path(path: String) {
    player_dispatch(PlayerVMCommand::SetSystemFontPath(path));
}

#[wasm_bindgen]
pub async fn load_movie_file(path: String, autoplay: bool) {
    player_dispatch(PlayerVMCommand::LoadMovieFromFile(path, autoplay));
}

// Player control commands bypass the command queue to allow stopping/resetting
// while a breakpoint is active.

#[wasm_bindgen]
pub fn play() {
    reserve_player_mut(|player| {
        player.play();
    });
}

#[wasm_bindgen]
pub fn stop() {
    reserve_player_mut(|player| {
        player.stop();
    });
}

#[wasm_bindgen]
pub fn reset() {
    reserve_player_mut(|player| {
        player.reset();
    });
}

/// Datum-arena census: live count per datum type, plus Int pool/refcount
/// detail. Callable from the console as `dirplayer_datumStats()` while a movie
/// is running, so a long Lingo loop that is growing the heap can be attributed
/// to what it is actually allocating instead of guessed at from a CPU profile.
#[wasm_bindgen(js_name = "dirplayer_datumStats")]
pub fn datum_stats() -> String {
    crate::player::reserve_player_ref(|player| player.allocator.datum_type_stats())
}

// Debug commands bypass the command queue to avoid deadlocks when a breakpoint
// is hit during command processing. These operations are safe to call directly
// because they only modify player state synchronously.

#[wasm_bindgen]
pub fn add_breakpoint(script_name: String, handler_name: String, bytecode_index: usize) {
    reserve_player_mut(|player| {
        player.breakpoint_manager.add_breakpoint(
            script_name,
            handler_name,
            bytecode_index,
        );
    });
}

/// Read the current breakpoint list.
///
/// The UI otherwise only ever learns breakpoints from the
/// `onBreakpointListChanged` push, so a view that mounts after the push — or a
/// session where the push never happened — shows none of them. This gives it a
/// way to ask.
#[wasm_bindgen]
pub fn get_breakpoints() -> js_sys::Array {
    reserve_player_ref(|player| {
        JsApi::get_breakpoint_list(player).into_iter().collect()
    })
}

#[wasm_bindgen]
pub fn remove_breakpoint(script_name: String, handler_name: String, bytecode_index: usize) {
    reserve_player_mut(|player| {
        player.breakpoint_manager.remove_breakpoint(
            script_name,
            handler_name,
            bytecode_index,
        );
    });
}

#[wasm_bindgen]
pub fn toggle_breakpoint(script_name: String, handler_name: String, bytecode_index: usize) {
    reserve_player_mut(|player| {
        player.breakpoint_manager.toggle_breakpoint(
            script_name,
            handler_name,
            bytecode_index,
        );
    });
}

#[wasm_bindgen]
pub fn resume_breakpoint() {
    reserve_player_mut(|player| {
        player.resume_breakpoint();
    });
}

#[wasm_bindgen]
pub fn step_into() {
    reserve_player_mut(|player| {
        player.step_into();
    });
}

#[wasm_bindgen]
pub fn step_over() {
    reserve_player_mut(|player| {
        player.step_over();
    });
}

#[wasm_bindgen]
pub fn step_out() {
    reserve_player_mut(|player| {
        player.step_out();
    });
}

#[wasm_bindgen]
pub fn step_over_line(skip_bytecode_indices: Vec<usize>) {
    reserve_player_mut(|player| {
        player.step_over_line(skip_bytecode_indices);
    });
}

#[wasm_bindgen]
pub fn step_into_line(skip_bytecode_indices: Vec<usize>) {
    reserve_player_mut(|player| {
        player.step_into_line(skip_bytecode_indices);
    });
}

/// Run a synthetic Lingo bytecode-throughput benchmark in the live (browser)
/// interpreter and return a human-readable report (ops/sec, ns/op). Call from
/// the DevTools console after a movie has loaded to measure real WASM per-op
/// cost. Requires an initialized player.
/// Turn the register-IR execution path on or off at runtime, so a movie can be
/// A/B'd in one session instead of one 6-minute wasm build per data point.
/// Returns the value now in effect.
#[wasm_bindgen]
pub fn set_ir_enabled(enabled: bool) -> bool {
    player::reserve_player_mut(|player| {
        player.ir_enabled = enabled;
        player.ir_enabled
    })
}

#[wasm_bindgen]
pub fn bench_bytecode_throughput() -> String {
    player::run_bytecode_benchmark()
}

/// Begin recording a speedscope profile of Lingo VM execution (handlers +
/// bytecode ops). Clears any previously recorded events.
#[wasm_bindgen]
pub fn start_profiling_recording() {
    player::profiling::start_recording();
}

/// Stop recording. Buffered events stay available for `export_profiling_speedscope`.
#[wasm_bindgen]
pub fn stop_profiling_recording() {
    player::profiling::stop_recording();
}

/// True while a profiling recording is active.
#[wasm_bindgen]
pub fn is_profiling_recording() -> bool {
    player::profiling::is_recording()
}

/// Discard all buffered profiling events.
#[wasm_bindgen]
pub fn clear_profiling_recording() {
    player::profiling::clear_recording();
}

/// Serialise the recorded events to a speedscope "evented" profile JSON string,
/// ready to be saved as a `.speedscope.json` file and opened in speedscope.
#[wasm_bindgen]
pub fn export_profiling_speedscope() -> String {
    player::profiling::export_speedscope_json()
}

#[wasm_bindgen]
pub fn set_break_on_error(enabled: bool) {
    reserve_player_mut(|player| {
        player.break_on_error = enabled;
    });
}

#[wasm_bindgen]
pub fn get_break_on_error() -> bool {
    reserve_player_ref(|player| player.break_on_error)
}

/// Returns the trace log file path and content as a JS object { path, content },
/// or null if no trace log file is set or empty.
#[wasm_bindgen]
pub fn get_trace_log() -> JsValue {
    use player::xtra::fileio::FILEIO_XTRA_MANAGER_OPT;

    let (path, data) = reserve_player_ref(|player| {
        let path = player.movie.trace_log_file.clone();
        if path.is_empty() {
            return (String::new(), Vec::new());
        }
        let manager = unsafe { FILEIO_XTRA_MANAGER_OPT.as_ref() };
        let data = manager
            .and_then(|mgr| mgr.virtual_fs.get(&path))
            .cloned()
            .unwrap_or_default();
        (path, data)
    });

    if path.is_empty() || data.is_empty() {
        return JsValue::NULL;
    }

    let obj = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&obj, &"path".into(), &path.into());
    let content = String::from_utf8_lossy(&data);
    let _ = js_sys::Reflect::set(&obj, &"content".into(), &content.as_ref().into());
    obj.into()
}

#[wasm_bindgen]
pub fn set_stage_size(width: u32, height: u32) {
    player_dispatch(PlayerVMCommand::SetStageSize(width, height));
}

#[wasm_bindgen]
pub fn trigger_timeout(name: &str) {
    player_dispatch(PlayerVMCommand::TimeoutTriggered(name.to_string()));
}

// ── Interpreter instrumentation ─────────────────────────────────────────
//
// Off by default; the browser e2e harness turns it on for the whole suite so
// the opcode histogram is sampled across every movie rather than one title.
// See `player::interp_stats`.

#[wasm_bindgen]
pub fn set_interp_stats_enabled(enabled: bool) {
    crate::player::interp_stats::set_enabled(enabled);
}

#[wasm_bindgen]
pub fn reset_interp_stats() {
    crate::player::interp_stats::reset();
}

#[wasm_bindgen]
pub fn get_interp_stats_report() -> String {
    crate::player::interp_stats::report()
}

// ── External Xtra plugin host surface ───────────────────────────────────
//
// JS calls these after fetching and instantiating a plugin .wasm. The
// loader and bridge live in `dirplayer-js-api`; the four host
// environments (dev / polyfill / extension / Electron) share them.

/// Register an externally-loaded plugin under its xtra name. Subsequent
/// Lingo dispatches (`new(xtra "name")`, `the xtraList`, etc.) will route
/// to the external plugin via the JS bridge. Case-insensitive.
#[wasm_bindgen]
pub fn register_external_xtra(name: &str) {
    crate::player::xtra::external::register(name);
}

/// Single-entry dispatcher for every `dx_host_call` a plugin makes. The
/// JS-side plugin import for `dirplayer_xtra_host::dx_host_call` reads
/// the args from plugin memory, passes them here, and writes the
/// returned bytes back into plugin memory. Returning an empty `Vec` is
/// the "void" sentinel for fire-and-forget ops like `log`.
#[wasm_bindgen]
pub fn external_xtra_host_dispatch(op_id: u32, args: &[u8]) -> Vec<u8> {
    crate::player::xtra::external::host_call_dispatch(op_id, args)
}

/// Signal completion of an on-demand xtra load. Called by JS after it
/// resolves `name` through the registry and either successfully loads
/// the plugin (`success = true`) or fails / can't find a matching URL
/// (`success = false`). Wakes every Lingo handler that's awaiting
/// `request_xtra_load(name)`; the bytecode dispatcher then retries the
/// lookup with the now-registered xtra.
///
/// Idempotent; calling with an unknown name or after the waiters have
/// already been drained is a no-op.
#[wasm_bindgen]
pub fn complete_external_xtra_load(name: &str, success: bool) {
    crate::player::xtra::external::complete_load(name, success);
}

/// Returns the currently-loaded movie's declared xtra dependencies
/// (parsed from its XTRl chunk). Each entry is a `js_sys::Object` with
/// `filename` (always present) and `displayName` (may be empty if the
/// movie's entry only had a filename).
///
/// JS-side hosts call this right after `load_movie_file` to resolve
/// each declared xtra against the host's name->URL registry, fetching
/// any plugins that aren't loaded yet.
///
/// Returns an empty array if no movie is loaded or the movie has no
/// XTRl chunk (older Director versions, lightweight movies).
#[wasm_bindgen]
pub fn movie_required_xtras() -> js_sys::Array {
    use crate::player::PLAYER_OPT;
    let result = js_sys::Array::new();
    unsafe {
        if let Some(player) = PLAYER_OPT.as_ref() {
            if let Some(file) = player.movie.file.as_ref() {
                if let Some(xtra_list) = file.xtra_list.as_ref() {
                    for decl in &xtra_list.entries {
                        let obj = js_sys::Object::new();
                        let _ = js_sys::Reflect::set(
                            &obj,
                            &"filename".into(),
                            &decl.filename.as_str().into(),
                        );
                        let _ = js_sys::Reflect::set(
                            &obj,
                            &"displayName".into(),
                            &decl
                                .display_name
                                .as_deref()
                                .unwrap_or("")
                                .into(),
                        );
                        result.push(&obj);
                    }
                }
            }
            // The 3D Groove engine is provided by an external plugin, but Groove
            // movies call its commands as bare globals (`InitGroove()`), never
            // `new(xtra "Groove")` — so nothing triggers an on-demand load. When
            // the movie carries any `.3GM` model (a `Groove3gm` cast member),
            // surface a synthetic "Groove" dependency so the JS resolver loads
            // the plugin from the registry before Lingo runs. (The name may also
            // appear in XTRl above; the JS side de-dupes by normalized key.)
            if movie_has_groove3gm(player) {
                let obj = js_sys::Object::new();
                let _ = js_sys::Reflect::set(&obj, &"filename".into(), &"Groove".into());
                let _ = js_sys::Reflect::set(&obj, &"displayName".into(), &"Groove".into());
                result.push(&obj);
            }
        }
    }
    result
}

/// True if any cast member of the loaded movie is a `.3GM` Groove model.
fn movie_has_groove3gm(player: &crate::player::DirPlayer) -> bool {
    use crate::player::cast_member::CastMemberType;
    player.movie.cast_manager.casts.iter().any(|cast| {
        cast.members
            .values()
            .any(|m| matches!(m.member_type, CastMemberType::Groove3gm(_)))
    })
}

#[wasm_bindgen]
pub fn player_print_member_bitmap_hex(cast_lib: i32, cast_member: i32) {
    player_dispatch(PlayerVMCommand::PrintMemberBitmapHex(CastMemberRef {
        cast_lib,
        cast_member,
    }));
}

/// Dev UI sound preview: dump a sound member's decoded header fields plus the
/// first 256 raw bytes (hex + ASCII) to the browser console. Lets a sound that
/// "doesn't play" be identified by its real format magic (RIFF/WAV, FORM/AIFF,
/// ID3 or 0xFF Ex = MP3, otherwise raw PCM) versus what the member metadata
/// claims. Read-only, so it resolves the member synchronously.
#[wasm_bindgen]
pub fn player_print_member_sound_hex(cast_lib: i32, cast_member: i32) {
    use crate::player::{cast_member::CastMemberType, reserve_player_ref};
    reserve_player_ref(|player| {
        let member_ref = CastMemberRef { cast_lib, cast_member };
        let Some(member) = player.movie.cast_manager.find_member_by_ref(&member_ref) else {
            web_sys::console::warn_1(
                &format!("[sound-preview] member {}:{} not found", cast_lib, cast_member).into(),
            );
            return;
        };
        let CastMemberType::Sound(snd) = &member.member_type else {
            web_sys::console::warn_1(
                &format!(
                    "[sound-preview] member {}:{} '{}' is not a sound member",
                    cast_lib, cast_member, member.name
                )
                .into(),
            );
            return;
        };
        let data = snd.sound.data();
        let info = &snd.info;
        let codec = snd.sound.codec();
        let big_endian = snd.sound.big_endian_data();
        let magic = if data.len() >= 4 && &data[0..4] == b"RIFF" {
            "RIFF/WAV"
        } else if data.len() >= 4 && &data[0..4] == b"FORM" {
            "AIFF (FORM)"
        } else if data.len() >= 3 && &data[0..3] == b"ID3" {
            "MP3 (ID3 tag)"
        } else if data.len() >= 2 && data[0] == 0xFF && (data[1] & 0xE0) == 0xE0 {
            "MP3 frame (FF Ex)"
        } else {
            "raw / PCM?"
        };
        web_sys::console::log_1(
            &format!(
                "🎧 SOUND {}:{} '{}' — {} Hz, {} ch, {}-bit, samples={}, dur={}ms, loop={}, codec='{}', big_endian={} — data={} bytes — magic={}",
                cast_lib, cast_member, member.name,
                info.sample_rate, info.channels, info.sample_size, info.sample_count,
                info.duration, info.loop_enabled, codec, big_endian,
                data.len(), magic
            )
            .into(),
        );
        let n = data.len().min(256);
        let mut hex = String::with_capacity(n * 3 + n / 16);
        let mut ascii = String::with_capacity(n + n / 16);
        for (i, &b) in data[..n].iter().enumerate() {
            hex.push_str(&format!("{:02X} ", b));
            ascii.push(if (0x20..0x7F).contains(&b) { b as char } else { '.' });
            if (i + 1) % 16 == 0 {
                hex.push('\n');
                ascii.push('\n');
            }
        }
        web_sys::console::log_1(&format!("🎧 first {} bytes (hex):\n{}", n, hex).into());
        web_sys::console::log_1(&format!("🎧 first {} bytes (ascii):\n{}", n, ascii).into());
    });
}

/// Dev UI sound preview: play a sound member on channel 1 via the real
/// puppetSound path. Routed through the command queue so playback starts at a
/// safe point; the triggering button click satisfies the audio-gesture gate.
#[wasm_bindgen]
pub fn player_play_member_sound(cast_lib: i32, cast_member: i32) {
    player_dispatch(PlayerVMCommand::PlayMemberSound(CastMemberRef {
        cast_lib,
        cast_member,
    }));
}

/// Dump every authored child sprite inside a filmloop member to the browser
/// console. Lingo can't reach a filmloop's child sprites directly (the
/// member.media is opaque), so this exposes the parsed score state
/// dirplayer-rs already holds in memory. Resolves keyframes the same way
/// `render_filmloop_from_channel_data` does (most-recent frame_idx per
/// channel up to current_frame). Call from the JS console:
///   `vm.player_print_filmloop_sprites(2, 145)` for the spiderweb filmloop.
#[wasm_bindgen]
pub fn player_print_filmloop_sprites(cast_lib: i32, cast_member: i32) {
    use crate::player::{cast_member::CastMemberType, reserve_player_ref};
    use crate::player::score::get_channel_number_from_index;
    reserve_player_ref(|player| {
        let member_ref = CastMemberRef { cast_lib, cast_member };
        let Some(member) = player.movie.cast_manager.find_member_by_ref(&member_ref) else {
            web_sys::console::warn_1(&format!(
                "[filmloop-dump] member {}:{} not found", cast_lib, cast_member
            ).into());
            return;
        };
        let CastMemberType::FilmLoop(film) = &member.member_type else {
            web_sys::console::warn_1(&format!(
                "[filmloop-dump] member {}:{} ('{}') is not a filmloop",
                cast_lib, cast_member, member.name
            ).into());
            return;
        };

        let frame = film.current_frame;
        let frame_idx_target = frame.saturating_sub(1);
        let init_data = &film.score.channel_initialization_data;

        // Resolve active sprite per channel: most-recent frame_idx <= target
        let mut latest: std::collections::HashMap<u16, (u32, &crate::director::chunks::score::ScoreFrameChannelData)> =
            std::collections::HashMap::new();
        for (frame_idx, channel_idx, data) in init_data.iter() {
            if *channel_idx < 6 { continue; }
            if data.cast_member == 0 { continue; }
            if *frame_idx > frame_idx_target { continue; }
            latest
                .entry(*channel_idx)
                .and_modify(|(f, d)| if *frame_idx > *f { *f = *frame_idx; *d = data; })
                .or_insert((*frame_idx, data));
        }
        let mut entries: Vec<_> = latest.into_iter().collect();
        entries.sort_by_key(|(ch, _)| *ch);

        web_sys::console::warn_1(&format!(
            "[filmloop-dump] member {}:{} '{}' frame={} init_data_entries={} active_channels={}",
            cast_lib, cast_member, member.name,
            frame, init_data.len(), entries.len()
        ).into());

        // Raw dump of ALL channel_init_data entries (no frame/filter), so we
        // can see channels that activate later, "reverse ink" companions, etc.
        let mut all_raw: Vec<_> = init_data.iter().collect();
        all_raw.sort_by_key(|(f, c, _)| (*c, *f));
        for (f, c, d) in all_raw.iter().take(80) {
            let ilib = if d.cast_lib == 65535 { cast_lib } else { d.cast_lib as i32 };
            let nm = player.movie.cast_manager
                .find_filmloop_inner_member(&CastMemberRef { cast_lib: ilib, cast_member: d.cast_member as i32 })
                .map(|m| m.name.clone())
                .unwrap_or_else(|| "<no_member>".into());
            web_sys::console::warn_1(&format!(
                "[filmloop-raw]   f={} ch={} ink={} blend={} member=({},{}) '{}' size={}x{}",
                f, c, d.ink, d.blend, ilib, d.cast_member, nm, d.width, d.height
            ).into());
        }

        for (channel_idx, (frame_idx, data)) in entries {
            let channel_num = get_channel_number_from_index(channel_idx as u32);
            let resolved_lib = if data.cast_lib == 65535 { cast_lib } else { data.cast_lib as i32 };
            let sprite_ref = CastMemberRef { cast_lib: resolved_lib, cast_member: data.cast_member as i32 };
            let inner = player.movie.cast_manager.find_filmloop_inner_member(&sprite_ref);
            let (mname, mtype, bm_info) = match inner {
                Some(m) => {
                    let info = if let CastMemberType::Bitmap(bm) = &m.member_type {
                        let bmp = player.bitmap_manager.get_bitmap(bm.image_ref);
                        match bmp {
                            Some(b) => format!(" bm={}x{} bd={} obd={} use_alpha={} pal={:?}",
                                b.width, b.height, b.bit_depth, b.original_bit_depth,
                                b.use_alpha, b.palette_ref),
                            None => " bm=<no_data>".into(),
                        }
                    } else {
                        String::new()
                    };
                    (m.name.clone(), format!("{:?}", m.member_type.member_type_id()), info)
                }
                None => ("<not found>".into(), "<none>".into(), String::new()),
            };
            web_sys::console::warn_1(&format!(
                "[filmloop-dump]   ch={} ink={} blend={} member=({},{}) '{}' [{}]{} pos=({},{}) size={}x{} flipH={} flipV={} fore/back=({}/{}) color_flag={} kf_frame={}",
                channel_num,
                data.ink,
                data.blend,
                resolved_lib, data.cast_member,
                mname, mtype, bm_info,
                data.pos_x, data.pos_y,
                data.width, data.height,
                data.flip_h(), data.flip_v(),
                data.fore_color, data.back_color,
                data.color_flag,
                frame_idx
            ).into());

            // If the child is itself a filmloop, dump one level deeper so we
            // can see what bitmaps it ultimately contains.
            if let Some(m) = inner {
                if let CastMemberType::FilmLoop(inner_film) = &m.member_type {
                    let inner_target = inner_film.current_frame.saturating_sub(1);
                    let mut inner_latest: std::collections::HashMap<u16, (u32, &crate::director::chunks::score::ScoreFrameChannelData)> =
                        std::collections::HashMap::new();
                    for (f, c, d) in inner_film.score.channel_initialization_data.iter() {
                        if *c < 6 || d.cast_member == 0 || *f > inner_target { continue; }
                        inner_latest
                            .entry(*c)
                            .and_modify(|(ef, ed)| if *f > *ef { *ef = *f; *ed = d; })
                            .or_insert((*f, d));
                    }
                    let mut inner_entries: Vec<_> = inner_latest.into_iter().collect();
                    inner_entries.sort_by_key(|(c, _)| *c);
                    for (ic, (ifr, id)) in inner_entries {
                        let icn = get_channel_number_from_index(ic as u32);
                        let ilib = if id.cast_lib == 65535 { resolved_lib } else { id.cast_lib as i32 };
                        let inested_ref = CastMemberRef { cast_lib: ilib, cast_member: id.cast_member as i32 };
                        let (inn_name, inn_type) = match player.movie.cast_manager.find_filmloop_inner_member(&inested_ref) {
                            Some(im) => (im.name.clone(), format!("{:?}", im.member_type.member_type_id())),
                            None => ("<not found>".into(), "<none>".into()),
                        };
                        web_sys::console::warn_1(&format!(
                            "[filmloop-dump]     >> nested ch={} ink={} member=({},{}) '{}' [{}] size={}x{} fore/back=({}/{}) color_flag={} kf_frame={}",
                            icn, id.ink, ilib, id.cast_member, inn_name, inn_type,
                            id.width, id.height, id.fore_color, id.back_color, id.color_flag, ifr
                        ).into());
                    }
                }
            }
        }
    });
}

/// Resolve a canvas-space mouse event to movie coordinates — EXCEPT during FPS
/// mouse-look (pointer lock). While the movie wants pointer lock it drives the
/// camera from `mouse_move_delta` and recenters `mouse_loc` every frame; the
/// browser also freezes the cursor at the lock-engage point, so a click's absolute
/// position is meaningless and would slam `mouse_loc` away from that center — a
/// one-frame delta spike that jolts the camera on EVERY click (left or right).
/// In that mode keep the existing delta-managed `mouse_loc` so the click only
/// registers the button, not a phantom move.
fn mouse_event_loc(x: f64, y: f64) -> (i32, i32) {
    reserve_player_ref(|p| {
        if p.wants_pointer_lock {
            p.mouse_loc
        } else {
            // Invert the stage auto-scale so mouseH/mouseV land in movie coordinates,
            // matching where sprites live in Lingo-facing state. No-op when scale=1.
            let (mx, my) = crate::player::stage::canvas_to_movie_coords(p, x, y);
            (mx.to_i32().unwrap(), my.to_i32().unwrap())
        }
    })
}

#[wasm_bindgen]
pub fn mouse_down(x: f64, y: f64) {
    let (ix, iy) = mouse_event_loc(x, y);
    reserve_player_mut(|player| {
        player.mouse_loc = (ix, iy);
        player.movie.mouse_down = true;
    });
    player_dispatch(PlayerVMCommand::MouseDown((ix, iy)));
    forward_mouse_to_nested(0, ix, iy);
}

#[wasm_bindgen]
pub fn mouse_up(x: f64, y: f64) {
    let (ix, iy) = mouse_event_loc(x, y);
    reserve_player_mut(|player| {
        player.mouse_loc = (ix, iy);
        player.movie.mouse_down = false;
    });
    player_dispatch(PlayerVMCommand::MouseUp((ix, iy)));
    forward_mouse_to_nested(1, ix, iy);
}

/// Forward a mouse event to a nested `#movie` sub-player when the cursor is over
/// its sprite: find the on-stage #movie sprite whose rect contains `(ix,iy)`, map
/// the point into the sub-player's stage rect, set the sub's `mouse_loc`, and
/// dispatch the event to the sub's own command queue so its behaviours
/// (`checkMouse` / `on mouseDown`) respond. `kind`: 0=down, 1=up, 2=move.
fn forward_mouse_to_nested(kind: u8, ix: i32, iy: i32) {
    use crate::player::{
        nested_player_id, reserve_player_mut, reserve_player_ref, ACTIVE_PLAYER_ID, NESTED_PLAYERS,
    };
    let target = reserve_player_ref(|host| {
        for channel in &host.movie.score.channels {
            let Some(member_ref) = channel.sprite.member.as_ref() else {
                continue;
            };
            let Some(id) = nested_player_id(member_ref) else {
                continue;
            };
            if !channel.sprite.visible {
                continue;
            }
            let rect = crate::player::score::get_concrete_sprite_rect(host, &channel.sprite);
            if ix >= rect.left && ix < rect.right && iy >= rect.top && iy < rect.bottom {
                let sub_rect = unsafe {
                    NESTED_PLAYERS
                        .get(id - 1)
                        .and_then(|o| o.as_ref())
                        .map(|s| s.movie.rect.clone())
                };
                if let Some(sr) = sub_rect {
                    let sw = rect.width().max(1);
                    let sh = rect.height().max(1);
                    // The sub renders 0-origin (the composite uses ortho at the
                    // sub's WIDTH/HEIGHT, ignoring movie.rect's left/top — g349's
                    // rect origin is (20,20) but its sprites live at 0..600). Map
                    // the click to that same 0-origin space; adding sr.left/top
                    // shifted every click ~20px and made small buttons (Restart /
                    // Quit) miss.
                    let sx = (ix - rect.left) * sr.width() / sw;
                    let sy = (iy - rect.top) * sr.height() / sh;
                    return Some((id, sx, sy));
                }
            }
        }
        None
    });
    let Some((id, sx, sy)) = target else {
        return;
    };
    // Update the sub-player's mouse STATE synchronously (so polling handlers like
    // the DGS `checkMouse` see `the mouseLoc`/`the mouseDown` immediately) AND
    // dispatch the event into the sub's own command queue so its sprite
    // behaviours fire — the Restart button is `on mouseDown me` and Quit is
    // `on mouseUp me`, which only run on an actual event, not state polling.
    // player_dispatch routes to the ACTIVE player's queue while ACTIVE_PLAYER_ID
    // = id; the sub's command loop resolves instance ids against the sub's own
    // allocator (de-globalization is in place, so the earlier cross-boundary
    // concern no longer applies).
    let prev = unsafe { ACTIVE_PLAYER_ID };
    unsafe {
        ACTIVE_PLAYER_ID = id;
    }
    reserve_player_mut(|sub| {
        sub.mouse_loc = (sx, sy);
        match kind {
            0 => sub.movie.mouse_down = true,
            1 => sub.movie.mouse_down = false,
            _ => {}
        }
    });
    match kind {
        0 => player_dispatch(PlayerVMCommand::MouseDown((sx, sy))),
        1 => player_dispatch(PlayerVMCommand::MouseUp((sx, sy))),
        // MouseMove drives the sub's rollover events (mouseEnter / mouseWithin /
        // mouseLeave) — dispatched in the MouseMove command handler by hover
        // hit-testing. Without this the sub never fires mouseWithin, so
        // hold-to-scroll behaviours ("scrolldisplay arrow bhv") highlight but
        // never scroll.
        2 => player_dispatch(PlayerVMCommand::MouseMove((sx, sy))),
        _ => {}
    }
    unsafe {
        ACTIVE_PLAYER_ID = prev;
    }
}

#[wasm_bindgen]
pub fn mouse_move(x: f64, y: f64) {
    // During FPS mouse-look the camera is driven by `mouse_move_delta` and the movie
    // recenters `mouse_loc` each frame. An absolute move here — e.g. right after
    // pointer lock exits on Esc, before the movie disables mouse-look, when the cursor
    // reappears far from center — would inject a large one-frame delta and snap the
    // view ("camera tilts up on focus loss"). Ignore absolute moves while mouse-look
    // is active; the delta path owns the camera.
    if reserve_player_ref(|p| p.wants_pointer_lock) {
        return;
    }
    let (mx, my) = reserve_player_ref(|p| crate::player::stage::canvas_to_movie_coords(p, x, y));
    let (ix, iy) = (mx.to_i32().unwrap(), my.to_i32().unwrap());
    reserve_player_mut(|player| {
        player.mouse_loc = (ix, iy);
    });
    player_dispatch(PlayerVMCommand::MouseMove((ix, iy)));
    forward_mouse_to_nested(2, ix, iy);
}

/// Right-mouse-button down. Tracked via a separate flag because Director
/// scripts use `the rightMouseDown` to gate right-drag behaviour. Position
/// is updated alongside so `the mouseLoc` reflects the click point.
#[wasm_bindgen]
pub fn right_mouse_down(x: f64, y: f64) {
    let (ix, iy) = mouse_event_loc(x, y);
    reserve_player_mut(|player| {
        player.mouse_loc = (ix, iy);
        player.movie.right_mouse_down = true;
    });
    player_dispatch(PlayerVMCommand::RightMouseDown((ix, iy)));
}

#[wasm_bindgen]
pub fn right_mouse_up(x: f64, y: f64) {
    let (ix, iy) = mouse_event_loc(x, y);
    reserve_player_mut(|player| {
        player.mouse_loc = (ix, iy);
        player.movie.right_mouse_down = false;
    });
    player_dispatch(PlayerVMCommand::RightMouseUp((ix, iy)));
}

/// Check if the game wants pointer lock (for FPS mouse look)
#[wasm_bindgen]
pub fn wants_pointer_lock() -> bool {
    reserve_player_ref(|player| player.wants_pointer_lock)
}

/// Mouse move with delta values (for pointer lock mode).
/// The delta is added to the current mouse_loc (which the game resets to center each
/// frame), so `the mouseH` tracks pointer-lock movementX. X must be ADDED, not
/// subtracted: `the mouseH` increases to the right (screen coords), so moving the
/// mouse right (movementX > 0) must increase mouseH → the movie yaws right. The
/// previous `-= dx` inverted horizontal look (move left → turn right).
#[wasm_bindgen]
pub fn mouse_move_delta(dx: f64, dy: f64) {
    reserve_player_mut(|player| {
        player.mouse_loc.0 += dx.to_i32().unwrap();
        player.mouse_loc.1 += dy.to_i32().unwrap();
    });
    let (x, y) = reserve_player_ref(|player| player.mouse_loc);
    player_dispatch(PlayerVMCommand::MouseMove((x, y)));
}

#[wasm_bindgen]
pub fn key_down(key: String, code: u16) {
    // Update keyboard state immediately so keyPressed() reflects
    // real state even during long-running script handlers
    reserve_player_mut(|player| {
        player.keyboard_manager.key_down(key.clone(), code);
    });
    forward_key_to_nested(true, &key, code);
    player_dispatch(PlayerVMCommand::KeyDown(key, code));
}

#[wasm_bindgen]
pub fn key_up(key: String, code: u16) {
    // Update keyboard state immediately so keyPressed() reflects
    // real state even during long-running script handlers
    reserve_player_mut(|player| {
        player.keyboard_manager.key_up(&key, code);
    });
    forward_key_to_nested(false, &key, code);
    player_dispatch(PlayerVMCommand::KeyUp(key, code));
}

/// Bring the modifier keys in line with what the browser reports on any
/// input event (`ctrlKey`, `shiftKey`, `altKey`, `metaKey`): a modifier the
/// event says is up is dropped from the held keys. State only, no keyUp is
/// sent to the movie. See `KeyboardManager::release_modifier`.
#[wasm_bindgen]
pub fn sync_modifiers(ctrl: bool, shift: bool, alt: bool, meta: bool) {
    let released: Vec<&str> = [
        (!ctrl, "Control"),
        (!shift, "Shift"),
        (!alt, "Alt"),
        (!alt, "AltGraph"),
        (!meta, "Meta"),
    ]
    .iter()
    .filter(|(up, _)| *up)
    .map(|(_, key)| *key)
    .collect();
    if released.is_empty() {
        return;
    }
    reserve_player_mut(|player| {
        for key in &released {
            player.keyboard_manager.release_modifier(key);
        }
    });
}

/// The page lost the focus: keys released from here on are not reported to
/// it, so none is held any more. State only, no keyUp is sent to the movie.
#[wasm_bindgen]
pub fn release_all_keys() {
    reserve_player_mut(|player| player.keyboard_manager.release_all());
}

/// Mirror the keyboard state into every on-stage nested `#movie` sub-player so
/// its polling `keyPressed(code)` (e.g. g349's arrow-key list scrolling) sees
/// the same keys as the host. State-only, like `forward_mouse_to_nested` — no
/// event dispatch across the player boundary (that resolves instance ids against
/// the wrong allocator). Keyboard has no cursor position, so it goes to all
/// visible nested sub-players (typically one active game).
fn forward_key_to_nested(is_down: bool, key: &str, code: u16) {
    use crate::player::{nested_player_id, reserve_player_mut, reserve_player_ref, ACTIVE_PLAYER_ID};
    let ids = reserve_player_ref(|host| {
        let mut ids: Vec<usize> = Vec::new();
        for channel in &host.movie.score.channels {
            if !channel.sprite.visible {
                continue;
            }
            if let Some(id) = channel.sprite.member.as_ref().and_then(nested_player_id) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        ids
    });
    for id in ids {
        let prev = unsafe { ACTIVE_PLAYER_ID };
        unsafe {
            ACTIVE_PLAYER_ID = id;
        }
        reserve_player_mut(|sub| {
            if is_down {
                sub.keyboard_manager.key_down(key.to_string(), code);
            } else {
                sub.keyboard_manager.key_up(key, code);
            }
        });
        unsafe {
            ACTIVE_PLAYER_ID = prev;
        }
    }
}

// Picking mode commands bypass the command queue for synchronous access.

#[wasm_bindgen]
pub fn player_set_picking_mode(enabled: bool) {
    reserve_player_mut(|player| {
        player.picking_mode = enabled;
    });
}

#[wasm_bindgen]
pub fn player_get_sprite_at(x: f64, y: f64) -> i32 {
    reserve_player_ref(|player| {
        let (mx, my) = crate::player::stage::canvas_to_movie_coords(player, x, y);
        get_sprite_at(player, mx as i32, my as i32, false)
            .map(|n| n as i32)
            .unwrap_or(0)
    })
}

/// Check if a sprite is an editable Field or Text member (for mobile keyboard
/// focus and to gate caret/selection events from JS).
#[wasm_bindgen]
pub fn is_sprite_editable_field(sprite_id: i32) -> bool {
    reserve_player_ref(|player| {
        let sprite = player.movie.score.get_sprite(sprite_id as i16);
        let member = sprite
            .and_then(|s| s.member.as_ref())
            .and_then(|m| player.movie.cast_manager.find_member_by_ref(m));
        member.map_or(false, |m| match &m.member_type {
            CastMemberType::Field(f) => f.editable,
            CastMemberType::Text(t) => t.info.as_ref().map_or(false, |i| i.editable),
            _ => false,
        })
    })
}

/// Members a movie uses as its own text inputs (see text_entry_members):
///   dirplayer_setTextEntryMembers(['name field'])
#[wasm_bindgen]
pub fn set_text_entry_members(names: JsValue) {
    use wasm_bindgen::JsCast;
    let mut set: Vec<String> = Vec::new();
    if let Some(arr) = names.dyn_ref::<js_sys::Array>() {
        for v in arr.iter() {
            if let Some(s) = v.as_string() {
                set.push(s.to_lowercase());
            }
        }
    }
    crate::player::text_entry_members::set_text_entry(set);
}

/// The canvas rect [left, top, right, bottom] of a sprite that accepts typed
/// text: a visible sprite whose Field/Text member is editable, that was made
/// editable with `the editable of sprite`, or whose member the host declared
/// a text entry. Empty when it does not.
fn text_entry_canvas_rect(player: &player::DirPlayer, sprite_id: i16) -> Vec<f64> {
    if sprite_id <= 0 {
        return Vec::new();
    }
    let Some(sprite) = player.movie.score.get_sprite(sprite_id) else { return Vec::new() };
    if !sprite.visible {
        return Vec::new();
    }
    let Some(member) = sprite
        .member
        .as_ref()
        .and_then(|m| player.movie.cast_manager.find_member_by_ref(m))
    else {
        return Vec::new();
    };
    let accepts_text = match &member.member_type {
        CastMemberType::Field(f) => f.editable || sprite.editable,
        CastMemberType::Text(t) => {
            t.info.as_ref().map_or(false, |i| i.editable) || sprite.editable
        }
        _ => false,
    } || crate::player::text_entry_members::is_text_entry(&member.name);
    if !accepts_text {
        return Vec::new();
    }
    let r = crate::player::score::get_concrete_sprite_rect(player, sprite);
    if r.right <= r.left || r.bottom <= r.top {
        return Vec::new();
    }
    let layout = crate::player::stage::stage_layout(player);
    crate::player::stage::movie_rect_to_canvas(
        [r.left as f64, r.top as f64, r.right as f64, r.bottom as f64],
        layout.draw_rect,
        player.movie.rect.width() as f64,
        player.movie.rect.height() as f64,
    )
    .to_vec()
}

/// The text entry under the given canvas point, or 0. Unlike the mouse hit
/// test, a non-editable Text member does not let the point fall through here
/// when it is a host-declared entry: the mouse passes through it, but it is
/// still the field the player tapped. Any other sprite that would take the
/// click on top of it hides it.
#[wasm_bindgen]
pub fn text_entry_sprite_at(x: f64, y: f64) -> i32 {
    reserve_player_ref(|player| {
        let (mx, my) = crate::player::stage::canvas_to_movie_coords(player, x, y);
        let (mx, my) = (mx as i32, my as i32);
        for channel in player
            .movie
            .score
            .get_sorted_channels(player.movie.current_frame)
            .iter()
            .rev()
        {
            let sprite = &channel.sprite;
            if !sprite.visible {
                continue;
            }
            let r = crate::player::score::get_concrete_sprite_rect(player, sprite);
            if mx < r.left || mx >= r.right || my < r.top || my >= r.bottom {
                continue;
            }
            if !text_entry_canvas_rect(player, sprite.number as i16).is_empty() {
                return sprite.number as i32;
            }
            if crate::player::score::concrete_sprite_hit_test(player, sprite, mx, my)
                && !crate::player::score::is_click_transparent_sprite(player, sprite)
            {
                return 0;
            }
        }
        0
    })
}

/// Canvas rect of the sprite if it accepts typed text, else empty. Lets a
/// touch frontend decide whether a tap should raise the on-screen keyboard.
#[wasm_bindgen]
pub fn sprite_text_entry_rect(sprite_id: i32) -> Vec<f64> {
    reserve_player_ref(|player| text_entry_canvas_rect(player, sprite_id as i16))
}

/// Canvas rect of the text entry that has the keyboard, else empty: the
/// keyboardFocusSprite when it accepts typed text, otherwise `opened_sprite`
/// (the sprite the frontend raised the keyboard for) when its member is a
/// host-declared text entry, since the movie never moves keyboard focus to
/// such a member. A touch frontend polls this to keep its keyboard proxy
/// over the field and to dismiss the keyboard once the field is gone.
#[wasm_bindgen]
pub fn focused_text_entry_rect(opened_sprite: i32) -> Vec<f64> {
    reserve_player_ref(|player| {
        let focused = text_entry_canvas_rect(player, player.keyboard_focus_sprite);
        if !focused.is_empty() || opened_sprite <= 0 {
            return focused;
        }
        let declared = player
            .movie
            .score
            .get_sprite(opened_sprite as i16)
            .and_then(|s| s.member.as_ref())
            .and_then(|m| player.movie.cast_manager.find_member_by_ref(m))
            .map_or(false, |m| crate::player::text_entry_members::is_text_entry(&m.name));
        if declared {
            text_entry_canvas_rect(player, opened_sprite as i16)
        } else {
            Vec::new()
        }
    })
}

/// Place the caret in an editable Field/Text at the given canvas coordinates.
/// `extend` mirrors a shift-click: extends from the existing anchor instead
/// of collapsing the selection.
#[wasm_bindgen]
pub fn field_set_caret_at(sprite_id: i32, canvas_x: f64, canvas_y: f64, extend: bool) {
    let mode = if extend {
        crate::player::keyboard_events::CaretAtMode::ExtendToAnchor
    } else {
        crate::player::keyboard_events::CaretAtMode::SetAndAnchor
    };
    let (mx, my) = reserve_player_ref(|player| {
        crate::player::stage::canvas_to_movie_coords(player, canvas_x, canvas_y)
    });
    crate::player::keyboard_events::set_caret_at_screen(
        sprite_id as i16, mx as i32, my as i32, mode,
    );
}

/// Continuation of a click-drag in an editable Field/Text — extends sel_end
/// to the position under the current pointer, sel_anchor unchanged.
#[wasm_bindgen]
pub fn field_drag_extend_to(sprite_id: i32, canvas_x: f64, canvas_y: f64) {
    let (mx, my) = reserve_player_ref(|player| {
        crate::player::stage::canvas_to_movie_coords(player, canvas_x, canvas_y)
    });
    crate::player::keyboard_events::set_caret_at_screen(
        sprite_id as i16, mx as i32, my as i32,
        crate::player::keyboard_events::CaretAtMode::DragExtend,
    );
}

/// Double-click word selection at the given canvas coordinates.
#[wasm_bindgen]
pub fn field_select_word_at(sprite_id: i32, canvas_x: f64, canvas_y: f64) {
    let (mx, my) = reserve_player_ref(|player| {
        crate::player::stage::canvas_to_movie_coords(player, canvas_x, canvas_y)
    });
    crate::player::keyboard_events::set_caret_at_screen(
        sprite_id as i16, mx as i32, my as i32,
        crate::player::keyboard_events::CaretAtMode::SelectWord,
    );
}

/// Triple-click line selection at the given canvas coordinates.
#[wasm_bindgen]
pub fn field_select_line_at(sprite_id: i32, canvas_x: f64, canvas_y: f64) {
    let (mx, my) = reserve_player_ref(|player| {
        crate::player::stage::canvas_to_movie_coords(player, canvas_x, canvas_y)
    });
    crate::player::keyboard_events::set_caret_at_screen(
        sprite_id as i16, mx as i32, my as i32,
        crate::player::keyboard_events::CaretAtMode::SelectLine,
    );
}

/// Whether a Field/Text sprite currently holds keyboard focus. Used by
/// frontend clipboard listeners to decide whether to intercept copy/paste.
#[wasm_bindgen]
pub fn is_field_focused() -> bool {
    reserve_player_ref(|player| {
        if player.keyboard_focus_sprite < 0 { return false; }
        let sprite_id = player.keyboard_focus_sprite as i16;
        let sprite = player.movie.score.get_sprite(sprite_id);
        let member = sprite
            .and_then(|s| s.member.as_ref())
            .and_then(|m| player.movie.cast_manager.find_member_by_ref(m));
        member.map_or(false, |m| matches!(&m.member_type,
            CastMemberType::Field(f) if f.editable
        ) || matches!(&m.member_type,
            CastMemberType::Text(t) if t.info.as_ref().map_or(false, |i| i.editable)
        ))
    })
}

/// Selected text from the focused editable Field/Text. Empty string if no
/// focus, no selection, or non-editable. Synchronous so it can be called
/// from a copy/cut event handler.
#[wasm_bindgen]
pub fn get_focused_field_selected_text() -> String {
    reserve_player_ref(|player| {
        if player.keyboard_focus_sprite < 0 { return String::new(); }
        let sprite_id = player.keyboard_focus_sprite as i16;
        let sprite = player.movie.score.get_sprite(sprite_id);
        let member = sprite
            .and_then(|s| s.member.as_ref())
            .and_then(|m| player.movie.cast_manager.find_member_by_ref(m));
        let Some(member) = member else { return String::new() };
        let (text, lo, hi) = match &member.member_type {
            CastMemberType::Field(f) if f.editable => {
                (&f.text, f.sel_start, f.sel_end)
            }
            CastMemberType::Text(t) if t.info.as_ref().map_or(false, |i| i.editable) => {
                (&t.text, t.sel_start, t.sel_end)
            }
            _ => return String::new(),
        };
        let len = text.len() as i32;
        let lo = lo.clamp(0, len).min(hi.clamp(0, len));
        let hi = lo.max(hi.clamp(0, len));
        // Snap to char boundaries before slicing. Caret indices are byte
        // positions into a UTF-8 string; if any prior path produced one
        // landing inside a multi-byte sequence (e.g. mid-ß), a raw slice
        // would panic.
        let mut lo_b = lo as usize;
        let mut hi_b = hi as usize;
        while lo_b < text.len() && !text.is_char_boundary(lo_b) { lo_b += 1; }
        while hi_b < text.len() && !text.is_char_boundary(hi_b) { hi_b += 1; }
        text[lo_b..hi_b].to_string()
    })
}

/// Select all text in the focused editable member (Cmd/Ctrl+A).
#[wasm_bindgen]
pub fn field_select_all() {
    reserve_player_mut(|player| {
        if player.keyboard_focus_sprite < 0 { return; }
        let sprite_id = player.keyboard_focus_sprite as i16;
        let sprite = player.movie.score.get_sprite(sprite_id);
        let Some(member_ref) = sprite.and_then(|s| s.member.clone()) else { return };
        let Some(member) = player.movie.cast_manager.find_mut_member_by_ref(&member_ref) else {
            return;
        };
        let (len, sel_start, sel_end, sel_anchor) = match &mut member.member_type {
            CastMemberType::Field(f) if f.editable => {
                (f.text.len() as i32, &mut f.sel_start, &mut f.sel_end, &mut f.sel_anchor)
            }
            CastMemberType::Text(t) if t.info.as_ref().map_or(false, |i| i.editable) => {
                (t.text.len() as i32, &mut t.sel_start, &mut t.sel_end, &mut t.sel_anchor)
            }
            _ => return,
        };
        *sel_start = 0;
        *sel_end = len;
        *sel_anchor = 0;
        player.text_selection_start = 0;
        player.text_selection_end = len.max(0) as u16;
    });
}

/// Delete the current selection in the focused editable member. Used by cut.
#[wasm_bindgen]
pub fn delete_focused_field_selection() {
    reserve_player_mut(|player| {
        if player.keyboard_focus_sprite < 0 { return; }
        let sprite_id = player.keyboard_focus_sprite as i16;
        let sprite = player.movie.score.get_sprite(sprite_id);
        let Some(member_ref) = sprite.and_then(|s| s.member.clone()) else { return };
        let Some(member) = player.movie.cast_manager.find_mut_member_by_ref(&member_ref) else {
            return;
        };
        let (text, sel_start, sel_end, sel_anchor) = match &mut member.member_type {
            CastMemberType::Field(f) if f.editable => (
                &mut f.text, &mut f.sel_start, &mut f.sel_end, &mut f.sel_anchor,
            ),
            CastMemberType::Text(t) if t.info.as_ref().map_or(false, |i| i.editable) => (
                &mut t.text, &mut t.sel_start, &mut t.sel_end, &mut t.sel_anchor,
            ),
            _ => return,
        };
        crate::player::keyboard_events::apply_text_insertion(text, sel_start, sel_end, sel_anchor, "");
        let s = *sel_start;
        let e = *sel_end;
        player.text_selection_start = s.max(0) as u16;
        player.text_selection_end = e.max(0) as u16;
    });
}

/// Update the VM-side mirror of the OS clipboard so Lingo `the clipBoard`
/// reads back what was last copied via the JS gesture event. The OS clipboard
/// itself remains the source of truth; this is purely so scripts can observe
/// what the user just copied/cut.
#[wasm_bindgen]
pub fn set_clipboard_mirror(text: String) {
    reserve_player_mut(|player| {
        player.clipboard_mirror = text;
    });
}

/// IME composition started — record the byte offset where the provisional
/// composition will begin (= current caret position, with any selection
/// already replaced). No-op if no editable member has focus.
#[wasm_bindgen]
pub fn ime_composition_start() {
    reserve_player_mut(|player| {
        if player.keyboard_focus_sprite < 0 { return; }
        let sprite_id = player.keyboard_focus_sprite as i16;
        let sprite = player.movie.score.get_sprite(sprite_id);
        let Some(member_ref) = sprite.and_then(|s| s.member.clone()) else { return };
        let Some(member) = player.movie.cast_manager.find_mut_member_by_ref(&member_ref) else {
            return;
        };
        let (text, sel_start, sel_end, sel_anchor) = match &mut member.member_type {
            CastMemberType::Field(f) if f.editable => (
                &mut f.text, &mut f.sel_start, &mut f.sel_end, &mut f.sel_anchor,
            ),
            CastMemberType::Text(t) if t.info.as_ref().map_or(false, |i| i.editable) => (
                &mut t.text, &mut t.sel_start, &mut t.sel_end, &mut t.sel_anchor,
            ),
            _ => return,
        };
        // Collapse any existing selection so the composition replaces it cleanly.
        if *sel_start != *sel_end {
            crate::player::keyboard_events::apply_text_insertion(text, sel_start, sel_end, sel_anchor, "");
        }
        let pos = (*sel_start).max(0);
        player.ime_composition = Some((pos, pos));
        player.text_selection_start = pos.max(0) as u16;
        player.text_selection_end = pos.max(0) as u16;
    });
}

/// IME composition update — replace the current provisional run with `text`.
/// Caret advances to the end of the new provisional text. No-op if no
/// composition is active.
#[wasm_bindgen]
pub fn ime_composition_update(text: String) {
    reserve_player_mut(|player| {
        let Some((start, end)) = player.ime_composition else { return };
        if player.keyboard_focus_sprite < 0 { return; }
        let sprite_id = player.keyboard_focus_sprite as i16;
        let sprite = player.movie.score.get_sprite(sprite_id);
        let Some(member_ref) = sprite.and_then(|s| s.member.clone()) else { return };
        let Some(member) = player.movie.cast_manager.find_mut_member_by_ref(&member_ref) else {
            return;
        };
        let (text_buf, sel_start, sel_end, sel_anchor) = match &mut member.member_type {
            CastMemberType::Field(f) if f.editable => (
                &mut f.text, &mut f.sel_start, &mut f.sel_end, &mut f.sel_anchor,
            ),
            CastMemberType::Text(t) if t.info.as_ref().map_or(false, |i| i.editable) => (
                &mut t.text, &mut t.sel_start, &mut t.sel_end, &mut t.sel_anchor,
            ),
            _ => return,
        };
        let len = text_buf.len() as i32;
        let lo = start.clamp(0, len) as usize;
        let hi = end.clamp(0, len) as usize;
        let hi = hi.max(lo);
        text_buf.replace_range(lo..hi, &text);
        let new_end = lo as i32 + text.len() as i32;
        *sel_start = new_end;
        *sel_end = new_end;
        *sel_anchor = new_end;
        player.ime_composition = Some((start, new_end));
        player.text_selection_start = new_end.max(0) as u16;
        player.text_selection_end = new_end.max(0) as u16;
    });
}

/// IME composition committed — `text` is the final string. Same replacement
/// as update, then clears composition state. No-op if no composition is active.
#[wasm_bindgen]
pub fn ime_composition_end(text: String) {
    ime_composition_update(text);
    reserve_player_mut(|player| {
        player.ime_composition = None;
    });
}

/// Insert text at the focused editable member's caret/selection. Used by
/// paste and IME commit.
#[wasm_bindgen]
pub fn paste_text_into_focused_field(text: String) {
    reserve_player_mut(|player| {
        if player.keyboard_focus_sprite < 0 { return; }
        let sprite_id = player.keyboard_focus_sprite as i16;
        let sprite = player.movie.score.get_sprite(sprite_id);
        let Some(member_ref) = sprite.and_then(|s| s.member.clone()) else { return };
        let Some(member) = player.movie.cast_manager.find_mut_member_by_ref(&member_ref) else {
            return;
        };
        let (target, sel_start, sel_end, sel_anchor) = match &mut member.member_type {
            CastMemberType::Field(f) if f.editable => (
                &mut f.text, &mut f.sel_start, &mut f.sel_end, &mut f.sel_anchor,
            ),
            CastMemberType::Text(t) if t.info.as_ref().map_or(false, |i| i.editable) => (
                &mut t.text, &mut t.sel_start, &mut t.sel_end, &mut t.sel_anchor,
            ),
            _ => return,
        };
        crate::player::keyboard_events::apply_text_insertion(target, sel_start, sel_end, sel_anchor, &text);
        let s = *sel_start;
        let e = *sel_end;
        player.text_selection_start = s.max(0) as u16;
        player.text_selection_end = e.max(0) as u16;
    });
}

// Inspector commands bypass the command queue to allow inspecting state
// while a breakpoint is active.

#[wasm_bindgen]
pub fn request_datum(datum_id: u32) {
    reserve_player_ref(|player| {
        if let Some(datum_ref) = player.allocator.get_datum_ref(datum_id as DatumId) {
            JsApi::dispatch_datum_snapshot(&datum_ref, player);
        }
    });
}

#[wasm_bindgen]
pub fn get_cast_chunk_list(cast_number: u32) -> JsValue {
    reserve_player_ref(|player| {
        JsApi::get_cast_chunk_list_for(player, cast_number).into()
    })
}

#[wasm_bindgen]
pub fn get_movie_top_level_chunks() -> JsValue {
    reserve_player_ref(|player| {
        JsApi::get_movie_top_level_chunks(player).into()
    })
}

#[wasm_bindgen]
pub fn get_chunk_bytes(cast_number: u32, chunk_id: u32) -> Option<Vec<u8>> {
    reserve_player_ref(|player| {
        JsApi::get_chunk_bytes(player, cast_number, chunk_id)
    })
}

#[wasm_bindgen]
pub fn get_parsed_chunk(cast_number: u32, chunk_id: u32) -> JsValue {
    reserve_player_ref(|player| {
        JsApi::get_parsed_chunk(player, cast_number, chunk_id).into()
    })
}

#[wasm_bindgen]
pub fn clear_debug_messages() {
    reserve_player_mut(|player| {
        player.debug_datum_refs.clear();
    });
}

#[wasm_bindgen]
pub fn set_eval_scope_index(index: i32) {
    reserve_player_mut(|player| {
        player.eval_scope_index = if index >= 0 { Some(index as u32) } else { None };
    });
}

#[wasm_bindgen]
pub fn request_script_instance_snapshot(script_instance_id: u32) {
    reserve_player_ref(|player| {
        JsApi::dispatch_script_instance_snapshot(
            if script_instance_id > 0 {
                Some(
                    player
                        .allocator
                        .get_script_instance_ref(script_instance_id)
                        .unwrap(),
                )
            } else {
                None
            },
            player,
        );
    });
}

#[wasm_bindgen]
pub fn subscribe_to_member(cast_lib: i32, cast_member: i32) {
    let member_ref = cast_member_ref(cast_lib, cast_member);
    reserve_player_mut(|player| {
        if !player.subscribed_member_refs.contains(&member_ref) {
            player.subscribed_member_refs.push(member_ref.clone());
        }
    });
    JsApi::dispatch_cast_member_changed(member_ref);
}

#[wasm_bindgen]
pub fn unsubscribe_from_member(cast_lib: i32, cast_member: i32) {
    let member_ref = cast_member_ref(cast_lib, cast_member);
    reserve_player_mut(|player| {
        player.subscribed_member_refs.retain(|x| x != &member_ref);
    });
}

#[wasm_bindgen]
pub fn trigger_alert_hook() {
    player_dispatch(PlayerVMCommand::TriggerAlertHook);
}

#[wasm_bindgen]
pub fn subscribe_to_channel_names() {
    crate::player::spawn_player_local(async {
        let player = unsafe { crate::player::player_mut() };

        player.is_subscribed_to_channel_names = true;
        // One message for all of them — see dispatch_all_channel_names.
        JsApi::dispatch_all_channel_names(player);
    });
}

/// The score inspector is showing: start pushing score snapshots, and send the
/// current one right away. Nothing is pushed while unsubscribed — a full score
/// snapshot is tens of thousands of objects and ordinary playback needs none of
/// it.
#[wasm_bindgen]
pub fn subscribe_to_score() {
    crate::player::spawn_player_local(async {
        let player = unsafe { crate::player::player_mut() };
        player.is_subscribed_to_score = true;
        JsApi::dispatch_score_changed();
    });
}

#[wasm_bindgen]
pub fn unsubscribe_from_score() {
    crate::player::spawn_player_local(async {
        let player = unsafe { crate::player::player_mut() };
        player.is_subscribed_to_score = false;
    });
}

/// Same deal per cast library: only the ones the cast inspector has expanded
/// get their member lists serialized.
#[wasm_bindgen]
pub fn subscribe_to_cast_member_list(cast_number: u32) {
    crate::player::spawn_player_local(async move {
        let player = unsafe { crate::player::player_mut() };
        player.subscribed_cast_member_lists.insert(cast_number);
        JsApi::dispatch_cast_member_list_changed(cast_number);
    });
}

#[wasm_bindgen]
pub fn unsubscribe_from_cast_member_list(cast_number: u32) {
    crate::player::spawn_player_local(async move {
        let player = unsafe { crate::player::player_mut() };
        player.subscribed_cast_member_lists.remove(&cast_number);
    });
}

#[wasm_bindgen]
pub fn unsubscribe_from_channel_names() {
    crate::player::spawn_player_local(async {
        let player = unsafe { crate::player::player_mut() };

        player.is_subscribed_to_channel_names = false;
    });
}

#[wasm_bindgen]
pub fn provide_net_task_data(task_id: u32, data: Vec<u8>) {
    // Directly fulfill the task without going through the command queue to avoid deadlock
    // This is safe because we only access the shared state which is behind a mutex
    crate::player::spawn_player_local(async move {
        let shared_state_arc =
            reserve_player_ref(|player| std::sync::Arc::clone(&player.net_manager.shared_state));
        let result = Ok(data);
        let mut shared_state = shared_state_arc.lock().await;
        shared_state.fulfill_task(task_id, result).await;
    });
}

#[wasm_bindgen]
pub fn provide_net_task_error(task_id: u32) {
    crate::player::spawn_player_local(async move {
        let shared_state_arc =
            reserve_player_ref(|player| std::sync::Arc::clone(&player.net_manager.shared_state));
        let result: player::net_task::NetResult = Err(4);
        let mut shared_state = shared_state_arc.lock().await;
        shared_state.fulfill_task(task_id, result).await;
    });
}

/// Receive a rendered Flash frame from JavaScript (Ruffle) and store it as a
/// per-sprite bitmap. Each Flash sprite has its own Ruffle player instance
/// (so multiple sprites that share a single Flash cast member can display
/// different frames at the same time — e.g. storyscramble's 3 story tiles
/// pinned to poster frames 2/4/6 of one shared SWF). The renderer reads
/// `flash_frame_buffers[sprite_num]` directly.
#[wasm_bindgen]
pub fn update_flash_frame(sprite_num: i32, width: u32, height: u32, rgba_data: &[u8]) {
    use player::bitmap::bitmap::{Bitmap, PaletteRef, get_system_default_palette};

    let expected_len = (width * height * 4) as usize;
    if rgba_data.len() != expected_len {
        warn!(
            "update_flash_frame: expected {} bytes, got {}",
            expected_len, rgba_data.len()
        );
        return;
    }

    let mut bitmap = Bitmap::new(
        width as u16,
        height as u16,
        32,
        32,
        8, // alpha depth
        PaletteRef::BuiltIn(get_system_default_palette()),
    );
    bitmap.data = rgba_data.to_vec();
    bitmap.use_alpha = true;

    unsafe {
        // Nested `#movie` sub-player Flash: a synthetic key encodes
        // (player_id, local_channel). Route the captured frame into THAT sub's
        // flash_frame_buffers so its own draw_frame composites it into the sub
        // stage — not the host's buffers.
        if let Some((pid, ch)) = crate::player::decode_nested_flash_key(sprite_num) {
            if let Some(sub) = crate::player::NESTED_PLAYERS
                .get_mut(pid.wrapping_sub(1))
                .and_then(|o| o.as_mut())
            {
                if let Some(&existing_ref) = sub.flash_frame_buffers.get(&ch) {
                    sub.bitmap_manager.replace_bitmap(existing_ref, bitmap);
                } else {
                    let bitmap_ref = sub.bitmap_manager.add_bitmap(bitmap);
                    sub.flash_frame_buffers.insert(ch, bitmap_ref);
                }
            }
            return;
        }

        if let Some(player) = PLAYER_OPT.as_mut() {
            let key = sprite_num as i16;

            // Off-screen Flash-as-3D-texture (synthetic negative sprite number):
            // route the captured frame into the named W3D texture rather than the
            // on-stage frame buffer. The incremental texture upload skips re-upload
            // when the byte length is unchanged, so re-pushing a static SWF frame
            // every RAF is cheap. See player.flash_texture_targets.
            if let Some((member_ref, tex_name)) = player.flash_texture_targets.get(&key).cloned() {
                let mut tex_data = Vec::with_capacity(8 + rgba_data.len());
                tex_data.extend_from_slice(&width.to_le_bytes());
                tex_data.extend_from_slice(&height.to_le_bytes());
                tex_data.extend_from_slice(rgba_data);
                if let Some(member) = player.movie.cast_manager.find_mut_member_by_ref(&member_ref) {
                    if let Some(w3d) = member.member_type.as_shockwave3d_mut() {
                        if let Some(scene) = w3d.scene_mut() {
                            // Only bump the content version when the pixels actually
                            // change size (cheap static-SWF guard mirroring the
                            // renderer's length-based incremental check).
                            let changed = scene.texture_images.get(&Symbol::from_str(&tex_name))
                                .map_or(true, |old| old.len() != tex_data.len());
                            scene.texture_images.insert(Symbol::from_str(&tex_name.clone()), tex_data);
                            if changed {
                                scene.texture_content_version += 1;
                            }
                        }
                    }
                }
                return;
            }

            if let Some(&existing_ref) = player.flash_frame_buffers.get(&key) {
                // Replace existing bitmap to reuse the BitmapRef.
                player.bitmap_manager.replace_bitmap(existing_ref, bitmap);
            } else {
                let bitmap_ref = player.bitmap_manager.add_bitmap(bitmap);
                player.flash_frame_buffers.insert(key, bitmap_ref);
            }
        }
    }
}

// Flash-to-Lingo callback mechanism
#[wasm_bindgen]
pub fn trigger_lingo_callback(sprite_num: i32, handler_name: String, args: JsValue) -> bool {
    use director::lingo::datum::Datum;

    let arg_refs = if js_sys::Array::is_array(&args) {
        let array = js_sys::Array::from(&args);
        let mut refs = Vec::new();
        for i in 0..array.length() {
            let item = array.get(i);
            let datum = if let Some(s) = item.as_string() {
                Datum::String(s)
            } else if let Some(n) = item.as_f64() {
                Datum::Float(n)
            } else {
                Datum::Void
            };
            refs.push(player::player_alloc_datum(datum));
        }
        refs
    } else {
        let datum = if let Some(s) = args.as_string() {
            Datum::String(s)
        } else if let Some(n) = args.as_f64() {
            Datum::Float(n)
        } else {
            Datum::Void
        };
        vec![player::player_alloc_datum(datum)]
    };

    player_dispatch_with_result(PlayerVMCommand::TriggerFlashCallback {
        sprite_num,
        handler_name: Symbol::from_str(&handler_name),
        args: arg_refs,
    })
}

/// Convert a JsValue to a DatumRef, handling objects as PropLists
fn js_value_to_datum_ref(item: &JsValue) -> player::datum_ref::DatumRef {
    js_value_to_datum_ref_with_flash(item, 1, 1)
}

fn js_value_to_datum_ref_with_flash(item: &JsValue, flash_cast_lib: i32, flash_cast_member: i32) -> player::datum_ref::DatumRef {
    use director::lingo::datum::{Datum, DatumType};

    if item.is_null() || item.is_undefined() {
        return player::player_alloc_datum(Datum::Void);
    }
    if let Some(s) = item.as_string() {
        return player::player_alloc_datum(Datum::String(s));
    }
    if let Some(n) = item.as_f64() {
        if n.fract() == 0.0 && n >= i32::MIN as f64 && n <= i32::MAX as f64 {
            return player::player_alloc_datum(Datum::Int(n as i32));
        } else {
            return player::player_alloc_datum(Datum::Float(n));
        }
    }
    if let Some(b) = item.as_bool() {
        return player::player_alloc_datum(Datum::Int(if b { 1 } else { 0 }));
    }
    // Check for arrays before objects (arrays are also objects in JS)
    if js_sys::Array::is_array(item) {
        let array = js_sys::Array::from(item);
        let mut items = std::collections::VecDeque::new();
        for i in 0..array.length() {
            let val = array.get(i);
            items.push_back(js_value_to_datum_ref_with_flash(&val, flash_cast_lib, flash_cast_member));
        }
        // Use XmlChildNodes type for 0-based indexing (Flash arrays are 0-based)
        return player::player_alloc_datum(Datum::List(DatumType::XmlChildNodes, items, false));
    }
    if item.is_object() {
        let obj = js_sys::Object::from(item.clone());

        // Check for __dirplayer_stored_path - this is a Flash object reference
        if let Ok(stored_path) = js_sys::Reflect::get(&obj, &JsValue::from_str("__dirplayer_stored_path")) {
            if let Some(path) = stored_path.as_string() {
                let flash_ref = director::lingo::datum::FlashObjectRef::from_path_with_member(&path, flash_cast_lib, flash_cast_member);
                return player::player_alloc_datum(Datum::FlashObjectRef(flash_ref));
            }
        }

        // Convert JS object to PropList
        let entries = js_sys::Object::entries(&obj);
        let mut props: std::collections::VecDeque<(player::datum_ref::DatumRef, player::datum_ref::DatumRef)> = std::collections::VecDeque::new();
        let mut flash_type: Option<String> = None;

        for i in 0..entries.length() {
            let entry = js_sys::Array::from(&entries.get(i));
            let key = entry.get(0).as_string().unwrap_or_default();
            let val = entry.get(1);

            if key == "#type" {
                flash_type = val.as_string();
                continue;
            }

            let key_ref = player::player_alloc_datum(Datum::Symbol(Symbol::from_str(&key)));
            let val_ref = js_value_to_datum_ref_with_flash(&val, flash_cast_lib, flash_cast_member);
            props.push_back((key_ref, val_ref));
        }

        // Store the type as a #type property if present
        if let Some(t) = flash_type {
            let key_ref = player::player_alloc_datum(Datum::Symbol(Symbol::from_str("#type")));
            let val_ref = player::player_alloc_datum(Datum::String(t));
            props.push_front((key_ref, val_ref));
        }

        return player::player_alloc_datum(Datum::PropList(props, false));
    }
    player::player_alloc_datum(Datum::Void)
}

#[wasm_bindgen]
pub fn trigger_lingo_callback_on_script(cast_lib: i32, cast_member: i32, handler_name: String, args: String, flash_cast_lib: i32, flash_cast_member: i32) -> bool {
    use director::lingo::datum::Datum;

    let args_js_value = match js_sys::JSON::parse(&args) {
        Ok(val) => val,
        Err(_) => return false,
    };

    let mut arg_refs = Vec::new();

    // Prepend oCaller (the calling object reference) - Director handlers expect this as first arg
    arg_refs.push(player::player_alloc_datum(Datum::Void));

    if js_sys::Array::is_array(&args_js_value) {
        let array = js_sys::Array::from(&args_js_value);
        for i in 0..array.length() {
            let item = array.get(i);
            let datum_ref = js_value_to_datum_ref_with_flash(&item, flash_cast_lib, flash_cast_member);
            arg_refs.push(datum_ref);
        }
    } else {
        return false;
    }


    player_dispatch_with_result(PlayerVMCommand::TriggerLingoCallbackOnScript {
        cast_lib,
        cast_member,
        handler_name: Symbol::from_str(&handler_name),
        args: arg_refs,
    })
}

/// Flash `LocalConnection.send(connName, method, …args)` forwarded from the
/// Ruffle fork's AVM1 hook. Routes to the Lingo handler a Director-created
/// LocalConnection registered via `setCallback` (connName → lc_path →
/// (handler, target)), dispatched to the exact target instance so `me` is
/// correct. Returns false for a connection dirplayer doesn't own — the caller
/// (fork) has already run Ruffle's normal routing, so a real SWF↔SWF
/// LocalConnection is unaffected. Neopets DGS uses this for the encrypted-score
/// / protocol channel (`send("gObjLC", "createESCORE", score)`).
#[wasm_bindgen]
pub fn local_connection_send(
    connection_name: String,
    method_name: String,
    args_json: String,
) -> bool {
    use director::lingo::datum::Datum;

    let params = player::reserve_player_ref(|player| {
        let lc_path = player.flash_lc_connections.get(&connection_name)?.clone();
        let cb = player.flash_lc_callbacks.get(&(lc_path, method_name.clone()))?;
        Some(cb.clone())
    });
    let (handler, target) = match params {
        Some(p) => p,
        None => return false, // not dirplayer-owned — Ruffle handled it normally
    };

    let args_js_value = match js_sys::JSON::parse(&args_json) {
        Ok(v) => v,
        Err(_) => return false,
    };
    let mut arg_refs = Vec::new();
    // Director LocalConnection callback shape: `on <handler> me, aInfo, aMessage`.
    // aInfo is a status/info arg Director supplies; pass VOID.
    arg_refs.push(player::player_alloc_datum(Datum::Void));
    if js_sys::Array::is_array(&args_js_value) {
        let array = js_sys::Array::from(&args_js_value);
        for i in 0..array.length() {
            let item = array.get(i);
            arg_refs.push(js_value_to_datum_ref(&item));
        }
    }

    player_dispatch_with_result(PlayerVMCommand::TriggerLocalConnectionCallback {
        target,
        handler_name: handler,
        args: arg_refs,
    })
}

/// Dispatch a Flash `getURL("event: …")` body into Director's event chain.
///
/// Called from the JS Flash bridge whenever a SWF tries to navigate to a
/// `event:`-scheme URL — Director's Flash Asset Xtra convention for sending a
/// Lingo message back to the host movie.
///
/// The first whitespace-delimited token is the handler name. The remainder is
/// the argument list, which Director's Flash Asset Xtra spells as a normal
/// Lingo argument list — comma-separated literals. age_of_speed's off-game SWF
/// builds `event:flash_start "1","1","0","1","1","0","1"` for
/// `on flash_start me, fRaceId, fAmbientationId, …`; splitting that on
/// whitespace yielded ONE String argument and left every real parameter VOID
/// (`member(179 + gLevelID)` then resolved to an empty slot).
///
/// Quoting is significant and must be preserved: a quoted `"1"` stays a
/// String, because these scripts compare against string literals
/// (`if fGenericHelp = "1"`, `if fAudioState = "0"`) — coercing it to Int
/// would silently break those tests.
///
/// Bodies with no comma keep the older whitespace tokenisation, so `send #done`
/// still invokes `on send` with `#done` as its first arg — `send` is not a
/// keyword, it's just the most common handler name games define for routing to
/// sendSprite / sendAllSprites (e.g. storyscramble's BehaviorScript 24).
///
/// `cast_lib` / `cast_member` identify the Flash member that fired the
/// navigation, so a future revision can target the host sprite first; for now
/// the dispatch is global via `player_invoke_global_event`.
///
/// Returns true when the body was understood and queued, false when the form
/// is unrecognised (caller may then fall through to a real navigation).
#[wasm_bindgen]
pub fn dispatch_flash_event(cast_lib: i32, cast_member: i32, body: String) -> bool {
    use director::lingo::datum::Datum;

    let trimmed = body.trim();
    let mut tokens = trimmed.split_whitespace();
    let Some(handler_token) = tokens.next() else {
        warn!("[dispatch_flash_event] empty event body: {:?}", body);
        return false;
    };
    // The handler token MAY have a leading `#` in Director's UI conventions
    // (e.g. `event: #done`), but the canonical `event: send …` form uses a
    // bare identifier. Strip the prefix in either case so handler lookup
    // matches the script-side spelling.
    let handler_name = handler_token.trim_start_matches('#').to_string();

    // Everything after the handler token is the argument list.
    let rest = trimmed[handler_token.len()..].trim();

    // Split on commas that are OUTSIDE double quotes — an argument may legally
    // contain one (`flash_openURL "http://host/p?a=1,2"`).
    let mut raw_args: Vec<String> = Vec::new();
    if !rest.is_empty() {
        let mut current = String::new();
        let mut in_quotes = false;
        for ch in rest.chars() {
            match ch {
                '"' => {
                    in_quotes = !in_quotes;
                    current.push(ch);
                }
                ',' if !in_quotes => {
                    raw_args.push(current.trim().to_string());
                    current.clear();
                }
                _ => current.push(ch),
            }
        }
        raw_args.push(current.trim().to_string());

        // No commas at all: fall back to the historical whitespace split so
        // legacy space-separated bodies keep working. An unquoted single token
        // is unaffected either way; a *quoted* one must stay whole.
        if raw_args.len() == 1 && !raw_args[0].starts_with('"') {
            raw_args = rest.split_whitespace().map(|s| s.to_string()).collect();
        }
    }

    let mut arg_refs: Vec<player::datum_ref::DatumRef> = Vec::new();
    for tok in raw_args {
        // Token typing matches what Director's interpreter would produce
        // when re-tokenising the event body before invoking the handler:
        // - double-quoted → String, verbatim (quoting wins over numeric look)
        // - leading `#` → Symbol
        // - parses as i32 / f64 → Int / Float
        // - otherwise → String (downstream handlers can `value()` / `integer()`)
        let datum = if tok.len() >= 2 && tok.starts_with('"') && tok.ends_with('"') {
            Datum::String(tok[1..tok.len() - 1].to_string())
        } else if let Some(sym) = tok.strip_prefix('#') {
            Datum::Symbol(Symbol::from_str(sym))
        } else if let Ok(n) = tok.parse::<i32>() {
            Datum::Int(n)
        } else if let Ok(f) = tok.parse::<f64>() {
            Datum::Float(f)
        } else {
            Datum::String(tok.to_string())
        };
        arg_refs.push(player::player_alloc_datum(datum));
    }

    player_dispatch(PlayerVMCommand::DispatchFlashEvent {
        cast_lib,
        cast_member,
        handler_name: Symbol::from_str(&handler_name),
        args: arg_refs,
    });
    true
}

/// Execute a `getURL("lingo: …")` navigation body from a Flash SWF as a
/// Lingo command, matching Director's Flash Asset Xtra convention.
///
/// Director's Flash sprite interprets a `getURL` whose URL begins with the
/// `lingo:` scheme by evaluating the remainder as a Lingo command in the
/// movie's global handler context — exactly like `do "…"`. Pengapop's
/// titleScreen SWF uses this for every button: the Play button navigates to
/// `lingo:startGameTimed`, the hover/click sounds to
/// `lingo:bdPlaySound(#generalSound,"tink")`, etc.
///
/// The body is everything after the `lingo:` scheme; we run it through the
/// same `eval_lingo_command` path the debugger console and `do` use, so it
/// supports bare handler calls (`startGameTimed`) and calls with args
/// (`bdPlaySound(#generalSound,"tink")`). Returns true so the JS caller can
/// swallow the navigation (nothing should actually open a URL).
#[wasm_bindgen]
pub fn dispatch_flash_lingo(body: String) -> bool {
    let trimmed = body.trim().to_string();
    if trimmed.is_empty() {
        warn!("[dispatch_flash_lingo] empty lingo body");
        return false;
    }
    // Run asynchronously (like eval_command): the caller is inside a
    // synchronous Flash mouse-event forward, so we must let the current
    // command unwind before reserving the player to run the handler.
    crate::player::spawn_player_local(async move {
        let result = eval_lingo_command(trimmed).await;
        if let Err(err) = result {
            reserve_player_ref(|player| {
                JsApi::dispatch_script_error(player, &err);
            });
        }
    });
    true
}

#[wasm_bindgen]
pub fn set_lingo_script_property(cast_lib: i32, cast_member: i32, prop_name: String, value: JsValue) -> bool {
    use director::lingo::datum::Datum;

    let datum = if let Some(s) = value.as_string() {
        Datum::String(s)
    } else if let Some(n) = value.as_f64() {
        if n.fract() == 0.0 && n >= i32::MIN as f64 && n <= i32::MAX as f64 {
            Datum::Int(n as i32)
        } else {
            Datum::Float(n)
        }
    } else if let Some(b) = value.as_bool() {
        Datum::Int(if b { 1 } else { 0 })
    } else {
        Datum::Void
    };

    let value_ref = player::player_alloc_datum(datum);

    player_dispatch_with_result(PlayerVMCommand::SetLingoScriptProperty {
        cast_lib,
        cast_member,
        prop_name: Symbol::from_str(&prop_name),
        value: value_ref,
    })
}

fn player_dispatch_with_result(command: PlayerVMCommand) -> bool {
    player_dispatch(command);
    true
}

// Eval command bypasses the command queue to allow evaluating expressions
// while a breakpoint is active (e.g., inspecting variables in the debugger).

#[wasm_bindgen]
pub fn eval_command(command: String) {
    crate::player::spawn_player_local(async move {
        JsApi::dispatch_debug_message(&command);
        let result = eval_lingo_command(command).await;
        if let Err(err) = result {
            reserve_player_ref(|player| {
                JsApi::dispatch_script_error(player, &err);
            });
        }
    });
}

/// Check if WebGL2 is supported in the browser
#[wasm_bindgen]
pub fn is_webgl2_supported() -> bool {
    rendering_gpu::is_webgl2_supported()
}

/// Set glyph rendering preference for text/field members.
/// Values: "auto" (default), "bitmap" (PFR atlas), "native" (Canvas2D fillText),
///         "outline" (force outline rasterization, skip PFR bitmap strikes — needs clear_font_cache)
#[wasm_bindgen]
pub fn set_glyph_preference(mode: &str) {
    use player::font::{GlyphPreference, set_glyph_preference as set_pref};
    let pref = match mode.to_lowercase().as_str() {
        "bitmap" => GlyphPreference::Bitmap,
        "native" => GlyphPreference::Native,
        "outline" => GlyphPreference::Outline,
        _ => GlyphPreference::Auto,
    };
    set_pref(pref);
}

/// Get the current glyph rendering preference.
#[wasm_bindgen]
pub fn get_glyph_preference() -> String {
    use player::font::{GlyphPreference, get_glyph_preference as get_pref};
    match get_pref() {
        GlyphPreference::Auto => "auto".to_string(),
        GlyphPreference::Bitmap => "bitmap".to_string(),
        GlyphPreference::Native => "native".to_string(),
        GlyphPreference::Outline => "outline".to_string(),
    }
}

/// Clear the font cache so fonts will be re-rasterized on next use.
/// Call this after set_glyph_preference("outline") to see the effect.
#[wasm_bindgen]
pub fn clear_font_cache() {
    reserve_player_mut(|player| {
        let count = player.font_manager.font_cache.len();
        player.font_manager.font_cache.clear();
        player.font_manager.fonts.clear();
        player.font_manager.font_by_id.clear();
        player.font_manager.font_counter = 0;
        debug!("[clear_font_cache] Cleared {} cached fonts. Reload movie to re-rasterize.", count);
    });
}

/// Get the current renderer backend name
#[wasm_bindgen]
pub fn get_renderer_backend() -> String {
    use rendering_gpu::Renderer;
    rendering::with_renderer_mut(|renderer_lock| {
        if let Some(renderer) = renderer_lock {
            renderer.backend_name().to_string()
        } else {
            "none".to_string()
        }
    })
}

/// Download raw W3D/IFX data for external testing
#[wasm_bindgen(js_name = "exportW3dRaw")]
pub fn export_w3d_raw(cast_lib: i32, cast_member: i32) {
    reserve_player_ref(|player| {
        let member_ref = CastMemberRef { cast_lib, cast_member };
        let member = match player.movie.cast_manager.find_member_by_ref(&member_ref) {
            Some(m) => m,
            None => return,
        };
        let w3d = match member.member_type.as_shockwave3d() {
            Some(w) => w,
            None => return,
        };
        // Find IFX start in the raw data
        let data = &w3d.w3d_data;
        let ifx_magic = [0x49u8, 0x46, 0x58, 0x00];
        let offset = (0..data.len().min(256)).find(|&i| i + 4 <= data.len() && data[i..i+4] == ifx_magic);
        if let Some(off) = offset {
            let ifx_data = &data[off..];
            trigger_browser_download(&format!("member_{}_{}.w3d", cast_lib, cast_member), ifx_data, "application/octet-stream");
            debug!("Exported {} bytes of IFX data (offset {} in {} byte XMED)", ifx_data.len(), off, data.len());
        } else {
            debug!("No IFX magic found in W3D data");
        }
    });
}

#[wasm_bindgen(js_name = "exportW3dObj")]
pub fn export_w3d_obj(cast_lib: i32, cast_member: i32) {
    reserve_player_ref(|player| {
        let member_ref = CastMemberRef { cast_lib, cast_member };
        let member = match player.movie.cast_manager.find_member_by_ref(&member_ref) {
            Some(m) => m,
            None => {
                web_sys::console::error_1(&format!("Member {}:{} not found", cast_lib, cast_member).into());
                return;
            }
        };
        let w3d = match member.member_type.as_shockwave3d() {
            Some(w) => w,
            None => {
                web_sys::console::error_1(&"Not a Shockwave3D member".into());
                return;
            }
        };
        let scene = match &w3d.parsed_scene {
            Some(s) => s,
            None => {
                web_sys::console::error_1(&"No parsed 3D scene".into());
                return;
            }
        };

        let name = if member.name.is_empty() {
            format!("member_{}_{}", cast_lib, cast_member)
        } else {
            member.name.replace(' ', "_")
        };

        // Build ZIP containing OBJ + MTL + GLB + textures
        let mtl_filename = format!("{}.mtl", name);
        let obj_data = scene.export_obj_with_mtl(&mtl_filename);
        let mtl_data = scene.export_mtl(&mtl_filename);
        let glb_data = crate::director::chunks::w3d::gltf_export::export_glb(scene);

        let obj_filename = format!("{}.obj", name);
        let glb_filename = format!("{}.glb", name);
        let zip_data = build_zip_with_glb(
            &obj_filename, obj_data.as_bytes(),
            &mtl_filename, mtl_data.as_bytes(),
            &glb_filename, &glb_data,
            &scene.texture_images,
        );

        trigger_browser_download(&format!("{}.zip", name), &zip_data, "application/zip");

        debug!(
            "Exported {}.obj ({} bytes), {}.mtl ({} bytes), {}.glb ({} bytes), {} textures",
            name, obj_data.len(), name, mtl_data.len(), name, glb_data.len(), scene.texture_images.len()
        );
    });
}

/// List all Shockwave3D members in the movie (for use with exportW3dObj)
#[wasm_bindgen(js_name = "listW3dMembers")]
pub fn list_w3d_members() -> String {
    reserve_player_ref(|player| {
        let mut result = String::new();
        for (lib_idx, cast) in player.movie.cast_manager.casts.iter().enumerate() {
            for (_, member) in cast.members.iter() {
                if member.member_type.as_shockwave3d().is_some() {
                    let line = format!(
                        "castLib {}  member {} \"{}\"  (call wasm.exportW3dObj({}, {}) to download)\n",
                        lib_idx + 1, member.number, member.name,
                        lib_idx + 1, member.number
                    );
                    result.push_str(&line);
                }
            }
        }
        if result.is_empty() {
            result = "No Shockwave3D members found.".to_string();
        }
        debug!("{}", result);
        result
    })
}

/// Build a minimal uncompressed ZIP file containing OBJ + MTL + textures
fn build_zip_with_glb(
    obj_name: &str, obj_data: &[u8],
    mtl_name: &str, mtl_data: &[u8],
    glb_name: &str, glb_data: &[u8],
    textures: &std::collections::HashMap<crate::player::symbols::symbol::Symbol, Vec<u8>>,
) -> Vec<u8> {
    let mut files: Vec<(String, &[u8])> = Vec::new();
    files.push((obj_name.to_string(), obj_data));
    files.push((mtl_name.to_string(), mtl_data));
    files.push((glb_name.to_string(), glb_data));

    for (tex_name, image_data) in textures {
        let tex_name = tex_name.as_str();
        let ext = if image_data.len() >= 2 && image_data[0] == 0xFF && image_data[1] == 0xD8 {
            "jpg"
        } else if image_data.len() >= 2 && image_data[0] == 0x89 && image_data[1] == 0x50 {
            "png"
        } else {
            "bin"
        };
        files.push((format!("{}.{}", tex_name, ext), image_data));
    }

    build_zip_files(&files)
}

/// Build a minimal uncompressed (stored) ZIP from a list of (name, bytes).
fn build_zip_files(files: &[(String, &[u8])]) -> Vec<u8> {
    let mut zip = Vec::new();
    let mut central_dir = Vec::new();
    let mut offsets: Vec<u32> = Vec::new();

    // Write local file headers + data
    for (name, data) in files {
        offsets.push(zip.len() as u32);
        let name_bytes = name.as_bytes();
        let crc = crc32(data);

        // Local file header (0x04034b50)
        zip.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]); // signature
        zip.extend_from_slice(&20u16.to_le_bytes()); // version needed
        zip.extend_from_slice(&0u16.to_le_bytes());  // flags
        zip.extend_from_slice(&0u16.to_le_bytes());  // compression (0=stored)
        zip.extend_from_slice(&0u16.to_le_bytes());  // mod time
        zip.extend_from_slice(&0u16.to_le_bytes());  // mod date
        zip.extend_from_slice(&crc.to_le_bytes());   // crc32
        zip.extend_from_slice(&(data.len() as u32).to_le_bytes()); // compressed size
        zip.extend_from_slice(&(data.len() as u32).to_le_bytes()); // uncompressed size
        zip.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes()); // name length
        zip.extend_from_slice(&0u16.to_le_bytes());  // extra length
        zip.extend_from_slice(name_bytes);
        zip.extend_from_slice(data);
    }

    // Write central directory
    let cd_offset = zip.len() as u32;
    for (i, (name, data)) in files.iter().enumerate() {
        let name_bytes = name.as_bytes();
        let crc = crc32(data);

        central_dir.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]); // signature
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central_dir.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central_dir.extend_from_slice(&0u16.to_le_bytes());  // flags
        central_dir.extend_from_slice(&0u16.to_le_bytes());  // compression
        central_dir.extend_from_slice(&0u16.to_le_bytes());  // mod time
        central_dir.extend_from_slice(&0u16.to_le_bytes());  // mod date
        central_dir.extend_from_slice(&crc.to_le_bytes());   // crc32
        central_dir.extend_from_slice(&(data.len() as u32).to_le_bytes()); // compressed size
        central_dir.extend_from_slice(&(data.len() as u32).to_le_bytes()); // uncompressed size
        central_dir.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes()); // name length
        central_dir.extend_from_slice(&0u16.to_le_bytes());  // extra length
        central_dir.extend_from_slice(&0u16.to_le_bytes());  // comment length
        central_dir.extend_from_slice(&0u16.to_le_bytes());  // disk number
        central_dir.extend_from_slice(&0u16.to_le_bytes());  // internal attrs
        central_dir.extend_from_slice(&0u32.to_le_bytes());  // external attrs
        central_dir.extend_from_slice(&offsets[i].to_le_bytes()); // local header offset
        central_dir.extend_from_slice(name_bytes);
    }

    zip.extend_from_slice(&central_dir);

    // End of central directory
    zip.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]); // signature
    zip.extend_from_slice(&0u16.to_le_bytes());  // disk number
    zip.extend_from_slice(&0u16.to_le_bytes());  // cd disk number
    zip.extend_from_slice(&(files.len() as u16).to_le_bytes()); // entries on disk
    zip.extend_from_slice(&(files.len() as u16).to_le_bytes()); // total entries
    zip.extend_from_slice(&(central_dir.len() as u32).to_le_bytes()); // cd size
    zip.extend_from_slice(&cd_offset.to_le_bytes()); // cd offset
    zip.extend_from_slice(&0u16.to_le_bytes());  // comment length

    zip
}

/// Simple CRC32 (used for ZIP file entries)
fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFFFFFF;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB88320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn trigger_browser_download(filename: &str, data: &[u8], mime_type: &str) {
    use js_sys::{Array, Uint8Array};
    use wasm_bindgen::JsCast;

    let uint8_array = Uint8Array::new_with_length(data.len() as u32);
    uint8_array.copy_from(data);

    let array = Array::new();
    array.push(&uint8_array.buffer());

    let options = web_sys::BlobPropertyBag::new();
    options.set_type(mime_type);

    let blob = match web_sys::Blob::new_with_buffer_source_sequence_and_options(&array, &options) {
        Ok(b) => b,
        Err(_) => return,
    };

    let url = match web_sys::Url::create_object_url_with_blob(&blob) {
        Ok(u) => u,
        Err(_) => return,
    };

    let window = match web_sys::window() {
        Some(w) => w,
        None => return,
    };
    let document = match window.document() {
        Some(d) => d,
        None => return,
    };
    let a = match document.create_element("a") {
        Ok(el) => el,
        Err(_) => return,
    };

    let _ = a.set_attribute("href", &url);
    let _ = a.set_attribute("download", filename);
    let _ = a.set_attribute("style", "display:none");

    let body = match document.body() {
        Some(b) => b,
        None => return,
    };
    let _ = body.append_child(&a);

    if let Some(html_el) = a.dyn_ref::<web_sys::HtmlElement>() {
        html_el.click();
    }

    let _ = body.remove_child(&a);
    let _ = web_sys::Url::revoke_object_url(&url);
}

// ============================================================================
// MCP (Model Context Protocol) functions for VM debugging
// These functions return JSON strings and are used by the MCP server
// ============================================================================

#[wasm_bindgen]
pub fn mcp_list_scripts(cast_lib: i32, limit: i32, offset: i32) -> String {
    reserve_player_ref(|player| {
        let cast_lib_opt = if cast_lib < 0 { None } else { Some(cast_lib) };
        let limit_opt = if limit < 0 { None } else { Some(limit as usize) };
        let offset_opt = if offset < 0 { None } else { Some(offset as usize) };
        player::mcp::mcp_list_scripts(player, cast_lib_opt, limit_opt, offset_opt)
    })
}

#[wasm_bindgen]
pub fn mcp_get_script(cast_lib: i32, cast_member: i32) -> String {
    reserve_player_ref(|player| player::mcp::mcp_get_script(player, cast_lib, cast_member))
}

#[wasm_bindgen]
pub fn mcp_disassemble_handler(cast_lib: i32, cast_member: i32, handler_name: String) -> String {
    reserve_player_ref(|player| {
        player::mcp::mcp_disassemble_handler(player, cast_lib, cast_member, &handler_name)
    })
}

#[wasm_bindgen]
pub fn mcp_decompile_handler(cast_lib: i32, cast_member: i32, handler_name: String) -> String {
    reserve_player_ref(|player| {
        player::mcp::mcp_decompile_handler(player, cast_lib, cast_member, &handler_name)
    })
}

#[wasm_bindgen]
pub fn mcp_get_call_stack(depth: i32, include_locals: bool) -> String {
    reserve_player_ref(|player| {
        let depth_opt = if depth < 0 { None } else { Some(depth as usize) };
        player::mcp::mcp_get_call_stack(player, depth_opt, include_locals)
    })
}

#[wasm_bindgen]
pub fn mcp_get_context() -> String {
    reserve_player_ref(|player| player::mcp::mcp_get_context(player))
}

#[wasm_bindgen]
pub fn mcp_get_execution_state() -> String {
    reserve_player_ref(|player| player::mcp::mcp_get_execution_state(player))
}

#[wasm_bindgen]
pub fn mcp_get_globals() -> String {
    reserve_player_ref(|player| player::mcp::mcp_get_globals(player))
}

#[wasm_bindgen]
pub fn mcp_get_locals(scope_index: i32) -> String {
    reserve_player_ref(|player| {
        let index = if scope_index < 0 {
            None
        } else {
            Some(scope_index as usize)
        };
        player::mcp::mcp_get_locals(player, index)
    })
}

#[wasm_bindgen]
pub fn mcp_inspect_datum(datum_id: u32) -> String {
    reserve_player_ref(|player| player::mcp::mcp_inspect_datum(player, datum_id as usize))
}

#[wasm_bindgen]
pub fn mcp_list_cast_libs() -> String {
    reserve_player_ref(|player| player::mcp::mcp_list_cast_libs(player))
}

#[wasm_bindgen]
pub fn mcp_get_console_output(last_n_lines: usize) -> String {
    let lines = reserve_player_ref(|player| {
        player
            .console
            .read_tail(last_n_lines) 
    });
    return lines;
}


#[wasm_bindgen]
pub fn mcp_list_cast_members(cast_lib: i32) -> String {
    reserve_player_ref(|player| {
        let lib = if cast_lib < 0 { None } else { Some(cast_lib) };
        player::mcp::mcp_list_cast_members(player, lib)
    })
}

#[wasm_bindgen]
pub fn mcp_inspect_cast_member(cast_lib: i32, cast_member: i32) -> String {
    reserve_player_ref(|player| {
        player::mcp::mcp_inspect_cast_member(player, cast_lib, cast_member)
    })
}

#[wasm_bindgen]
pub fn mcp_list_breakpoints() -> String {
    reserve_player_ref(|player| player::mcp::mcp_list_breakpoints(player))
}

/// Evaluate a Lingo expression and return the result as JSON.
/// Unlike eval_command, this waits for completion and returns the result.
#[wasm_bindgen]
pub async fn mcp_eval_lingo(code: String) -> String {
    let result = eval_lingo_command(code).await;
    reserve_player_ref(|player| player::mcp::mcp_format_eval_result(player, result))
}

/// Switch the renderer backend at runtime
#[wasm_bindgen]
pub fn set_renderer_backend(backend: &str) -> Result<(), JsValue> {
    rendering::player_set_renderer_backend(backend)
}

/// Set whether PFR font rasterization is enabled
#[wasm_bindgen]
pub fn set_pfr_font_enabled(enabled: bool) {
    reserve_player_mut(|player| {
        player.font_manager.pfr_enabled = enabled;
        player.font_manager.font_cache.clear();
    });
}

/// Get whether PFR font rasterization is enabled
#[wasm_bindgen]
pub fn get_pfr_font_enabled() -> bool {
    reserve_player_ref(|player| player.font_manager.pfr_enabled)
}

#[wasm_bindgen(start)]
pub fn start() {
    set_panic_hook();
    // In test mode, BrowserTestPlayer::new() handles initialization
    // with fresh state for each test. Skip init_player() here to avoid
    // spawning command/event loops that interfere with the test harness.
    #[cfg(target_arch = "wasm32")]
    {
        let is_test = web_sys::window()
            .and_then(|w| js_sys::Reflect::get(&w, &"__dirplayerTestMode".into()).ok())
            .map_or(false, |v| v.is_truthy());
        if is_test {
            return;
        }
    }
    init_player();
}
