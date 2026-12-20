.PHONY: run fmt fmt-check check test test-postgres clippy build verify verify-all \
	api-generate api-check web-install web-dev web-lint web-typecheck web-test \
	web-check web-build

run:
	cargo run -p tianqi-gateway

fmt:
	cargo fmt --all

fmt-check:
	cargo fmt --all -- --check

check:
	cargo check --workspace --all-targets --locked

test:
	cargo test --workspace --locked

# Requires an isolated PostgreSQL 18 database; never use a development database.
test-postgres:
	@test -n "$$TIANQI_TEST_DATABASE_URL" || (echo "TIANQI_TEST_DATABASE_URL is required" >&2; exit 1)
	cargo test -p tianqi-gateway adapter::outbound::postgres --locked -- --ignored

clippy:
	cargo clippy --workspace --all-targets --locked -- -D warnings

build:
	cargo build --workspace --locked

verify: fmt-check check test clippy build

api-generate:
	cargo run --quiet -p tianqi-gateway --example export-openapi > web/openapi.json
	pnpm --dir web run api:generate

api-check:
	cargo run --quiet -p tianqi-gateway --example export-openapi | cmp - web/openapi.json
	pnpm --dir web run api:check

web-install:
	pnpm --dir web install

web-dev:
	pnpm --dir web dev

web-lint:
	pnpm --dir web lint

web-typecheck:
	pnpm --dir web typecheck

web-test:
	pnpm --dir web test

web-check: web-lint web-typecheck web-test

web-build:
	pnpm --dir web build

verify-all: api-check verify web-check web-build
