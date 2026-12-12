# DCC Buddy for C++17

DCC Buddy 0.3.0 is a header-only client for the **v2** local IPC protocol. Use it to report a tool's work to the companion, without making the tool depend on a running daemon. There are no third-party dependencies or extra Windows link libraries.

## Add to a native build

Vendor the `cpp` directory and link the interface target:

```cmake
add_subdirectory(vendor/agent-buddy/cpp)
target_link_libraries(your_tool PRIVATE agent_buddy::agent_buddy)
```

Alternatively install with `cmake --install cpp/build --prefix <prefix>`, add `<prefix>` to `CMAKE_PREFIX_PATH`, and use `find_package(agent_buddy 0.3 CONFIG REQUIRED)` followed by the same `target_link_libraries`. For a non-CMake build, copy [the canonical header](include/agent_buddy/client.hpp) onto the include path as `agent_buddy/client.hpp` and enable C++17. Keep the [MIT copyright and license notice](LICENSE) with any vendored copy, including header-only redistribution. CMake installs it under `share/licenses/agent_buddy/LICENSE` by default. Vendoring does not add tests, example binaries or install rules to the parent build by default.

```cpp
#include <agent_buddy/client.hpp>
using namespace agent_buddy;

void report_example() {
  auto buddy = BuddyClient::try_connect();
  const std::string session = "reader-42"; // unique per in-flight operation
  buddy.session_start(session, BuddyRole::Code, "Count text lines");
  buddy.emit_orav(session, OravPhase::Act);
  buddy.emit_status(session, BuddyStatus::Busy, "Reading files", 0.5);
  // Finish the real operation before reporting Done. Report Failed on errors.
  buddy.emit_status(session, BuddyStatus::Done, "Count complete", 1.0);
  buddy.session_end(session);
}
```

Use short UTF-8 display labels, never raw commands, private paths or input contents. Progress is optional; when supplied it must be finite in `[0,1]`. Pass `std::nullopt` for optional detail or progress. For events without a typed helper, `emit_raw_event` accepts a trusted, caller-serialized compact v2 event object (not a command envelope). It rejects multiline or oversized frames; it is not a JSON schema validator.

## Attributed interactions and companion expressions

```cpp
auto buddy = BuddyClient::try_connect();
const std::string session = "reader-42";

buddy.emit_interaction(session, R"({"kind":"click","button":"left"})",
                       InteractionPhase::Begin, R"({"label":"Run"})");
buddy.focus(session, R"({"app":"editor"})");
buddy.spotlight(true, 0x1A2B, "[6699]");

// One-shot gesture and/or speech bubble. Presentation only.
buddy.express(session, BuddyGesture::Cheer, "Review complete");
buddy.say(session, "No blocking issues.");
```

`express` / `say` never change the reduced status, never report task success, and never grant input authority. Gestures: `Wave`, `Nod`, `Shake`, `Jump`, `Spin`, `Bow`, `Cheer`, `Think`, `Love`, `Shrug`, `Sleep`, `Wake`, `Attention`. `emit_interaction` and `focus` take caller-serialized compact JSON objects for the interaction kind and target.

**Connect and writes are synchronous.** Use one client per worker or serialize access; keep transport off your host's UI thread. `true` means the whole frame was written locally, not acknowledged or rendered. Connection failure, disable, invalid typed input or a broken stream returns `false`; no auto-spawn, retries, or change to the tool's own result. `BuddyClient::noop()` never connects.

## Endpoints & compatibility

| Platform | Default native IPC endpoint |
| --- | --- |
| Windows | `\\.\pipe\agent-buddy-v1` (stable pipe name, **v2** wire) |
| macOS / Linux | `~/.dcc-mcp/buddy.sock` |

`BuddyClient::try_connect(path)` chooses an explicit local endpoint. Without an argument, precedence is nonblank `AGENT_BUDDY_ENDPOINT`, then `DCC_BUDDY_ENDPOINT`, then the platform default. Disable uses the same canonical-first rule (`AGENT_BUDDY_DISABLE`, `DCC_BUDDY_DISABLE`); `1`, `true`, `yes` or `on` are true, ignoring case. A canonical `0` overrides a legacy `1`. The daemon does **not** receive SDK events over TCP.

On Unix, `~/` expands against `HOME`, `USERPROFILE`, or `XDG_RUNTIME_DIR`, in order. With none set the default resolves under the OS temporary directory as `dcc-mcp/buddy.sock`. Overlong socket paths (>103 UTF-8 bytes after expansion) use `agent-buddy-<16 lowercase hex FNV-1a digest>.sock` under that directory, or `/tmp` if necessary.

Version 0.3.0 uses **protocol v2**, not the retired v1 wire format. Replace old phase/mood/action/progress/cursor/lidar APIs with session/status/ORAV or a v2 interaction event. Start the upgraded daemon before migrating producers.

## Build and run the line counter

From the repository root:

```sh
cmake -S cpp -B cpp/build -DBUILD_TESTING=OFF
cmake --build cpp/build --config Release
cargo run -p agent-buddy-daemon --bin agent-buddy-daemon -- daemon --headless
```

In a second terminal, run `./cpp/build/agent_buddy_example cpp/README.md` on a single-config Unix build or `.\cpp\build\Release\agent_buddy_example.exe cpp/README.md` on Windows. The [example](examples/basic.cpp) reports a unique session, an ORAV phase and file progress. It prints the same line count and returns the same errors without a daemon or with `AGENT_BUDDY_DISABLE=1`.

## Verify

Python 3.8+ (stdlib only) is required **only for tests**. To include the optional integration test, build the daemon first and pass its absolute executable path:

```sh
cargo build -p agent-buddy-daemon --bin agent-buddy-daemon
cmake -S cpp -B cpp/build -DBUILD_TESTING=ON -DAGENT_BUDDY_TEST_DAEMON=/absolute/path/to/agent-buddy-daemon
cmake --build cpp/build --config Release
ctest --test-dir cpp/build -C Release --output-on-failure
```

The wire test checks the emitted frames on an isolated native pipe/socket and verifies disconnect handling after the peer closes. The daemon test uses another private endpoint and home directory, runs the real line counter on success and partial failure, and checks the daemon's snapshot via native `query`. No desktop or fixed network port is required.

## Optional tool attribution

Use `client.emit_tool_status("job", BuddyStatus::Busy, BuddyToolKind::Mcp)` or `BuddyToolKind::Cua` only for a confirmed active invocation. The source SDK attaches `tool_kind` to the v2 envelope for busy or search. Ordinary tools send a plain status and keep the executing portrait. Use distinct session IDs for concurrent calls, renew active markers before 12 seconds and report a result or end on exit. Existing readers ignore the extra field. See the [DCC Buddy integration contract](../docs/PERSONAL-ASSISTANTS.md#typed-dispatch-bridge).
