#!/bin/sh
set -e

cd vm-rust
WASM_OPT=0 wasm-pack build --target web --release
cd ..
