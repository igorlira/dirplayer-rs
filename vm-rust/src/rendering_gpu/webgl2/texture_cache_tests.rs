//! Real WebGL regression coverage for the renderer's texture cache.
use super::{Scene3dRenderer, W3dScene, WebGL2Context};
use crate::player::symbols::{symbol::Symbol, symbol_table::init_symbol_table};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::*;
use web_sys::{HtmlCanvasElement, WebGl2RenderingContext as Gl, WebGlTexture};

fn context() -> WebGL2Context {
    init_symbol_table();
    let canvas: HtmlCanvasElement = web_sys::window()
        .unwrap()
        .document()
        .unwrap()
        .create_element("canvas")
        .unwrap()
        .dyn_into()
        .unwrap();
    canvas.set_width(1);
    canvas.set_height(1);
    let gl: Gl = canvas
        .get_context("webgl2")
        .unwrap()
        .expect("WebGL2 is required for these tests")
        .dyn_into()
        .unwrap();
    WebGL2Context::new(gl).unwrap()
}

fn image(color: [u8; 4]) -> Vec<u8> {
    [
        1u32.to_le_bytes().as_slice(),
        1u32.to_le_bytes().as_slice(),
        &color,
    ]
    .concat()
}

fn pixel(context: &WebGL2Context, texture: &WebGlTexture) -> [u8; 4] {
    let gl = context.gl();
    let fbo = gl.create_framebuffer().unwrap();
    gl.bind_framebuffer(Gl::FRAMEBUFFER, Some(&fbo));
    gl.framebuffer_texture_2d(
        Gl::FRAMEBUFFER,
        Gl::COLOR_ATTACHMENT0,
        Gl::TEXTURE_2D,
        Some(texture),
        0,
    );
    assert_eq!(
        gl.check_framebuffer_status(Gl::FRAMEBUFFER),
        Gl::FRAMEBUFFER_COMPLETE
    );
    let mut rgba = [0; 4];
    gl.read_pixels_with_opt_u8_array(0, 0, 1, 1, Gl::RGBA, Gl::UNSIGNED_BYTE, Some(&mut rgba))
        .unwrap();
    gl.bind_framebuffer(Gl::FRAMEBUFFER, None);
    gl.delete_framebuffer(Some(&fbo));
    rgba
}

fn texture(renderer: &Scene3dRenderer, name: Symbol) -> WebGlTexture {
    renderer.member_data[&(1, 1)].textures[&name].clone()
}

#[wasm_bindgen_test]
fn same_size_recolor_updates_real_gpu_pixels_and_retires_old_texture() {
    let context = context();
    let mut renderer = Scene3dRenderer::new();
    let mut scene = W3dScene::default();
    let name = Symbol::from_str("paint");
    scene.set_texture_image(name, image([255, 0, 0, 255]));
    renderer
        .ensure_member_data(&context, (1, 1), &scene, None)
        .unwrap();
    let old = texture(&renderer, name);
    assert_eq!(pixel(&context, &old), [255, 0, 0, 255]);
    scene.set_texture_image(name, image([0, 0, 255, 255]));
    renderer
        .ensure_member_data(&context, (1, 1), &scene, None)
        .unwrap();
    assert_eq!(pixel(&context, &texture(&renderer, name)), [0, 0, 255, 255]);
    assert!(!context.gl().is_texture(Some(&old)));
}

#[wasm_bindgen_test]
fn unrelated_texture_is_reused_during_a_mesh_rebuild() {
    let context = context();
    let mut renderer = Scene3dRenderer::new();
    let mut scene = W3dScene::default();
    let stable = Symbol::from_str("stable");
    let changed = Symbol::from_str("changed");
    scene.set_texture_image(stable, image([255, 0, 0, 255]));
    scene.set_texture_image(changed, image([0, 0, 255, 255]));
    renderer
        .ensure_member_data(&context, (1, 1), &scene, None)
        .unwrap();
    let old_stable = texture(&renderer, stable);
    let old_changed = texture(&renderer, changed);
    scene.mesh_content_version += 1;
    scene.set_texture_image(changed, image([0, 255, 0, 255]));
    renderer
        .ensure_member_data(&context, (1, 1), &scene, None)
        .unwrap();
    assert_eq!(texture(&renderer, stable), old_stable);
    assert!(context.gl().is_texture(Some(&old_stable)));
    assert!(!context.gl().is_texture(Some(&old_changed)));
    assert_eq!(
        pixel(&context, &texture(&renderer, changed)),
        [0, 255, 0, 255]
    );
}

#[wasm_bindgen_test]
fn renaming_a_texture_with_the_same_scene_counts_deletes_the_old_handle() {
    let context = context();
    let mut renderer = Scene3dRenderer::new();
    let mut scene = W3dScene::default();
    let old_name = Symbol::from_str("old");
    let new_name = Symbol::from_str("new");
    scene.set_texture_image(old_name, image([255, 0, 0, 255]));
    renderer
        .ensure_member_data(&context, (1, 1), &scene, None)
        .unwrap();
    let old = texture(&renderer, old_name);
    scene.remove_texture_image(&old_name);
    scene.set_texture_image(new_name, image([0, 255, 0, 255]));
    renderer
        .ensure_member_data(&context, (1, 1), &scene, None)
        .unwrap();
    assert!(
        !renderer.member_data[&(1, 1)]
            .textures
            .contains_key(&old_name)
    );
    assert!(!context.gl().is_texture(Some(&old)));
    assert_eq!(
        pixel(&context, &texture(&renderer, new_name)),
        [0, 255, 0, 255]
    );
}

#[wasm_bindgen_test]
fn a_same_shape_replacement_world_cannot_reuse_old_pixels() {
    let context = context();
    let mut renderer = Scene3dRenderer::new();
    let name = Symbol::from_str("paint");
    let mut first = W3dScene::default();
    first.set_texture_image(name, image([255, 0, 0, 255]));
    renderer
        .ensure_member_data(&context, (1, 1), &first, None)
        .unwrap();
    let mut replacement = W3dScene::default();
    replacement
        .texture_images
        .insert(name, image([0, 255, 0, 255]));
    replacement.invalidate_texture_images();
    renderer
        .ensure_member_data(&context, (1, 1), &replacement, None)
        .unwrap();
    assert_eq!(pixel(&context, &texture(&renderer, name)), [0, 255, 0, 255]);
}

#[wasm_bindgen_test]
fn recoloring_updates_alpha_classification_too() {
    let context = context();
    let mut renderer = Scene3dRenderer::new();
    let name = Symbol::from_str("paint");
    let mut scene = W3dScene::default();
    scene.set_texture_image(name, image([255, 0, 0, 255]));
    renderer
        .ensure_member_data(&context, (1, 1), &scene, None)
        .unwrap();
    assert!(!renderer.member_data[&(1, 1)].alpha_textures.contains(&name));
    scene.set_texture_image(name, image([0, 0, 255, 128]));
    renderer
        .ensure_member_data(&context, (1, 1), &scene, None)
        .unwrap();
    assert!(renderer.member_data[&(1, 1)].alpha_textures.contains(&name));
    assert!(
        renderer.member_data[&(1, 1)]
            .soft_alpha_textures
            .contains(&name)
    );
    assert_eq!(pixel(&context, &texture(&renderer, name))[3], 128);
}

#[wasm_bindgen::prelude::wasm_bindgen(inline_js = "
import {registerVmCallbacks} from 'dirplayer-js-api';
let audioContext;
export function installTextureTestAudioContext() {
  registerVmCallbacks({onFrameChanged() {}, onScopeListChanged() {}, onScriptErrorCleared() {}, onGlobalListChanged() {}});
    globalThis.getAudioContext = () => audioContext ||= new AudioContext();
}
")]
extern "C" {
    fn installTextureTestAudioContext();
}

#[wasm_bindgen_test]
fn captured_flash_frames_with_equal_dimensions_reach_the_gpu() {
    use crate::{
        director::enums::Shockwave3dInfo,
        player::{
            DirPlayer, PLAYER_OPT,
            cast_lib::{CastLib, CastLibState, CastMemberRef},
            cast_member::{CastMember, CastMemberType, Shockwave3dMember, Shockwave3dRuntimeState},
            reserve_player_mut,
        },
    };
    let context = context();
    installTextureTestAudioContext();
    let (tx, _) = async_std::channel::unbounded();
    unsafe {
        PLAYER_OPT = Some(DirPlayer::new(tx));
    }
    let name = Symbol::from_str("flash-paint");
    let member_ref = CastMemberRef {
        cast_lib: 1,
        cast_member: 1,
    };
    reserve_player_mut(|p| {
        let info = Shockwave3dInfo {
            loops: false,
            duration: 0,
            direct_to_stage: false,
            animation_enabled: false,
            preload: false,
            reg_point: (0, 0),
            default_rect: (0, 0, 1, 1),
            camera_position: None,
            camera_rotation: None,
            bg_color: None,
            ambient_color: None,
        };
        let mut scene = W3dScene::default();
        scene.flash_texture_sources.insert(name, -1);
        let scene = std::rc::Rc::new(scene);
        let w3d = Shockwave3dMember {
            runtime_state: Shockwave3dRuntimeState::from_info(&info, Some(&scene)),
            info,
            parsed_scene: Some(scene),
            source_scene: None,
            w3d_data: vec![],
            converted_from_text: false,
            text3d_state: None,
            text3d_source: None,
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
        cast.insert_member(1, CastMember::new(1, CastMemberType::Shockwave3d(w3d)));
        p.movie.cast_manager.casts.push(cast);
        p.flash_texture_targets
            .insert(-1, (member_ref.clone(), name.to_string()));
    });
    let mut renderer = Scene3dRenderer::new();
    let mut last_generation = 0;
    for (color, changed) in [
        ([255, 0, 0, 255], true),
        ([0, 0, 255, 255], true),
        ([0, 0, 255, 255], false),
    ] {
        crate::update_flash_frame(-1, 1, 1, &color);
        let scene = reserve_player_mut(|p| {
            p.movie
                .cast_manager
                .find_member_by_ref(&member_ref)
                .unwrap()
                .member_type
                .as_shockwave3d()
                .unwrap()
                .parsed_scene
                .as_ref()
                .unwrap()
                .clone()
        });
        renderer
            .ensure_member_data(&context, (1, 1), &scene, None)
            .unwrap();
        assert_eq!(pixel(&context, &texture(&renderer, name)), color);
        let generation = scene.texture_image_version(&name);
        assert_eq!(generation != last_generation, changed);
        last_generation = generation;
    }
    // Exercise the actual exported callback after script assignment and deletion.
    let with_scene = |edit: &dyn Fn(&mut W3dScene)| {
        reserve_player_mut(|p| {
            let world = p
                .movie
                .cast_manager
                .find_mut_member_by_ref(&member_ref)
                .unwrap()
                .member_type
                .as_shockwave3d_mut()
                .unwrap();
            edit(world.scene_mut().unwrap());
        });
    };
    let replacement = image([0, 255, 0, 255]);
    with_scene(&|scene| {
        scene.set_texture_image(name, replacement.clone());
    });
    crate::update_flash_frame(-1, 1, 1, &[255, 0, 0, 255]);
    with_scene(&|scene| {
        assert_eq!(scene.texture_images[&name], replacement);
        scene.flash_texture_sources.insert(name, -1);
        scene.remove_texture_image(&name);
    });
    crate::update_flash_frame(-1, 1, 1, &[255, 0, 0, 255]);
    with_scene(&|scene| assert!(!scene.texture_images.contains_key(&name)));
}
