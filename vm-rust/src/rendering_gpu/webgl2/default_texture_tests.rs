use super::{CHECKER_PIXELS, IDENTITY_4X4, default_checker_transform};
use crate::director::chunks::w3d::runtime_box::generate_box;

// Apply the vertex shader's UV remap and nearest sampling to the default texture,
// indexing the projected corners by position, independently of vertex order.
fn check_face(normal: [f32; 3], up: usize) {
    let face = generate_box(50.0, 30.0, 70.0, &Default::default())
        .into_iter()
        .find(|mesh| mesh.normals[0] == normal)
        .unwrap();
    let transform = default_checker_transform("box");
    let mut colors = [[0u8; 4]; 4];
    for (pos, [u, v]) in face.positions.iter().zip(face.tex_coords) {
        let x = 0.5 + u;
        let y = 0.5 - v;
        let col = ((transform[0] * x + transform[4] * y + transform[12]) * 2.0) as usize;
        let row = ((transform[1] * x + transform[5] * y + transform[13]) * 2.0) as usize;
        let offset = (row * 2 + col) * 4;
        let corner = usize::from(pos[0] > 0.0) + 2 * usize::from(pos[up] < 0.0);
        colors[corner].copy_from_slice(&CHECKER_PIXELS[offset..offset + 4]);
    }
    let red = [204, 102, 102, 255];
    let white = [255; 4];
    assert_eq!(colors, [red, white, white, red]);
}

#[test]
fn default_texture_on_positive_z_face_matches_director() {
    check_face([0.0, 0.0, 1.0], 1);
}

#[test]
fn default_texture_on_negative_y_face_matches_director() {
    check_face([0.0, -1.0, 0.0], 2);
}

#[test]
fn non_box_primitives_keep_their_default_texture_orientation() {
    for primitive in ["sphere", "plane", "cylinder"] {
        assert_eq!(default_checker_transform(primitive), IDENTITY_4X4);
    }
    // Director displays a white upper-left quadrant on a sphere seen from +Z.
    // Inverting the shared checker pixels to fix boxes would also change this.
    assert_eq!(&CHECKER_PIXELS[12..16], &[255; 4]);
}
