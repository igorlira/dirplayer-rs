# Script-created box geometry: evidence and regression coverage

## Trigger and resulting behavior

A script-created `#box` ignored face switches and subdivision counts, leaving a single 24-vertex cube. Movies that deform a top-only road grid consequently used invalid mesh indices. An original-game debugger capture recorded `List index 0 out of bounds (list has 24 items)`; a builder probe reported 400 longitudinal samples, four strips and only 24 vertices.

For an existing 3D member, a minimal version of the affected operation is:

```lingo
road = member("world").newModelResource("road", #box, #front)
road.front = 0
road.back = 0
road.left = 0
road.right = 0
road.bottom = 0
road.height = 0
road.heightVertices = 4
road.lengthVertices = 400
```

The top face now contains 1,600 vertices and 2,394 triangles. Each enabled face remains a separate mesh, and #back/#both reverse the appropriate normals, winding and U coordinates. Box changes refresh geometry metadata and shader-binding lengths, including when every face is disabled.

## Original Director observations

The included probe programs were authored for this investigation and run against the original Adobe Director 10.1.1 projector (SPRD loader supplied through Flashpoint), under Wine 10.20. They create their own geometry and inspect public Lingo/meshDeform output; no Adobe implementation was decompiled. Logs have normalized line delimiters for readability.

| Probe | Captured output | Checks |
|---|---|---|
| [Default counts](original-box-before.lingo) | [Trace](box-before-direct.log) | Two vertices per axis in this runtime; captured model geometry is a snapshot |
| [Unequal axes](original-box-map.lingo) | [Trace](box-native-map.log) | Dimension/count axes, row ordering and UVs |
| [Mesh/face iteration](original-box-faces2.lingo) | [Trace](box-native-faces2.log) | Six separate meshes, mesh order and one-based face indices |
| [Facing](original-box-facing.lingo) | [Trace](box-native-facing.log) | Front/back/both mesh behavior and mirrored U |

Important observed details: width is X, height is Y, length is Z; the vertex-count property names map heightVertices to X, widthVertices to Y, and lengthVertices to Z. Mesh order is front(-Z), right(+X), back(+Z), left(-X), top(+Y), bottom(-Y). A 3-by-4 top grid has first triangles [5,1,2], [4,1,5] in Lingo's one-based coordinates.

The [Director MX dictionary](https://www.manualslib.com/manual/389805/Macromedia-Director-Mx-Lingo-Dictionary.html?page=340) documents the subdivision property but lists a default of four. These tests use the measured two-vertex default from the stated native runtime rather than silently treating that manual default as observed behavior. Other Director versions have not been exhaustively compared.

## Regression tests and validation

Six tessellator tests cover zero-height roads, all-disabled faces, native face order, vertex/UV/triangle order, independent dimensions/subdivisions and back-facing output. Four additional tests exercise the actual resource creation/setter/getter handlers: open-road geometry plus metadata, invalid count rejection without mutation, #both mesh pairs, and preserving unrelated primitive behavior.

```sh
cargo test --verbose --manifest-path vm-rust/Cargo.toml -- --skip e2e
cargo check --manifest-path vm-rust/Cargo.toml --target wasm32-unknown-unknown
```

Result: **131 native unit tests passed**, including the ten new tests; wasm32 compilation check passed. The default-thread CI-style Cargo test invocation also completed successfully. See [native test output](native-tests.log). External-asset movie E2E suites were not run. Existing compiler warnings remain in unrelated code.

## Gameplay context

![Road printing in the combined compatibility build](combined-build-road-printing.jpg)

This screenshot is historical evidence from Drift ’n’ Burn 2 running with the combined compatibility patch. It demonstrates why the grid was needed; it does not claim that this isolated PR alone fixes loading, Flash or physics. No original game binary or decompiled game source is included.

## Review scope and remaining limits

- Imported W3D geometry is untouched. The box tessellator is shared by initial creation and later resource updates.
- Sphere/cylinder/plane generation is retained. Metadata refresh and the new face/count mutations are restricted to boxes; a regression checks the unrelated-primitive path.
- Native-style 50-unit box dimensions and new mesh/vertex order intentionally replace the old unit-cube approximation. Content depending on the old emulator approximation can look different.
- Probe evidence establishes the stated CPU geometry behavior, not numerical identity of every renderer, very large allocation limits, physics or every Director version.
- No game-name branches, machine paths, startup debugger hooks, extra logging or generated build binaries were added to production code. Native tests are cfg(test); evidence lives under docs.
