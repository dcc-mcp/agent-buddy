#include <agent_buddy/client.hpp>
#include <fstream>
#include <iostream>

// The CLI result never depends on the daemon. No paths or file contents cross IPC.
int main(int argc, char** argv) {
  using namespace agent_buddy;
  auto buddy = BuddyClient::try_connect();
  // One CLI invocation = one session, even with multiple copies running in parallel.
#ifdef _WIN32
  const auto pid = ::GetCurrentProcessId();
#else
  const auto pid = ::getpid();
#endif
  const auto session = "native-reader-" + std::to_string(pid);
  buddy.session_start(session, BuddyRole::Code, "Count text lines");
  buddy.emit_orav(session, OravPhase::Act);
  buddy.emit_status(session, BuddyStatus::Busy, "Reading files", 0.0);
  const auto total = argc - 1;
  uint64_t lines = 0;
  for (int i = 1; i <= total; ++i) {
    std::ifstream input(argv[i]);
    std::string line;
    while (std::getline(input, line)) ++lines;
    if (input.bad() || !input.eof()) {
      buddy.emit_status(session, BuddyStatus::Failed, "Could not read input", double(i - 1) / total);
      buddy.session_end(session);
      std::cerr << "Could not read input " << i << '\n';
      return 1;
    }
    buddy.emit_status(session, BuddyStatus::Busy, "Reading files", double(i) / total);
  }
  buddy.emit_status(session, BuddyStatus::Done, "Count complete", 1.0);
  buddy.session_end(session);
  std::cout << "files=" << total << " lines=" << lines << '\n';
  return 0;
}
