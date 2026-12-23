# `make demo` builds the contract, installs the demo's dependencies and runs the testnet demo.
export STELLAR_CLI_VERSION ?= 30.0.1

.PHONY: test build demo
test:
	cargo test

build:
	rustup target add wasm32v1-none
	cargo build --release --target wasm32v1-none

demo: build
	cd demo && npm install && node demo.mjs
