use crate::{
    director::lingo::datum::Datum,
    js_api::JsApi,
    player::{
        DirPlayer, ScriptError, DatumRef, bitmap::bitmap::{Bitmap, BuiltInPalette, PaletteRef}, cast_lib::CastMemberRef, cast_member::{CastMemberType, Media}, handlers::datum_handlers::{bitmap::BitmapDatumHandlers, cast_member_ref::{CastMemberRefHandlers, borrow_member_mut, preloaded_task_bytes}}, reserve_player_mut, symbols::{builtin::BuiltInSymbol, symbol::Symbol}
    },
};
use num_traits::FromPrimitive;

pub struct BitmapMemberHandlers {}

impl BitmapMemberHandlers {
    pub fn decode_image_bitmap(bytes: &[u8]) -> Option<(Bitmap, u16, u16)> {
        let img = image::load_from_memory(bytes).ok()?.to_rgba8();
        let (w, h) = (img.width() as u16, img.height() as u16);
        if w == 0 || h == 0 {
            return None;
        }
        let mut bitmap = Bitmap::new(
            w,
            h,
            32,
            32,
            8,
            PaletteRef::BuiltIn(BuiltInPalette::SystemWin),
        );
        bitmap.data = img.into_raw();
        Some((bitmap, w, h))
    }

    /// Method calls on a bitmap MEMBER. Director exposes the image methods on
    /// the member too (`member("x").crop(rect)` is as valid as
    /// `member("x").image.crop(rect)`), so forward to the image the member
    /// holds. Without this a bitmap member reached the generic "No handler"
    /// error: a Director MX 2004 movie halts its whole scene on the first
    /// `crop` call, leaving a black stage.
    pub fn call(
        player: &mut DirPlayer,
        cast_member_ref: &CastMemberRef,
        handler_name: &str,
        args: &Vec<DatumRef>,
    ) -> Result<DatumRef, ScriptError> {
        let bitmap_ref = player
            .movie
            .cast_manager
            .find_member_by_ref(cast_member_ref)
            .and_then(|m| m.member_type.as_bitmap())
            .map(|b| b.image_ref)
            .ok_or_else(|| ScriptError::new("Cannot call handler on invalid bitmap".to_string()))?;
        let image_datum = player.alloc_datum(Datum::BitmapRef(bitmap_ref));
        BitmapDatumHandlers::call(&image_datum, Symbol::from_str(handler_name), args)
    }

    pub fn get_prop(
        player: &mut DirPlayer,
        cast_member_ref: &CastMemberRef,
        prop: Symbol,
    ) -> Result<Datum, ScriptError> {
        let member = player
            .movie
            .cast_manager
            .find_member_by_ref(cast_member_ref)
            .unwrap();
        let bitmap_member = member.member_type.as_bitmap().unwrap();
        let bitmap_ref = bitmap_member.image_ref;
        let bitmap = player.bitmap_manager.get_bitmap(bitmap_member.image_ref);

        if !bitmap.is_some() {
            return Err(ScriptError::new(format!(
                "Cannot get prop of invalid bitmap ref"
            )));
        }
        match prop.into_builtin() {
            Some(BuiltInSymbol::Width) => Ok(Datum::Int(bitmap.map(|x| x.width as i32).unwrap_or(0))),
            Some(BuiltInSymbol::Height) => Ok(Datum::Int(bitmap.map(|x| x.height as i32).unwrap_or(0))),
            Some(BuiltInSymbol::Image | BuiltInSymbol::Picture) => Ok(Datum::BitmapRef(bitmap_ref)),
            Some(BuiltInSymbol::Media) => Ok(Datum::media(Media::Bitmap {
                bitmap: bitmap.unwrap().clone(),
                reg_point: bitmap_member.reg_point,
            })),
            // `palette` and `paletteRef` are the same thing in our model —
            // both return the bitmap's current PaletteRef. CS catalog
            // scripts read both interchangeably (`member.palette` for
            // applying a swap, `member.paletteRef` for inspecting). Without
            // the alias, `put member("studiofloor_1_preview").palette`
            // errored even though the matching setter at line 200 accepts
            // the same name.
            Some(BuiltInSymbol::Palette | BuiltInSymbol::PaletteRef) => {
                let palette = bitmap
                    .map(|x| x.palette_ref.clone())
                    .unwrap_or(PaletteRef::BuiltIn(BuiltInPalette::GrayScale));
                match palette {
                    PaletteRef::BuiltIn(builtin) => Ok(Datum::Symbol(Symbol::builtin(builtin.symbol()))),
                    PaletteRef::Member(member_ref) => {
                        let member_ref = CastMemberRef {
                            cast_member: member_ref.cast_member,
                            cast_lib: member_ref.cast_lib,
                        };
                        Ok(Datum::CastMember(member_ref))
                    }
                    // "Built-in Director palettes are indicated by symbols"
                    // (11.5 Scripting Dictionary, `paletteRef`). `Default` is
                    // our marker for palette_id = 0, i.e. the movie's default
                    // system palette — still a BUILT-IN, so it must report as a
                    // symbol like any other. Returning a bare PaletteRef datum
                    // broke the standard probe
                    //   if ilk(member.paletteRef) <> #symbol then …member.paletteRef.name
                    // (Habbo v31's dynamic downloader): the test passed for a
                    // built-in and the script then asked a non-member for `.name`.
                    PaletteRef::Default => Ok(Datum::Symbol(Symbol::builtin(
                        crate::player::bitmap::bitmap::get_system_default_palette().symbol(),
                    ))),
                }
            },
            Some(BuiltInSymbol::Rect) => {
                let width = bitmap.map(|x| x.width as i32).unwrap_or(0);
                let height = bitmap.map(|x| x.height as i32).unwrap_or(0);
                Ok(Datum::Rect([0.0, 0.0, width as f64, height as f64], 0))
            }
            Some(BuiltInSymbol::Depth) => Ok(Datum::Int(
                bitmap
                    .map(|x| x.bit_depth as i32)
                    .unwrap_or(0),
            )),
            Some(BuiltInSymbol::UseAlpha) => Ok(Datum::Int(if bitmap_member.info.use_alpha { 1 } else { 0 })),
            Some(BuiltInSymbol::TrimWhiteSpace) => Ok(Datum::Int(if bitmap_member.info.trim_white_space { 1 } else { 0 })),
            Some(BuiltInSymbol::CenterRegPoint) => Ok(Datum::Int(if bitmap_member.info.center_reg_point { 1 } else { 0 })),
            Some(BuiltInSymbol::FileName) => Ok(Datum::String(bitmap_member.file_name.clone())),
            _ => Err(ScriptError::new(format!(
                "Cannot get castMember property {} for bitmap",
                prop
            ))),
        }
    }

    pub fn set_prop(
        member_ref: &CastMemberRef,
        prop: Symbol,
        value: Datum,
    ) -> Result<(), ScriptError> {
        if prop.eq_ignore_ascii_case("filename") || prop.eq_ignore_ascii_case("pathname") {
            let url = value.string_value()?;
            return reserve_player_mut(|player| {
                if let Some(cm) = player.movie.cast_manager.find_member_by_ref_mut(member_ref) {
                    if let CastMemberType::Bitmap(b) = &mut cm.member_type {
                        b.file_name = url.clone();
                    }
                }
                if let Some(bytes) = preloaded_task_bytes(player, &url) {
                    if let Some((bitmap, w, h)) = Self::decode_image_bitmap(&bytes) {
                        let mut old_ref = None;
                        if let Some(cm) = player.movie.cast_manager.find_member_by_ref_mut(member_ref) {
                            if let CastMemberType::Bitmap(b) = &mut cm.member_type {
                                b.info.width = w;
                                b.info.height = h;
                                b.info.bit_depth = 32;
                                b.info.pitch = w.saturating_mul(4);
                                b.reg_point = ((w as i32 / 2) as i16, (h as i32 / 2) as i16);
                                old_ref = Some(b.image_ref);
                            }
                            cm.reg_point = (w as i32 / 2, h as i32 / 2);
                        }
                        if let Some(old_ref) = old_ref {
                            player.bitmap_manager.replace_bitmap(old_ref, bitmap);
                            JsApi::dispatch_cast_member_changed(member_ref.clone());
                        }
                    }
                }
                Ok(())
            });
        }
        match prop.into_builtin() {
            Some(BuiltInSymbol::Image | BuiltInSymbol::Picture) => {
                if value.is_void() {
                    return Ok(());
                }
                reserve_player_mut(|player| {
                    let bitmap_ref = player.resolve_bitmap_ref(&value)?;
                    let bitmap = player.bitmap_manager.get_bitmap(bitmap_ref).unwrap();
                    let new_width = bitmap.width;
                    let new_height = bitmap.height;
                    let mut clone = bitmap.clone();

                    let (member_image_ref, old_palette) = {
                        let cast_member = player
                            .movie
                            .cast_manager
                            .find_member_by_ref(member_ref)
                            .unwrap();
                        let bitmap_member = cast_member.member_type.as_bitmap().unwrap();
                        let old_palette = player.bitmap_manager.get_bitmap(bitmap_member.image_ref)
                            .map(|bm| bm.palette_ref.clone());
                        (bitmap_member.image_ref, old_palette)
                    };

                    // Inherit the member's existing palette when the new bitmap has
                    // the default system palette (e.g. from image(w,h,24) with no
                    // palette arg). This preserves the cast member's original palette.
                    if let Some(old_pal) = old_palette {
                        if matches!(clone.palette_ref, PaletteRef::BuiltIn(BuiltInPalette::SystemWin)) {
                            clone.palette_ref = old_pal;
                        }
                    }

                    player
                        .bitmap_manager
                        .replace_bitmap(member_image_ref, clone);

                    // Update the member's info.width and info.height to match the new bitmap
                    let cast_member = player
                        .movie
                        .cast_manager
                        .find_mut_member_by_ref(member_ref)
                        .unwrap();
                    let bitmap_member = cast_member.member_type.as_bitmap_mut().unwrap();
                    bitmap_member.info.width = new_width as u16;
                    bitmap_member.info.height = new_height as u16;
                    // Director auto-centers regPoint when `member.image = ...` is
                    // assigned. Without this, dynamically composed bitmaps (e.g.
                    // Coke Studios' AvatarEngine v-ego preview, where the script
                    // does `member("...").image = oPreviewImage` and expects the
                    // sprite to render with the figure centered on the sprite's
                    // loc) end up at regPoint (0, 0) and render off-center.
                    let reg_x = (new_width as i32) / 2;
                    let reg_y = (new_height as i32) / 2;
                    bitmap_member.reg_point = (reg_x as i16, reg_y as i16);
                    cast_member.reg_point = (reg_x, reg_y);

                    // A sprite that does not own its size follows its member.
                    // The measured movie builds its scrolling sky in `on startMovie` by
                    // cropping one wide bitmap into eight 199-wide members; the
                    // sprites were authored before that crop, so they kept the
                    // source's 1600x342 and each tile covered the whole stage
                    // eight times over. The member itself was already correct -
                    // only the sprites showing it were stale.
                    let mut resized = false;
                    for channel in player.movie.score.channels.iter_mut() {
                        if channel.number == 0 {
                            continue;
                        }
                        if channel.sprite.member.as_ref() != Some(member_ref) {
                            continue;
                        }
                        if channel.sprite.stretch != 0 || channel.sprite.explicit_lingo_size {
                            continue;
                        }
                        channel.sprite.width = new_width as i32;
                        channel.sprite.height = new_height as i32;
                        channel.sprite.base_width = new_width as i32;
                        channel.sprite.base_height = new_height as i32;
                        resized = true;
                    }
                    if resized {
                        player.movie.score.invalidate_render_channel_cache();
                        player.stage_dirty = true;
                    }

                    Ok(())
                })
            }
            Some(BuiltInSymbol::Media) => {
                let media = value.media_value()?;
                let (media_bitmap, media_reg_point) = match media {
                    Media::Bitmap { bitmap, reg_point } => (bitmap, reg_point),
                    _ => return Err(ScriptError::new("Expected a bitmap media".to_string())),
                };
                reserve_player_mut(|player| {
                    let member_image_ref = {
                        let cast_member = player
                            .movie
                            .cast_manager
                            .find_member_by_ref(member_ref)
                            .unwrap();
                        let bitmap_member = cast_member.member_type.as_bitmap().unwrap();
                        bitmap_member.image_ref
                    };
                    player.bitmap_manager.replace_bitmap(member_image_ref, media_bitmap.clone());

                    let cast_member = player
                        .movie
                        .cast_manager
                        .find_mut_member_by_ref(member_ref)
                        .unwrap();
                    let bitmap_member = cast_member.member_type.as_bitmap_mut().unwrap();
                    bitmap_member.reg_point = media_reg_point;
                    cast_member.reg_point = (media_reg_point.0 as i32, media_reg_point.1 as i32);
                    Ok(())
                })
            }
            Some(BuiltInSymbol::PaletteRef) => {
                let bitmap_id = borrow_member_mut(
                    member_ref,
                    |_| {},
                    |cast_member, _| {
                        let bitmap_member = cast_member.member_type.as_bitmap().unwrap();
                        let bitmap = bitmap_member.image_ref;
                        Ok(bitmap)
                    },
                )?;
                match value {
                    Datum::Symbol(name) => {
                        // A symbol that isn't one of Director's built-in palette
                        // names is a script error, not a panic — `.unwrap()` here
                        // took down the whole VM on a typo or an unsupported
                        // palette name.
                        let palette_ref = BuiltInPalette::from_symbol(name).ok_or_else(|| {
                            ScriptError::new(format!(
                                "Unknown built-in palette symbol #{} for paletteRef",
                                name
                            ))
                        })?;
                        reserve_player_mut(|player| {
                            let bitmap = player.bitmap_manager.get_bitmap_mut(bitmap_id).unwrap();
                            bitmap.palette_ref = PaletteRef::BuiltIn(palette_ref);
                            Ok(())
                        })?;
                    }
                    Datum::CastMember(member_ref) => {
                        reserve_player_mut(|player| {
                            let bitmap = player.bitmap_manager.get_bitmap_mut(bitmap_id).unwrap();
                            bitmap.palette_ref = PaletteRef::Member(member_ref.clone());
                            Ok(())
                        })?;
                    }
                    Datum::PaletteRef(palette_ref) => {
                        reserve_player_mut(|player| {
                            let bitmap = player.bitmap_manager.get_bitmap_mut(bitmap_id).unwrap();
                            bitmap.palette_ref = palette_ref;
                            Ok(())
                        })?;
                    }
                    _ => {
                        return Err(ScriptError::new(format!(
                            "Cannot set bitmap member paletteRef to type {}",
                            value.type_str()
                        )))
                    }
                }
                Ok(())
            }
            Some(BuiltInSymbol::Palette) => {
                let bitmap_id = borrow_member_mut(
                    member_ref,
                    |_| {},
                    |cast_member, _| {
                        let bitmap_member = cast_member.member_type.as_bitmap().unwrap();
                        let bitmap = bitmap_member.image_ref;
                        Ok(bitmap)
                    },
                )?;
                match value {
                    Datum::Int(palette_ref) => {
                        let member =
                            CastMemberRefHandlers::member_ref_from_slot_number(palette_ref as u32);
                        reserve_player_mut(|player| {
                            let bitmap = player.bitmap_manager.get_bitmap_mut(bitmap_id).unwrap();
                            if palette_ref < 0 {
                                bitmap.palette_ref = PaletteRef::BuiltIn(
                                    BuiltInPalette::from_i16(palette_ref as i16).unwrap(),
                                )
                            } else {
                                bitmap.palette_ref = PaletteRef::Member(member.clone());
                            }
                            Ok(())
                        })?;
                    }
                    Datum::CastMember(member_ref) => {
                        reserve_player_mut(|player| {
                            let bitmap = player.bitmap_manager.get_bitmap_mut(bitmap_id).unwrap();
                            bitmap.palette_ref = PaletteRef::Member(member_ref.clone());
                            Ok(())
                        })?;
                    }
                    _ => {
                        return Err(ScriptError::new(format!(
                            "Cannot set bitmap member palette to type {}",
                            value.type_str()
                        )))
                    }
                }
                Ok(())
            }
            Some(BuiltInSymbol::UseAlpha) => {
                let use_alpha = value.to_bool()?;
                borrow_member_mut(
                    member_ref,
                    |_| {},
                    |cast_member, _| {
                        let bitmap_member = cast_member.member_type.as_bitmap_mut().unwrap();
                        bitmap_member.info.use_alpha = use_alpha;
                        Ok(())
                    },
                )?;
                // Also update the actual bitmap's use_alpha flag
                reserve_player_mut(|player| {
                    let member = player
                        .movie
                        .cast_manager
                        .find_member_by_ref(member_ref)
                        .unwrap();
                    let bitmap_member = member.member_type.as_bitmap().unwrap();
                    let bitmap_ref = bitmap_member.image_ref;
                    if let Some(bitmap) = player.bitmap_manager.get_bitmap_mut(bitmap_ref) {
                        bitmap.use_alpha = use_alpha;
                    }
                    Ok(())
                })
            }
            Some(BuiltInSymbol::TrimWhiteSpace) => {
                let trim_white_space = value.to_bool()?;
                borrow_member_mut(
                    member_ref,
                    |_| {},
                    |cast_member, _| {
                        let bitmap_member = cast_member.member_type.as_bitmap_mut().unwrap();
                        bitmap_member.info.trim_white_space = trim_white_space;
                        Ok(())
                    },
                )?;
                reserve_player_mut(|player| {
                    let member = player
                        .movie
                        .cast_manager
                        .find_member_by_ref(member_ref)
                        .unwrap();
                    let bitmap_member = member.member_type.as_bitmap().unwrap();
                    let bitmap_ref = bitmap_member.image_ref;
                    if let Some(bitmap) = player.bitmap_manager.get_bitmap_mut(bitmap_ref) {
                        bitmap.trim_white_space = trim_white_space;
                    }
                    Ok(())
                })
            }
            Some(BuiltInSymbol::CenterRegPoint) => {
                let center = value.to_bool()?;
                borrow_member_mut(
                    member_ref,
                    |_| {},
                    |cast_member, _| {
                        let bitmap_member = cast_member.member_type.as_bitmap_mut().unwrap();
                        bitmap_member.info.center_reg_point = center;
                        // Director snaps regPoint to bitmap center when the
                        // flag is turned on — the renderer also recomputes
                        // when reading the flag, but external readers of
                        // `regPoint` (Lingo getters, cached layout) expect
                        // the centered value once the flag flips.
                        if center {
                            // Need bitmap dimensions: defer to next reserve_player_mut.
                        }
                        Ok(())
                    },
                )?;
                if center {
                    reserve_player_mut(|player| {
                        let member = player
                            .movie
                            .cast_manager
                            .find_member_by_ref(member_ref)
                            .unwrap();
                        let bitmap_member = member.member_type.as_bitmap().unwrap();
                        let bitmap_ref = bitmap_member.image_ref;
                        let (w, h) = if let Some(bm) = player.bitmap_manager.get_bitmap(bitmap_ref) {
                            (bm.width as i32, bm.height as i32)
                        } else {
                            (0, 0)
                        };
                        let reg_x = w / 2;
                        let reg_y = h / 2;
                        let member = player
                            .movie
                            .cast_manager
                            .find_mut_member_by_ref(member_ref)
                            .unwrap();
                        let bm = member.member_type.as_bitmap_mut().unwrap();
                        bm.reg_point = (reg_x as i16, reg_y as i16);
                        member.reg_point = (reg_x, reg_y);
                        Ok(())
                    })?;
                }
                Ok(())
            }
            _ => Err(ScriptError::new(format!(
                "Cannot set castMember prop {} for bitmap",
                prop
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::{
        cast_lib::{CastLib, CastLibState},
        cast_member::{BitmapMember, CastMember},
        net_task::{HttpMethod, NetTask, NetTaskState},
        symbols::symbol_table::init_symbol_table,
        testing::{run_test, TestPlayer},
    };
    use std::cell::RefCell;

    const PNG_2X2: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x06, 0x00, 0x00, 0x00, 0x72,
        0xb6, 0x0d, 0x24, 0x00, 0x00, 0x00, 0x11, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0xf8,
        0xcf, 0xc0, 0xf0, 0x1f, 0x84, 0x19, 0x60, 0x0c, 0x00, 0x47, 0xca, 0x07, 0xf9, 0x67, 0x59,
        0x6e, 0xb7, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    fn setup_bitmap_member(player: &mut DirPlayer) -> CastMemberRef {
        player
            .net_manager
            .set_base_path(url::Url::parse("http://example.com/games/").unwrap());
        if player.movie.cast_manager.casts.is_empty() {
            player.movie.cast_manager.casts.push(CastLib {
                name: String::new(),
                file_name: String::new(),
                number: 1,
                is_external: false,
                state: CastLibState::Loaded,
                lctx: None,
                members: Default::default(),
                scripts: Default::default(),
                name_symbols: Vec::new(),
                preload_mode: 0,
                capital_x: false,
                dir_version: 0,
                palette_id_offset: 0,
                name_index: RefCell::new(None),
                font_table: Default::default(),
            });
        }
        let placeholder = Bitmap::new(
            1,
            1,
            32,
            32,
            8,
            PaletteRef::BuiltIn(BuiltInPalette::SystemWin),
        );
        let image_ref = player.bitmap_manager.add_bitmap(placeholder);
        let member = CastMember::new(
            5,
            CastMemberType::Bitmap(BitmapMember {
                image_ref,
                reg_point: (0, 0),
                script_id: 0,
                member_script_ref: None,
                info: Default::default(),
                file_name: String::new(),
            }),
        );
        player.movie.cast_manager.casts[0].insert_member(5, member);
        CastMemberRef {
            cast_lib: 1,
            cast_member: 5,
        }
    }

    fn prime_net_task(player: &mut DirPlayer, id: u32, url: &str, bytes: Vec<u8>) {
        player.net_manager.tasks.insert(
            id,
            NetTask {
                id,
                url: url.to_string(),
                resolved_url: url::Url::parse(&format!("http://example.com/{url}")).unwrap(),
                method: HttpMethod::Get,
                post_data: None,
            },
        );
        let len = bytes.len() as u64;
        player
            .net_manager
            .shared_state
            .try_lock()
            .unwrap()
            .task_states
            .insert(
                id,
                NetTaskState {
                    result: Some(Ok(bytes)),
                    bytes_loaded: len,
                    bytes_total: len,
                },
            );
    }

    #[test]
    fn decode_image_bitmap_sniffs_png_and_rejects_garbage() {
        let (bitmap, w, h) = BitmapMemberHandlers::decode_image_bitmap(PNG_2X2).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(bitmap.data.len(), 16);
        assert!(BitmapMemberHandlers::decode_image_bitmap(b"not an image").is_none());
    }

    #[test]
    fn bitmap_file_name_setter_swaps_in_preloaded_image() {
        init_symbol_table();
        run_test(async {
            let _p = TestPlayer::new();
            let member_ref = reserve_player_mut(|player| {
                let r = setup_bitmap_member(player);
                prime_net_task(player, 7, "level.png", PNG_2X2.to_vec());
                r
            });
            BitmapMemberHandlers::set_prop(
                &member_ref,
                Symbol::from_str("fileName"),
                Datum::String("level.png".to_string()),
            )
            .unwrap();
            reserve_player_mut(|player| {
                let cm = player
                    .movie
                    .cast_manager
                    .find_member_by_ref(&member_ref)
                    .unwrap();
                let b = cm.member_type.as_bitmap().unwrap();
                assert_eq!(b.file_name, "level.png");
                assert_eq!((b.info.width, b.info.height), (2, 2));
                let bm = player.bitmap_manager.get_bitmap(b.image_ref).unwrap();
                assert_eq!((bm.width, bm.height), (2, 2));
                assert_eq!(bm.data.len(), 16);

                let v = BitmapMemberHandlers::get_prop(
                    player,
                    &member_ref,
                    Symbol::from_str("fileName"),
                )
                .unwrap();
                match v {
                    Datum::String(s) => assert_eq!(s, "level.png"),
                    _other => panic!("expected fileName string datum"),
                }
            });
        });
    }

    #[test]
    fn bitmap_file_name_setter_without_preload_only_records_name() {
        init_symbol_table();
        run_test(async {
            let _p = TestPlayer::new();
            let member_ref = reserve_player_mut(|player| setup_bitmap_member(player));
            BitmapMemberHandlers::set_prop(
                &member_ref,
                Symbol::from_str("fileName"),
                Datum::String("missing.png".to_string()),
            )
            .unwrap();
            reserve_player_mut(|player| {
                let cm = player
                    .movie
                    .cast_manager
                    .find_member_by_ref(&member_ref)
                    .unwrap();
                let b = cm.member_type.as_bitmap().unwrap();
                assert_eq!(b.file_name, "missing.png");
                let bm = player.bitmap_manager.get_bitmap(b.image_ref).unwrap();
                assert_eq!((bm.width, bm.height), (1, 1));
            });
        });
    }
}
