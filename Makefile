CXX := /home/linuxbrew/.linuxbrew/bin/clang++
PENGVIN_INCLUDE ?= $(HOME)/.local/share/PengVIn/current/source/crates/pengvin-mod/include
BUILD_DIR := build
LIB := $(BUILD_DIR)/libgunfu.so
TEST_BIN := $(BUILD_DIR)/gunfu_tests
TRANSPORT_TEST_BIN := $(BUILD_DIR)/transport_tests
NATIVE_TEST_BIN := $(BUILD_DIR)/native_tests
TIME_SCALE_TEST_BIN := $(BUILD_DIR)/time_scale_tests
HUD_TEST_BIN := $(BUILD_DIR)/hud_tests
LUAU_CLI_DIR ?= $(HOME)/.local/share/gunfu-pengvin/tools/luau-0.751
GUNFU_SOURCE_ASI ?=

CPPFLAGS := -Iinclude -I$(PENGVIN_INCLUDE)
CXXFLAGS := -std=c++20 -O2 -g -fPIC -fvisibility=hidden -fvisibility-inlines-hidden -Wall -Wextra -Wpedantic -Werror -stdlib=libc++ $(EXTRA_CXXFLAGS)
# Static libc++/libc++abi/libunwind avoid a host Homebrew dependency inside
# PengVIn's Arch container. Do not add a Homebrew RPATH to the shipped module.
LDFLAGS := -stdlib=libc++ -L/home/linuxbrew/.linuxbrew/lib -static-libstdc++ $(EXTRA_LDFLAGS)
MODULE_LDFLAGS := $(LDFLAGS) -Wl,--exclude-libs,ALL -Wl,--version-script=exports.map

SOURCES := src/gunfu.cpp src/resources.cpp src/codec.cpp
OBJECTS := $(patsubst src/%.cpp,$(BUILD_DIR)/%.o,$(SOURCES))
DEPS := $(OBJECTS:.o=.d)
RESOURCE_HEADERS := include/gunfu/resources.hpp
CODEC_HEADERS := include/gunfu/codec.hpp include/gunfu/resources.hpp
TRANSPORT_HEADERS := include/gunfu/transport.hpp
NATIVE_HEADERS := src/native.hpp include/gunfu/resources.hpp
TIME_SCALE_HEADERS := include/gunfu/time_scale.hpp
HUD_HEADERS := include/gunfu/hud.hpp

.PHONY: all test test-luau inspect clean
all: $(LIB)

$(LIB): $(OBJECTS) Makefile exports.map
	$(CXX) -shared $(MODULE_LDFLAGS) $(OBJECTS) -o $@

$(BUILD_DIR)/%.o: src/%.cpp Makefile | $(BUILD_DIR)
	$(CXX) $(CPPFLAGS) $(CXXFLAGS) -MMD -MP -c $< -o $@

$(BUILD_DIR)/gunfu.o: $(HUD_HEADERS)

$(BUILD_DIR):
	mkdir -p $@

$(TEST_BIN): src/resources.cpp src/codec.cpp tests/resource_tests.cpp tests/codec_tests.cpp $(RESOURCE_HEADERS) $(CODEC_HEADERS) Makefile | $(BUILD_DIR)
	$(CXX) $(CPPFLAGS) $(CXXFLAGS) $(filter %.cpp,$^) $(LDFLAGS) -o $@

$(TRANSPORT_TEST_BIN): tests/transport_tests.cpp $(TRANSPORT_HEADERS) Makefile | $(BUILD_DIR)
	$(CXX) $(CPPFLAGS) $(CXXFLAGS) $(filter %.cpp,$^) $(LDFLAGS) -o $@

$(NATIVE_TEST_BIN): tests/native_tests.cpp $(NATIVE_HEADERS) Makefile | $(BUILD_DIR)
	$(CXX) $(CPPFLAGS) $(CXXFLAGS) $(filter %.cpp,$^) $(LDFLAGS) -o $@

$(TIME_SCALE_TEST_BIN): tests/time_scale_tests.cpp $(TIME_SCALE_HEADERS) Makefile | $(BUILD_DIR)
	$(CXX) $(CPPFLAGS) $(CXXFLAGS) $(filter %.cpp,$^) $(LDFLAGS) -o $@

$(HUD_TEST_BIN): tests/hud_tests.cpp $(HUD_HEADERS) Makefile | $(BUILD_DIR)
	$(CXX) $(CPPFLAGS) $(CXXFLAGS) $(filter %.cpp,$^) $(LDFLAGS) -o $@

test: $(TEST_BIN) $(TRANSPORT_TEST_BIN) $(NATIVE_TEST_BIN) $(TIME_SCALE_TEST_BIN) $(HUD_TEST_BIN) test-luau
	./$(TEST_BIN)
	./$(TRANSPORT_TEST_BIN)
	./$(NATIVE_TEST_BIN)
	./$(TIME_SCALE_TEST_BIN)
	./$(HUD_TEST_BIN)
	GUNFU_SOURCE_ASI="$(GUNFU_SOURCE_ASI)" PYTHONDONTWRITEBYTECODE=1 python3 -B -m unittest discover -s tests -v

test-luau:
	PYTHONDONTWRITEBYTECODE=1 python3 -B tests/run_luau_tests.py --cli-dir "$(LUAU_CLI_DIR)"

inspect: $(LIB)
	file $(LIB)
	nm -D --defined-only $(LIB)
	ldd $(LIB)

clean:
	rm -rf build build-sanitize

-include $(DEPS)
