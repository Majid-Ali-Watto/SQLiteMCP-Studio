# SQLiteMCP Studio. Everything runs in Docker: the only thing you install is Docker (with Compose).
# The toolchain image (sqlitemcp-dev, see Dockerfile) holds Rust, Node and the Tauri system
# libraries; docker-compose.yml wires it to the repo and to your screen.

# Containers write files into the repo as you, not as root.
export LOCAL_UID := $(shell id -u)
export LOCAL_GID := $(shell id -g)
RUN := docker compose run --rm

.DEFAULT_GOAL := help
.PHONY: help install image dev build bundle install-deb install-built-deb uninstall-deb test test-web test-rust lint fmt e2e shell clean

help: ## Show this list
	@awk -F":.*## " '/^[a-zA-Z0-9_-]+:.*## /{printf "  \033[36m%-12s\033[0m %s\n", $$1, $$2}' $(MAKEFILE_LIST)

install: ## One-time setup: build the toolchain image, install npm packages, download Rust crates
	docker compose build
	$(RUN) install

image: ## Rebuild the toolchain image (only needed after editing the Dockerfile)
	docker compose build

dev: ## Run the app with hot reload; the window opens on your screen (DB_DIR=/path to limit file access)
	$(RUN) dev

build: ## Typecheck and bundle the frontend
	$(RUN) build

bundle: ## Build an installable Linux package (.deb) into ./out
	$(RUN) bundle

install-deb: bundle install-built-deb ## Build the .deb, then install it on this machine

install-built-deb: ## Install the already built .deb from ./out (no rebuild; asks for sudo)
	@ls ./out/*.deb >/dev/null 2>&1 || { echo "No .deb in ./out. Run 'make bundle' first."; exit 1; }
	sudo apt install -y ./out/*.deb

uninstall-deb: ## Remove the installed app from this machine (asks for sudo)
	sudo apt remove -y sq-lite-mcp-studio

test: test-web test-rust ## Run all tests

test-web: ## Frontend: typecheck + vitest
	$(RUN) test-web

test-rust: ## Backend: cargo test
	$(RUN) test-rust

lint: ## cargo fmt --check + clippy -D warnings
	$(RUN) lint

fmt: ## Format the Rust code
	$(RUN) fmt

e2e: ## Run the real app headless and drive its MCP server over HTTP
	$(RUN) e2e

shell: ## Open a shell in the toolchain container
	$(RUN) shell

clean: ## Delete the cargo cache, build output, node_modules and app-data volumes
	docker compose down --volumes --remove-orphans
