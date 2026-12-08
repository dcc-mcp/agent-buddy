#ifdef USE_COMPATIBILITY_HEADER
#include <agent_buddy/client.hpp>
namespace sdk = agent_buddy;
using Client = agent_buddy::BuddyClient;
#else
#include <agent_body/client.hpp>
namespace sdk = agent_body;
using Client = agent_body::BodyClient;
#endif
#include <iostream>

struct Commas : std::numpunct<char> {
  char do_decimal_point() const override { return ','; }
  char do_thousands_sep() const override { return '.'; }
  std::string do_grouping() const override { return "\3"; }
};
#define CHECK(expr) do { if (!(expr)) { std::cerr << #expr << '\n'; return 1; } } while (false)

int main(int argc, char** argv) {
  using namespace sdk;
  static_assert(kProtocolVersion == 2);
  CHECK(argc == 2);
  if (std::string(argv[1]) == "resolve") {
    std::cout << detail::resolve_endpoint() << '\n' << detail::is_disabled_by_env();
    return 0;
  }
  std::locale::global(std::locale(std::locale::classic(), new Commas));
  auto client = Client::try_connect();
  if (std::string(argv[1]) == "noop") {
    CHECK(!client.is_connected() && !client.session_start("test", BodyRole::Lead, "No-op"));
    return 0;
  }
  CHECK(!Client::noop().session_end("test"));
  auto body = std::move(client);
  CHECK(!client.is_connected() && body.is_connected());
  CHECK(!body.emit_orav(u8"\u3000", OravPhase::Reflect));
  CHECK(!body.emit_status("session", static_cast<BodyStatus>(-1)));
  CHECK(!body.session_start("session", BodyRole::Lead, "\xff"));
  CHECK(!body.emit_status("session", BodyStatus::Search, {}, 1.1));
  CHECK(!body.emit_status("session", BodyStatus::Search, {}, std::numeric_limits<double>::quiet_NaN()));
  CHECK(!body.emit_status("session", BodyStatus::Busy, std::string(kMaxFrameBytes, 'a')));
  CHECK(!body.emit_raw_event("{\n}"));
  CHECK(body.session_start("test", BodyRole::Code, u8"Count \"lines\"\n\u4e66", "lead", "cli"));
  CHECK(body.emit_status("test", BodyStatus::Busy, "working", 0.5));
  CHECK(body.emit_status("test", BodyStatus::Idle));
  CHECK(body.emit_orav("test", OravPhase::Act));
  CHECK(body.emit_orav("test", OravPhase::Verify, false, "failed"));
  CHECK(body.emit_raw_event(R"({"type":"spotlight","active":false})"));
  CHECK(body.session_end("test"));
  CHECK(body.restore_overlay(42));
  std::string signal;
  CHECK(std::getline(std::cin, signal) && signal == "closed");
  for (int i = 0; i < 100 && body.is_connected(); ++i) body.session_end("test");
  CHECK(!body.is_connected() && !body.session_end("test"));
}
