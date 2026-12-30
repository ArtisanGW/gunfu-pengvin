#pragma once

#include <cmath>
#include <optional>
#include <utility>

namespace gunfu {

enum class TimeScaleResult {
    Inactive,
    Unchanged,
    Written,
    ExternalChange,
    Invalid,
    WriteFailed,
};

// Cooperative ownership of MISC::SET_TIME_SCALE. Get/set callbacks must be
// noexcept. A changed or unreadable current value makes the owner inactive so
// cleanup cannot overwrite a newer value from the game or another mod.
class TimeScaleOwner {
public:
    template <typename Get>
    bool begin(Get&& get) noexcept {
        reset();
        const std::optional<float> current = get();
        if (!valid(current)) return false;
        baseline_ = current;
        last_ = current;
        active_ = true;
        return true;
    }

    template <typename Get, typename Set>
    TimeScaleResult update(float factor, Get&& get, Set&& set) noexcept {
        if (!active_ || !baseline_.has_value() || !last_.has_value()) {
            return TimeScaleResult::Inactive;
        }
        const std::optional<float> current = get();
        if (!valid(current)) {
            active_ = false;
            return TimeScaleResult::Invalid;
        }
        if (*current != *last_) {
            active_ = false;
            return TimeScaleResult::ExternalChange;
        }
        const float desired = *baseline_ * factor;
        if (!std::isfinite(factor) || factor < 0.0F || !std::isfinite(desired) || desired < 0.0F) {
            active_ = false;
            return TimeScaleResult::Invalid;
        }
        if (desired == *current) return TimeScaleResult::Unchanged;
        if (!set(desired)) {
            active_ = false;
            return TimeScaleResult::WriteFailed;
        }
        const std::optional<float> verified = get();
        if (!valid(verified) || *verified != desired) {
            active_ = false;
            return TimeScaleResult::WriteFailed;
        }
        last_ = desired;
        return TimeScaleResult::Written;
    }

    template <typename Get, typename Set>
    TimeScaleResult restore(Get&& get, Set&& set) noexcept {
        const TimeScaleResult result = update(1.0F, std::forward<Get>(get), std::forward<Set>(set));
        reset();
        return result;
    }

    void reset() noexcept {
        baseline_.reset();
        last_.reset();
        active_ = false;
    }

    bool active() const noexcept { return active_; }

private:
    static bool valid(const std::optional<float>& value) noexcept {
        return value.has_value() && std::isfinite(*value) && *value >= 0.0F;
    }

    std::optional<float> baseline_;
    std::optional<float> last_;
    bool active_ = false;
};

}  // namespace gunfu
