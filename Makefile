# SQLiteMCP Studio: common tasks. Run `make` for the list.
#
# Two ways to run things:
#   make <target>          uses the Rust and Node toolchains installed on this machine
#   make docker-<target>   uses the toolchain image from ./Dockerfile via docker compose
#                          (nothing but Docker is needed; see docker-compose.yml)

MANIFEST := src-tauri/Cargo.toml
# Containers write files into the repo as you, not as root.
export LOCAL_UID := $(shell id -u)
export LOCAL_GID := $(shell id -g)
COMPOSE := docker compose

.DEFAULT_GOAL := help
.PHONY: help install dev build bundle test test-web test-rust lint fmt e2e clean \
        docker-image docker-test docker-test-web docker-test-rust docker-lint docker-e2e docker-shell docker-clean

help: ## Show this list
	@awk -F":.*## " '/^[a-zA-Z0-9_-]+:.*## /{printf "  \033[36m%-18s\033[0m %s\n", $$1, $$2}' $(MAKEFILE_LIST)

##@ Local toolchain (needs Node, Rust and the Tauri system packages)

install: ## Install npm dependencies (reproducible, from package-lock.json)
	npm ci

dev: ## Run the app with hot reload
	npm run tauri dev

build: ## Typecheck and bundle the frontend
	npm run build

bundle: ## Build the installable desktop app (tauri build)
	npm run tauri build

test: test-web test-rust ## Run all tests

test-web: ## Frontend: typecheck + vitest
	npm run build
	npm test

test-rust: ## Backend: cargo test
	@mkdir -p dist; [ -f dist/index.html ] || echo '<!doctype html>' > dist/index.html
	cargo test --manifest-path $(MANIFEST)

lint: ## cargo fmt --check + clippy -D warnings
	@mkdir -p dist; [ -f dist/index.html ] || echo '<!doctype html>' > dist/index.html
	cargo fmt --manifest-path $(MANIFEST) --check
	cargo clippy --manifest-path $(MANIFEST) --all-targets -- -D warnings

fmt: ## Format the Rust code
	cargo fmt --manifest-path $(MANIFEST)

e2e: build ## Build the app and drive its MCP server headless (needs Xvfb, python3, curl)
	cargo build --manifest-path $(MANIFEST) --features tauri/custom-protocol
	APP_BIN=src-tauri/target/debug/sqlitemcp-studio scripts/e2e-smoke.sh

clean: ## Remove build output (dist, src-tauri/target)
	rm -rf dist src-tauri/target

##@ Docker (only Docker needed)

docker-image: ## Build the toolchain image (sqlitemcp-dev)
	$(COMPOSE) build shell

docker-test: docker-test-rust docker-test-web ## Run all tests in containers

docker-test-rust: ## Backend tests in a container
	$(COMPOSE) run --rm rust-test

docker-test-web: ## Frontend typecheck + tests in a container
	$(COMPOSE) run --rm web-test

docker-lint: ## fmt + clippy in a container
	$(COMPOSE) run --rm rust-lint

docker-e2e: ## Headless end-to-end smoke test in a container
	$(COMPOSE) run --rm e2e

docker-shell: ## Open a shell in the toolchain container
	$(COMPOSE) run --rm shell

docker-clean: ## Delete the cargo cache, build output and node_modules volumes
	$(COMPOSE) down --volumes
