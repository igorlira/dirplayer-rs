#!/bin/sh
set -e

cd vm-rust
wasm-pack build --target web --release
wasm-opt pkg/vm_rust_bg.wasm -o pkg/vm_rust_bg.wasm-opt.wasm -Oz
mv pkg/vm_rust_bg.wasm-opt.wasm pkg/vm_rust_bg.wasm
cd ..
