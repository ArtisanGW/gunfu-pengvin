#include <pengvin_mod.h>

#include <gunfu/codec.hpp>
#include <gunfu/hud.hpp>
#include <gunfu/resources.hpp>
#include <gunfu/time_scale.hpp>
#include <gunfu/transport.hpp>

#include "native.hpp"

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <exception>
#include <fstream>
#include <stdexcept>
#include <limits>
#include <memory>
#include <new>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

namespace gunfu {
namespace {

constexpr float kPi = 3.14159265358979323846F;
constexpr float kTwoPi = 2.0F * kPi;
constexpr float kFps = 30.0F;
constexpr float kShotBlendSeconds = 0.2F;
constexpr float kShotWaitSeconds = 8.0F;
constexpr uint32_t kExpectedTitleTimestamp = 1794606036U;
constexpr uint32_t kTestDecorName = joaat("gunfu_test_dummy");
constexpr int32_t kTestDecorValue = 0x47554e31;
constexpr pengvin_config_id_t kInvalidConfig = std::numeric_limits<pengvin_config_id_t>::max();

pengvin_utf8_t utf8(std::string_view text) noexcept {
    return pengvin_utf8_t{reinterpret_cast<const uint8_t*>(text.data()), text.size()};
}

std::string_view view(pengvin_utf8_t text) noexcept {
    return std::string_view(reinterpret_cast<const char*>(text.data), text.len);
}

float clamp01(float value) noexcept { return std::clamp(value, 0.0F, 1.0F); }

float smoothstep(float value) noexcept {
    const float t = clamp01(value);
    return (3.0F - 2.0F * t) * t * t;
}

float wrap_pi(float value) noexcept {
    if (!std::isfinite(value)) return 0.0F;
    float result = std::fmod(value + kPi, kTwoPi);
    if (result < 0.0F) result += kTwoPi;
    return result - kPi;
}

Vec3 forward(float heading) noexcept { return Vec3{-std::sin(heading), std::cos(heading), 0.0F}; }
Vec3 right(float heading) noexcept { return Vec3{std::cos(heading), std::sin(heading), 0.0F}; }

float distance_xy(Vec3 a, Vec3 b) noexcept { return std::hypot(a.x - b.x, a.y - b.y); }

bool finite_vec(Vec3 value) noexcept {
    return std::isfinite(value.x) && std::isfinite(value.y) && std::isfinite(value.z);
}

float quaternion_yaw(const Quat& q) noexcept {
    return std::atan2(2.0F * (q.w * q.z + q.x * q.y),
                      1.0F - 2.0F * (q.y * q.y + q.z * q.z));
}

std::shared_ptr<const Bytes> read_resource(const std::string& path) {
    std::ifstream input(path, std::ios::binary | std::ios::ate);
    if (!input) throw std::runtime_error("cannot open " + path);
    const std::streamoff end = input.tellg();
    if (end <= 0 || end > 64 * 1024 * 1024) {
        throw std::runtime_error("invalid resource size for " + path);
    }
    auto bytes = std::make_shared<Bytes>(static_cast<std::size_t>(end));
    input.seekg(0, std::ios::beg);
    input.read(reinterpret_cast<char*>(bytes->data()), end);
    if (!input) throw std::runtime_error("cannot read " + path);
    return bytes;
}

enum class Mode { Idle, Execution, Throw, Hold, Down, ExecuteS, ExecuteG, Up };

const char* mode_name(Mode mode) noexcept {
    switch (mode) {
    case Mode::Idle: return "idle";
    case Mode::Execution: return "execution";
    case Mode::Throw: return "throw";
    case Mode::Hold: return "hold";
    case Mode::Down: return "ground";
    case Mode::ExecuteS: return "standing finish";
    case Mode::ExecuteG: return "ground finish";
    case Mode::Up: return "stand up";
    }
    return "unknown";
}

struct InputState {
    bool menu = false;
    bool pause = false;
    bool execute = false;
    bool throw_pressed = false;
    bool fire = false;
    bool release = false;
    bool accept = false;
    bool back = false;
    bool up = false;
    bool down = false;
    bool left = false;
    bool right = false;
};

struct ActorMotion {
    Handle handle{};
    std::vector<int> bones;
    bool initialized = false;
    Vec3 base_position{};
    Vec3 initial_root{};
    float base_heading = 0.0F;
    float initial_yaw = 0.0F;
    float previous_yaw = 0.0F;
    float unwrapped_yaw = 0.0F;
    float initial_hint = 0.0F;
};

class GunFu {
public:
    GunFu(const pengvin_host_api_t* host, std::string mod_dir)
        : host_(host), natives_(host), mod_dir_(std::move(mod_dir)) {}

    bool initialize() {
        register_config();
        load_resources();
        ready_subscription_ = host_->events.subscribe(
            host_->events.ctx, PENGVIN_UTF8_LIT("vise:ready"), &on_vise_ready,
            reinterpret_cast<uintptr_t>(this));
        emit_registration();
        status_ = "Ready. Equip a pistol; F7 or LB+View opens the menu.";
        log(PENGVIN_LOG_INFO, "Gun Fu 1.0.4 native port initialized; original ASI was not executed");
        return true;
    }

    void tick(uint32_t frame, double dt, bool player_ready) {
        (void)frame;
        const float delta = std::isfinite(dt) ? std::clamp(static_cast<float>(dt), 0.0F, 0.1F) : 0.0F;
        const InputState input = read_input();
        fire_requested_ = false;
        const bool spawn_back = spawn_back_requested_.exchange(false, std::memory_order_acq_rel);
        const bool spawn_front = spawn_requested_.exchange(false, std::memory_order_acq_rel);
        if (spawn_back || spawn_front) request_test_dummy(player_ready, spawn_back);
        if (delete_requested_.exchange(false, std::memory_order_acq_rel)) delete_test_dummy();
        if (!config_bool(config_enabled_, true)) {
            if (sequence_active_) cleanup("disabled");
            menu_open_ = false;
            return;
        }
        // A menu must never postpone actor-loss cleanup and leave time frozen.
        if (sequence_active_) {
            const Handle menu_player = natives_.player_ped();
            if (!player_ready || !menu_player.valid() || menu_player != player_ ||
                !natives_.exists(player_) || !natives_.exists(target_)) {
                cleanup(player_ready ? "cut short: an actor is gone" : "cut short: you're gone");
                draw_hud();
                return;
            }
        }

        const bool menu_was_open = menu_open_;
        handle_menu(input);
        if (menu_open_ || menu_was_open) {
            if (sequence_active_) {
                update_time_scale();
                if (menu_open_ || paused_) refresh_frozen_poses();
            }
            // Consume the closing tick too, so B/Escape/A cannot also act in game.
            block_menu_input();
            draw_hud();
            return;
        }
        if (!player_ready) {
            if (sequence_active_) cleanup("cut short: you're gone");
            draw_hud();
            return;
        }
        const Handle current_player = natives_.player_ped();
        if (sequence_active_) {
            if (!current_player.valid() || current_player != player_ ||
                !natives_.exists(player_) || !natives_.exists(target_)) {
                cleanup("cut short: an actor is gone");
                draw_hud();
                return;
            }
            if (input.pause) {
                paused_ = !paused_;
                status_ = paused_ ? "Paused. Esc/Menu resumes." : "Resumed.";
            }
            handle_sequence_input(input);
            if (!sequence_active_) {
                draw_hud();
                return;
            }
            if (paused_) {
                update_time_scale();
                refresh_frozen_poses();
                block_menu_input();
                draw_hud();
                return;
            }
            update_time_scale();
            block_sequence_input();
            natives_.no_collision(player_, target_, true);
            natives_.no_collision(target_, player_, true);
            observe_target_damage();
            update_lethal_fallback(delta);
            account_ammo(false);
            if (!sequence_active_) {
                draw_hud();
                return;
            }
            switch (mode_) {
            case Mode::Execution: update_execution(delta); break;
            case Mode::Throw:
            case Mode::Down:
            case Mode::ExecuteS:
            case Mode::ExecuteG:
            case Mode::Up: update_hold_transition(delta); break;
            case Mode::Hold: update_holding(delta); break;
            case Mode::Idle: break;
            }
        } else {
            player_ = current_player;
            if (input.execute) {
                try_start(false, player_ready);
            } else if (input.throw_pressed) {
                try_start(true, player_ready);
            }
        }
        draw_hud();
    }

    void shutdown() noexcept {
        try {
            if (sequence_active_) cleanup("mod unloaded");
            emit_clear(generation_);
            emit_vise_event("gunfu.dummy.delete", "D1");
            if (ready_subscription_ != 0 && host_->events.unsubscribe) {
                host_->events.unsubscribe(host_->events.ctx, ready_subscription_);
            }
            ready_subscription_ = 0;
        } catch (...) {
        }
    }

    void mouse(uint8_t buttons) noexcept {
        const uint8_t previous = mouse_buttons_.load(std::memory_order_acquire);
        mouse_buttons_.store(buttons, std::memory_order_release);
        if ((buttons & PENGVIN_MOUSE_LEFT) != 0 && (previous & PENGVIN_MOUSE_LEFT) == 0) {
            mouse_fire_edge_.store(true, std::memory_order_release);
        }
    }

    void abort_with_error(const char* message) {
        if (sequence_active_) cleanup("port error: sequence stopped");
        status_ = std::string("Port error: ") + message;
        log(PENGVIN_LOG_ERROR, status_);
    }

private:
    void log(pengvin_log_level_t level, const std::string& text) noexcept {
        if (host_ && host_->log) host_->log(host_->ctx, level, utf8(text));
    }

    void register_config() {
        auto& config = host_->config;
        if (config.register_bool) {
            config_enabled_ = config.register_bool(
                config.ctx, PENGVIN_UTF8_LIT("enabled"), PENGVIN_UTF8_LIT("Gun Fu enabled"),
                PENGVIN_UTF8_LIT("Enable executions, throwing and the Gun Fu HUD."), true, nullptr, 0);
            config_controller_ = config.register_bool(
                config.ctx, PENGVIN_UTF8_LIT("controller"), PENGVIN_UTF8_LIT("Steam Controller / gamepad"),
                PENGVIN_UTF8_LIT("Poll all four slots using Xbox-layout buttons and triggers."), true, nullptr, 0);
            config_slow_motion_ = config.register_bool(
                config.ctx, PENGVIN_UTF8_LIT("slow_motion"), PENGVIN_UTF8_LIT("Slow-motion shot window"),
                PENGVIN_UTF8_LIT("Slow time while waiting for a manual execution shot."), true, nullptr, 0);
        }
        if (config.register_int) {
            config_menu_key_ = config.register_int(
                config.ctx, PENGVIN_UTF8_LIT("menu_key"), PENGVIN_UTF8_LIT("Menu virtual-key code"),
                PENGVIN_UTF8_LIT("Windows virtual-key code; 0x76 is F7."), 0x76, 0, 255, 1, nullptr, 0);
        }
        if (config.register_choice) {
            const pengvin_utf8_t options[] = {
                PENGVIN_UTF8_LIT("Automatic"), PENGVIN_UTF8_LIT("Head Off"),
                PENGVIN_UTF8_LIT("Over The Hip"), PENGVIN_UTF8_LIT("Leg And Head"),
                PENGVIN_UTF8_LIT("Behind You"), PENGVIN_UTF8_LIT("On Your Knees"),
            };
            config_clip_ = config.register_choice(
                config.ctx, PENGVIN_UTF8_LIT("clip"), PENGVIN_UTF8_LIT("Preferred execution"),
                PENGVIN_UTF8_LIT("Prefer a clip when its orientation and ammo requirements fit."),
                options, std::size(options), 0, nullptr, 0);
        }
        if (config.register_button) {
            config_spawn_dummy_ = config.register_button(
                config.ctx, PENGVIN_UTF8_LIT("spawn_dummy"), PENGVIN_UTF8_LIT("Spawn test scenario"),
                PENGVIN_UTF8_LIT("Spawn a tagged, stationary practice ped in front of the player."),
                &on_config_button, reinterpret_cast<uintptr_t>(this));
            config_spawn_dummy_back_ = config.register_button(
                config.ctx, PENGVIN_UTF8_LIT("spawn_dummy_back"), PENGVIN_UTF8_LIT("Spawn test dummy facing away"),
                PENGVIN_UTF8_LIT("Spawn a tagged practice ped facing away for the ground execution."),
                &on_config_button, reinterpret_cast<uintptr_t>(this));
            config_delete_dummy_ = config.register_button(
                config.ctx, PENGVIN_UTF8_LIT("delete_dummy"), PENGVIN_UTF8_LIT("Delete test dummy"),
                PENGVIN_UTF8_LIT("Delete the practice ped and cancel any pending test spawn."),
                &on_config_button, reinterpret_cast<uintptr_t>(this));
        }
    }

    static void on_config_button(uintptr_t user, pengvin_config_id_t id) noexcept {
        auto* self = reinterpret_cast<GunFu*>(user);
        if (self == nullptr) return;
        if (id == self->config_spawn_dummy_) {
            self->spawn_requested_.store(true, std::memory_order_release);
        } else if (id == self->config_spawn_dummy_back_) {
            self->spawn_back_requested_.store(true, std::memory_order_release);
        } else if (id == self->config_delete_dummy_) {
            self->delete_requested_.store(true, std::memory_order_release);
        }
    }

    bool config_bool(pengvin_config_id_t id, bool fallback) const noexcept {
        return id != kInvalidConfig && host_->config.get_bool
                   ? host_->config.get_bool(host_->config.ctx, id) : fallback;
    }

    int64_t config_int(pengvin_config_id_t id, int64_t fallback) const noexcept {
        return id != kInvalidConfig && host_->config.get_int
                   ? host_->config.get_int(host_->config.ctx, id) : fallback;
    }

    uint32_t config_choice(pengvin_config_id_t id) const noexcept {
        return id != kInvalidConfig && host_->config.get_choice
                   ? host_->config.get_choice(host_->config.ctx, id) : 0;
    }

    void set_bool(pengvin_config_id_t id, bool value) noexcept {
        if (id != kInvalidConfig && host_->config.set_bool) host_->config.set_bool(host_->config.ctx, id, value);
    }

    void set_choice(pengvin_config_id_t id, uint32_t value) noexcept {
        if (id != kInvalidConfig && host_->config.set_choice) {
            host_->config.set_choice(host_->config.ctx, id, value);
        }
    }

    void load_resources() {
        auto clip_bytes = read_resource(mod_dir_ + "/resources/GUNFU_CLIPS.gfu5");
        auto hold_bytes = read_resource(mod_dir_ + "/resources/GUNFU_HOLDS.gfh1");
        Gfu5 clips = parse_gfu5(std::move(clip_bytes));
        Gfh1 holds = parse_gfh1(std::move(hold_bytes), clips.bone_ids);
        if (clips.clips.size() != 5 || holds.holds.size() != 5 || holds.grids.size() != 2) {
            throw std::runtime_error("unexpected Gun Fu resource counts");
        }
        gfu_ = std::move(clips);
        gfh_ = std::move(holds);
        resources_ready_ = true;
    }

    bool emit_topic(std::string_view name, std::string_view payload, uint32_t flags) noexcept {
        if (!host_ || !host_->events.emit) return false;
        return host_->events.emit(host_->events.ctx, utf8(name), utf8(payload), flags);
    }

    bool emit_vise_event(std::string_view name, std::string_view payload) {
        const std::string envelope = make_vise_event_envelope(name, payload);
        const bool ok = emit_topic("vise:emit_event", envelope, PENGVIN_EVENT_EXCLUDE_SELF);
        if (!ok) {
            ++transport_errors_;
            if (transport_errors_ == 1 || transport_errors_ % 60 == 0) {
                log(PENGVIN_LOG_WARN, "VISE event transport refused " + std::string(name));
            }
        }
        return ok;
    }

    void emit_registration() {
        const std::string payload = "{\"name\":\"gunfu\",\"dir\":" + json_quote(mod_dir_ + "/scripts") + "}";
        emit_topic("vise:register_scripts", payload, PENGVIN_EVENT_DEFERRED | PENGVIN_EVENT_EXCLUDE_SELF);
    }

    static void on_vise_ready(uintptr_t user, pengvin_utf8_t, pengvin_utf8_t) noexcept {
        auto* self = reinterpret_cast<GunFu*>(user);
        if (self == nullptr) return;
        try {
            self->emit_registration();
            self->emit_clear(self->generation_);
            ++self->generation_;
            self->player_motion_.initialized = false;
            self->target_motion_.initialized = false;
        } catch (...) {
        }
    }

    void emit_clear(uint32_t generation) { emit_vise_event("gunfu.pose.clear", encode_clear_packet(generation)); }

    void emit_pose(std::string_view topic, const ActorMotion& actor, const PoseSample& sample) {
        PosePacket packet{};
        packet.generation = generation_;
        packet.handle_lo = actor.handle.lo;
        packet.handle_hi = actor.handle.hi;
        const std::size_t count = std::min(actor.bones.size(), sample.rotations.size());
        packet.rows.reserve(count);
        for (std::size_t index = 0; index < count; ++index) {
            const int bone = actor.bones[index];
            if (bone >= 0 && bone <= 65535) {
                packet.rows.push_back(PoseRow{static_cast<uint16_t>(bone), sample.rotations[index]});
            }
        }
        emit_vise_event(topic, encode_pose_packet(packet));
    }

    void refresh_frozen_poses() {
        if (!sequence_active_ || !have_last_samples_) return;
        const auto now = std::chrono::steady_clock::now();
        if (now < next_frozen_pose_) return;
        next_frozen_pose_ = now + std::chrono::milliseconds(100);
        // Keep the existing overrides alive without advancing root motion,
        // transition clocks, shots, or gameplay state while time is frozen.
        emit_pose("gunfu.pose.player", player_motion_, last_player_sample_);
        emit_pose("gunfu.pose.target", target_motion_, last_target_sample_);
    }

    InputState read_input() {
        InputState result{};
        std::array<bool, 256> down{};
        std::array<bool, 256> edge{};
        std::array<bool, 256> sampled{};
        const int keys[] = {
            PENGVIN_VK_G, PENGVIN_VK_T, PENGVIN_VK_SPACE, PENGVIN_VK_ESCAPE,
            PENGVIN_VK_RETURN, PENGVIN_VK_BACK, PENGVIN_VK_LEFT, PENGVIN_VK_UP,
            PENGVIN_VK_RIGHT, PENGVIN_VK_DOWN,
        };
        for (const int key : keys) {
            const uint8_t vk = static_cast<uint8_t>(key);
            down[vk] = host_->input.is_key_down && host_->input.is_key_down(vk);
            edge[vk] = down[vk] && !previous_keys_[vk];
            previous_keys_[vk] = down[vk];
            sampled[vk] = true;
        }
        const int configured_menu_key = static_cast<int>(config_int(config_menu_key_, 0x76));
        const uint8_t menu_vk = static_cast<uint8_t>(std::clamp(configured_menu_key, 0, 255));
        if (!sampled[menu_vk]) {
            down[menu_vk] = host_->input.is_key_down && host_->input.is_key_down(menu_vk);
            edge[menu_vk] = down[menu_vk] && !previous_keys_[menu_vk];
            previous_keys_[menu_vk] = down[menu_vk];
        }
        uint32_t buttons = 0;
        float right_trigger = 0.0F;
        if (config_bool(config_controller_, true) && host_->input.pad_state) {
            for (uint32_t slot = 0; slot < 4; ++slot) {
                pengvin_pad_t pad{};
                if (host_->input.pad_state(slot, &pad)) {
                    buttons |= pad.buttons;
                    right_trigger = std::max(right_trigger, pad.right_trigger);
                }
            }
        }
        const auto pad_edge = [&](uint32_t bit) {
            return (buttons & bit) != 0 && (previous_buttons_ & bit) == 0;
        };
        const auto chord = [&](uint32_t bits) {
            return (buttons & bits) == bits && (previous_buttons_ & bits) != bits;
        };
        const uint32_t lb = PENGVIN_PAD_LEFT_SHOULDER;
        result.menu = edge[menu_vk] || chord(lb | PENGVIN_PAD_VIEW);
        result.pause = edge[PENGVIN_VK_ESCAPE] || pad_edge(PENGVIN_PAD_MENU);
        result.execute = edge[PENGVIN_VK_G] || chord(lb | PENGVIN_PAD_RIGHT_THUMB);
        result.throw_pressed = edge[PENGVIN_VK_T] || chord(lb | PENGVIN_PAD_LEFT_THUMB);
        result.release = edge[PENGVIN_VK_SPACE] || pad_edge(PENGVIN_PAD_B);
        result.accept = edge[PENGVIN_VK_RETURN] || pad_edge(PENGVIN_PAD_A);
        result.back = edge[PENGVIN_VK_BACK] || pad_edge(PENGVIN_PAD_B);
        result.up = edge[PENGVIN_VK_UP] || pad_edge(PENGVIN_PAD_DPAD_UP);
        result.down = edge[PENGVIN_VK_DOWN] || pad_edge(PENGVIN_PAD_DPAD_DOWN);
        result.left = edge[PENGVIN_VK_LEFT] || pad_edge(PENGVIN_PAD_DPAD_LEFT);
        result.right = edge[PENGVIN_VK_RIGHT] || pad_edge(PENGVIN_PAD_DPAD_RIGHT);
        const uint8_t mouse = mouse_buttons_.load(std::memory_order_acquire);
        const bool mouse_edge = mouse_fire_edge_.exchange(false, std::memory_order_acq_rel) ||
                                ((mouse & PENGVIN_MOUSE_LEFT) != 0 && (previous_mouse_ & PENGVIN_MOUSE_LEFT) == 0);
        result.fire = mouse_edge || (right_trigger >= 0.5F && previous_right_trigger_ < 0.5F);
        previous_mouse_ = mouse;
        previous_buttons_ = buttons;
        previous_right_trigger_ = right_trigger;
        return result;
    }

    void handle_menu(const InputState& input) {
        if (input.menu) {
            menu_open_ = !menu_open_;
            menu_index_ = 0;
            if (sequence_active_) update_time_scale();
            return;
        }
        if (!menu_open_) return;
        if (input.back || input.pause) {
            menu_open_ = false;
            if (sequence_active_) update_time_scale();
            return;
        }
        constexpr int kItems = 8;
        if (input.up) menu_index_ = (menu_index_ + kItems - 1) % kItems;
        if (input.down) menu_index_ = (menu_index_ + 1) % kItems;
        const int direction = (input.right ? 1 : 0) - (input.left ? 1 : 0);
        if (direction != 0) adjust_menu(direction);
        if (input.accept) activate_menu();
    }

    void adjust_menu(int direction) {
        switch (menu_index_) {
        case 0:
            set_bool(config_enabled_, direction > 0);
            if (direction < 0 && sequence_active_) cleanup("disabled");
            break;
        case 1: set_bool(config_controller_, direction > 0); break;
        case 2: set_bool(config_slow_motion_, direction > 0); break;
        case 3: {
            const int current = static_cast<int>(std::min(config_choice(config_clip_), 5U));
            set_choice(config_clip_, static_cast<uint32_t>((current + direction + 6) % 6));
            break;
        }
        default: break;
        }
    }

    void activate_menu() {
        switch (menu_index_) {
        case 0: set_bool(config_enabled_, !config_bool(config_enabled_, true)); break;
        case 1: set_bool(config_controller_, !config_bool(config_controller_, true)); break;
        case 2: set_bool(config_slow_motion_, !config_bool(config_slow_motion_, true)); break;
        case 3: set_choice(config_clip_, (std::min(config_choice(config_clip_), 5U) + 1U) % 6U); break;
        case 4:
            spawn_requested_.store(true, std::memory_order_release);
            menu_open_ = false;
            break;
        case 5:
            spawn_back_requested_.store(true, std::memory_order_release);
            menu_open_ = false;
            break;
        case 6:
            delete_requested_.store(true, std::memory_order_release);
            menu_open_ = false;
            break;
        case 7: menu_open_ = false; break;
        default: break;
        }
    }

    void block_menu_input() {
        if (host_->input.block_title) {
            host_->input.block_title(host_->input.ctx,
                                     PENGVIN_BLOCK_KEYBOARD | PENGVIN_BLOCK_ALL_PAD | PENGVIN_BLOCK_MOUSE);
        }
    }

    void block_sequence_input() {
        uint32_t mask = PENGVIN_BLOCK_KEYBOARD | PENGVIN_BLOCK_PAD_NAV;
        if (mode_ != Mode::Hold) mask |= PENGVIN_BLOCK_MOUSE;
        if (host_->input.block_title) host_->input.block_title(host_->input.ctx, mask);
        for (const char* control : {"INPUT_JUMP", "INPUT_RELOAD", "INPUT_COVER", "INPUT_ENTER",
                                    "INPUT_DUCK", "INPUT_DIVE", "INPUT_SPRINT", "INPUT_PAUSE"}) {
            natives_.disable_control(joaat(control));
        }
        if (mode_ != Mode::Hold) {
            natives_.disable_control(joaat("INPUT_ATTACK"));
            natives_.disable_firing();
        }
    }

    void begin_time_scale() {
        const bool begun = time_scale_owner_.begin([this]() noexcept { return natives_.time_scale(); });
        if (!begun) {
            log(PENGVIN_LOG_WARN,
                "Gun Fu could not read the script time scale; world slow-motion/pause is disabled");
        }
    }

    void update_time_scale() {
        if (!sequence_active_) return;
        float factor = 1.0F;
        if (paused_ || menu_open_) {
            factor = 0.0F;
        } else if (mode_ == Mode::Execution && waiting_ && config_bool(config_slow_motion_, true)) {
            factor = 0.35F;
        }
        const TimeScaleResult result = time_scale_owner_.update(
            factor,
            [this]() noexcept { return natives_.time_scale(); },
            [this](float scale) noexcept { return natives_.set_time_scale(scale); });
        if (result == TimeScaleResult::ExternalChange) {
            log(PENGVIN_LOG_WARN,
                "Gun Fu detected another time-scale writer; leaving the newer value untouched");
        } else if (result == TimeScaleResult::Invalid || result == TimeScaleResult::WriteFailed) {
            log(PENGVIN_LOG_WARN,
                "Gun Fu could not verify a time-scale write; leaving the current value untouched");
        }
    }

    void restore_time_scale() {
        const TimeScaleResult result = time_scale_owner_.restore(
            [this]() noexcept { return natives_.time_scale(); },
            [this](float scale) noexcept { return natives_.set_time_scale(scale); });
        if (result == TimeScaleResult::ExternalChange) {
            log(PENGVIN_LOG_WARN,
                "Gun Fu cleanup preserved a newer time-scale value from another writer");
        } else if (result == TimeScaleResult::Invalid || result == TimeScaleResult::WriteFailed) {
            log(PENGVIN_LOG_WARN, "Gun Fu could not verify time-scale restoration");
        }
    }

    bool valid_player(Handle ped) {
        return ped.valid() && natives_.exists(ped) && !natives_.dead(ped) &&
               !natives_.in_vehicle(ped) && !natives_.ragdoll(ped) &&
               !natives_.swimming(ped) && !natives_.falling(ped);
    }

    bool valid_target(Handle ped, Handle player) {
        return ped.valid() && ped != player && natives_.exists(ped) && !natives_.dead(ped) &&
               natives_.human(ped) && !natives_.player(ped) && !natives_.in_vehicle(ped) &&
               !natives_.ragdoll(ped) && !natives_.swimming(ped) && !natives_.falling(ped) &&
               !natives_.story_character(ped);
    }

    int orientation(Handle player, Handle target) {
        const Vec3 p = natives_.coords(player);
        const Vec3 t = natives_.coords(target);
        const float length = distance_xy(p, t);
        if (length <= 0.0001F) return 0;
        const Vec3 direction{(t.x - p.x) / length, (t.y - p.y) / length, 0.0F};
        const Vec3 target_forward = forward(natives_.heading(target));
        const float dot = direction.x * target_forward.x + direction.y * target_forward.y;
        return dot > 0.35F ? 1 : 0;
    }

    bool is_test_dummy(Handle ped) {
        int32_t value = 0;
        return natives_.decor_int(ped, kTestDecorName, value) && value == kTestDecorValue;
    }

    bool find_target(Handle player, Handle& out) {
        const Vec3 origin = natives_.coords(player);
        const Vec3 player_forward = forward(natives_.heading(player));
        const Vec3 camera_forward = forward(natives_.camera_rotation().z);
        float best_score = std::numeric_limits<float>::infinity();
        bool found = false;
        for (const Handle candidate : natives_.nearby_peds(player)) {
            if (!valid_target(candidate, player)) continue;
            const Vec3 position = natives_.coords(candidate);
            const float distance = distance_xy(origin, position);
            if (distance < 0.35F || distance > 2.4F || std::abs(position.z - origin.z) > 2.0F ||
                distance <= 0.0001F) continue;
            const Vec3 direction{(position.x - origin.x) / distance,
                                 (position.y - origin.y) / distance, 0.0F};
            const float player_dot = direction.x * player_forward.x + direction.y * player_forward.y;
            const float camera_dot = direction.x * camera_forward.x + direction.y * camera_forward.y;
            const float facing = std::max(player_dot, camera_dot);
            if (facing < 0.35F) continue;
            // The worker tags only its own practice ped. Prefer that exact
            // target without needing a reverse event or a second handle owner.
            const float score = distance + (1.0F - facing) - (is_test_dummy(candidate) ? 100.0F : 0.0F);
            if (score < best_score) {
                best_score = score;
                out = candidate;
                found = true;
            }
        }
        if (!found) status_ = "Gun Fu: nobody close enough in front of you.";
        return found;
    }

    std::optional<int> ammo() { return natives_.ammo(player_, ammo_type_); }
    bool has_ammo() {
        const std::optional<int> available = ammo();
        return available.has_value() && *available != 0;
    }

    int select_clip(int orientation_class, int available_ammo) {
        const uint32_t preferred = config_choice(config_clip_);
        const auto fits = [&](std::size_t index) {
            const Clip& clip = gfu_.clips[index];
            return clip.orientation == static_cast<uint32_t>(orientation_class) &&
                   (available_ammo < 0 || available_ammo >= static_cast<int>(clip.shot_count));
        };
        if (preferred >= 1 && preferred <= gfu_.clips.size() && fits(preferred - 1)) {
            return static_cast<int>(preferred - 1);
        }
        std::vector<uint32_t> candidates;
        for (std::size_t index = 0; index < gfu_.clips.size(); ++index) {
            if (fits(index)) candidates.push_back(static_cast<uint32_t>(index));
        }
        if (candidates.empty()) return -1;
        if (candidates.size() > 1 && last_clip_ >= 0) {
            candidates.erase(std::remove(candidates.begin(), candidates.end(),
                                         static_cast<uint32_t>(last_clip_)), candidates.end());
        }
        return static_cast<int>(candidates[clip_rotation_++ % candidates.size()]);
    }

    void try_start(bool throw_mode, bool player_ready) {
        if (!resources_ready_ || sequence_active_ || !player_ready) return;
        player_ = natives_.player_ped();
        if (!valid_player(player_)) {
            status_ = "Get out of the vehicle and stand up first.";
            return;
        }
        weapon_ = natives_.current_weapon(player_);
        const int group = natives_.weapon_group(weapon_);
        if (weapon_ == 0 || (static_cast<uint32_t>(group) != joaat("GROUP_PISTOL") &&
                             static_cast<uint32_t>(group) != joaat("GROUP_REVOLVER"))) {
            status_ = "Take a pistol in your hand first.";
            return;
        }
        ammo_type_ = natives_.ammo_type(player_, weapon_);
        const std::optional<int> available_ammo = ammo();
        if (ammo_type_ == 0 || !available_ammo.has_value()) {
            status_ = "Ammo could not be read.";
            return;
        }
        if (*available_ammo == 0) {
            status_ = "No ammo left.";
            return;
        }
        Handle target{};
        if (!find_target(player_, target)) return;
        const int orientation_class = orientation(player_, target);
        const int clip_index = throw_mode ? -1 : select_clip(orientation_class, *available_ammo);
        if (!throw_mode && clip_index < 0) {
            status_ = "None of the executions fits here or your remaining ammo.";
            return;
        }
        target_ = target;
        active_clip_ = clip_index;
        const float placement = throw_mode ? gfh_.placement
                                           : gfu_.clips[static_cast<std::size_t>(clip_index)].placement;
        const Vec3 player_position = natives_.coords(player_);
        const float player_heading = natives_.heading(player_);
        const Vec3 old_target_position = natives_.coords(target_);
        const float old_target_heading = natives_.heading(target_);
        const Vec3 player_forward = forward(player_heading);
        Vec3 placed{player_position.x + player_forward.x * placement,
                    player_position.y + player_forward.y * placement, player_position.z};
        float ground = placed.z;
        if (natives_.ground_z(Vec3{placed.x, placed.y, placed.z + 2.0F}, ground)) placed.z = ground;
        const float target_heading = wrap_pi(player_heading + ((throw_mode || orientation_class == 0) ? kPi : 0.0F));
        natives_.set_coords_heading(target_, placed, target_heading);
        if (!natives_.clear_los(player_, target_)) {
            natives_.set_coords_heading(target_, old_target_position, old_target_heading);
            status_ = "There's no room, or something is in the way.";
            target_ = Handle{};
            return;
        }
        saved_health_ = std::max(1, natives_.health(target_));
        saved_max_health_ = std::max(saved_health_, natives_.max_health(target_));
        saved_player_can_damage_ = natives_.can_be_damaged(player_);
        saved_target_can_damage_ = natives_.can_be_damaged(target_);
        damage_dealt_ = 0;
        last_target_health_ = 2000;
        ammo_debt_active_ = false;
        lethal_pending_ = false;
        lethal_stage_ = 0;
        shots_fired_ = 0;
        natives_.mission_entity(target_);
        natives_.block_events(target_, true);
        natives_.keep_task(target_, true);
        natives_.clear_tasks(target_);
        natives_.stand_still(target_, 60000);
        natives_.can_ragdoll(target_, false);
        natives_.set_max_health(target_, 2000);
        natives_.set_health(target_, 2000);
        natives_.freeze(target_, true);
        natives_.freeze(player_, true);
        natives_.invincible(player_, true);
        if (!natives_.weapon_ready(player_)) natives_.refill_current_weapon(player_);
        begin_time_scale();
        sequence_active_ = true;
        paused_ = false;
        ground_ = false;
        waiting_ = false;
        blend_active_ = false;
        fire_requested_ = false;
        base_time_ = 0.0F;
        state_time_ = 0.0F;
        wait_time_ = 0.0F;
        shot_clock_ = 0.0F;
        phase_blend_ = 0.0F;
        next_shot_ = 0;
        blend_shot_index_ = -1;
        have_last_samples_ = false;
        transition_active_ = false;
        grid_axes_initialized_ = false;
        next_frozen_pose_ = {};
        emit_clear(generation_);
        ++generation_;
        mode_ = throw_mode ? Mode::Throw : Mode::Execution;
        player_motion_ = ActorMotion{};
        target_motion_ = ActorMotion{};
        player_motion_.handle = player_;
        target_motion_.handle = target_;
        if (!resolve_bones(player_motion_, gfu_.bone_ids) || !resolve_bones(target_motion_, gfu_.bone_ids)) {
            cleanup("the game's skeleton could not be read");
            return;
        }
        begin_motion(player_motion_);
        begin_motion(target_motion_);
        if (!throw_mode) last_clip_ = clip_index;
        status_ = throw_mode ? "Throw started. Space/B releases."
                             : "Execution: " + gfu_.clips[static_cast<std::size_t>(clip_index)].display_name;
        log(PENGVIN_LOG_INFO, status_);
    }

    bool resolve_bones(ActorMotion& actor, const std::vector<uint32_t>& hashes) {
        actor.bones.assign(hashes.size(), -1);
        std::size_t mapped = 0;
        for (std::size_t index = 0; index < hashes.size(); ++index) {
            const int bone = natives_.bone_index(actor.handle, hashes[index]);
            if (bone >= 0 && bone <= 65535) {
                actor.bones[index] = bone;
                ++mapped;
            }
        }
        return !actor.bones.empty() && actor.bones[0] >= 0 && mapped >= 8;
    }

    void begin_motion(ActorMotion& actor) {
        actor.initialized = false;
        actor.base_position = natives_.coords(actor.handle);
        actor.base_heading = natives_.heading(actor.handle);
    }

    void apply_motion(ActorMotion& actor, const PoseSample& sample, float heading_hint,
                      bool use_heading_hint, std::string_view topic) {
        if (sample.rotations.empty()) throw std::runtime_error("empty pose sample");
        const float yaw = quaternion_yaw(sample.rotations[0]);
        if (!actor.initialized) {
            actor.initialized = true;
            actor.base_position = natives_.coords(actor.handle);
            actor.base_heading = natives_.heading(actor.handle);
            actor.initial_root = sample.root;
            actor.initial_yaw = yaw;
            actor.previous_yaw = yaw;
            actor.unwrapped_yaw = yaw;
            actor.initial_hint = heading_hint;
        } else {
            actor.unwrapped_yaw += wrap_pi(yaw - actor.previous_yaw);
            actor.previous_yaw = yaw;
        }
        const float heading_delta = use_heading_hint ? heading_hint - actor.initial_hint
                                                     : actor.unwrapped_yaw - actor.initial_yaw;
        const float heading = wrap_pi(actor.base_heading + heading_delta);
        const Vec3 local{sample.root.x - actor.initial_root.x,
                         sample.root.y - actor.initial_root.y,
                         sample.root.z - actor.initial_root.z};
        const Vec3 f = forward(heading);
        const Vec3 r = right(heading);
        Vec3 world{actor.base_position.x + r.x * local.x + f.x * local.y,
                   actor.base_position.y + r.y * local.x + f.y * local.y,
                   actor.base_position.z + local.z};
        float ground = world.z;
        if (natives_.ground_z(Vec3{world.x, world.y, world.z + 2.0F}, ground) && world.z < ground) {
            world.z = ground;
        }
        if (!finite_vec(world) || !std::isfinite(heading)) throw std::runtime_error("non-finite root motion");
        natives_.set_coords_heading(actor.handle, world, heading);
        emit_pose(topic, actor, sample);
    }

    void apply_frame(PoseSample player_sample, PoseSample target_sample,
                     float player_hint, float target_hint, bool use_hints, float delta) {
        if (transition_active_) {
            transition_time_ += delta;
            const float weight = smoothstep(transition_time_ / kShotBlendSeconds);
            player_sample = blend_samples(transition_from_player_, player_sample, weight);
            target_sample = blend_samples(transition_from_target_, target_sample, weight);
            if (transition_time_ >= kShotBlendSeconds) transition_active_ = false;
        }
        apply_motion(player_motion_, player_sample, player_hint, use_hints, "gunfu.pose.player");
        apply_motion(target_motion_, target_sample, target_hint, use_hints, "gunfu.pose.target");
        last_player_sample_ = std::move(player_sample);
        last_target_sample_ = std::move(target_sample);
        have_last_samples_ = true;
    }

    void set_mode(Mode next) {
        if (have_last_samples_) {
            transition_from_player_ = last_player_sample_;
            transition_from_target_ = last_target_sample_;
            transition_active_ = true;
            transition_time_ = 0.0F;
        }
        mode_ = next;
        state_time_ = 0.0F;
        wait_time_ = 0.0F;
        shot_clock_ = 0.0F;
        phase_blend_ = 0.0F;
        next_shot_ = 0;
        waiting_ = false;
        blend_active_ = false;
        blend_shot_index_ = -1;
        begin_motion(player_motion_);
        begin_motion(target_motion_);
        if (next == Mode::Hold) {
            aim_base_heading_ = natives_.heading(player_);
            grid_axes_initialized_ = false;
        }
        status_ = mode_name(next);
    }

    const Hold& transition_hold() const {
        switch (mode_) {
        case Mode::Throw: return gfh_.holds[0];
        case Mode::ExecuteS: return gfh_.holds[1];
        case Mode::Down: return gfh_.holds[2];
        case Mode::ExecuteG: return gfh_.holds[3];
        case Mode::Up: return gfh_.holds[4];
        default: return gfh_.holds[0];
        }
    }

    static std::pair<float, float> sample_scalars(const ScalarTrack& track, float time) {
        if (track.frames == 0) return {0.0F, 0.0F};
        const float frame = std::clamp(time * kFps, 0.0F, static_cast<float>(track.frames - 1));
        const uint32_t lower = static_cast<uint32_t>(frame);
        const uint32_t upper = std::min(lower + 1U, track.frames - 1U);
        const float weight = frame - static_cast<float>(lower);
        const auto a = track.get(lower);
        const auto b = track.get(upper);
        return {a.first + (b.first - a.first) * weight, a.second + (b.second - a.second) * weight};
    }

    void handle_sequence_input(const InputState& input) {
        if (mode_ == Mode::Execution) {
            if (input.execute) {
                cleanup("let go");
            } else if (input.fire) {
                fire_requested_ = true;
            }
            return;
        }
        if (mode_ == Mode::ExecuteS || mode_ == Mode::ExecuteG || mode_ == Mode::Up) return;
        if (input.release) {
            cleanup("let go");
            return;
        }
        if (mode_ == Mode::Throw) return;
        if (mode_ == Mode::Hold) {
            if (input.execute || input.accept) {
                begin_hold_execution(false);
            } else if (input.throw_pressed || input.down) {
                set_mode(Mode::Down);
            }
        } else if (mode_ == Mode::Down) {
            if (input.execute || input.accept) {
                begin_hold_execution(true);
            } else if (input.throw_pressed || input.down) {
                set_mode(Mode::Up);
            }
        }
    }

    void begin_hold_execution(bool ground) {
        if (!has_ammo()) {
            cleanup("Out of ammo. Gun Fu lets them go");
            return;
        }
        ground_ = ground;
        set_mode(ground ? Mode::ExecuteG : Mode::ExecuteS);
    }

    void update_execution(float delta) {
        const Clip& clip = gfu_.clips[static_cast<std::size_t>(active_clip_)];
        if (waiting_) {
            wait_time_ += delta;
            shot_clock_ += delta;
            phase_blend_ += delta;
            if (fire_requested_) {
                fire_requested_ = false;
                if (!has_ammo()) {
                    cleanup("Out of ammo. Gun Fu lets them go");
                    return;
                }
                const uint32_t fired = next_shot_;
                fire_shot(clip.shot_slots[fired]);
                if (!sequence_active_) return;
                ++next_shot_;
                blend_shot_index_ = static_cast<int>(fired);
                blend_shot_clock_ = shot_clock_;
                blend_time_ = 0.0F;
                blend_active_ = true;
                waiting_ = false;
                base_time_ = clip.shot_slots[fired].time;
            } else if (wait_time_ >= kShotWaitSeconds + kShotBlendSeconds) {
                cleanup("you waited too long: let go");
                return;
            }
        } else {
            base_time_ += delta;
            if (blend_active_) {
                blend_time_ += delta;
                blend_shot_clock_ += delta;
                if (blend_time_ >= kShotBlendSeconds) blend_active_ = false;
            }
            if (next_shot_ < clip.shot_count && base_time_ >= clip.shot_slots[next_shot_].time) {
                base_time_ = clip.shot_slots[next_shot_].time;
                waiting_ = true;
                wait_time_ = 0.0F;
                shot_clock_ = 0.0F;
                phase_blend_ = 0.0F;
            } else if (base_time_ >= clip.duration && next_shot_ >= clip.shot_count) {
                cleanup("over, they live");
                return;
            }
        }
        PoseSample player_sample;
        PoseSample target_sample;
        if (waiting_) {
            const std::size_t shot = next_shot_;
            player_sample = blend_samples(
                sample_track(clip.player_base, base_time_),
                sample_track_loop(clip.player_shots[shot], shot_clock_),
                smoothstep(phase_blend_ / kShotBlendSeconds));
            target_sample = blend_samples(
                sample_track(clip.target_base, base_time_),
                sample_track_loop(clip.target_shots[shot], shot_clock_),
                smoothstep(phase_blend_ / kShotBlendSeconds));
        } else {
            player_sample = sample_track(clip.player_base, base_time_);
            target_sample = sample_track(clip.target_base, base_time_);
            if (blend_active_ && blend_shot_index_ >= 0) {
                const std::size_t shot = static_cast<std::size_t>(blend_shot_index_);
                const float weight = 1.0F - smoothstep(blend_time_ / kShotBlendSeconds);
                player_sample = blend_samples(
                    player_sample, sample_track_loop(clip.player_shots[shot], blend_shot_clock_), weight);
                target_sample = blend_samples(
                    target_sample, sample_track_loop(clip.target_shots[shot], blend_shot_clock_), weight);
            }
        }
        apply_frame(std::move(player_sample), std::move(target_sample), 0.0F, 0.0F, false, delta);
    }

    void update_hold_transition(float delta) {
        const Hold& hold = transition_hold();
        state_time_ += delta;
        if ((mode_ == Mode::ExecuteS || mode_ == Mode::ExecuteG) && next_shot_ < hold.shot_count &&
            state_time_ >= hold.shot_slots[next_shot_].time) {
            if (!has_ammo()) {
                cleanup("no round left");
                return;
            }
            fire_shot(hold.shot_slots[next_shot_]);
            if (!sequence_active_) return;
            ++next_shot_;
        }
        if (state_time_ >= hold.duration) {
            switch (mode_) {
            case Mode::Throw:
            case Mode::Down:
            case Mode::Up:
                set_mode(Mode::Hold);
                return;
            case Mode::ExecuteS:
            case Mode::ExecuteG:
                cleanup("done");
                return;
            default: break;
            }
        }
        const Hold& current = transition_hold();
        const float time = std::min(state_time_, current.duration);
        PoseSample player_sample = sample_track(current.player, time);
        PoseSample target_sample = sample_track(current.target, time);
        const auto player_scalars = sample_scalars(current.scalars, time);
        const auto target_scalars = sample_scalars(current.scalars, time);
        apply_frame(std::move(player_sample), std::move(target_sample),
                    player_scalars.first, target_scalars.second, true, delta);
    }

    static std::pair<uint32_t, float> axis_cell(const std::vector<float>& axis, float value) {
        if (value <= axis.front()) return {0, 0.0F};
        if (value >= axis.back()) return {static_cast<uint32_t>(axis.size() - 2), 1.0F};
        for (std::size_t index = 0; index + 1 < axis.size(); ++index) {
            if (value >= axis[index] && value < axis[index + 1]) {
                const float width = axis[index + 1] - axis[index];
                return {static_cast<uint32_t>(index), width > 0.0F ? (value - axis[index]) / width : 0.0F};
            }
        }
        return {0, 0.0F};
    }

    static PoseSample sample_grid(const ThrowGrid& grid, float a, float b) {
        const auto ac = axis_cell(grid.axis_a, a);
        const auto bc = axis_cell(grid.axis_b, b);
        const uint32_t a0 = ac.first;
        const uint32_t b0 = bc.first;
        const uint32_t a1 = std::min(a0 + 1U, grid.count_a - 1U);
        const uint32_t b1 = std::min(b0 + 1U, grid.count_b - 1U);
        const auto frame = [&](uint32_t x, uint32_t y) {
            return sample_track_frame(grid.grid, grid.grid_index(x, y));
        };
        const PoseSample low = blend_samples(frame(a0, b0), frame(a1, b0), ac.second);
        const PoseSample high = blend_samples(frame(a0, b1), frame(a1, b1), ac.second);
        return blend_samples(low, high, bc.second);
    }

    void update_holding(float delta) {
        state_time_ += delta;
        const ThrowGrid& grid = gfh_.grids[ground_ ? 1 : 0];
        const Vec3 camera = natives_.camera_rotation();
        const float target_a = wrap_pi(camera.z - aim_base_heading_);
        const float target_b = camera.x;
        if (!grid_axes_initialized_) {
            grid_a_ = target_a;
            grid_b_ = target_b;
            grid_axes_initialized_ = true;
        } else {
            const float blend = clamp01(delta * 5.0F);
            grid_a_ += wrap_pi(target_a - grid_a_) * blend;
            grid_b_ += (target_b - grid_b_) * blend;
        }
        grid_a_ = std::clamp(grid_a_, grid.axis_a.front(), grid.axis_a.back());
        grid_b_ = std::clamp(grid_b_, grid.axis_b.front(), grid.axis_b.back());
        PoseSample player_sample = sample_grid(grid, grid_a_, grid_b_);
        PoseSample target_sample = sample_track_loop(grid.target, state_time_);
        const PoseSample transition_player = sample_track_loop(grid.player, state_time_);
        player_sample = blend_samples(player_sample, transition_player, 0.35F);
        apply_frame(std::move(player_sample), std::move(target_sample), 0.0F, 0.0F, false, delta);
    }

    Vec3 muzzle_position() {
        bool ok = false;
        const Vec3 bone = natives_.bone_coords(player_, joaat("SKEL_R_Hand"), ok);
        if (ok && finite_vec(bone)) return bone;
        Vec3 fallback = natives_.coords(player_);
        fallback.z += 1.2F;
        return fallback;
    }

    void fire_shot(const Shot& shot) {
        if (!natives_.weapon_ready(player_)) natives_.refill_current_weapon(player_);
        if (!account_ammo(true)) {
            cleanup("Ammo could not be read; shot cancelled");
            return;
        }
        const std::optional<int> before = ammo();
        if (!before.has_value()) {
            cleanup("Ammo could not be read; shot cancelled");
            return;
        }
        ammo_before_shot_ = *before;
        ammo_debt_active_ = ammo_before_shot_ > 0;
        ammo_debt_frames_ = 8;
        const int remaining = std::max(1, saved_health_ - damage_dealt_);
        if (shot.type == 1) {
            const int low_health = std::clamp(remaining, 1, 60);
            natives_.set_max_health(target_, saved_max_health_);
            natives_.set_health(target_, low_health);
            last_target_health_ = low_health;
            natives_.clear_last_damage(target_);
            lethal_pending_ = true;
            lethal_stage_ = 0;
            lethal_timer_ = 0.0F;
        } else if (shots_fired_ == 0) {
            natives_.play_pain(target_);
        }
        bool bone_ok = false;
        Vec3 target_position = natives_.bone_coords(target_, shot.bone_hash, bone_ok);
        if (!bone_ok || !finite_vec(target_position)) {
            target_position = natives_.coords(target_);
            target_position.z += shot.type == 1 ? 1.4F : 0.7F;
        }
        const Vec3 muzzle = muzzle_position();
        const float dx = target_position.x - muzzle.x;
        const float dy = target_position.y - muzzle.y;
        const float dz = target_position.z - muzzle.z;
        const float length = std::max(0.001F, std::sqrt(dx * dx + dy * dy + dz * dz));
        const Vec3 aim{target_position.x + dx / length * 0.5F,
                       target_position.y + dy / length * 0.5F,
                       target_position.z + dz / length * 0.5F};
        natives_.shoot_trigger(player_, aim);
        ++shots_fired_;
        status_ = shot.type == 1 ? "Lethal shot fired." : "Shot fired.";
    }

    bool account_ammo(bool force) {
        if (!ammo_debt_active_) return true;
        if (!player_.valid() || !natives_.exists(player_)) {
            ammo_debt_active_ = false;
            return true;
        }
        if (!force && ammo_debt_frames_ > 0) {
            --ammo_debt_frames_;
            return true;
        }
        const std::optional<int> current = ammo();
        if (!current.has_value()) {
            if (force) log(PENGVIN_LOG_WARN, "Gun Fu could not read ammo for delayed accounting");
            return false;
        }
        if (ammo_before_shot_ > 0 && *current >= ammo_before_shot_) {
            natives_.set_ammo(player_, ammo_type_, ammo_before_shot_ - 1);
        }
        ammo_debt_active_ = false;
        return true;
    }

    void observe_target_damage() {
        if (!natives_.exists(target_)) return;
        const int current = natives_.health(target_);
        if (current >= 0 && last_target_health_ > current) damage_dealt_ += last_target_health_ - current;
        last_target_health_ = current;
    }

    void update_lethal_fallback(float delta) {
        if (!lethal_pending_) return;
        if (natives_.dead(target_)) {
            lethal_pending_ = false;
            return;
        }
        lethal_timer_ += delta;
        bool bone_ok = false;
        Vec3 target_position = natives_.bone_coords(target_, joaat("SKEL_Head"), bone_ok);
        if (!bone_ok) {
            target_position = natives_.coords(target_);
            target_position.z += 1.4F;
        }
        if (lethal_stage_ == 0 && lethal_timer_ >= 0.45F) {
            natives_.shoot_bullet(muzzle_position(), target_position, 5000, weapon_, player_, true);
            lethal_stage_ = 1;
            lethal_timer_ = 0.0F;
        } else if (lethal_stage_ == 1 && lethal_timer_ >= 0.35F) {
            natives_.damage(target_, 5000, player_, weapon_);
            lethal_stage_ = 2;
            lethal_timer_ = 0.0F;
        } else if (lethal_stage_ == 2 && lethal_timer_ >= 0.20F) {
            natives_.set_health(target_, 0);
            last_target_health_ = 0;
            lethal_pending_ = false;
        }
    }

    void cleanup(const std::string& reason) {
        restore_time_scale();
        if (sequence_active_) {
            emit_clear(generation_);
            account_ammo(true);
            const bool player_exists = natives_.exists(player_);
            const bool target_exists = natives_.exists(target_);
            if (player_exists && target_exists) {
                natives_.no_collision(player_, target_, false);
                natives_.no_collision(target_, player_, false);
            }
            if (player_exists) {
                natives_.freeze(player_, false);
                natives_.invincible(player_, false);
                natives_.can_be_damaged(player_, saved_player_can_damage_);
            }
            if (target_exists) {
                natives_.freeze(target_, false);
                natives_.can_ragdoll(target_, true);
                natives_.block_events(target_, false);
                natives_.keep_task(target_, false);
                natives_.can_be_damaged(target_, saved_target_can_damage_);
                natives_.set_max_health(target_, saved_max_health_);
                if (!natives_.dead(target_)) {
                    const int restored = std::max({1, saved_health_ - damage_dealt_, (saved_max_health_ + 2) / 3});
                    natives_.set_health(target_, restored);
                    natives_.clear_tasks(target_);
                }
            }
            log(PENGVIN_LOG_INFO, "Gun Fu cleanup: " + reason);
        }
        sequence_active_ = false;
        paused_ = false;
        mode_ = Mode::Idle;
        active_clip_ = -1;
        waiting_ = false;
        blend_active_ = false;
        fire_requested_ = false;
        lethal_pending_ = false;
        ammo_debt_active_ = false;
        have_last_samples_ = false;
        next_frozen_pose_ = {};
        transition_active_ = false;
        player_motion_ = ActorMotion{};
        target_motion_ = ActorMotion{};
        player_ = Handle{};
        target_ = Handle{};
        status_ = reason;
    }

    void request_test_dummy(bool player_ready, bool facing_away) {
        if (!config_bool(config_enabled_, true)) return;
        if (sequence_active_) {
            status_ = "Finish or release the current target before spawning a test dummy.";
            return;
        }
        if (!player_ready) {
            status_ = "The player is not ready for a test scenario.";
            return;
        }
        const Handle player = natives_.player_ped();
        if (!valid_player(player)) {
            status_ = "Get out of the vehicle and stand up first.";
            return;
        }
        static constexpr std::array<uint64_t, 3> kModels{
            0xb71ca950f8eadfe5ULL, 0x99aab817c549b47eULL, 0xa7612a347c55134dULL,
        };
        const Vec3 position = natives_.coords(player);
        const float heading = natives_.heading(player);
        const Vec3 f = forward(heading);
        Vec3 spawn{position.x + f.x * 1.8F, position.y + f.y * 1.8F, position.z};
        float ground = spawn.z;
        if (natives_.ground_z(Vec3{spawn.x, spawn.y, spawn.z + 2.0F}, ground)) spawn.z = ground;
        ++dummy_request_serial_;
        if (dummy_request_serial_ == 0) ++dummy_request_serial_;
        const float dummy_heading = wrap_pi(heading + (facing_away ? 0.0F : kPi));
        const DummySpawnPacket packet{
            dummy_request_serial_, kModels[dummy_model_index_++ % kModels.size()], spawn, dummy_heading,
        };
        if (!emit_vise_event("gunfu.dummy.spawn", encode_dummy_spawn_packet(packet))) {
            status_ = "Could not send the test scenario to VISE.";
            return;
        }
        status_ = facing_away ? "Test dummy requested, facing away."
                              : "Test dummy requested, facing you.";
    }

    void delete_test_dummy() {
        if (sequence_active_ && is_test_dummy(target_)) {
            status_ = "Finish or release the current test dummy first.";
            return;
        }
        if (!emit_vise_event("gunfu.dummy.delete", "D1")) {
            status_ = "Could not send test dummy deletion to VISE.";
            return;
        }
        status_ = "Test dummy deletion requested.";
    }

    void draw_text(std::string_view text, float x, float y, float scale, uint32_t color, int32_t align = 0) {
        if (host_->draw2d.text) {
            host_->draw2d.text(host_->draw2d.ctx, utf8(text), x, y, scale, color, align);
        }
    }

    void draw_hud() {
        if (!host_->draw2d.rect || !config_bool(config_enabled_, true)) return;
        uint32_t width = 1920;
        uint32_t height = 1080;
        if (host_->memory_ext.output_size) host_->memory_ext.output_size(host_->memory_ext.ctx, &width, &height);
        if (width == 0 || height == 0) return;
        const HudLayout layout = make_hud_layout(height);
        const float ui = layout.ui;
        const float x = layout.x;
        const float y = layout.y;
        const float text_scale = layout.text_scale;
        const uint32_t background = 0x101820e6U;
        const uint32_t foreground = 0xf4f7fbffU;
        const uint32_t accent = 0x55d6beffU;
        const uint32_t warning = 0xffcc66ffU;
        if (menu_open_) {
            host_->draw2d.rect(host_->draw2d.ctx, x - 10.0F * ui, y - 10.0F * ui,
                               570.0F * ui, layout.panel_height(10U), background);
            draw_text("GUN FU 1.0.4 - native PengVIn port", x, layout.row(0U), text_scale, accent);
            const std::array<std::string, 8> items{
                std::string("Enabled: ") + (config_bool(config_enabled_, true) ? "yes" : "no"),
                std::string("Controller (all 4 slots): ") + (config_bool(config_controller_, true) ? "yes" : "no"),
                std::string("Slow-motion shot window: ") + (config_bool(config_slow_motion_, true) ? "yes" : "no"),
                "Preferred clip: " + clip_choice_name(config_choice(config_clip_)),
                "Spawn test dummy: facing you",
                "Spawn test dummy: facing away",
                "Delete test dummy",
                "Close",
            };
            for (std::size_t index = 0; index < items.size(); ++index) {
                const float row_y = layout.row(static_cast<uint32_t>(index + 1));
                draw_text(index == static_cast<std::size_t>(menu_index_) ? "> " : "  ", x, row_y, text_scale, accent);
                draw_text(items[index], x + 24.0F * ui, row_y, text_scale, foreground);
            }
            draw_text("Arrows/D-pad: change   Enter/A: select   Esc/B: close",
                      x, layout.row(10U), text_scale * 0.85F, foreground);
            return;
        }
        const uint32_t last_row = sequence_active_ && paused_ ? 4U : 3U;
        host_->draw2d.rect(host_->draw2d.ctx, x - 10.0F * ui, y - 10.0F * ui,
                           760.0F * ui, layout.panel_height(last_row), background);
        draw_text("GUN FU", x, layout.row(0U), text_scale, accent);
        draw_text(status_, x, layout.row(1U), text_scale * 0.9F, foreground);
        if (sequence_active_) {
            std::string details = mode_name(mode_);
            if (mode_ == Mode::Execution && active_clip_ >= 0) {
                const Clip& clip = gfu_.clips[static_cast<std::size_t>(active_clip_)];
                details += " - " + clip.display_name;
                if (waiting_) {
                    details += " - FIRE: click/RT (" +
                               std::to_string(static_cast<int>(std::max(
                                   0.0F, kShotWaitSeconds + kShotBlendSeconds - wait_time_))) + "s)";
                }
            } else if (mode_ == Mode::Hold || mode_ == Mode::Down) {
                details += ground_ ? " - A/G: ground finish; T/D-down: stand"
                                   : " - A/G: finish; T/D-down: ground; B: release";
            } else if (mode_ == Mode::Throw) {
                details += " - B/Space: release";
            }
            draw_text(details, x, layout.row(2U), text_scale * 0.88F, waiting_ ? warning : foreground);
            const std::optional<int> rounds = ammo();
            const std::string ammo_text = !rounds.has_value() ? "Ammo: unavailable" :
                (*rounds < 0 ? "Ammo: unlimited" : "Ammo: " + std::to_string(*rounds));
            draw_text(ammo_text, x, layout.row(3U), text_scale * 0.85F, foreground);
            if (paused_) draw_text("PAUSED", x, layout.row(4U), text_scale, warning);
        } else {
            draw_text("G / LB+R3: execute    T / LB+L3: throw", x, layout.row(2U), text_scale * 0.85F, foreground);
            draw_text("F7 / LB+View: menu and test scenario", x, layout.row(3U), text_scale * 0.85F, foreground);
        }
    }

    std::string clip_choice_name(uint32_t choice) const {
        if (choice == 0) return "Automatic";
        if (choice <= gfu_.clips.size()) return gfu_.clips[choice - 1].display_name;
        return "Automatic";
    }

    const pengvin_host_api_t* host_;
    Natives natives_;
    std::string mod_dir_;
    Gfu5 gfu_{};
    Gfh1 gfh_{};
    bool resources_ready_ = false;
    std::string status_ = "Loading resources...";
    pengvin_config_id_t config_enabled_ = kInvalidConfig;
    pengvin_config_id_t config_controller_ = kInvalidConfig;
    pengvin_config_id_t config_slow_motion_ = kInvalidConfig;
    pengvin_config_id_t config_menu_key_ = kInvalidConfig;
    pengvin_config_id_t config_clip_ = kInvalidConfig;
    pengvin_config_id_t config_spawn_dummy_ = kInvalidConfig;
    pengvin_config_id_t config_spawn_dummy_back_ = kInvalidConfig;
    pengvin_config_id_t config_delete_dummy_ = kInvalidConfig;
    uint64_t ready_subscription_ = 0;
    uint32_t transport_errors_ = 0;
    uint32_t generation_ = 0;
    std::atomic<uint8_t> mouse_buttons_{0};
    std::atomic<bool> mouse_fire_edge_{false};
    std::atomic<bool> spawn_requested_{false};
    std::atomic<bool> spawn_back_requested_{false};
    std::atomic<bool> delete_requested_{false};
    std::array<bool, 256> previous_keys_{};
    uint32_t previous_buttons_ = 0;
    float previous_right_trigger_ = 0.0F;
    uint8_t previous_mouse_ = 0;
    bool menu_open_ = false;
    int menu_index_ = 0;
    Mode mode_ = Mode::Idle;
    bool sequence_active_ = false;
    bool paused_ = false;
    TimeScaleOwner time_scale_owner_;
    Handle player_{};
    Handle target_{};
    uint32_t dummy_request_serial_ = 0;
    uint32_t dummy_model_index_ = 0;
    int active_clip_ = -1;
    int last_clip_ = -1;
    uint32_t clip_rotation_ = 0;
    uint32_t weapon_ = 0;
    int ammo_type_ = 0;
    int saved_health_ = 0;
    int saved_max_health_ = 0;
    int saved_player_can_damage_ = 1;
    int saved_target_can_damage_ = 1;
    int damage_dealt_ = 0;
    int last_target_health_ = 0;
    int shots_fired_ = 0;
    float base_time_ = 0.0F;
    float state_time_ = 0.0F;
    float wait_time_ = 0.0F;
    float shot_clock_ = 0.0F;
    float phase_blend_ = 0.0F;
    float blend_time_ = 0.0F;
    float blend_shot_clock_ = 0.0F;
    uint32_t next_shot_ = 0;
    int blend_shot_index_ = -1;
    bool waiting_ = false;
    bool blend_active_ = false;
    bool fire_requested_ = false;
    bool ground_ = false;
    ActorMotion player_motion_{};
    ActorMotion target_motion_{};
    PoseSample last_player_sample_{};
    PoseSample last_target_sample_{};
    PoseSample transition_from_player_{};
    PoseSample transition_from_target_{};
    bool have_last_samples_ = false;
    std::chrono::steady_clock::time_point next_frozen_pose_{};
    bool transition_active_ = false;
    float transition_time_ = 0.0F;
    float aim_base_heading_ = 0.0F;
    float grid_a_ = 0.0F;
    float grid_b_ = 0.0F;
    bool grid_axes_initialized_ = false;
    bool lethal_pending_ = false;
    int lethal_stage_ = 0;
    float lethal_timer_ = 0.0F;
    bool ammo_debt_active_ = false;
    int ammo_debt_frames_ = 0;
    int ammo_before_shot_ = 0;
};

GunFu* g_instance = nullptr;

void tick_callback(uintptr_t user, uint32_t frame, double dt, bool player_ready) noexcept {
    auto* self = reinterpret_cast<GunFu*>(user);
    if (self == nullptr) return;
    try {
        self->tick(frame, dt, player_ready);
    } catch (const std::exception& error) {
        try {
            self->abort_with_error(error.what());
        } catch (...) {
        }
    } catch (...) {
        try {
            self->abort_with_error("unknown C++ exception");
        } catch (...) {
        }
    }
}

bool mouse_callback(uintptr_t user, uint8_t buttons, int32_t, int32_t, int32_t) noexcept {
    auto* self = reinterpret_cast<GunFu*>(user);
    if (self != nullptr) self->mouse(buttons);
    return false;
}

void shutdown_callback(uintptr_t user) noexcept {
    auto* self = reinterpret_cast<GunFu*>(user);
    if (self != nullptr) {
        self->shutdown();
        delete self;
        if (g_instance == self) g_instance = nullptr;
    }
}

}  // namespace
}  // namespace gunfu

extern "C" __attribute__((visibility("default")))
bool pengvin_mod_entry(const pengvin_host_api_t* host, pengvin_mod_callbacks_t* callbacks) noexcept {
    using namespace gunfu;
    if (host == nullptr || callbacks == nullptr || g_instance != nullptr ||
        host->abi_version != PENGVIN_MOD_ABI_VERSION ||
        host->size < offsetof(pengvin_host_api_t, texture_layers) ||
        callbacks->size < sizeof(pengvin_mod_callbacks_t)) return false;
    if (host->title_timestamp != kExpectedTitleTimestamp) {
        if (host->log) {
            host->log(host->ctx, PENGVIN_LOG_ERROR,
                      PENGVIN_UTF8_LIT("Gun Fu: unsupported game build; expected timestamp 1794606036"));
        }
        return false;
    }
    if (!host->log || !host->natives.invoke || !host->memory.read || !host->input.pad_state ||
        !host->events.subscribe || !host->events.emit || !host->draw2d.rect) return false;
    try {
        auto instance = std::make_unique<GunFu>(host, std::string(view(host->mod_dir)));
        try {
            if (!instance->initialize()) {
                instance->shutdown();
                return false;
            }
        } catch (...) {
            instance->shutdown();
            throw;
        }
        g_instance = instance.get();
        callbacks->user = reinterpret_cast<uintptr_t>(instance.get());
        callbacks->tick = &tick_callback;
        callbacks->on_mouse = &mouse_callback;
        callbacks->shutdown = &shutdown_callback;
        instance.release();
        return true;
    } catch (const std::exception& error) {
        if (host->log) {
            try {
                const std::string message = std::string("Gun Fu initialization failed: ") + error.what();
                host->log(host->ctx, PENGVIN_LOG_ERROR, utf8(message));
            } catch (...) {
                host->log(host->ctx, PENGVIN_LOG_ERROR, PENGVIN_UTF8_LIT("Gun Fu initialization failed"));
            }
        }
    } catch (...) {
        if (host->log) {
            host->log(host->ctx, PENGVIN_LOG_ERROR, PENGVIN_UTF8_LIT("Gun Fu initialization failed: unknown error"));
        }
    }
    return false;
}
