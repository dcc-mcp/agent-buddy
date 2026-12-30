#pragma once

// DCC Buddy v2: synchronous, header-only native IPC for C++17 hosts.
// Keep connect/write on a worker; never use transport success as the tool result.
#include <atomic>
#include <cerrno>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iomanip>
#include <limits>
#include <locale>
#include <optional>
#include <sstream>
#include <string>
#include <utility>

#ifdef _WIN32
#  ifndef WIN32_LEAN_AND_MEAN
#    define WIN32_LEAN_AND_MEAN
#  endif
#  include <windows.h>
#else
#  include <sys/socket.h>
#  include <sys/un.h>
#  include <unistd.h>
#endif

namespace agent_buddy {

inline constexpr uint32_t kProtocolVersion = 2;
inline constexpr size_t kMaxFrameBytes = 262144;
inline constexpr const char* kEnvEndpoint = "AGENT_BUDDY_ENDPOINT";
inline constexpr const char* kEnvDisable = "AGENT_BUDDY_DISABLE";
#ifdef _WIN32
inline constexpr const char* kDefaultEndpoint = R"(\\.\pipe\agent-buddy-v1)";
#else
inline constexpr const char* kDefaultEndpoint = "~/.dcc-mcp/buddy.sock";
#endif

enum class BuddyRole { Lead, Model, Rig, Skin, Anim, Param, Lookdev, Code };
enum class BuddyStatus { Idle, Capture, Search, Busy, Waiting, Connecting, Done, Failed };
enum class BuddyToolKind { Mcp, Cua };
enum class OravPhase { Observe, Reflect, Act, Verify };
enum class InteractionPhase { Begin, Update, End, Cancel };
enum class BuddyGesture {
  Wave, Nod, Shake, Jump, Spin, Bow, Cheer, Think, Love, Shrug, Sleep, Wake, Attention,
  Run, Dash, Brake, Search, Code, Click, Delete, Clean, Tweak, Keyframe, Build, Read, Oops, Stretch, Yawn,
  Takeover, Queue, Capture, Verify, Pause, Resume
};
struct ScreenPoint { double x = 0.0, y = 0.0; };
struct YieldOverlayAck { uint64_t token = 0; bool yielded = true; uint64_t elapsed_ms = 0; };

namespace detail {
template <typename E, size_t N>
constexpr const char* wire_name(E value, const char* const (&names)[N]) {
  const auto i = static_cast<size_t>(value);
  return i < N ? names[i] : nullptr;
}
} // namespace detail

inline const char* to_string(BuddyRole value) {
  constexpr const char* names[] = {"lead", "model", "rig", "skin", "anim", "param", "lookdev", "code"};
  return detail::wire_name(value, names);
}
inline const char* to_string(BuddyStatus value) {
  constexpr const char* names[] = {"idle", "capture", "search", "busy", "waiting", "connecting", "done", "failed"};
  return detail::wire_name(value, names);
}
inline const char* to_string(OravPhase value) {
  constexpr const char* names[] = {"observe", "reflect", "act", "verify"};
  return detail::wire_name(value, names);
}
inline const char* to_string(InteractionPhase value) {
  constexpr const char* names[] = {"begin", "update", "end", "cancel"};
  return detail::wire_name(value, names);
}
inline const char* to_string(BuddyGesture value) {
  constexpr const char* names[] = {"wave", "nod",   "shake", "jump",     "spin",  "bow",  "cheer",
                                   "think", "love",  "shrug", "sleep",    "wake",  "attention",
                                   "run", "dash", "brake", "search", "code", "click", "delete", "clean", "tweak", "keyframe", "build", "read", "oops", "stretch", "yawn",
                                   "takeover", "queue", "capture", "verify", "pause", "resume"};
  return detail::wire_name(value, names);
}

namespace detail {
// Use wire-format punctuation and preserve normalized coordinates on round trip,
// even when the host application installed a non-English global locale.
inline std::ostringstream json_stream() {
  std::ostringstream out;
  out.imbue(std::locale::classic());
  out.precision(std::numeric_limits<double>::max_digits10);
  return out;
}

// Decode one UTF-8 scalar; reject truncation, overlong encodings and surrogates.
inline bool next_scalar(const std::string& s, size_t& i, uint32_t& cp) {
  const auto lead = static_cast<unsigned char>(s[i++]);
  cp = lead;
  if (lead < 0x80) return true;
  unsigned cont;
  if (lead >= 0xC2 && lead <= 0xDF) { cp &= 0x1F; cont = 1; }
  else if (lead >= 0xE0 && lead <= 0xEF) { cp &= 0x0F; cont = 2; }
  else if (lead >= 0xF0 && lead <= 0xF4) { cp &= 0x07; cont = 3; }
  else return false;
  if (s.size() - i < cont) return false;
  for (unsigned j = 0; j < cont; ++j) {
    const auto byte = static_cast<unsigned char>(s[i++]);
    if ((byte & 0xC0) != 0x80) return false;
    cp = (cp << 6) | (byte & 0x3F);
  }
  return (cont != 2 || cp >= 0x800) && (cont != 3 || cp >= 0x10000) &&
         !(cp >= 0xD800 && cp <= 0xDFFF) && cp <= 0x10FFFF;
}
inline bool whitespace(uint32_t cp) {
  return (cp >= 9 && cp <= 13) || cp == 0x20 || cp == 0x85 || cp == 0xA0 ||
      cp == 0x1680 || (cp >= 0x2000 && cp <= 0x200A) || cp == 0x2028 || cp == 0x2029 ||
      cp == 0x202F || cp == 0x205F || cp == 0x3000;
}
inline bool activity_text(const std::string& s, size_t limit, bool id = false) {
  if (s.size() > limit) return false;
  bool nonblank = false;
  for (size_t i = 0; i < s.size();) {
    uint32_t cp;
    if (!next_scalar(s, i, cp)) return false;
    nonblank |= !whitespace(cp);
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


inline std::string trim(const std::string& text) {
  // Match std::env::var(...).ok() and str::trim() in the Rust resolver.
  size_t first = std::string::npos, last = 0;
  for (size_t i = 0; i < text.size();) {
    const size_t pos = i;
    uint32_t cp;
    if (!next_scalar(text, i, cp)) return {};
    if (!whitespace(cp)) {
      if (first == std::string::npos) first = pos;
      last = i;
    }
  }
  return first == std::string::npos ? "" : text.substr(first, last - first);
}
inline std::string without_trailing_slash(std::string s) {
  s.erase(s.find_last_not_of("/\\") + 1);
  return s;
}
#ifdef _WIN32
inline std::string utf8(const std::wstring& wide) {
  if (wide.empty()) return {};
  const int n = ::WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, wide.data(),
      static_cast<int>(wide.size()), nullptr, 0, nullptr, nullptr);
  std::string s(n, '\0');
  if (n) ::WideCharToMultiByte(CP_UTF8, WC_ERR_INVALID_CHARS, wide.data(),
      static_cast<int>(wide.size()), s.data(), n, nullptr, nullptr);
  return s;
}
#endif
inline std::string env(const char* name) {
#ifdef _WIN32
  // The process environment on Windows is UTF-16; getenv uses the host codepage.
  std::wstring key(name, name + std::strlen(name));
  const DWORD size = ::GetEnvironmentVariableW(key.c_str(), nullptr, 0);
  if (!size) return {};
  std::wstring buf(size, L'\0');
  const DWORD read = ::GetEnvironmentVariableW(key.c_str(), buf.data(), size);
  if (!read || read >= size) return {};
  buf.resize(read);
  return trim(utf8(buf));
#else
  const char* v = std::getenv(name);
  return v ? trim(v) : "";
#endif
}
inline std::string setting(const char* canonical, const char* legacy) {
  const auto value = env(canonical);
  return value.empty() ? env(legacy) : value;
}
inline bool is_disabled_by_env() {
  auto v = setting(kEnvDisable, "DCC_BUDDY_DISABLE");
  for (auto& c : v) if (c >= 'A' && c <= 'Z') c = static_cast<char>(c + ('a' - 'A'));
  return v == "1" || v == "true" || v == "yes" || v == "on";
}
inline std::string temp_dir() {
#ifdef _WIN32
  wchar_t buf[MAX_PATH + 1];
  const DWORD n = ::GetTempPathW(MAX_PATH + 1, buf);
  return n && n <= MAX_PATH ? without_trailing_slash(utf8(std::wstring(buf, n))) : ".";
#else
  if (const char* dir = std::getenv("TMPDIR")) return without_trailing_slash(dir);
#  if defined(_CS_DARWIN_USER_TEMP_DIR)
  const auto n = ::confstr(_CS_DARWIN_USER_TEMP_DIR, nullptr, 0);
  if (n) {
    std::string dir(n, '\0');
    if (::confstr(_CS_DARWIN_USER_TEMP_DIR, dir.data(), n) == n) {
      dir.pop_back();
      return without_trailing_slash(dir);
    }
  }
#  endif
  return "/tmp";
#endif
}
inline std::string expand_tilde(std::string path) {
  if (path.compare(0, 2, "~/") == 0) {
    std::string base;
    for (const auto* key : {"HOME", "USERPROFILE", "XDG_RUNTIME_DIR"}) {
      base = without_trailing_slash(env(key));
      if (!base.empty()) break;
    }
    auto rest = path.substr(2);
    if (base.empty()) {
      base = temp_dir();
      rest.erase(0, rest.find_first_not_of('.'));
    }
    path = base + "/" + rest;
  }
#ifndef _WIN32
  if (path.size() > 103 && path.compare(0, 9, R"(\\.\pipe\)") != 0) {
    uint64_t digest = 0xcbf29ce484222325ULL;
    for (unsigned char c : path) digest = (digest ^ c) * 0x100000001b3ULL;
    auto file = json_stream();
    file << "/agent-buddy-" << std::hex << std::setfill('0') << std::setw(16) << digest << ".sock";
    const auto candidate = temp_dir() + file.str();
    return candidate.size() <= 103 ? candidate : "/tmp" + file.str();
  }
#endif
  return path;
}
inline std::string resolve_endpoint() {
  auto v = setting(kEnvEndpoint, "DCC_BUDDY_ENDPOINT");
  return expand_tilde(v.empty() ? kDefaultEndpoint : v);
}
inline bool valid_text(const std::string& s) { return activity_text(s, kMaxFrameBytes); }
inline bool valid_text(const std::optional<std::string>& s) { return !s || valid_text(*s); }
inline bool valid_session(const std::string& s) { return activity_text(s, kMaxFrameBytes, true); }
inline void opt_field(std::ostream& out, const char* name, const std::optional<std::string>& val) {
  if (val) out << ",\"" << name << "\":\"" << json_escape(*val) << '"';
}
} // namespace detail

class BuddyClient {
 public:
  BuddyClient() = default;
  ~BuddyClient() { close(); }
  BuddyClient(const BuddyClient&) = delete;
  BuddyClient& operator=(const BuddyClient&) = delete;
  BuddyClient(BuddyClient&& other) noexcept
      : endpoint_(std::move(other.endpoint_)), connected_(other.connected_.exchange(false)),
#ifdef _WIN32
        pipe_(std::exchange(other.pipe_, INVALID_HANDLE_VALUE)) {}
#else
        fd_(std::exchange(other.fd_, -1)) {}
#endif

  static BuddyClient noop() { return {}; }
  static BuddyClient try_connect(const std::string& endpoint = "") {
    if (detail::is_disabled_by_env()) return noop();
    BuddyClient client;
    auto target = endpoint.empty() ? detail::resolve_endpoint() : detail::expand_tilde(endpoint);
    if (client.connect_endpoint(target)) {
      client.endpoint_ = std::move(target);
      client.connected_.store(true);
    }
    return client;
  }
  bool is_connected() const { return connected_.load(std::memory_order_relaxed); }
  const std::string& endpoint() const { return endpoint_; }

  bool session_start(const std::string& session, BuddyRole role, const std::string& label,
                     const std::optional<std::string>& parent = {},
                     const std::optional<std::string>& dcc_type = {}) {
    if (!is_connected() || !detail::valid_session(session) || !to_string(role) ||
        !detail::valid_text(label) || !detail::valid_text(parent) || !detail::valid_text(dcc_type)) return false;
    auto out = event_builder("session_start", session);
    out << R"(,"role":")" << to_string(role) << R"(","label":")" << detail::json_escape(label) << '"';
    detail::opt_field(out, "parent", parent);
    detail::opt_field(out, "dcc_type", dcc_type);
    return finish(out);
  }
  bool emit_status(const std::string& session, BuddyStatus status,
                   const std::optional<std::string>& detail_text = {}, std::optional<double> progress = {}) {
    return write_status(session, status, detail_text, progress, {});
  }
  // Attribute only an active dispatch. Ordinary tools continue to use emit_status.
  bool emit_tool_status(const std::string& session, BuddyStatus status, BuddyToolKind kind,
                        const std::optional<std::string>& detail_text = {}, std::optional<double> progress = {}) {
    if ((kind != BuddyToolKind::Mcp && kind != BuddyToolKind::Cua) ||
        (status != BuddyStatus::Busy && status != BuddyStatus::Search)) return false;
    return write_status(session, status, detail_text, progress, kind);
  }
  bool emit_orav(const std::string& session, OravPhase phase, std::optional<bool> ok = {},
                 const std::optional<std::string>& detail_text = {}) {
    if (!is_connected() || !detail::valid_session(session) || !to_string(phase) || !detail::valid_text(detail_text)) return false;
    auto out = event_builder("orav", session);
    out << R"(,"phase":")" << to_string(phase) << '"';
    if (ok) out << R"(,"ok":)" << (*ok ? "true" : "false");
    detail::opt_field(out, "detail", detail_text);
    return finish(out);
  }
  bool session_end(const std::string& session) {
    if (!is_connected() || !detail::valid_session(session)) return false;
    auto out = event_builder("session_end", session);
    return finish(out);
  }

  // One-shot companion gesture and/or speech bubble. Presentation only: it never
  // changes the reduced status and never reports task success.
  bool express(const std::string& session, BuddyGesture gesture = BuddyGesture::Wave,
               const std::optional<std::string>& text = {}, std::optional<uint64_t> ttl_ms = {}) {
    if (!is_connected() || !detail::valid_session(session) || !to_string(gesture) ||
        !detail::valid_text(text)) return false;
    auto out = event_builder("express", session);
    out << R"(,"gesture":")" << to_string(gesture) << '"';
    detail::opt_field(out, "text", text);
    if (ttl_ms) out << R"(,"ttl_ms":)" << *ttl_ms;
    return finish(out);
  }

  // Speech-bubble-only convenience wrapper over `express`.
  bool say(const std::string& session, const std::string& text, std::optional<uint64_t> ttl_ms = {}) {
    if (text.empty()) return false;
    return express(session, BuddyGesture::Wave, text, ttl_ms);
  }

  // Agent-attributed UI interaction. `kind_json` is a caller-serialized compact
  // InteractionKind object, e.g. {"kind":"click","button":"left"}.
  bool emit_interaction(const std::string& session, const std::string& kind_json,
                        InteractionPhase phase = InteractionPhase::Begin,
                        const std::string& target_json = "{}") {
    if (!is_connected() || !detail::valid_session(session) || !to_string(phase) ||
        kind_json.empty() || kind_json.front() != '{' || kind_json.back() != '}' ||
        kind_json.find_first_of("\r\n") != std::string::npos ||
        target_json.empty() || target_json.front() != '{' || target_json.back() != '}' ||
        target_json.find_first_of("\r\n") != std::string::npos ||
        !detail::valid_text(kind_json) || !detail::valid_text(target_json)) return false;
    auto out = event_builder("interaction", session);
    out << R"(,"kind":)" << kind_json << R"(,"target":)" << target_json << R"(,"phase":")"
        << to_string(phase) << '"';
    return finish(out);
  }

  // Declare the window / element an agent is focusing. `target_json` is a compact TargetRef object.
  bool focus(const std::string& session, const std::string& target_json) {
    if (!is_connected() || !detail::valid_session(session) || target_json.empty() ||
        target_json.front() != '{' || target_json.back() != '}' ||
        target_json.find_first_of("\r\n") != std::string::npos ||
        !detail::valid_text(target_json)) return false;
    auto out = event_builder("focus", session);
    out << R"(,"target":)" << target_json;
    return finish(out);
  }

  // Privacy spotlight: keep the focus window clear and blur the listed windows.
  bool spotlight(bool active, std::optional<uint64_t> focus_hwnd = {},
                 const std::optional<std::string>& blur_hwnds_json = {}) {
    if (!is_connected()) return false;
    auto event = detail::json_stream();
    event << R"({"type":"spotlight","active":)" << (active ? "true" : "false");
    if (focus_hwnd) event << R"(,"focus_hwnd":)" << *focus_hwnd;
    if (blur_hwnds_json && !blur_hwnds_json->empty()) event << R"(,"blur_hwnds":)" << *blur_hwnds_json;
    event << '}';
    return write_event(event.str());
  }

  // Escape hatch for a caller-serialized, compact v2 BuddyEvent object. Only the
  // framing and encoding are checked here; schema validation belongs to the serializer.
  bool emit_raw_event(const std::string& event_json) {
    if (!is_connected() || event_json.empty() || event_json.front() != '{' || event_json.back() != '}' ||
        event_json.find_first_of("\r\n") != std::string::npos || !detail::valid_text(event_json)) return false;
    return write_event(event_json);
  }
  bool restore_overlay(uint64_t token) {
    if (!is_connected()) return false;
    auto out = detail::json_stream();
    out << R"({"cmd":"restore_overlay","protocol_version":)" << kProtocolVersion << R"(,"token":)" << token << "}\n";
    return write_all(out.str());
  }
  void close() {
    connected_.store(false);
#ifdef _WIN32
    if (pipe_ != INVALID_HANDLE_VALUE) ::CloseHandle(std::exchange(pipe_, INVALID_HANDLE_VALUE));
#else
    if (fd_ != -1) ::close(std::exchange(fd_, -1));
#endif
  }

 private:
  static std::ostringstream event_builder(const char* type, const std::string& session) {
    auto out = detail::json_stream();
    out << R"({"type":")" << type << R"(","session":")" << detail::json_escape(session) << '"';
    return out;
  }
  bool finish(std::ostringstream& out) { out << '}'; return write_event(out.str()); }
  bool write_status(const std::string& session, BuddyStatus status,
                    const std::optional<std::string>& detail_text, std::optional<double> progress,
                    std::optional<BuddyToolKind> kind) {
    if (!is_connected() || !detail::valid_session(session) || !to_string(status) ||
        !detail::valid_text(detail_text) || (progress && (!std::isfinite(*progress) || *progress < 0 || *progress > 1))) return false;
    auto out = event_builder("status", session);
    out << R"(,"status":")" << to_string(status) << '"';
    detail::opt_field(out, "detail", detail_text);
    if (progress) out << R"(,"progress":)" << *progress;
    out << '}';
    return write_event(out.str(), kind);
  }
  bool write_event(const std::string& event, std::optional<BuddyToolKind> kind = {}) {
    auto out = detail::json_stream();
    out << R"({"cmd":"emit","protocol_version":)" << kProtocolVersion << R"(,"event":)" << event;
    if (kind) out << R"(,"tool_kind":")" << (*kind == BuddyToolKind::Mcp ? "mcp" : "cua") << '"';
    out << "}\n";
    const auto frame = out.str();
    return frame.size() <= kMaxFrameBytes && write_all(frame);
  }
  bool connect_endpoint(const std::string& target) {
    if (target.empty() || target.find('\0') != std::string::npos || target.find("://") != std::string::npos) return false;
#ifdef _WIN32
    if (target.compare(0, 9, R"(\\.\pipe\)") != 0 && target.compare(0, 9, "//./pipe/") != 0) return false;
    if (target.size() > 1024) return false;
    const int n = ::MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, target.data(), static_cast<int>(target.size()), nullptr, 0);
    if (!n) return false;
    std::wstring path(n, L'\0');
    ::MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, target.data(), static_cast<int>(target.size()), path.data(), n);
    pipe_ = ::CreateFileW(path.c_str(), GENERIC_READ | GENERIC_WRITE, 0, nullptr, OPEN_EXISTING, 0, nullptr);
    return pipe_ != INVALID_HANDLE_VALUE;
#else
    sockaddr_un addr{};
    if (target.size() >= sizeof(addr.sun_path)) return false;
    addr.sun_family = AF_UNIX;
    std::memcpy(addr.sun_path, target.c_str(), target.size() + 1);
    const int fd = ::socket(AF_UNIX, SOCK_STREAM, 0);
    if (fd < 0) return false;
    if (!detail::configure_socket(fd) || ::connect(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) != 0) {
      ::close(fd);
      return false;
    }
    fd_ = fd;
    return true;
#endif
  }
  bool write_all(const std::string& data) {
    size_t offset = 0;
    while (offset < data.size()) {
#ifdef _WIN32
      DWORD n = 0; // All frames are bounded to 256 KiB.
      if (!::WriteFile(pipe_, data.data() + offset, static_cast<DWORD>(data.size() - offset), &n, nullptr) || !n) break;
#else
#  ifdef MSG_NOSIGNAL
      constexpr int flags = MSG_NOSIGNAL;
#  else
      constexpr int flags = 0; // SO_NOSIGPIPE on macOS.
#  endif
      const auto n = ::send(fd_, data.data() + offset, data.size() - offset, flags);
      if (n < 0 && errno == EINTR) continue;
      if (n <= 0) break;
#endif
      offset += static_cast<size_t>(n);
    }
    if (offset == data.size()) return true;
    close(); // A partial frame cannot be resumed on a different connection.
    return false;
  }

  std::string endpoint_;
  std::atomic<bool> connected_{false};
#ifdef _WIN32
  HANDLE pipe_ = INVALID_HANDLE_VALUE;
#else
  int fd_ = -1;
#endif
};

} // namespace agent_buddy
