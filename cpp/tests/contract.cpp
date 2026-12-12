#include <agent_buddy/client.hpp>
#include <iostream>

struct Commas : std::numpunct<char> {
  char do_decimal_point() const override { return ','; }
  char do_thousands_sep() const override { return '.'; }
  std::string do_grouping() const override { return "\3"; }
};
#define CHECK(expr) do { if (!(expr)) { std::cerr << #expr << '\n'; return 1; } } while (false)

int main(int argc, char** argv) {
  using namespace agent_buddy;
  static_assert(kProtocolVersion == 2);
  CHECK(argc == 2);
  if (std::string(argv[1]) == "resolve") {
    std::cout << detail::resolve_endpoint() << '\n' << detail::is_disabled_by_env();
    return 0;
  }
  std::locale::global(std::locale(std::locale::classic(), new Commas));
  auto client = BuddyClient::try_connect();
  if (std::string(argv[1]) == "noop") {
    CHECK(!client.is_connected() && !client.session_start("test", BuddyRole::Lead, "No-op"));
    return 0;
  }
  CHECK(!BuddyClient::noop().session_end("test"));
  auto buddy = std::move(client);
  CHECK(!client.is_connected() && buddy.is_connected());
  CHECK(!buddy.emit_orav(u8"\u3000", OravPhase::Reflect));
  CHECK(!buddy.emit_status("session", static_cast<BuddyStatus>(-1)));
  CHECK(!buddy.session_start("session", BuddyRole::Lead, "\xff"));
  CHECK(!buddy.emit_status("session", BuddyStatus::Search, {}, 1.1));
  CHECK(!buddy.emit_status("session", BuddyStatus::Search, {}, std::numeric_limits<double>::quiet_NaN()));
  CHECK(!buddy.emit_status("session", BuddyStatus::Busy, std::string(kMaxFrameBytes, 'a')));
  CHECK(!buddy.emit_raw_event("{\n}"));
  CHECK(buddy.session_start("test", BuddyRole::Code, u8"Count \"lines\"\n\u4e66", "lead", "cli"));
  CHECK(buddy.emit_status("test", BuddyStatus::Busy, "working", 0.5));
  CHECK(buddy.emit_tool_status("test", BuddyStatus::Busy, BuddyToolKind::Mcp));
  CHECK(buddy.emit_tool_status("test", BuddyStatus::Search, BuddyToolKind::Cua));
  CHECK(!buddy.emit_tool_status("test", BuddyStatus::Done, BuddyToolKind::Cua));
  CHECK(!buddy.emit_tool_status("test", BuddyStatus::Busy, static_cast<BuddyToolKind>(-1)));
  CHECK(buddy.emit_status("test", BuddyStatus::Idle));
  CHECK(buddy.emit_orav("test", OravPhase::Act));
  CHECK(buddy.emit_orav("test", OravPhase::Verify, false, "failed"));
  CHECK(buddy.emit_raw_event(R"({"type":"spotlight","active":false})"));
  CHECK(buddy.express("test", BuddyGesture::Wave, "hello"));
  CHECK(buddy.express("test", BuddyGesture::Cheer));
  CHECK(buddy.say("test", "done thinking"));
  CHECK(!buddy.say("test", ""));
  CHECK(!buddy.express("test", static_cast<BuddyGesture>(-1)));
  CHECK(buddy.emit_interaction("test", R"({"kind":"click","button":"left"})", InteractionPhase::Begin,
                               R"({"hwnd":4242,"label":"OK"})"));
  CHECK(!buddy.emit_interaction("test", "not-json", InteractionPhase::Begin));
  CHECK(buddy.focus("test", R"({"hwnd":4242})"));
  CHECK(buddy.spotlight(true, 4242, "[1,2]"));
  CHECK(buddy.session_end("test"));
  CHECK(buddy.restore_overlay(42));
  std::string signal;
  CHECK(std::getline(std::cin, signal) && signal == "closed");
  for (int i = 0; i < 100 && buddy.is_connected(); ++i) buddy.session_end("test");
  CHECK(!buddy.is_connected() && !buddy.session_end("test"));
}
