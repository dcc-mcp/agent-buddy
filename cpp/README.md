# Instrument an existing C++17 tool

The header-only SDK writes presentation events; it does not run the tool, collect its arguments, or control a window. Neither an agent framework nor a running daemon is required for your tool to work.

## Add it to your build

Vendor this directory, then link the interface target. This adds no example binaries, Python, or test targets to a consuming project.

```cmake
add_subdirectory(vendor/agent-buddy/cpp)
target_link_libraries(your_existing_tool PRIVATE agent_buddy::agent_buddy)
```

Alternatively, copy [client.hpp](include/agent_buddy/client.hpp) onto your include path as `agent_buddy/client.hpp`; link `ws2_32` on Windows. Include it **before** any `windows.h` header that might import legacy Winsock, or define `WIN32_LEAN_AND_MEAN` for your target.

## Report from the existing operation

Open one client per worker and pass it by reference to the existing tool handler. Keep the original success, failure and cancellation paths. This example instruments an existing `read_file(path)` that returns `bool`:

```cpp
#include <agent_buddy/client.hpp>

// In the handler, after the call was dispatched:
using namespace agent_buddy;
auto buddy = BuddyClient::try_connect();
uint64_t done = 0;
const uint64_t total = files.size();
buddy.emit_action("reader", ActionSource::Mcp, ActionKind::ToolCall, "Read text files");
buddy.emit_progress("reader", "batch", done, total, ProgressStatus::Running, "files");
for (const auto& path : files) {
  if (!read_file(path)) {
    buddy.emit_progress("reader", "batch", done, total, ProgressStatus::Failed, "files");
    return false;
  }
  ++done;
  buddy.emit_progress("reader", "batch", done, total, ProgressStatus::Running, "files");
}
buddy.emit_progress("reader", "batch", done, total, ProgressStatus::Succeeded, "files");
return true;
```

- Use a stable `(agent_id, task_id)` per in-flight operation. Counters are absolute `uint64_t`. Unknown total: `std::nullopt`; known empty task: `0`. Only report success after verification; a failed or cancelled snapshot preserves `done`. Validate signed values before converting to unsigned counters.
- For a confirmed CUA click in a **known** surface: `buddy.emit_action("pointer", ActionSource::Cua, ActionKind::Click, "Confirm", NormalizedPoint{0.75, 0.25});`. Coordinates are finite fractions from the top-left; omit the marker when the location is unknown. Do not guess, pass pixels, or put raw commands, paths or secrets in labels. IDs must be nonblank UTF-8 (≤128 bytes), labels ≤256 bytes and units ≤64 bytes.
- **Synchronous by design.** Connect and writes may block; keep them on a worker, batch frequent updates and serialize access to a shared client. `true` means the whole frame was written locally, not acknowledged or rendered. Disabled, invalid or disconnected emits return `false`. The client does not retry. Keep the tool result independent of those returns.

## Run the real CLI example

From the repo root, build [the line counter](examples/basic.cpp) and the daemon:

```sh
cmake -S cpp -B cpp/build -DBUILD_TESTING=OFF
cmake --build cpp/build --config Release
cargo build -p agent-buddy-daemon
cargo run -p agent-buddy-daemon -- --endpoint tcp://127.0.0.1:9876
```

In another terminal, select the same trusted local endpoint. For PowerShell:

```powershell
$env:AGENT_BUDDY_ENDPOINT = 'tcp://127.0.0.1:9876'
.\cpp\build\Release\agent_buddy_example.exe cpp/README.md
```

With a single-config Unix build: `AGENT_BUDDY_ENDPOINT=tcp://127.0.0.1:9876 ./cpp/build/agent_buddy_example cpp/README.md`. `AGENT_BUDDY_DISABLE=1` disables all transport attempts. The bundled daemon also accepts Unix sockets on macOS/Linux; it does **not** provide the default Windows named-pipe listener. Use TCP on Windows (the SDK can connect to an existing compatible local pipe).

## Verify

CTest uses Python 3.8+ (stdlib only) **for tests only**. To include the real daemon test, pass the absolute path to your built binary when configuring:

```sh
cmake -S cpp -B cpp/build -DBUILD_TESTING=ON -DAGENT_BUDDY_TEST_DAEMON=/absolute/path/to/agent-buddy-daemon
cmake --build cpp/build --config Release
ctest --test-dir cpp/build -C Release --output-on-failure
```

The wire test independently parses marker and progress frames and closes a live peer. The daemon test exercises the CLI against temporary inputs and checks events on the actual SSE bridge, including partial failure and identical disabled results. Neither test drives a host UI.
