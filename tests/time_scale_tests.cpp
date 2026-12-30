#include <gunfu/time_scale.hpp>

#include <cassert>
#include <cmath>
#include <iostream>
#include <optional>
#include <vector>

namespace {

struct FakeTimeScale {
    std::optional<float> current = 1.0F;
    bool get_ok = true;
    bool set_ok = true;
    bool verify_ok = true;
    std::vector<float> writes;

    std::optional<float> get() noexcept {
        return get_ok ? current : std::nullopt;
    }

    bool set(float value) noexcept {
        writes.push_back(value);
        if (set_ok) current = verify_ok ? std::optional<float>(value) : std::optional<float>(0.125F);
        return set_ok;
    }
};

template <typename Owner, typename Fake>
void update(Owner& owner, Fake& fake, float factor) {
    owner.update(
        factor,
        [&]() noexcept { return fake.get(); },
        [&](float value) noexcept { return fake.set(value); });
}

void test_baseline_and_restore() {
    FakeTimeScale fake;
    fake.current = 0.8F;
    gunfu::TimeScaleOwner owner;
    assert(owner.begin([&]() noexcept { return fake.get(); }));
    assert(owner.update(1.0F, [&]() noexcept { return fake.get(); },
                        [&](float value) noexcept { return fake.set(value); }) ==
           gunfu::TimeScaleResult::Unchanged);
    assert(fake.writes.empty());
    update(owner, fake, 0.35F);
    assert(fake.writes.size() == 1 && std::abs(fake.writes[0] - 0.28F) < 0.00001F);
    update(owner, fake, 0.0F);
    assert(fake.writes.size() == 2 && fake.writes[1] == 0.0F);
    const auto restored = owner.restore(
        [&]() noexcept { return fake.get(); },
        [&](float value) noexcept { return fake.set(value); });
    assert(restored == gunfu::TimeScaleResult::Written);
    assert(fake.writes.size() == 3 && std::abs(fake.writes[2] - 0.8F) < 0.00001F);
    assert(!owner.active());
}

void test_external_change_is_never_overwritten() {
    FakeTimeScale fake;
    gunfu::TimeScaleOwner owner;
    assert(owner.begin([&]() noexcept { return fake.get(); }));
    update(owner, fake, 0.35F);
    assert(fake.writes.size() == 1);
    fake.current = 0.5F;  // Another mod writes while Gun Fu is active.
    const auto changed = owner.update(
        1.0F,
        [&]() noexcept { return fake.get(); },
        [&](float value) noexcept { return fake.set(value); });
    assert(changed == gunfu::TimeScaleResult::ExternalChange);
    assert(fake.writes.size() == 1);
    const auto restored = owner.restore(
        [&]() noexcept { return fake.get(); },
        [&](float value) noexcept { return fake.set(value); });
    assert(restored == gunfu::TimeScaleResult::Inactive);
    assert(fake.current == 0.5F && fake.writes.size() == 1);
}

void test_external_change_before_first_write() {
    FakeTimeScale fake;
    fake.current = 0.7F;
    gunfu::TimeScaleOwner owner;
    assert(owner.begin([&]() noexcept { return fake.get(); }));
    fake.current = 0.4F;
    update(owner, fake, 0.35F);
    assert(fake.current == 0.4F && fake.writes.empty());
    assert(!owner.active());
}

void test_fail_closed_get_set_and_verification() {
    {
        FakeTimeScale fake;
        fake.get_ok = false;
        gunfu::TimeScaleOwner owner;
        assert(!owner.begin([&]() noexcept { return fake.get(); }));
        update(owner, fake, 0.35F);
        assert(fake.writes.empty());
    }
    {
        FakeTimeScale fake;
        fake.set_ok = false;
        gunfu::TimeScaleOwner owner;
        assert(owner.begin([&]() noexcept { return fake.get(); }));
        const auto result = owner.update(
            0.35F,
            [&]() noexcept { return fake.get(); },
            [&](float value) noexcept { return fake.set(value); });
        assert(result == gunfu::TimeScaleResult::WriteFailed);
        assert(!owner.active() && fake.writes.size() == 1);
    }
    {
        FakeTimeScale fake;
        fake.verify_ok = false;
        gunfu::TimeScaleOwner owner;
        assert(owner.begin([&]() noexcept { return fake.get(); }));
        const auto result = owner.update(
            0.35F,
            [&]() noexcept { return fake.get(); },
            [&](float value) noexcept { return fake.set(value); });
        assert(result == gunfu::TimeScaleResult::WriteFailed);
        const auto restored = owner.restore(
            [&]() noexcept { return fake.get(); },
            [&](float value) noexcept { return fake.set(value); });
        assert(restored == gunfu::TimeScaleResult::Inactive);
        assert(fake.writes.size() == 1);  // Do not overwrite the unverified/newer value.
    }
}

void test_invalid_factor_and_zero_baseline() {
    FakeTimeScale fake;
    gunfu::TimeScaleOwner owner;
    assert(owner.begin([&]() noexcept { return fake.get(); }));
    const auto invalid = owner.update(
        NAN,
        [&]() noexcept { return fake.get(); },
        [&](float value) noexcept { return fake.set(value); });
    assert(invalid == gunfu::TimeScaleResult::Invalid && fake.writes.empty());

    FakeTimeScale zero;
    zero.current = 0.0F;
    gunfu::TimeScaleOwner zero_owner;
    assert(zero_owner.begin([&]() noexcept { return zero.get(); }));
    update(zero_owner, zero, 0.35F);
    assert(zero.writes.empty() && zero.current == 0.0F);
}

}  // namespace

int main() {
    test_baseline_and_restore();
    test_external_change_is_never_overwritten();
    test_external_change_before_first_write();
    test_fail_closed_get_set_and_verification();
    test_invalid_factor_and_zero_baseline();
    std::cout << "time scale tests passed\n";
    return 0;
}
