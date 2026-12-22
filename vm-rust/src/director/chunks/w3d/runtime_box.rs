//! Tessellation for Director's script-created #box model resources.

#[derive(Clone, Debug)]
pub struct BoxPrimitiveSettings {
    pub width_vertices: u32,
    pub height_vertices: u32,
    pub length_vertices: u32,
    pub front: bool,
    pub back: bool,
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

impl Default for BoxPrimitiveSettings {
    fn default() -> Self {
        // Verified against Adobe's original projector: two vertices per edge,
        // six closed faces (some versions of the manual incorrectly list four).
        Self {
            width_vertices: 2,
            height_vertices: 2,
            length_vertices: 2,
            front: true,
            back: true,
            top: true,
            bottom: true,
            left: true,
            right: true,
        }
    }
}

impl BoxPrimitiveSettings {
    /// Emulator allocation limit for the raw position, normal, UV, and triangle
    /// buffers of one resource. Includes every enabled face and both windings.
    pub fn fits_geometry_budget(&self, facing: &str) -> bool {
        const LIMIT: u64 = 64 * 1024 * 1024;
        let x = u64::from(self.height_vertices.max(2));
        let y = u64::from(self.width_vertices.max(2));
        let z = u64::from(self.length_vertices.max(2));
        let mut remaining = if facing.eq_ignore_ascii_case("both") {
            LIMIT / 2
        } else {
            LIMIT
        };
        for (a, b, faces) in [
            (x, y, [self.front, self.back]),
            (z, y, [self.left, self.right]),
            (x, z, [self.top, self.bottom]),
        ] {
            // Each axis is u32, so the grid product fits in u64. Bound it
            // before multiplying by strides or narrowing to a mesh index.
            for _ in faces.into_iter().filter(|enabled| *enabled) {
                if a * b > remaining / 32 {
                    return false;
                }
                let bytes = a * b * 32 + (a - 1) * (b - 1) * 2 * 12;
                if bytes > remaining {
                    return false;
                }
                remaining -= bytes;
            }
        }
        true
    }
}

#[derive(Clone, Default)]
pub struct BoxGeometry {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub tex_coords: Vec<[f32; 2]>,
    pub faces: Vec<[u32; 3]>,
}

/// Width is X, height is Y, length is Z. Faces do not share vertices:
/// their normals and UV seams must remain independent at the box edges.
pub fn generate_box(
    width: f32,
    height: f32,
    length: f32,
    settings: &BoxPrimitiveSettings,
) -> Vec<BoxGeometry> {
    let mut patches = Vec::new();
    // Native box resources swap the vertex-count property names for X/Y.
    // Width/height DIMENSIONS still mean X/Y respectively.
    let nx = settings.height_vertices.max(2);
    let ny = settings.width_vertices.max(2);
    let nz = settings.length_vertices.max(2);
    let hx = width * 0.5;
    let hy = height * 0.5;
    let hz = length * 0.5;

    let mut add_face = |origin, u_axis, v_axis, normal, columns, rows| {
        let mut geometry = BoxGeometry::default();
        geometry.add_face(origin, u_axis, v_axis, normal, columns, rows);
        patches.push(geometry);
    };

    // Each face is a separate mesh with a row-major grid.
    // U cross V points out of the box.
    // Director calls the -Z face front and the +Z face back.
    if settings.front {
        add_face(
            [hx, -hy, -hz],
            [-width, 0.0, 0.0],
            [0.0, height, 0.0],
            [0.0, 0.0, -1.0],
            nx,
            ny,
        );
    }
    if settings.right {
        add_face(
            [hx, -hy, hz],
            [0.0, 0.0, -length],
            [0.0, height, 0.0],
            [1.0, 0.0, 0.0],
            nz,
            ny,
        );
    }
    if settings.back {
        add_face(
            [-hx, -hy, hz],
            [width, 0.0, 0.0],
            [0.0, height, 0.0],
            [0.0, 0.0, 1.0],
            nx,
            ny,
        );
    }
    if settings.left {
        add_face(
            [-hx, -hy, -hz],
            [0.0, 0.0, length],
            [0.0, height, 0.0],
            [-1.0, 0.0, 0.0],
            nz,
            ny,
        );
    }
    if settings.top {
        add_face(
            [hx, hy, -hz],
            [-width, 0.0, 0.0],
            [0.0, 0.0, length],
            [0.0, 1.0, 0.0],
            nx,
            nz,
        );
    }
    if settings.bottom {
        add_face(
            [-hx, -hy, -hz],
            [width, 0.0, 0.0],
            [0.0, 0.0, length],
            [0.0, -1.0, 0.0],
            nx,
            nz,
        );
    }
    patches
}

impl BoxGeometry {
    pub fn back_face(&self) -> Self {
        let mut back = self.clone();
        for normal in &mut back.normals {
            for component in normal {
                *component = -*component;
            }
        }
        for face in &mut back.faces {
            face.swap(1, 2);
        }
        for uv in &mut back.tex_coords {
            uv[0] = -uv[0];
        }
        back
    }

    fn add_face(
        &mut self,
        origin: [f32; 3],
        u_axis: [f32; 3],
        v_axis: [f32; 3],
        normal: [f32; 3],
        columns: u32,
        rows: u32,
    ) {
        let vertices = (columns * rows) as usize;
        self.positions.reserve_exact(vertices);
        self.normals.reserve_exact(vertices);
        self.tex_coords.reserve_exact(vertices);
        self.faces
            .reserve_exact((2 * (columns - 1) * (rows - 1)) as usize);
        let base = self.positions.len() as u32;
        for row in 0..rows {
            let v = row as f32 / (rows - 1) as f32;
            for column in 0..columns {
                let u = column as f32 / (columns - 1) as f32;
                self.positions.push(std::array::from_fn(|axis| {
                    origin[axis] + u * u_axis[axis] + v * v_axis[axis]
                }));
                self.normals.push(normal);
                // Lingo's UV API maps both centred components by +0.5.
                // The renderer additionally flips V for top-down image storage.
                // Native Director keeps the UVs just inside the texture border.
                let s = (u + 0.0001).min(0.9999);
                let t = (v + 0.0001).min(0.9999);
                self.tex_coords.push([s - 0.5, t - 0.5]);
            }
        }
        for row in 0..rows - 1 {
            for column in 0..columns - 1 {
                let a = base + row * columns + column;
                let b = a + 1;
                let c = a + columns;
                let d = c + 1;
                self.faces.push([d, a, b]);
                self.faces.push([c, a, d]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn budget_accounts_for_windings_and_all_enabled_faces_without_allocating() {
        let mut settings = top_only();
        settings.height_vertices = 1024;
        settings.length_vertices = 1024;
        assert!(settings.fits_geometry_budget("front"));
        assert!(!settings.fits_geometry_budget("both"));
        settings.bottom = true;
        assert!(!settings.fits_geometry_budget("front"));
        settings.height_vertices = u32::MAX;
        settings.length_vertices = u32::MAX;
        assert!(!settings.fits_geometry_budget("front"));
    }

    fn top_only() -> BoxPrimitiveSettings {
        BoxPrimitiveSettings {
            front: false,
            back: false,
            bottom: false,
            left: false,
            right: false,
            ..Default::default()
        }
    }

    #[test]
    fn open_box_is_a_subdivided_surface_even_at_zero_height() {
        let settings = BoxPrimitiveSettings {
            length_vertices: 400,
            height_vertices: 4,
            ..top_only()
        };
        let mesh = generate_box(500.0, 0.0, 39900.0, &settings).remove(0);
        assert_eq!(mesh.positions.len(), 1600);
        assert_eq!(mesh.faces.len(), 399 * 3 * 2);
        assert!(mesh.positions.iter().all(|v| v[1] == 0.0));
        assert!(mesh.faces.iter().flatten().all(|&v| v < 1600));
        // A reverse scan consumes one lateral row at a time.
        let row: Vec<_> = mesh.positions.iter().rev().take(4).collect();
        assert!(row.windows(2).all(|p| p[0][0] < p[1][0]));
        assert!(row.iter().all(|p| p[2] == 19950.0));
    }

    #[test]
    fn top_patch_matches_native_director_vertex_and_uv_order() {
        // Captured from Adobe's original projector, not a renderer approximation.
        let mesh = generate_box(50.0, 50.0, 50.0, &top_only()).remove(0);
        assert_eq!(
            mesh.positions,
            vec![
                [25.0, 25.0, -25.0],
                [-25.0, 25.0, -25.0],
                [25.0, 25.0, 25.0],
                [-25.0, 25.0, 25.0],
            ]
        );
        let expected_uvs = [
            [0.0001, 0.0001],
            [0.9999, 0.0001],
            [0.0001, 0.9999],
            [0.9999, 0.9999],
        ];
        for (stored, expected) in mesh.tex_coords.iter().zip(expected_uvs) {
            let uv = [stored[0] + 0.5, stored[1] + 0.5];
            assert!((uv[0] - expected[0]).abs() < 0.000001);
            assert!((uv[1] - expected[1]).abs() < 0.000001);
        }
        assert_eq!(mesh.faces, vec![[3, 0, 1], [2, 0, 3]]);
    }

    #[test]
    fn native_box_faces_are_separate_meshes_in_director_order() {
        let meshes = generate_box(50.0, 30.0, 70.0, &Default::default());
        assert_eq!(meshes.len(), 6);
        let normals: Vec<_> = meshes.iter().map(|mesh| mesh.normals[0]).collect();
        assert_eq!(
            normals,
            vec![
                [0.0, 0.0, -1.0],
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                [-1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [0.0, -1.0, 0.0],
            ]
        );
        assert!(meshes.iter().all(|mesh| mesh.positions.len() == 4));
        assert_eq!(
            meshes[5].positions,
            vec![
                [-25.0, -15.0, -35.0],
                [25.0, -15.0, -35.0],
                [-25.0, -15.0, 35.0],
                [25.0, -15.0, 35.0],
            ]
        );
    }

    #[test]
    fn unequal_subdivisions_and_triangle_indices_match_native_probe() {
        let settings = BoxPrimitiveSettings {
            height_vertices: 3,
            width_vertices: 5,
            length_vertices: 4,
            ..top_only()
        };
        let mesh = generate_box(50.0, 30.0, 70.0, &settings).remove(0);
        assert_eq!(mesh.positions.len(), 12);
        assert_eq!(
            &mesh.positions[..3],
            &[
                [25.0, 15.0, -35.0],
                [0.0, 15.0, -35.0],
                [-25.0, 15.0, -35.0],
            ]
        );
        let faces: Vec<_> = mesh.faces[..8]
            .iter()
            .map(|face| face.map(|i| i + 1))
            .collect();
        assert_eq!(
            faces,
            vec![
                [5, 1, 2],
                [4, 1, 5],
                [6, 2, 3],
                [5, 2, 6],
                [8, 4, 5],
                [7, 4, 8],
                [9, 5, 6],
                [8, 5, 9],
            ]
        );
        assert!((mesh.tex_coords[1][0] + 0.5 - 0.5001).abs() < 0.000001);
        let back = mesh.back_face();
        assert_eq!(back.positions, mesh.positions);
        assert_eq!(back.faces[0], [4, 1, 0]);
        assert_eq!(back.normals[0], [0.0, -1.0, 0.0]);
        assert!((back.tex_coords[1][0] + 0.5 - 0.4999).abs() < 0.000001);
    }

    #[test]
    fn dimensions_and_subdivision_axes_are_independent() {
        let settings = BoxPrimitiveSettings {
            width_vertices: 5,
            height_vertices: 3,
            length_vertices: 7,
            ..Default::default()
        };
        let meshes = generate_box(20.0, 30.0, 40.0, &settings);
        assert_eq!(meshes.len(), 6);
        assert_eq!(
            meshes.iter().map(|m| m.positions.len()).sum::<usize>(),
            2 * (3 * 5 + 3 * 7 + 7 * 5)
        );
        assert_eq!(
            meshes.iter().map(|m| m.faces.len()).sum::<usize>(),
            4 * (2 * 4 + 2 * 6 + 6 * 4)
        );
        assert!(
            meshes
                .iter()
                .flat_map(|m| &m.positions)
                .all(|p| p[0].abs() <= 10.0 && p[1].abs() <= 15.0 && p[2].abs() <= 20.0)
        );
        for mesh in &meshes {
            for face in &mesh.faces {
                let p = face.map(|i| mesh.positions[i as usize]);
                let ab: [f32; 3] = std::array::from_fn(|i| p[1][i] - p[0][i]);
                let ac: [f32; 3] = std::array::from_fn(|i| p[2][i] - p[0][i]);
                let cross = [
                    ab[1] * ac[2] - ab[2] * ac[1],
                    ab[2] * ac[0] - ab[0] * ac[2],
                    ab[0] * ac[1] - ab[1] * ac[0],
                ];
                let normal = mesh.normals[face[0] as usize];
                assert!(cross.iter().zip(normal).map(|(a, b)| a * b).sum::<f32>() > 0.0);
            }
        }
    }

    #[test]
    fn opening_every_face_removes_all_geometry() {
        let settings = BoxPrimitiveSettings {
            top: false,
            ..top_only()
        };
        assert!(generate_box(50.0, 50.0, 50.0, &settings).is_empty());
    }
}
