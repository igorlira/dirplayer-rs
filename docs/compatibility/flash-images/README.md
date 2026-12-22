# Flash member poster images: evidence and regression coverage

## Trigger and resulting behavior

`member.posterFrame` writes were ignored, and `member.image` for a Flash cast member did not return a usable bitmap. Movies using SWF frames as texture or overlay sources therefore received missing/stale images.

```lingo
source = member("paint")
source.posterFrame = 2
firstImage = source.image
source.posterFrame = 3
secondImage = source.image
```

The read now prepares a snapshot asynchronously when needed and returns independent Bitmap values. Bytecode GetObjProp/GetChainedProp and runtime AST property access share this preparation path. Ordinary and cached bytecode property reads retain the synchronous fast path. The source URL, SWF bytes, dimensions, frame and movie generation protect against stale reuse.

An offscreen Ruffle player is separate from on-stage players. It seeks the requested root frame and waits for a source-frame interval plus browser painting before capture. Linked SWFs retain their source URL; embedded members resolve against the containing cast/movie. Pixel capture supports the existing extension main-world bridge. No Ruffle submodule update is required.

## Independent browser fixture

[generate-poster-fixture.py](generate-poster-fixture.py) produces the self-authored 146-byte [SWF7 fixture](poster-frames.swf): a red square, green square and blue square on frames 1, 2 and 3. It contains no game or Adobe source/assets. The [browser harness](smoke.html) imports the actual renderer, requests 1,2,3,1, checks center RGBA values and verifies that a separate live player's frame stays at 3.

After building/copying the project's normal Ruffle assets into public/ruffle:

```sh
python3 docs/compatibility/flash-images/generate-poster-fixture.py
npx vite --host 127.0.0.1 --port 3101
```

Open `http://127.0.0.1:3101/docs/compatibility/flash-images/smoke.html` and click Capture frames. This manual regression harness is under docs and is not an application entry point or production debug feature.

The recorded run used the pre-method-resolution DirPlayer Ruffle bundle, not our later method-resolution/pointer changes. It successfully returned [255,0,0,255], [0,255,0,255], [0,0,255,255], then red again, while the independent live timeline remained at 3. See [rendered browser result](poster-browser-smoke.txt).

![Actual Ruffle poster-frame capture](poster-browser-smoke.jpg)

## Automated regression coverage

```sh
cargo test --verbose --manifest-path vm-rust/Cargo.toml -- --skip e2e
cargo check --manifest-path vm-rust/Cargo.toml --target wasm32-unknown-unknown
CI=true npm test -- --watchAll=false --runInBand --runTestsByPath src/services/flashPosterRenderer.test.ts src/services/flashPosterBridge.test.ts
npx tsc --noEmit
```

Results: **128 native unit tests passed**, including four image/cache/preflight tests and three source-URL tests. **14 JavaScript tests passed**: eleven renderer tests plus three tests of the actual exported global shim/reset integration. wasm32 compilation and TypeScript checks passed. See [native output](native-tests.log) and [JavaScript output](flash-poster-tests.log). Existing compiler warnings remain; external-asset movie E2E suites and a full isolated-world extension replay were not run.

Tests exercise serialized frames, copied WASM bytes, independent returned pixels, reset/capture races, cache reuse and eviction, source URL keys, clamped frame reuse, stalled loads, invalid dimensions, bridge routing, the host's disableFlash preference and reset integration.

## Defects found and corrected during PR review

- A caller could mutate a cached pixel buffer. The test returned 99 instead of the original 1; public results now copy the cached bytes.
- A stalled load could keep the serialized queue pending forever. Operations now time out and reset detaches the old queue.
- Reset during an asynchronous bridge capture could still return old-movie pixels. Generation is rechecked after asynchronous boundaries and cleanup.
- Oversized snapshots are rejected before canvas/allocation work, and out-of-range poster requests use the actual clamped frame as their cache key.
- The global image shim honors the existing host disableFlash flag.

The [initial failure log](flash-poster-review-before.log) and [capture/reset race failure](flash-capture-reset-before.log) document actual failing regressions before correction. The final fourteen-test log records their passing state; these logs are deliberately not presented as failures against pristine upstream, where the feature did not exist.

## Original-game context

An earlier live getter check returned width 256, height 256 and center pixel rgb(201,128,128) for a creator overlay. The full compatibility build also produced this car-paint result:

![Car paint in the combined compatibility build](combined-build-car-paint.jpg)

This historical screenshot uses additional texture-generation/rendering fixes that are deliberately outside this PR. It explains the need for frame extraction; the independent SWF fixture above is the focused renderer proof. No original game binary or decompiled game source is included.

## Review scope and limits

Offscreen players are muted, cannot call host scripts through ExternalInterface and cannot open URLs. Their instance count is limited to four; cached pixels and individual snapshots are limited to 32 MiB. Each awaited operation and paint has a ten-second timeout. These are explicit emulator resource policies, not claims about native Adobe limits.

Frames whose scripts redirect the root timeline can fail the explicit frame check. Very slow Flash frame rates or background-tab painting can time out. Native non-browser extraction reports an explicit browser-runtime requirement. The direct browser fixture passes; bridge behavior has automated routing/race coverage, rather than a complete Chrome-extension realm replay. Exact Adobe poster rendering across arbitrary animated/action-heavy SWFs remains a compatibility boundary.

No game-name branches, machine paths, console/debug tracing, startup debugger hooks, production smoke pages, third-party build output or unrelated physics/input/storage/method-dispatch patches are added. The smoke page is an explicit docs-only regression fixture. The GPU texture-generation fix is a separate follow-up.
