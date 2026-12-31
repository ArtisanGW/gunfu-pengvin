CARGO ?= cargo
LUAU_CLI_DIR ?= $(HOME)/.local/share/gunfu-pengvin/tools/luau-0.751
GUNFU_SOURCE_ASI ?=
LIB := target/release/libgunfu.so

.PHONY: all test test-luau inspect clean

all:
	$(CARGO) build --workspace --release --offline

test:
	$(CARGO) test --workspace --all-targets --offline
	GUNFU_SOURCE_ASI="$(GUNFU_SOURCE_ASI)" PYTHONDONTWRITEBYTECODE=1 python3 -B -m unittest discover -s tests -v
	$(MAKE) test-luau

test-luau:
	PYTHONDONTWRITEBYTECODE=1 python3 -B tests/run_luau_tests.py --cli-dir "$(LUAU_CLI_DIR)"

inspect: all
	file $(LIB)
	sha256sum $(LIB)
	nm -D --defined-only $(LIB)
	readelf -d $(LIB) | grep -E 'NEEDED|RPATH|RUNPATH' || true
	ldd $(LIB)

clean:
	$(CARGO) clean
