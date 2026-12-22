//! Flash member thumbnails are snapshots, not frames from a live sprite.
//! Preparing one can suspend the Lingo instruction while Ruffle paints it.
use crate::player::{
    ScriptError,
    bitmap::bitmap::{Bitmap, PaletteRef, get_system_default_palette},
    cast_lib::CastMemberRef,
    reserve_player_mut, reserve_player_ref,
};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_name = "dirplayer_ruffleRenderMemberImage", catch)]
    fn render_member_image(
        data: &[u8],
        width: u32,
        height: u32,
        frame: u32,
        source_base_url: &str,
    ) -> Result<js_sys::Promise, JsValue>;
}

pub async fn prepare_image(member_ref: &CastMemberRef) -> Result<(), ScriptError> {
    let source = reserve_player_ref(|player| {
        let flash = player
            .movie
            .cast_manager
            .find_member_by_ref(member_ref)
            .and_then(|member| member.member_type.as_flash())?;
        if flash.poster_image.is_some() {
            return None;
        }
        let (left, top, right, bottom) = flash.effective_rect();
        Some((
            flash.data.clone(),
            (right - left).max(1) as u32,
            (bottom - top).max(1) as u32,
            flash.poster_frame,
            crate::player::cast_member::flash_source_base_url(player, member_ref),
        ))
    });
    let Some((data, width, height, frame, source_base_url)) = source else {
        return Ok(());
    };
    if data.is_empty()
        || width > u16::MAX as u32
        || height > u16::MAX as u32
        || u64::from(width) * u64::from(height) * 4 > 32 * 1024 * 1024
    {
        return Err(ScriptError::new(
            "Cannot render an empty or oversized Flash member".to_string(),
        ));
    }
    let rgba = rasterize(&data, width, height, frame, &source_base_url).await?;
    let mut bitmap = Bitmap::new(
        width as u16,
        height as u16,
        32,
        32,
        8,
        PaletteRef::BuiltIn(get_system_default_palette()),
    );
    bitmap.data = rgba;
    bitmap.use_alpha = true;
    reserve_player_mut(|player| {
        let source_matches = crate::player::cast_member::flash_source_base_url(player, member_ref)
            == source_base_url;
        let flash = player
            .movie
            .cast_manager
            .find_member_by_ref_mut(member_ref)
            .and_then(|member| member.member_type.as_flash_mut())
            .ok_or_else(|| {
                ScriptError::new("Flash member was removed during image extraction".to_string())
            })?;
        // A reset or script callback may replace a member while JS is painting.
        // Never attach the old movie's pixels to a changed cast slot.
        if !source_matches || flash.poster_frame != frame || flash.data != data {
            return Err(ScriptError::new(
                "Flash member changed during image extraction".to_string(),
            ));
        }
        flash.poster_image = Some(bitmap);
        Ok(())
    })
}

#[cfg(target_arch = "wasm32")]
async fn rasterize(
    data: &[u8],
    width: u32,
    height: u32,
    frame: u32,
    source_base_url: &str,
) -> Result<Vec<u8>, ScriptError> {
    let promise =
        render_member_image(data, width, height, frame, source_base_url).map_err(js_error)?;
    let result = wasm_bindgen_futures::JsFuture::from(promise)
        .await
        .map_err(js_error)?;
    let pixels = js_sys::Uint8Array::new(&result).to_vec();
    if pixels.len() != width as usize * height as usize * 4 {
        return Err(ScriptError::new(
            "Flash image renderer returned an invalid pixel buffer".to_string(),
        ));
    }
    Ok(pixels)
}

#[cfg(target_arch = "wasm32")]
fn js_error(error: JsValue) -> ScriptError {
    ScriptError::new(format!(
        "Flash image extraction failed: {}",
        error.as_string().unwrap_or_else(|| format!("{:?}", error))
    ))
}

#[cfg(not(target_arch = "wasm32"))]
async fn rasterize(_: &[u8], _: u32, _: u32, _: u32, _: &str) -> Result<Vec<u8>, ScriptError> {
    Err(ScriptError::new(
        "Flash image extraction requires the browser Ruffle runtime".to_string(),
    ))
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use crate::{
        director::lingo::datum::Datum,
        player::{
            DatumRef,
            cast_lib::{CastLib, CastLibState},
            cast_member::{CastMember, CastMemberType, FlashMember},
            handlers::datum_handlers::cast_member_ref::CastMemberRefHandlers,
            script::{get_obj_prop_async, obj_prop_needs_prepare},
            symbols::{symbol::Symbol, symbol_table::init_symbol_table},
            testing::{TestPlayer, run_test},
        },
    };

    fn member() -> (CastMemberRef, DatumRef) {
        let reference = CastMemberRef {
            cast_lib: 1,
            cast_member: 1,
        };
        reserve_player_mut(|p| {
            let flash = FlashMember {
                data: vec![70, 87, 83, 7, 8, 0, 0, 0],
                source_url: None,
                reg_point: (0, 0),
                flash_info: None,
                poster_frame: 1,
                poster_image: None,
            };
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
            cast.insert_member(1, CastMember::new(1, CastMemberType::Flash(flash)));
            p.movie.cast_manager.casts.push(cast);
            (
                reference.clone(),
                p.alloc_datum(Datum::CastMember(reference)),
            )
        })
    }

    fn cache(reference: &CastMemberRef) {
        reserve_player_mut(|p| {
            let flash = p
                .movie
                .cast_manager
                .find_member_by_ref_mut(reference)
                .unwrap()
                .member_type
                .as_flash_mut()
                .unwrap();
            let mut image = Bitmap::new(
                2,
                2,
                32,
                32,
                8,
                PaletteRef::BuiltIn(get_system_default_palette()),
            );
            image.data = vec![17; 16];
            image.use_alpha = true;
            flash.poster_image = Some(image);
        });
    }

    #[test]
    fn poster_frame_invalidates_only_when_changed() {
        init_symbol_table();
        run_test(async {
            let _player = TestPlayer::new();
            let (reference, _) = member();
            cache(&reference);
            CastMemberRefHandlers::set_prop(
                &reference,
                Symbol::from_str("posterFrame"),
                Datum::Int(1),
            )
            .unwrap();
            reserve_player_ref(|p| {
                assert!(
                    p.movie
                        .cast_manager
                        .find_member_by_ref(&reference)
                        .unwrap()
                        .member_type
                        .as_flash()
                        .unwrap()
                        .poster_image
                        .is_some()
                )
            });
            CastMemberRefHandlers::set_prop(
                &reference,
                Symbol::from_str("POSTERFRAME"),
                Datum::Int(2),
            )
            .unwrap();
            reserve_player_ref(|p| {
                let flash = p
                    .movie
                    .cast_manager
                    .find_member_by_ref(&reference)
                    .unwrap()
                    .member_type
                    .as_flash()
                    .unwrap();
                assert_eq!(flash.poster_frame, 2);
                assert!(flash.poster_image.is_none());
            });
        });
    }

    #[test]
    fn cached_image_reads_return_independent_bitmaps() {
        init_symbol_table();
        run_test(async {
            let _player = TestPlayer::new();
            let (reference, object) = member();
            cache(&reference);
            let first = get_obj_prop_async(&object, Symbol::from_str("image"))
                .await
                .unwrap();
            let second = get_obj_prop_async(&object, Symbol::from_str("image"))
                .await
                .unwrap();
            reserve_player_mut(|p| {
                let Datum::BitmapRef(first) = p.get_datum(&first).clone() else {
                    panic!("bitmap");
                };
                let Datum::BitmapRef(second) = p.get_datum(&second).clone() else {
                    panic!("bitmap");
                };
                p.bitmap_manager.get_bitmap_mut(first).unwrap().data[0] = 99;
                assert_eq!(p.bitmap_manager.get_bitmap(second).unwrap().data[0], 17);
                assert_eq!(
                    p.movie
                        .cast_manager
                        .find_member_by_ref(&reference)
                        .unwrap()
                        .member_type
                        .as_flash()
                        .unwrap()
                        .poster_image
                        .as_ref()
                        .unwrap()
                        .data[0],
                    17
                );
            });
        });
    }

    #[test]
    fn only_uncached_flash_image_reads_require_preparation() {
        init_symbol_table();
        run_test(async {
            let _player = TestPlayer::new();
            let (reference, object) = member();
            reserve_player_ref(|p| {
                assert!(obj_prop_needs_prepare(
                    p,
                    &object,
                    Symbol::from_str("image")
                ));
                assert!(!obj_prop_needs_prepare(
                    p,
                    &object,
                    Symbol::from_str("width")
                ));
                assert!(!obj_prop_needs_prepare(
                    p,
                    &DatumRef::Void,
                    Symbol::from_str("image")
                ));
            });
            cache(&reference);
            reserve_player_ref(|p| {
                assert!(!obj_prop_needs_prepare(
                    p,
                    &object,
                    Symbol::from_str("image")
                ))
            });
        });
    }

    #[test]
    fn native_uncached_read_reports_browser_requirement() {
        init_symbol_table();
        run_test(async {
            let _player = TestPlayer::new();
            let (_, object) = member();
            let error = get_obj_prop_async(&object, Symbol::from_str("image"))
                .await
                .unwrap_err();
            assert!(error.message.contains("browser Ruffle runtime"));
        });
    }
}
