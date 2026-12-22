//! Scripted moves must not reuse the contact plane at the previous position.
#![cfg(not(target_arch = "wasm32"))]
use vm_rust::{
    director::lingo::datum::{Datum, HavokObjectRef},
    player::{
        cast_lib::{CastLib, CastLibState, cast_member_ref},
        cast_member::{
            CastMemberType, HavokPhysicsMember, HavokPhysicsState, HavokRigidBody, RestingContact,
        },
        datum_ref::DatumRef,
        handlers::datum_handlers::{
            cast_member::havok_physics::{CollisionMesh, step_native},
            havok_object::HavokObjectDatumHandlers as Handler,
        },
        reserve_player_mut, reserve_player_ref,
        symbols::{builtin::BuiltInSymbol, symbol::Symbol, symbol_table::init_symbol_table},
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
fn setup() -> (TestPlayer, DatumRef) {
    init_symbol_table();
    let player = TestPlayer::new();
    let obj = reserve_player_mut(|p| {
        p.movie.cast_manager.casts = vec![empty_cast(1)];
        let r = p
            .movie
            .cast_manager
            .get_cast_mut(1)
            .create_member_at(1, "field", &mut p.bitmap_manager)
            .unwrap();
        let mut physics = HavokPhysicsMember::new(vec![]);
        let state = &mut physics.state;
        state.gravity = [0., -2000., 0.];
        state.tolerance = 0.;
        state.use_ground_constraint = false;
        let name = Symbol::from_str("ball");
        let mut rb = HavokRigidBody::new_movable(name, 1., true);
        rb.inertia_half_extents = [10.; 3];
        rb.position = [0., 10., -500.];
        rb.active = true;
        rb.driven = true;
        rb.resting_normal = Some(RestingContact {
            normal: [0., 0.8, 0.6],
            plane_point: [0., 2., -506.],
            ground_friction: 0.,
            aabb_min: [-1000.; 3],
            aabb_max: [1000.; 3],
        });
        state.rigid_bodies.push(rb);
        p.movie
            .cast_manager
            .find_mut_member_by_ref(&r)
            .unwrap()
            .member_type = CastMemberType::HavokPhysics(physics);
        p.alloc_datum(Datum::HavokObjectRef(HavokObjectRef {
            cast_lib: 1,
            cast_member: 1,
            object_type: BuiltInSymbol::RigidBody,
            name,
        }))
    });
    (player, obj)
}

fn world<T>(f: impl FnOnce(&mut HavokPhysicsState) -> T) -> T {
    reserve_player_mut(|p| {
        let member = p
            .movie
            .cast_manager
            .find_mut_member_by_ref(&cast_member_ref(1, 1))
            .unwrap();
        let CastMemberType::HavokPhysics(h) = &mut member.member_type else {
            panic!("physics fixture")
        };
        f(&mut h.state)
    })
}

fn vector(pos: [f64; 3]) -> DatumRef {
    reserve_player_mut(|p| p.alloc_datum(Datum::Vector(pos)))
}

#[test]
fn checkpoint_does_not_snap_back_to_the_old_slope_on_the_next_step() {
    run_test(async {
        let (_player, obj) = setup();
        let moved = Handler::call(&obj, "attemptMoveTo", &vec![vector([0., 70., -100.])]).unwrap();
        assert_eq!(
            reserve_player_ref(|p| p.get_datum(&moved).int_value().unwrap()),
            1
        );
        world(|state| {
            step_native(state, 0.01, 1);
            let body = &state.rigid_bodies[0];
            assert_eq!(body.position[2], -100.);
            assert!(body.resting_normal.is_none());
        });
    });
}

#[test]
fn a_blocked_destination_is_checked_and_original_support_survives() {
    run_test(async {
        let (_player, obj) = setup();
        world(|state| {
            let mut mesh = CollisionMesh {
                name: Symbol::empty(),
                vertices: vec![[-100., 0., -100.], [0., 0., 100.], [100., 0., -100.]],
                triangles: vec![[0, 1, 2]],
                aabb_min: [0.; 3],
                aabb_max: [0.; 3],
                body_index: None,
            };
            mesh.compute_aabb();
            state.collision_meshes.push(mesh);
        });
        let moved = Handler::call(&obj, "attemptMoveTo", &vec![vector([0., 2., 0.])]).unwrap();
        assert_eq!(
            reserve_player_ref(|p| p.get_datum(&moved).int_value().unwrap()),
            0
        );
        world(|state| {
            let rb = &state.rigid_bodies[0];
            assert_eq!(rb.position, [0., 10., -500.]);
            assert!(rb.resting_normal.is_some());
        });
    });
}

#[test]
fn direct_and_corrective_position_changes_release_the_contact() {
    run_test(async {
        let (_player, obj) = setup();
        let old = world(|s| s.rigid_bodies[0].resting_normal.clone());
        for op in ["position", "correctorMoveTo", "interpolatingMoveTo"] {
            world(|s| {
                let rb = &mut s.rigid_bodies[0];
                rb.resting_normal = old.clone();
                rb.position = [0., 10., -500.];
                rb.received_force = true;
            });
            let pos = vector([0., 70., -100.]);
            if op == "position" {
                Handler::set_prop(&obj, op, pos).unwrap();
            } else {
                Handler::call(&obj, op, &vec![pos]).unwrap();
            }
            world(|s| {
                let rb = &s.rigid_bodies[0];
                assert_eq!(rb.position, [0., 70., -100.]);
                assert!(rb.resting_normal.is_none(), "{op}");
            });
        }
    });
}
