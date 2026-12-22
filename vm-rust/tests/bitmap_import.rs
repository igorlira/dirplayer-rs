//! Import against an in-memory NetManager task, without a movie or network access.
#![cfg(not(target_arch = "wasm32"))]

use image::{ImageFormat, Rgba, RgbaImage};
use std::io::Cursor;
use vm_rust::{
    director::lingo::datum::Datum,
    player::{
        cast_lib::{CastLib, CastLibState, cast_member_ref},
        cast_member::CastMemberType,
        handlers::datum_handlers::player_call_datum_handler,
        net_task::{NetResult, NetTask},
        reserve_player_mut, reserve_player_ref,
        symbols::{symbol::Symbol, symbol_table::init_symbol_table},
        testing::{TestPlayer, run_test},
    },
};

const URL: &str = "https://example.invalid/image.png";

fn image_bytes(width: u32) -> Vec<u8> {
    let mut data = Cursor::new(Vec::new());
    RgbaImage::from_pixel(width, 2, Rgba([10, 20, 30, 255]))
        .write_to(&mut data, ImageFormat::Png)
        .unwrap();
    data.into_inner()
}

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
        p.movie.cast_manager.casts = vec![empty_cast(1), empty_cast(2)];
        p.net_manager
            .tasks
            .insert(1, NetTask::new(1, URL, &URL.parse().unwrap()));
    });
    player
}

async fn complete(result: NetResult) {
    let shared = reserve_player_ref(|p| p.net_manager.shared_state.clone());
    shared.lock().await.fulfill_task(1, result).await;
}

async fn import(lib: i32, slot: i32) -> i32 {
    let (member, url) = reserve_player_mut(|p| {
        (
            p.alloc_datum(Datum::CastMember(cast_member_ref(lib, slot))),
            p.alloc_datum(Datum::String(URL.into())),
        )
    });
    let status = player_call_datum_handler(&member, Symbol::from_str("importFileInto"), &vec![url])
        .await
        .unwrap();
    reserve_player_ref(|p| p.get_datum(&status).int_value().unwrap())
}

#[test]
fn decoded_image_populates_only_the_requested_slot() {
    run_test(async {
        let _player = setup();
        complete(Ok(image_bytes(4))).await;
        assert_eq!(import(2, 25).await, 0);
        let check = || {
            reserve_player_ref(|p| {
                let casts = &p.movie.cast_manager;
                assert!(casts.get_cast(1).unwrap().members.is_empty());
                let cast = casts.get_cast(2).unwrap();
                assert_eq!(cast.members.len(), 1);
                let member = &cast.members[&25];
                let bitmap = member.member_type.as_bitmap().unwrap();
                assert_eq!(member.reg_point, (2, 1));
                assert_eq!(bitmap.reg_point, (2, 1));
                assert_eq!(
                    (bitmap.info.width, bitmap.info.height, bitmap.info.bit_depth),
                    (4, 2, 32)
                );
                let pixels = p.bitmap_manager.get_bitmap(bitmap.image_ref).unwrap();
                assert_eq!(pixels.data, [10, 20, 30, 255].repeat(8));
                bitmap.image_ref
            })
        };
        let original = check();
        assert_eq!(import(2, 25).await, 0);
        assert_eq!(check(), original);
    });
}

#[test]
fn failed_fetch_and_decode_do_not_allocate_members() {
    run_test(async {
        let _player = setup();
        complete(Err(404)).await;
        assert_eq!(import(1, 2).await, -200);
        complete(Ok(vec![1, 2, 3])).await;
        assert_eq!(import(1, 2).await, -120);
        // A truncating u16 conversion would treat this as a one-pixel-wide image.
        complete(Ok(image_bytes(65537))).await;
        assert_eq!(import(1, 2).await, -120);
        reserve_player_ref(|p| {
            assert!(p.movie.cast_manager.get_cast(1).unwrap().members.is_empty())
        });
    });
}

#[test]
fn invalid_slots_and_other_member_types_are_rejected() {
    run_test(async {
        let _player = setup();
        complete(Ok(image_bytes(4))).await;
        reserve_player_mut(|p| {
            p.movie
                .cast_manager
                .get_cast_mut(1)
                .create_member_at(5, "field", &mut p.bitmap_manager)
                .unwrap();
        });
        for (lib, slot) in [
            (0, 0),
            (-1, -1),
            (3, 1),
            (1, 0),
            (1, -1),
            (1, 65536),
            (1, 5),
        ] {
            assert_eq!(import(lib, slot).await, -2);
        }
        reserve_player_ref(|p| {
            let cast = p.movie.cast_manager.get_cast(1).unwrap();
            assert_eq!(cast.members.len(), 1);
            assert!(matches!(
                cast.members[&5].member_type,
                CastMemberType::Field(_)
            ));
        });
    });
}

#[test]
fn slot_taken_while_fetching_is_not_overwritten() {
    run_test(async {
        let _player = setup();
        let mut pending = Box::pin(import(1, 3));
        assert!(futures::poll!(&mut pending).is_pending());
        reserve_player_mut(|p| {
            p.movie
                .cast_manager
                .get_cast_mut(1)
                .create_member_at(3, "field", &mut p.bitmap_manager)
                .unwrap();
        });
        complete(Ok(image_bytes(4))).await;
        assert_eq!(pending.await, -2);
        reserve_player_ref(|p| {
            let member = &p.movie.cast_manager.get_cast(1).unwrap().members[&3];
            assert!(matches!(member.member_type, CastMemberType::Field(_)));
        });
    });
}

#[test]
fn existing_sound_member_receives_raw_bytes() {
    run_test(async {
        let _player = setup();
        reserve_player_mut(|p| {
            p.movie
                .cast_manager
                .get_cast_mut(1)
                .create_member_at(4, "sound", &mut p.bitmap_manager)
                .unwrap();
        });
        complete(Ok(vec![9, 8, 7])).await;
        assert_eq!(import(1, 4).await, 0);
        reserve_player_ref(|p| {
            let member = &p.movie.cast_manager.get_cast(1).unwrap().members[&4];
            assert_eq!(
                member.member_type.as_sound().unwrap().sound.data(),
                [9, 8, 7]
            );
        });
    });
}
