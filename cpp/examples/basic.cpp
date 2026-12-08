#include <agent_buddy/client.hpp>
#include <fstream>
#include <iostream>

// A plain CLI tool, usable on its own or called by an existing agent. Only the
// presentation hooks know about Buddy; paths and file contents never enter IPC.
int main(int argc, char** argv) {
  using namespace agent_buddy;
  auto buddy = BuddyClient::try_connect();
  constexpr auto agent = "native-reader";
  constexpr auto task = "count-lines";
  const auto total = static_cast<uint64_t>(argc - 1);
  uint64_t files = 0, lines = 0;
  buddy.emit_action(agent, ActionSource::Cli, ActionKind::Command, "Count text lines");
  buddy.emit_progress(agent, task, files, total, ProgressStatus::Running, "files");
  for (int i = 1; i < argc; ++i) {
    std::ifstream input(argv[i]);
    std::string line;
    while (std::getline(input, line)) ++lines;
    if (input.bad() || !input.eof()) {
      buddy.emit_progress(agent, task, files, total, ProgressStatus::Failed, "files");
      std::cerr << "Could not read input " << i << '\n';
      return 1;
    }
    ++files;
    buddy.emit_progress(agent, task, files, total, ProgressStatus::Running, "files");
  }
  buddy.emit_progress(agent, task, files, total, ProgressStatus::Succeeded, "files");
  std::cout << "files=" << files << " lines=" << lines << '\n';
  return 0;
}
