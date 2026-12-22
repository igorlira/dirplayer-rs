# Flash scalar properties and array subscripts

Implicit Flash property writes currently turn every Lingo scalar into a JavaScript string. For ActionScript code such as `points += score`, two numeric assignments can therefore concatenate instead of adding. Separately, undeclared Flash sprite properties do not reach the root timeline, and Flash object references do not support bracket access through the normal VM or runtime text evaluator.

The patch carries Lingo integers/floats as JavaScript Numbers, keeps Strings as Strings, forwards otherwise-undeclared Flash sprite properties to the root, and adds zero-based Flash object subscripts. Declared behavior properties and built-in sprite properties retain priority. Ordinary Lingo list indexing is unchanged. Subscript string keys preserve their case without passing through the case-insensitive Symbol interner.

## Evidence and tests

- [Browser VM output](browser-tests.txt): four tests exercise the real compiled WASM setter/getter, VM subscript dispatch, runtime text evaluation, and sprite/behavior precedence against a small self-authored JS object fixture.
- The score fixture assigns 359 and 315 and performs JavaScript `points += score`: the result is numeric 674. A -1.25 float yields 672.75. A numeric-looking string `00359` remains a string.
- Array reads/writes address elements 0 and 1. String keys `Name` and `name` remain distinct; unsupported path delimiters are rejected. The same check confirms index 0 remains invalid for an ordinary Lingo list.
- [JavaScript output](javascript-tests.txt): seven tests cover ready direct writes, writes queued before instance creation in their original order, and ready extension writes through the actual manager and synchronous DOM bridge request.
- [Native output](native-tests.txt): 124 unit tests and 99 existing native tests pass, including three scalar-conversion regressions. [TypeScript](typecheck.txt) and production wasm32 compilation pass.

![Final browser VM tests](browser-tests.jpg)

These browser tests isolate Director-side transport with a JavaScript object fixture. They **do not run a SWF, certify Adobe equivalence, or exercise a full isolated-world extension**. The scalar type error is directly established by the old Rust `&str` import/string conversion and the new WASM-to-JS assertions. No original game binary, decompiled game/Adobe implementation source or Ruffle changes are included.

## Reproduction

Use the repository's normal dependencies:

```sh
cargo test --verbose --manifest-path vm-rust/Cargo.toml -- --skip e2e
cargo check --manifest-path vm-rust/Cargo.toml --target wasm32-unknown-unknown
CI=true npm test -- --watch=false --runInBand --runTestsByPath src/services/flashPropertyInterop.test.ts
npx tsc --noEmit
cargo test --lib --manifest-path vm-rust/Cargo.toml --target wasm32-unknown-unknown --no-run
```

Use `wasm-bindgen-test-runner` matching the Cargo lockfile's wasm-bindgen version (0.2.108 here), passing the test `.wasm` printed by Cargo:

```sh
NO_HEADLESS=1 wasm-bindgen-test-runner <test.wasm> flash_property_tests --nocapture
```

Leave the runner on its default port 8000. In another terminal, from the repo root:

```sh
python3 docs/flash-property-interop/browser-test-proxy.py
```

Visit http://127.0.0.1:3101. The adapter adds an import map for the VM's existing `dirplayer-js-api` package and otherwise proxies the runner. The fixture registers no-op host UI callbacks and creates a browser AudioContext for DirPlayer's normal initialization; no audio is played. Stop both servers afterward.

Recorded environment: macOS Apple Silicon, rustc 1.91.1, Node v26.13.1. Default native test concurrency. Existing compiler warnings remain. Browser tests are separate manual checks, not run by current native CI. Pre-existing tests requiring the native-only `player::testing` module are target-gated so the browser unit harness compiles; native coverage remains active.

## Review and scope

Explicit `sprite.setVariable(name, string)` retains its existing string contract. VOID and unsupported compound assignments retain the previous literal `"null"` fallback; this patch does not invent new object/VOID marshalling rules. Property helpers accept an existing player borrow so the new subscript and root-forwarding paths do not re-enter the global mutable-player accessor. Root writes release the sprite borrow before calling the Flash bridge.

Literal subscript keys containing `.`, `:` or `/` cannot be represented safely through the existing path API and return a clear error. General literal-key transport requires a separate Ruffle API. Existing extension reads that cannot return object references and dot-property name casing retain their previous limitations. Case-insensitive implicit method dispatch also needs a separate integration-fork Ruffle change and is excluded here.

This is a source/self-review, not an independent runtime certification. Source review retained built-in/declared-property precedence and the non-Flash fallback. Full movie E2E, native Director comparisons and real isolated-world extension coverage remain validation boundaries. No debug hooks or game-specific branches are added to production code. The patch is independent of the road, member-image and GPU cache drafts.
