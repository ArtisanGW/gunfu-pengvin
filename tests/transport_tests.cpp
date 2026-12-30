#include <gunfu/transport.hpp>

#include <cassert>
#include <iostream>
#include <string>

int main() {
    using gunfu::json_quote;
    using gunfu::make_vise_event_envelope;

    assert(json_quote("G1abc") == "\"G1abc\"");
    assert(json_quote("a\"b\\c\n") == "\"a\\\"b\\\\c\\n\"");
    assert(json_quote(std::string_view("\x01", 1)) == "\"\\u0001\"");

    const std::string envelope = make_vise_event_envelope("gunfu.pose.player", "G1abc");
    assert(envelope == "{\"name\":\"gunfu.pose.player\",\"payload\":\"\\\"G1abc\\\"\"}");

    // The outer payload decodes to inner JSON text, which decodes to the raw
    // packet. This is the exact contract implemented by vise/src/lib.rs and
    // Runtime::on_host_event in the Luau plugin.
    const std::string inner = "\"G1abc\"";
    assert(json_quote(inner) == "\"\\\"G1abc\\\"\"");

    const std::string maximum = make_vise_event_envelope("gunfu.pose.target", std::string(3682, 'a'));
    assert(maximum.size() < 4096);

    std::cout << "transport tests passed\n";
    return 0;
}
