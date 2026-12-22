//! Exercise the real duplicate handler with independent, in-memory casts.
#![cfg(not(target_arch = "wasm32"))]

use vm_rust::{
    director::lingo::datum::Datum,
    player::{
        cast_lib::{CastLib, CastLibState, CastMemberRef, cast_member_ref},
        handlers::datum_handlers::cast_member_ref::CastMemberRefHandlers,
        reserve_player_mut, reserve_player_ref,
        symbols::{symbol::Symbol, symbol_table::init_symbol_table},
        testing::{TestPlayer, run_test},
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
        let mut cast = empty_cast(2);
        cast.create_member_at(1, "field", &mut p.bitmap_manager)
            .unwrap();
        cast.create_member_at(3, "bitmap", &mut p.bitmap_manager)
            .unwrap();
        p.movie.cast_manager.casts = vec![empty_cast(1), cast];
    });
    player
}

fn duplicate(src: CastMemberRef, dest: Option<Datum>) -> Result<CastMemberRef, String> {
    let (source, args) = reserve_player_mut(|p| {
        let source = p.alloc_datum(Datum::CastMember(src));
        (source, dest.into_iter().map(|d| p.alloc_datum(d)).collect())
    });
    let result = CastMemberRefHandlers::call(&source, Symbol::from_str("duplicate"), &args)
        .map_err(|err| err.message)?;
    reserve_player_ref(|p| match p.get_datum(&result) {
        Datum::CastMember(r) => Ok(*r),
        _ => panic!("expected a cast member"),
    })
}

#[test]
fn omitted_destination_uses_first_gap_in_source_cast_and_copies_bitmap() {
    run_test(async {
        let _player = setup();
        let source = cast_member_ref(2, 3);
        let copy = duplicate(source, None).unwrap();
        assert_eq!(copy, cast_member_ref(2, 2));
        reserve_player_ref(|p| {
            let casts = &p.movie.cast_manager;
            assert!(casts.get_cast(1).unwrap().members.is_empty());
            let bitmap_id = |r| {
                let member = casts.find_member_by_ref(&r).unwrap();
                assert_eq!(member.number, r.cast_member as u32);
                member.member_type.as_bitmap().unwrap().image_ref
            };
            assert_ne!(bitmap_id(source), bitmap_id(copy));
            assert!(casts.drain_texture_invalidations().contains(&copy));
        });
        assert_eq!(duplicate(source, None).unwrap(), cast_member_ref(2, 4));
    });
}

#[test]
fn explicit_member_and_slot_destinations_are_preserved() {
    run_test(async {
        let _player = setup();
        let src = cast_member_ref(2, 3);
        let dest = cast_member_ref(1, 8);
        assert_eq!(duplicate(src, Some(Datum::CastMember(dest))).unwrap(), dest);
        assert_eq!(
            duplicate(src, Some(Datum::Int(5))).unwrap(),
            cast_member_ref(1, 5)
        );
    });
}

#[test]
fn missing_member_or_cast_does_not_consume_a_slot() {
    run_test(async {
        let _player = setup();
        assert!(duplicate(cast_member_ref(2, 9), None).is_err());
        assert!(duplicate(cast_member_ref(3, 1), None).is_err());
        reserve_player_ref(|p| {
            assert_eq!(
                p.movie
                    .cast_manager
                    .get_cast(2)
                    .unwrap()
                    .first_free_member_id(),
                2
            )
        });
    });
}
