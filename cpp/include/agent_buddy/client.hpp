#pragma once

// Zero-dependency header-only C++17 IPC client SDK for agent-buddy.
//
// Designed for native C++ plugins (Unreal Engine, Maya C++ API, Houdini HDK,
// Qt/C++ studio tools, game engines, and desktop apps). Supports:
//   - Cross-platform TCP loopback: "tcp://127.0.0.1:9876" (Windows / macOS / Linux)
//   - Windows Named Pipes: "\\\\.\\pipe\\agent-buddy-v1"
//   - macOS / Linux Unix Domain Sockets: "~/.agent-buddy/buddy.sock"
//
// Connect and writes are synchronous. Use one client per worker (or serialize
// calls externally); disabled/disconnected clients do not attempt event I/O.
// The bundled v1 daemon has no Windows pipe listener: use loopback TCP there.

#include <algorithm>
#include <atomic>
#include <cerrno>
#include <cmath>
#include <cstdio>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <locale>
#include <optional>
#include <sstream>
#include <string>
#include <utility>

#ifdef _WIN32
  #ifndef WIN32_LEAN_AND_MEAN
    #define WIN32_LEAN_AND_MEAN
  #endif
  #include <winsock2.h>
  #include <ws2tcpip.h>
  #include <windows.h>
#else
  #include <arpa/inet.h>
  #include <netdb.h>
  #include <sys/socket.h>
  #include <sys/un.h>
  #include <unistd.h>
#endif

namespace agent_buddy {

constexpr uint32_t kProtocolVersion = 1;
constexpr const char* kEnvEndpoint = "AGENT_BUDDY_ENDPOINT";
constexpr const char* kEnvDisable = "AGENT_BUDDY_DISABLE";

#ifdef _WIN32
constexpr const char* kDefaultEndpoint = R"(\\.\pipe\agent-buddy-v1)";
#else
constexpr const char* kDefaultEndpoint = "~/.agent-buddy/buddy.sock";
#endif

enum class BuddyPhase { Standby, Observe, Reflect, Act, Verify };
enum class BuddyMood { Idle, Curious, Focused, Success, Warning, Error };

inline const char* to_string(BuddyPhase phase) {
  switch (phase) {
    case BuddyPhase::Standby: return "standby";
    case BuddyPhase::Observe: return "observe";
    case BuddyPhase::Reflect: return "reflect";
    case BuddyPhase::Act: return "act";
    case BuddyPhase::Verify: return "verify";
  }
  return "standby";
}

inline const char* to_string(BuddyMood mood) {
  switch (mood) {
    case BuddyMood::Idle: return "idle";
    case BuddyMood::Curious: return "curious";
    case BuddyMood::Focused: return "focused";
    case BuddyMood::Success: return "success";
    case BuddyMood::Warning: return "warning";
    case BuddyMood::Error: return "error";
  }
  return "idle";
}

enum class ActionSource { Cli, Cua, Mcp };
enum class ActionKind { Command, Click, Scroll, TabSwitch, ToolCall, Keyframe, Verify };
enum class ProgressStatus { Running, Succeeded, Failed, Cancelled };

// A marker relative to a known target surface, distinct from a legacy cursor in pixels.
struct NormalizedPoint { double x, y; };

struct ScreenPoint {
  double x = 0.0;
  double y = 0.0;
};

struct PhaseOptions {
  std::optional<BuddyMood> mood;
  std::optional<std::string> agent_id;
  std::optional<std::string> app_type;
  std::optional<uint64_t> window_id;
  std::optional<std::string> tool_name;
  std::optional<std::string> summary;
};

struct YieldOverlayAck {
  uint64_t token = 0;
  bool yielded = true;
  uint64_t elapsed_ms = 0;
};

namespace detail {

inline const char* wire_name(ActionSource value) {
  switch (value) {
    case ActionSource::Cli: return "cli";
    case ActionSource::Cua: return "cua";
    case ActionSource::Mcp: return "mcp";
  }
  return nullptr;
}

inline const char* wire_name(ActionKind value) {
  switch (value) {
    case ActionKind::Command: return "command";
    case ActionKind::Click: return "click";
    case ActionKind::Scroll: return "scroll";
    case ActionKind::TabSwitch: return "tab_switch";
    case ActionKind::ToolCall: return "tool_call";
    case ActionKind::Keyframe: return "keyframe";
    case ActionKind::Verify: return "verify";
  }
  return nullptr;
}

inline const char* wire_name(ProgressStatus value) {
  switch (value) {
    case ProgressStatus::Running: return "running";
    case ProgressStatus::Succeeded: return "succeeded";
    case ProgressStatus::Failed: return "failed";
    case ProgressStatus::Cancelled: return "cancelled";
  }
  return nullptr;
}

// Use wire-format punctuation and preserve normalized coordinates on round trip,
// even when the host application installed a non-English global locale.
inline std::ostringstream json_stream() {
  std::ostringstream out;
  out.imbue(std::locale::classic());
  out.precision(std::numeric_limits<double>::max_digits10);
  return out;
}

// Validate UTF-8 and, for identifiers, reject strings made solely of Unicode
// White_Space (matching Rust str::trim). Limits count bytes, not characters.
inline bool activity_text(const std::string& s, size_t limit, bool id = false) {
  if (s.size() > limit) return false;
  bool nonblank = false;
  for (size_t i = 0; i < s.size();) {
    const auto lead = static_cast<unsigned char>(s[i++]);
    uint32_t cp = lead;
    unsigned cont = 0;
    if (lead >= 0x80) {
      if (lead >= 0xC2 && lead <= 0xDF) { cp &= 0x1F; cont = 1; }
      else if (lead >= 0xE0 && lead <= 0xEF) { cp &= 0x0F; cont = 2; }
      else if (lead >= 0xF0 && lead <= 0xF4) { cp &= 0x07; cont = 3; }
      else return false;
      if (s.size() - i < cont) return false;
      for (unsigned j = 0; j < cont; ++j) {
        auto byte = static_cast<unsigned char>(s[i++]);
        if ((byte & 0xC0) != 0x80) return false;
        cp = (cp << 6) | (byte & 0x3F);
      }
      if ((cont == 2 && cp < 0x800) || (cont == 3 && cp < 0x10000) ||
          (cp >= 0xD800 && cp <= 0xDFFF) || cp > 0x10FFFF) return false;
    }
    const bool space = (cp >= 9 && cp <= 13) || cp == 0x20 || cp == 0x85 ||
        cp == 0xA0 || cp == 0x1680 || (cp >= 0x2000 && cp <= 0x200A) ||
        cp == 0x2028 || cp == 0x2029 || cp == 0x202F || cp == 0x205F || cp == 0x3000;
    nonblank |= !space;
  }
  return !id || nonblank;
}

#if !defined(_WIN32)
inline bool configure_socket(int fd) {
#if defined(SO_NOSIGPIPE)
  int on = 1; // macOS: suppress SIGPIPE for this socket, not the whole host.
  return ::setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &on, sizeof(on)) == 0;
#else
  (void)fd; // Linux uses MSG_NOSIGNAL on send().
  return true;
#endif
}
#endif

inline std::string json_escape(const std::string& input) {
  std::string out;
  out.reserve(input.size() + 8);
  for (unsigned char c : input) {
    switch (c) {
      case '"': out += "\\\""; break;
      case '\\': out += "\\\\"; break;
      case '\b': out += "\\b"; break;
      case '\f': out += "\\f"; break;
      case '\n': out += "\\n"; break;
      case '\r': out += "\\r"; break;
      case '\t': out += "\\t"; break;
      default:
        if (c < 0x20) {
          char buf[8];
          std::snprintf(buf, sizeof(buf), "\\u%04x", static_cast<unsigned>(c));
          out += buf;
        } else {
          out.push_back(static_cast<char>(c));
        }
    }
  }
  return out;
}

inline bool is_disabled_by_env() {
  const char* v = std::getenv(kEnvDisable);
  if (!v) return false;
  std::string s(v);
  return s == "1" || s == "true" || s == "TRUE" || s == "yes" || s == "YES";
}

inline std::string expand_tilde(const std::string& path) {
  if (path.rfind("~/", 0) == 0) {
    const char* home = std::getenv("HOME");
    if (!home) home = std::getenv("USERPROFILE");
    if (home && *home) {
      std::string h(home);
      while (!h.empty() && (h.back() == '/' || h.back() == '\\')) h.pop_back();
      return h + "/" + path.substr(2);
    }
  }
  return path;
}

inline std::string resolve_endpoint() {
  const char* v = std::getenv(kEnvEndpoint);
  if (v && *v) return expand_tilde(v);
  return expand_tilde(kDefaultEndpoint);
}

}  // namespace detail

class BuddyClient {
 public:
  BuddyClient() = default;

  ~BuddyClient() { close(); }

  BuddyClient(const BuddyClient&) = delete;
  BuddyClient& operator=(const BuddyClient&) = delete;

  BuddyClient(BuddyClient&& other) noexcept
      : endpoint_(std::move(other.endpoint_)),
        connected_(other.connected_.load()) {
#ifdef _WIN32
    wsa_started_ = std::exchange(other.wsa_started_, false);
    sock_ = other.sock_;
    pipe_ = other.pipe_;
    other.sock_ = INVALID_SOCKET;
    other.pipe_ = INVALID_HANDLE_VALUE;
#else
    fd_ = other.fd_;
    other.fd_ = -1;
#endif
    other.connected_.store(false);
  }

  static BuddyClient noop() { return BuddyClient(); }

  static BuddyClient try_connect(const std::string& endpoint = "") {
    if (detail::is_disabled_by_env()) return noop();
    std::string target = endpoint.empty() ? detail::resolve_endpoint()
                                          : detail::expand_tilde(endpoint);
    BuddyClient client;
    if (client.connect_endpoint(target)) {
      client.endpoint_ = target;
      client.connected_.store(true);
    } else {
      client.close();
    }
    return client;
  }

  bool is_connected() const { return connected_.load(std::memory_order_relaxed); }
  const std::string& endpoint() const { return endpoint_; }

  bool emit_raw_event(const std::string& event_json) {
    if (!is_connected()) return false;
    auto oss = detail::json_stream();
    oss << R"({"cmd":"emit","protocol_version":)" << kProtocolVersion
        << R"(,"event":)" << event_json << "}\n";
    return write_all(oss.str());
  }

  bool emit_phase(BuddyPhase phase, const PhaseOptions& opts = {}) {
    if (!is_connected()) return false;
    auto oss = detail::json_stream();
    oss << R"({"type":"phase","phase":")" << to_string(phase) << '"';
    if (opts.mood) oss << R"(,"mood":")" << to_string(*opts.mood) << '"';
    if (opts.agent_id) oss << R"(,"agent_id":")" << detail::json_escape(*opts.agent_id) << '"';
    if (opts.app_type) oss << R"(,"app_type":")" << detail::json_escape(*opts.app_type) << '"';
    if (opts.window_id) oss << R"(,"window_id":)" << *opts.window_id;
    if (opts.tool_name) oss << R"(,"tool_name":")" << detail::json_escape(*opts.tool_name) << '"';
    if (opts.summary) oss << R"(,"summary":")" << detail::json_escape(*opts.summary) << '"';
    oss << '}';
    return emit_raw_event(oss.str());
  }

  bool emit_action(const std::string& agent_id, ActionSource source, ActionKind kind,
                   const std::optional<std::string>& label = std::nullopt,
                   std::optional<NormalizedPoint> target = std::nullopt) {
    if (!is_connected()) return false;
    auto source_name = detail::wire_name(source);
    auto kind_name = detail::wire_name(kind);
    if (!source_name || !kind_name || !detail::activity_text(agent_id, 128, true) ||
        (label && !detail::activity_text(*label, 256))) return false;
    if (target && !(0 <= target->x && target->x <= 1 && 0 <= target->y && target->y <= 1))
      return false;
    auto oss = detail::json_stream();
    oss << R"({"type":"action","agent_id":")" << detail::json_escape(agent_id)
        << R"(","source":")" << source_name << R"(","kind":")" << kind_name << '"';
    if (label) oss << R"(,"label":")" << detail::json_escape(*label) << '"';
    if (target) oss << R"(,"target":{"x":)" << target->x << R"(,"y":)" << target->y << '}';
    oss << '}';
    return emit_raw_event(oss.str());
  }

  bool emit_progress(const std::string& agent_id, const std::string& task_id, uint64_t completed,
                     std::optional<uint64_t> total = std::nullopt,
                     ProgressStatus status = ProgressStatus::Running,
                     const std::optional<std::string>& unit = std::nullopt) {
    if (!is_connected()) return false;
    auto status_name = detail::wire_name(status);
    if (!status_name || !detail::activity_text(agent_id, 128, true) ||
        !detail::activity_text(task_id, 128, true) || (unit && !detail::activity_text(*unit, 64)))
      return false;
    if (total && (completed > *total || (status == ProgressStatus::Succeeded && completed != *total)))
      return false;
    auto oss = detail::json_stream();
    oss << R"({"type":"progress","agent_id":")" << detail::json_escape(agent_id)
        << R"(","task_id":")" << detail::json_escape(task_id) << R"(","completed":)" << completed
        << R"(,"status":")" << status_name << '"';
    if (total) oss << R"(,"total":)" << *total;
    if (unit) oss << R"(,"unit":")" << detail::json_escape(*unit) << '"';
    oss << '}';
    return emit_raw_event(oss.str());
  }

  bool emit_cursor_move(const std::string& agent_id, ScreenPoint target,
                        std::optional<ScreenPoint> param_origin = std::nullopt,
                        std::optional<std::string> label = std::nullopt) {
    if (!is_connected()) return false;
    if (!std::isfinite(target.x) || !std::isfinite(target.y) ||
        (param_origin && (!std::isfinite(param_origin->x) || !std::isfinite(param_origin->y)))) return false;
    auto oss = detail::json_stream();
    oss << R"({"type":"cursor_move","agent_id":")" << detail::json_escape(agent_id)
        << R"(","target":{"x":)" << target.x << R"(,"y":)" << target.y << '}';
    if (param_origin) {
      oss << R"(,"param_origin":{"x":)" << param_origin->x
          << R"(,"y":)" << param_origin->y << '}';
    }
    if (label) oss << R"(,"label":")" << detail::json_escape(*label) << '"';
    oss << '}';
    return emit_raw_event(oss.str());
  }

  bool emit_lidar_scan(std::optional<uint64_t> window_id = std::nullopt,
                       std::optional<std::string> agent_id = std::nullopt,
                       std::optional<std::string> label = std::nullopt) {
    if (!is_connected()) return false;
    auto oss = detail::json_stream();
    oss << R"({"type":"lidar_scan")";
    if (window_id) oss << R"(,"window_id":)" << *window_id;
    if (agent_id) oss << R"(,"agent_id":")" << detail::json_escape(*agent_id) << '"';
    if (label) oss << R"(,"label":")" << detail::json_escape(*label) << '"';
    oss << '}';
    return emit_raw_event(oss.str());
  }

  bool restore_overlay(uint64_t token) {
    if (!is_connected()) return false;
    auto oss = detail::json_stream();
    oss << R"({"cmd":"restore_overlay","protocol_version":)" << kProtocolVersion
        << R"(,"token":)" << token << "}\n";
    return write_all(oss.str());
  }

  void close() {
    connected_.store(false);
#ifdef _WIN32
    if (sock_ != INVALID_SOCKET) {
      ::closesocket(sock_);
      sock_ = INVALID_SOCKET;
    }
    if (pipe_ != INVALID_HANDLE_VALUE) {
      ::CloseHandle(pipe_);
      pipe_ = INVALID_HANDLE_VALUE;
    }
    if (wsa_started_) {
      ::WSACleanup();
      wsa_started_ = false;
    }
#else
    if (fd_ >= 0) {
      ::close(fd_);
      fd_ = -1;
    }
#endif
  }

 private:
  bool connect_endpoint(const std::string& target) {
    if (target.rfind("tcp://", 0) == 0 || target.rfind("TCP://", 0) == 0) {
      std::string rest = target.substr(6);
      auto colon = rest.rfind(':');
      if (colon == std::string::npos) return false;
      std::string host = rest.substr(0, colon);
      if (host.size() >= 2 && host.front() == '[' && host.back() == ']')
        host = host.substr(1, host.size() - 2);
      std::string port = rest.substr(colon + 1);
      return connect_tcp(host, port);
    }
#ifdef _WIN32
    if (target.rfind(R"(\\.\pipe\)", 0) != 0 && target.rfind("//./pipe/", 0) != 0) return false;
    HANDLE h = ::CreateFileA(target.c_str(), GENERIC_READ | GENERIC_WRITE, 0,
                             nullptr, OPEN_EXISTING, 0, nullptr);
    if (h == INVALID_HANDLE_VALUE) return false;
    pipe_ = h;
    return true;
#else
    int fd = ::socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) return false;
    sockaddr_un addr{};
    addr.sun_family = AF_UNIX;
    if (!detail::configure_socket(fd) || target.empty() || target.size() >= sizeof(addr.sun_path)) {
      ::close(fd);
      return false;
    }
    std::strncpy(addr.sun_path, target.c_str(), sizeof(addr.sun_path) - 1);
    if (::connect(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) != 0) {
      ::close(fd);
      return false;
    }
    fd_ = fd;
    return true;
#endif
  }

  bool connect_tcp(const std::string& host, const std::string& port) {
#ifdef _WIN32
    WSADATA wsa{};
    if (::WSAStartup(MAKEWORD(2, 2), &wsa) != 0) return false;
    wsa_started_ = true;
#endif
    addrinfo hints{};
    hints.ai_family = AF_UNSPEC;
    hints.ai_socktype = SOCK_STREAM;
    addrinfo* res = nullptr;
    if (::getaddrinfo(host.c_str(), port.c_str(), &hints, &res) != 0 || !res) {
      return false;
    }
    bool ok = false;
    for (addrinfo* p = res; p != nullptr; p = p->ai_next) {
#ifdef _WIN32
      SOCKET s = ::socket(p->ai_family, p->ai_socktype, p->ai_protocol);
      if (s == INVALID_SOCKET) continue;
      if (::connect(s, p->ai_addr, static_cast<int>(p->ai_addrlen)) == 0) {
        sock_ = s;
        ok = true;
        break;
      }
      ::closesocket(s);
#else
      int fd = ::socket(p->ai_family, p->ai_socktype, p->ai_protocol);
      if (fd < 0) continue;
      if (detail::configure_socket(fd) && ::connect(fd, p->ai_addr, p->ai_addrlen) == 0) {
        fd_ = fd;
        ok = true;
        break;
      }
      ::close(fd);
#endif
    }
    ::freeaddrinfo(res);
    return ok;
  }

  bool write_all(const std::string& data) {
#ifdef _WIN32
    size_t offset = 0;
    while (offset < data.size()) {
      const auto remaining = (std::min)(data.size() - offset,
          static_cast<size_t>((std::numeric_limits<int>::max)()));
      const char* ptr = data.data() + offset;
      if (sock_ != INVALID_SOCKET) {
        int n = ::send(sock_, ptr, static_cast<int>(remaining), 0);
        if (n == SOCKET_ERROR && ::WSAGetLastError() == WSAEINTR) continue;
        if (n <= 0) break;
        offset += static_cast<size_t>(n);
      } else {
        DWORD n = 0;
        if (!::WriteFile(pipe_, ptr, static_cast<DWORD>(remaining), &n, nullptr) || n == 0) break;
        offset += n;
      }
    }
#else
    size_t offset = 0;
    while (offset < data.size()) {
#ifdef MSG_NOSIGNAL
      constexpr int flags = MSG_NOSIGNAL;
#else
      constexpr int flags = 0; // macOS uses SO_NOSIGPIPE at connect time.
#endif
      const auto n = ::send(fd_, data.data() + offset, data.size() - offset, flags);
      if (n < 0 && errno == EINTR) continue;
      if (n <= 0) break;
      offset += static_cast<size_t>(n);
    }
#endif
    if (offset == data.size()) return true;
    close(); // A partial frame cannot be resumed on a new connection.
    return false;
  }

  std::string endpoint_;
  std::atomic<bool> connected_{false};
#ifdef _WIN32
  bool wsa_started_ = false;
  SOCKET sock_ = INVALID_SOCKET;
  HANDLE pipe_ = INVALID_HANDLE_VALUE;
#else
  int fd_ = -1;
#endif
};

}  // namespace agent_buddy
