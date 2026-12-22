//! Exercise the public resource handlers, not just the tessellator.
use crate::{
    director::lingo::datum::Datum,
    player::{
        DatumRef,
        cast_lib::{CastLib, CastLibState},
        handlers::datum_handlers::{
            cast_member::shockwave3d::Shockwave3dMemberHandlers,
            shockwave3d_object::Shockwave3dObjectDatumHandlers,
        },
        reserve_player_mut, reserve_player_ref,
        symbols::{symbol::Symbol, symbol_table::init_symbol_table},
        testing::{TestPlayer, run_test},
    },
};

async fn resource(kind: &str, facing: &str) -> (DatumRef, DatumRef) {
    reserve_player_mut(|p| {
        p.movie.cast_manager.casts.push(CastLib {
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
        })
    });
    let member = reserve_player_mut(|p| {
        use crate::{
            director::{chunks::w3d::types::W3dScene, enums::Shockwave3dInfo},
            player::{
                cast_lib::CastMemberRef,
                cast_member::{
                    CastMember, CastMemberType, Shockwave3dMember, Shockwave3dRuntimeState,
                },
            },
        };
        let info = Shockwave3dInfo {
            loops: false,
            duration: 0,
            direct_to_stage: false,
            animation_enabled: false,
            preload: false,
            reg_point: (0, 0),
            default_rect: (0, 0, 320, 240),
            camera_position: None,
            camera_rotation: None,
            bg_color: None,
            ambient_color: None,
        };
        let scene = std::rc::Rc::new(W3dScene::default());
        let runtime_state = Shockwave3dRuntimeState::from_info(&info, Some(&scene));
        let world = Shockwave3dMember {
            info,
            w3d_data: vec![],
            source_scene: Some(scene.clone()),
            parsed_scene: Some(scene),
            runtime_state,
            converted_from_text: false,
            text3d_state: None,
            text3d_source: None,
        };
        p.movie.cast_manager.casts[0]
            .insert_member(1, CastMember::new(1, CastMemberType::Shockwave3d(world)));
        p.alloc_datum(Datum::CastMember(CastMemberRef {
            cast_lib: 1,
            cast_member: 1,
        }))
    });
    let args = reserve_player_mut(|p| {
        vec![
            p.alloc_datum(Datum::String("surface".into())),
            p.alloc_datum(Datum::Symbol(Symbol::from_str(kind))),
            p.alloc_datum(Datum::Symbol(Symbol::from_str(facing))),
        ]
    });
    let resource =
        Shockwave3dMemberHandlers::call(&member, Symbol::from_str("newModelResource"), &args)
            .unwrap();
    (member, resource)
}

fn set(resource: &DatumRef, name: &str, value: i32) {
    Shockwave3dObjectDatumHandlers::set_prop(resource, name, &Datum::Int(value)).unwrap();
}

fn integer(resource: &DatumRef, name: &str) -> i32 {
    let value = Shockwave3dObjectDatumHandlers::get_prop(resource, name).unwrap();
    reserve_player_ref(|p| p.get_datum(&value).int_value().unwrap())
}

#[test]
fn resource_setters_rebuild_open_road_and_metadata() {
    init_symbol_table();
    run_test(async {
        let _player = TestPlayer::new();
        let (member, resource) = resource("box", "front").await;
        assert_eq!(integer(&resource, "numVertices"), 24);
        for face in ["front", "right", "back", "left", "bottom"] {
            set(&resource, face, 0);
        }
        set(&resource, "height", 0);
        set(&resource, "HEIGHTVERTICES", 4);
        set(&resource, "lengthVertices", 400);
        assert_eq!(integer(&resource, "heightVertices"), 4);
        assert_eq!(integer(&resource, "numVertices"), 1600);
        assert_eq!(integer(&resource, "numFaces"), 2394);
        reserve_player_ref(|p| {
            let Datum::CastMember(reference) = p.get_datum(&member) else {
                panic!("member reference");
            };
            let scene = p
                .movie
                .cast_manager
                .find_member_by_ref(reference)
                .unwrap()
                .member_type
                .as_shockwave3d()
                .unwrap()
                .parsed_scene
                .as_ref()
                .unwrap();
            let info = &scene.model_resources[&Symbol::from_str("surface")];
            assert_eq!(info.mesh_infos.len(), 1);
            assert_eq!(info.mesh_infos[0].num_vertices, 1600);
            assert_eq!(info.shader_bindings[0].mesh_bindings.len(), 1);
            assert!(
                scene.clod_meshes[&Symbol::from_str("surface")][0]
                    .positions
                    .iter()
                    .all(|v| v[1] == 0.0)
            );
        });
        set(&resource, "top", 0);
        assert_eq!(integer(&resource, "numVertices"), 0);
        assert_eq!(integer(&resource, "numFaces"), 0);
        set(&resource, "top", 1);
        assert_eq!(integer(&resource, "numVertices"), 1600);
    });
}

#[test]
fn oversized_subdivision_and_face_reactivation_preserve_the_previous_mesh() {
    init_symbol_table();
    run_test(async {
        let _player = TestPlayer::new();
        let (_, resource) = resource("box", "front").await;
        for face in ["front", "right", "back", "left", "bottom"] {
            set(&resource, face, 0);
        }
        set(&resource, "heightVertices", 10_000);
        let rejected = |prop, value| {
            assert!(
                Shockwave3dObjectDatumHandlers::set_prop(&resource, prop, &Datum::Int(value))
                    .is_err()
            );
        };
        rejected("lengthVertices", 10_000);
        assert_eq!(integer(&resource, "lengthVertices"), 2);
        assert_eq!(integer(&resource, "numVertices"), 20_000);
        set(&resource, "top", 0);
        set(&resource, "lengthVertices", 10_000);
        rejected("top", 1);
        assert_eq!(integer(&resource, "top"), 0);
        assert_eq!(integer(&resource, "numVertices"), 0);
        set(&resource, "lengthVertices", 2);
        set(&resource, "top", 1);
        assert_eq!(integer(&resource, "numVertices"), 20_000);
    });
}

#[test]
fn invalid_box_count_does_not_mutate_resource() {
    init_symbol_table();
    run_test(async {
        let _player = TestPlayer::new();
        let (_, resource) = resource("box", "front").await;
        for value in [
            Datum::Int(1),
            Datum::Int(-2),
            Datum::Float(f64::NAN),
            Datum::Float(f64::INFINITY),
            Datum::Float(4294967296.0),
        ] {
            assert!(
                Shockwave3dObjectDatumHandlers::set_prop(&resource, "lengthVertices", &value)
                    .is_err()
            );
            assert_eq!(integer(&resource, "lengthVertices"), 2);
            assert_eq!(integer(&resource, "numVertices"), 24);
        }
    });
}

#[test]
fn box_only_property_does_not_regenerate_other_primitives() {
    init_symbol_table();
    run_test(async {
        let _player = TestPlayer::new();
        let (member, resource) = resource("sphere", "front").await;
        let before = reserve_player_ref(|p| {
            let Datum::CastMember(reference) = p.get_datum(&member) else {
                panic!("member reference");
            };
            p.movie
                .cast_manager
                .find_member_by_ref(reference)
                .unwrap()
                .member_type
                .as_shockwave3d()
                .unwrap()
                .parsed_scene
                .as_ref()
                .unwrap()
                .mesh_content_version
        });
        set(&resource, "front", 0);
        set(&resource, "lengthVertices", 1);
        assert_eq!(integer(&resource, "lengthVertices"), 0);
        for name in ["front", "heightVertices"] {
            let value = Shockwave3dObjectDatumHandlers::get_prop(&resource, name).unwrap();
            reserve_player_ref(|p| assert!(matches!(p.get_datum(&value), Datum::Void)));
        }
        let after = reserve_player_ref(|p| {
            let Datum::CastMember(reference) = p.get_datum(&member) else {
                panic!("member reference");
            };
            p.movie
                .cast_manager
                .find_member_by_ref(reference)
                .unwrap()
                .member_type
                .as_shockwave3d()
                .unwrap()
                .parsed_scene
                .as_ref()
                .unwrap()
                .mesh_content_version
        });
        assert_eq!(before, after);
    });
}

#[test]
fn both_facing_keeps_front_back_mesh_pairs() {
    init_symbol_table();
    run_test(async {
        let _player = TestPlayer::new();
        let (member, resource) = resource("box", "both").await;
        assert_eq!(integer(&resource, "numVertices"), 48);
        for face in ["front", "right", "back", "left", "bottom"] {
            set(&resource, face, 0);
        }
        assert_eq!(integer(&resource, "numVertices"), 8);
        reserve_player_ref(|p| {
            let Datum::CastMember(reference) = p.get_datum(&member) else {
                panic!("member reference");
            };
            let scene = p
                .movie
                .cast_manager
                .find_member_by_ref(reference)
                .unwrap()
                .member_type
                .as_shockwave3d()
                .unwrap()
                .parsed_scene
                .as_ref()
                .unwrap();
            let meshes = &scene.clod_meshes[&Symbol::from_str("surface")];
            assert_eq!(meshes.len(), 2);
            assert_eq!(meshes[0].positions, meshes[1].positions);
            assert_eq!(meshes[0].normals[0], [0.0, 1.0, 0.0]);
            assert_eq!(meshes[1].normals[0], [0.0, -1.0, 0.0]);
            assert_eq!(meshes[0].faces[0], [3, 0, 1]);
            assert_eq!(meshes[1].faces[0], [3, 1, 0]);
        });
    });
}
