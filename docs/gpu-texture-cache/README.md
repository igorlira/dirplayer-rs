# 2D GPU texture content invalidation

Changing an image without changing its encoded byte length leaves old GPU pixels on screen. The old incremental path compared lengths, while full mesh rebuilds invalidated all textures together. Flash frame capture also only bumped the scene version on size changes, so repainting a same-size car texture could never reach the upload path.

The patch assigns process-wide content generations to images, routes live image mutations through the same helper, and stamps parsed/restored worlds. Exact byte comparison avoids uploading identical repeated captures. A changed image gets a fresh upload and alpha classification; stable images keep their GPU handles even through a geometry rebuild. Retired 2D handles are explicitly deleted.

## Evidence

- [Before browser output](before-browser.txt): five failures with the **upstream renderer**, using the new scene-generation helpers and original versions of the first five regression fixtures. This isolates renderer behavior; it is not a pristine whole-upstream build. The sixth capture-path test was added afterward.
- [After browser output](after-browser.txt): all six WebGL2 tests pass on the final patch. They read real framebuffer pixels and inspect texture handles, rather than mocking the cache.
- [Native output](native-tests.txt): 125 unit tests and 99 existing native tests pass. Four new native tests cover identical/recolored content, removal/recreation, restored/reloaded worlds and merge invalidation.
- Before and after screenshots are checked in beside those logs.

![Final WebGL2 tests](after-browser.jpg)

The browser tests cover same-size red-to-blue pixels, unchanged texture reuse during a mesh rebuild, deleting replaced/renamed handles, replacement worlds with identical counts, alpha metadata, and the actual exported `update_flash_frame` path. Fixtures are self-authored 1-by-1 RGBA images. No game binary or decompiled game/Adobe source is included.

## Reproduction

Use the repository's normal Rust dependencies and wasm32 target. Native validation follows the current Rust workflow:

```sh
cargo test --verbose --manifest-path vm-rust/Cargo.toml -- --skip e2e
cargo check --manifest-path vm-rust/Cargo.toml --target wasm32-unknown-unknown
cargo test --lib --manifest-path vm-rust/Cargo.toml --target wasm32-unknown-unknown --no-run
```

Run `wasm-bindgen-test-runner` matching the Cargo lockfile's wasm-bindgen version (0.2.108 for this revision), passing the test `.wasm` printed by the final command:

```sh
NO_HEADLESS=1 wasm-bindgen-test-runner <test.wasm> texture_cache --nocapture
```

Leave that runner listening on its default port 8000. In another terminal, from the repo root:

```sh
python3 docs/gpu-texture-cache/browser-test-proxy.py
```

Visit http://127.0.0.1:3101 in a WebGL2-capable browser. The adapter supplies an import map for the VM's existing bare `dirplayer-js-api` import; it serves the actual package and proxies the runner. The capture-path fixture registers no-op host UI notifications and creates a browser AudioContext because DirPlayer initializes its sound manager; it plays no audio. Stop both test servers afterward. [wasm-bindgen's browser runner documentation](https://wasm-bindgen.github.io/wasm-bindgen/wasm-bindgen-test/browsers.html) explains interactive mode.

Recorded environment: macOS Apple Silicon, rustc 1.91.1, Node v26.13.1. Native suites use default concurrency. The production wasm32 check passed. Existing compiler warnings remain. Browser tests are a separate manual check, not automatically executed by the current native CI command. Three pre-existing native-only test groups are target-gated because their `player::testing` dependency does not exist on wasm32; they still run on native.

## Review boundaries

This branch is independent of the road geometry and Flash member-image drafts. It changes no Ruffle gitlink, Flash image extraction API, game handling, pointer behavior or persistent storage. All live source-image writers were audited; the parser's temporary direct insertion is followed by a bulk generation stamp. Mesh-only updates no longer pretend to change texture content.

This is a source/self-review, not an independent compatibility certification. Dynamic cubemap refresh and the existing render-to-texture replacement leak are separate issues. Failed image decoding keeps existing policy. Exact byte comparison adds a linear scan for unchanged captures; no broad performance benchmark is claimed. Full movie E2E and other GPU/browser implementations remain maintainer validation work. Upstream fork workflows may need maintainer approval.
