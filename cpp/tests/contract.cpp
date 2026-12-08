#include <agent_buddy/client.hpp>
#include <iostream>

// Deliberately hostile numeric formatting: grouping / decimal commas must
// never affect JSON. Python independently parses and checks each actual frame.
struct Commas : std::numpunct<char> {
  char do_decimal_point() const override { return ','; }
  char do_thousands_sep() const override { return '.'; }
  std::string do_grouping() const override { return "\3"; }
};

#define CHECK(expr) do { if (!(expr)) { std::cerr << #expr << '\n'; return 1; } } while (false)

int main(int argc, char** argv) {
  using namespace agent_buddy;
  CHECK(argc == 2);
  std::locale::global(std::locale(std::locale::classic(), new Commas));
  auto client = BuddyClient::try_connect(argv[1]);
  auto buddy = std::move(client);
  CHECK(!client.is_connected() && buddy.is_connected());
  auto click = [&](NormalizedPoint p) {
    return buddy.emit_action("pointer", ActionSource::Cua, ActionKind::Click, "Click \"OK\"\n", p);
  };
  CHECK(!click({-0.1, 0.5}));
  CHECK(!click({0.1, 1080}));
  CHECK(!click({std::numeric_limits<double>::quiet_NaN(), 0.5}));
  CHECK(!click({0.5, std::numeric_limits<double>::infinity()}));
  CHECK(!buddy.emit_action("\t ", ActionSource::Cli, ActionKind::Command));
  CHECK(!buddy.emit_action(u8"\u3000", ActionSource::Cli, ActionKind::Command));
  CHECK(!buddy.emit_action("a", ActionSource::Cli, ActionKind::Command, std::string(257, 'a')));
  CHECK(!buddy.emit_action("a", ActionSource::Cli, ActionKind::Command, "\xFF"));
  CHECK(!buddy.emit_progress("worker", "scan", 2, 1));
  CHECK(!buddy.emit_progress("worker", "scan", 1, 2, ProgressStatus::Succeeded));
  CHECK(!buddy.emit_progress("worker", "", 1));
  CHECK(!buddy.emit_progress("worker", "scan", 1, 2, ProgressStatus::Running, std::string(65, 'f')));
  CHECK(click({0.01234567890123456, 1.0}));
  CHECK(buddy.emit_action("worker", ActionSource::Mcp, ActionKind::ToolCall));
  CHECK(buddy.emit_progress("worker", "scan", (std::numeric_limits<uint64_t>::max)()));
  CHECK(buddy.emit_progress("worker", "scan", 0, 0, ProgressStatus::Succeeded, "files"));
  CHECK(buddy.emit_progress("worker", "scan", 1, 2, ProgressStatus::Failed));
  // The harness resets this exact connection after reading the frames.
  std::string signal;
  CHECK(std::getline(std::cin, signal) && signal == "closed");
  for (int i = 0; i < 100 && buddy.is_connected(); ++i) buddy.emit_progress("worker", "scan", i);
  CHECK(!buddy.is_connected());
  CHECK(!buddy.emit_action("worker", ActionSource::Cli, ActionKind::Verify));
}
