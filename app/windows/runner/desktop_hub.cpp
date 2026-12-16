#include "desktop_hub.h"

#include <flutter/standard_method_codec.h>
#include <shellapi.h>

#include <thread>
#include <vector>

#include "firewall_rules.h"
#include "resource.h"

namespace {

constexpr UINT kTrayMessage = WM_APP + 0x51;
constexpr UINT kFirewallDone = WM_APP + 0x52;
constexpr UINT kTrayId = 1;
constexpr UINT kOpen = 1, kPair = 2, kQuit = 3;

const wchar_t* kRunKey = L"Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const wchar_t* kApprovedKey =
    L"Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run";
const wchar_t* kRunValue = L"Camstead";

std::wstring Wide(const std::string& utf8) {
  if (utf8.empty()) return std::wstring();
  int n = ::MultiByteToWideChar(CP_UTF8, 0, utf8.data(),
                                static_cast<int>(utf8.size()), nullptr, 0);
  std::wstring out(n, L'\0');
  ::MultiByteToWideChar(CP_UTF8, 0, utf8.data(), static_cast<int>(utf8.size()),
                        out.data(), n);
  return out;
}

std::wstring ExePath() {
  wchar_t exe[MAX_PATH];
  DWORD len = ::GetModuleFileNameW(nullptr, exe, MAX_PATH);
  if (len == 0 || len == MAX_PATH) return std::wstring();
  return std::wstring(exe, len);
}

// What the Run key holds for this app: it starts hidden.
std::wstring RunCommand() { return L"\"" + ExePath() + L"\" --hidden"; }

std::string Label(const flutter::EncodableMap& map, const char* key,
                  const char* fallback) {
  auto it = map.find(flutter::EncodableValue(key));
  if (it != map.end()) {
    if (const auto* s = std::get_if<std::string>(&it->second)) return *s;
  }
  return fallback;
}

}  // namespace

bool DesktopHub::launched_hidden = false;

DesktopHub::DesktopHub(flutter::BinaryMessenger* messenger, HWND window)
    : window_(window),
      taskbar_created_(::RegisterWindowMessageW(L"TaskbarCreated")) {
  channel_ = std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
      messenger, "camstead/desktop_hub",
      &flutter::StandardMethodCodec::GetInstance());
  channel_->SetMethodCallHandler(
      [this](const flutter::MethodCall<flutter::EncodableValue>& call,
             Result result) { Handle(call, std::move(result)); });
}

DesktopHub::~DesktopHub() {
  RemoveTray();
  if (channel_) channel_->SetMethodCallHandler(nullptr);
}

void DesktopHub::Handle(const flutter::MethodCall<flutter::EncodableValue>& call,
                        Result result) {
  const std::string& method = call.method_name();
  const flutter::EncodableValue* args = call.arguments();
  auto flag = [args]() {
    if (args == nullptr) return false;
    const auto* b = std::get_if<bool>(args);
    return b != nullptr && *b;
  };
  if (method == "setTray") {
    result->Success(flutter::EncodableValue(SetTray(args)));
  } else if (method == "setOpenAtLogin") {
    result->Success(flutter::EncodableValue(SetOpenAtLogin(flag())));
  } else if (method == "openAtLogin") {
    result->Success(flutter::EncodableValue(OpenAtLogin()));
  } else if (method == "setKeepRunning") {
    keep_running_ = flag();
    result->Success();
  } else if (method == "setKeepAwake") {
    // The PC doesn't sleep while this (the platform thread, which lives as
    // long as the app) holds it; the display still may.
    EXECUTION_STATE was = ::SetThreadExecutionState(
        flag() ? (ES_CONTINUOUS | ES_SYSTEM_REQUIRED) : ES_CONTINUOUS);
    result->Success(flutter::EncodableValue(flag() && was != 0));
  } else if (method == "launchedHidden") {
    result->Success(flutter::EncodableValue(launched_hidden));
  } else if (method == "showWindow") {
    ShowMainWindow();
    result->Success();
  } else if (method == "quit") {
    result->Success();
    quitting_ = true;
    keep_running_ = false;
    RemoveTray();
    ::DestroyWindow(window_);
  } else if (method == "openLoginItems") {
    ::ShellExecuteW(nullptr, L"open", L"ms-settings:startupapps", nullptr,
                    nullptr, SW_SHOWNORMAL);
    result->Success();
  } else if (method == "allowIncoming") {
    int tcp = 8443, udp = 8555;
    if (args != nullptr) {
      if (const auto* map = std::get_if<flutter::EncodableMap>(args)) {
        auto port = [map](const char* key, int fallback) {
          auto it = map->find(flutter::EncodableValue(key));
          if (it == map->end()) return fallback;
          if (const auto* v = std::get_if<int32_t>(&it->second)) return *v;
          return fallback;
        };
        tcp = port("tcp", tcp);
        udp = port("udp", udp);
      }
    }
    AllowIncoming(tcp, udp, std::move(result));
  } else {
    result->NotImplemented();
  }
}

// ---------------------------------------------------------------- the tray

bool DesktopHub::SetTray(const flutter::EncodableValue* labels) {
  const flutter::EncodableMap* map =
      labels == nullptr ? nullptr : std::get_if<flutter::EncodableMap>(labels);
  if (map == nullptr) {
    RemoveTray();
    return false;
  }
  tooltip_ = Wide(Label(*map, "tooltip", "Camstead"));
  open_ = Wide(Label(*map, "open", "Open"));
  pair_ = Wide(Label(*map, "pair", "Pair a phone"));
  quit_ = Wide(Label(*map, "quit", "Quit"));
  return AddTrayIcon();
}

bool DesktopHub::AddTrayIcon() {
  NOTIFYICONDATAW data = {};
  data.cbSize = sizeof(data);
  data.hWnd = window_;
  data.uID = kTrayId;
  data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
  data.uCallbackMessage = kTrayMessage;
  data.hIcon = static_cast<HICON>(::LoadImageW(
      ::GetModuleHandleW(nullptr), MAKEINTRESOURCEW(IDI_APP_ICON), IMAGE_ICON,
      ::GetSystemMetrics(SM_CXSMICON), ::GetSystemMetrics(SM_CYSMICON), 0));
  wcsncpy_s(data.szTip, tooltip_.c_str(), _TRUNCATE);
  BOOL ok = ::Shell_NotifyIconW(tray_shown_ ? NIM_MODIFY : NIM_ADD, &data);
  if (!ok && tray_shown_) ok = ::Shell_NotifyIconW(NIM_ADD, &data);
  tray_shown_ = ok == TRUE;
  return tray_shown_;
}

void DesktopHub::RemoveTray() {
  if (!tray_shown_) return;
  NOTIFYICONDATAW data = {};
  data.cbSize = sizeof(data);
  data.hWnd = window_;
  data.uID = kTrayId;
  ::Shell_NotifyIconW(NIM_DELETE, &data);
  tray_shown_ = false;
}

void DesktopHub::ShowTrayMenu() {
  HMENU menu = ::CreatePopupMenu();
  if (menu == nullptr) return;
  ::AppendMenuW(menu, MF_STRING, kOpen, open_.c_str());
  ::AppendMenuW(menu, MF_STRING, kPair, pair_.c_str());
  ::AppendMenuW(menu, MF_SEPARATOR, 0, nullptr);
  ::AppendMenuW(menu, MF_STRING, kQuit, quit_.c_str());
  ::SetMenuDefaultItem(menu, kOpen, FALSE);
  POINT at;
  ::GetCursorPos(&at);
  // Without this the menu stays open when the click lands elsewhere.
  ::SetForegroundWindow(window_);
  UINT chosen = ::TrackPopupMenu(
      menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, 0,
      window_, nullptr);
  ::PostMessageW(window_, WM_NULL, 0, 0);
  ::DestroyMenu(menu);
  switch (chosen) {
    case kOpen:
      Tray("open");
      break;
    case kPair:
      Tray("pair");
      break;
    case kQuit:
      Tray("quit");
      break;
  }
}

void DesktopHub::Tray(const char* action) {
  channel_->InvokeMethod(
      "tray", std::make_unique<flutter::EncodableValue>(std::string(action)));
}

void DesktopHub::ShowMainWindow() {
  ::ShowWindow(window_, ::IsIconic(window_) ? SW_RESTORE : SW_SHOW);
  ::SetForegroundWindow(window_);
}

std::optional<LRESULT> DesktopHub::HandleMessage(HWND hwnd, UINT message,
                                                 WPARAM wparam,
                                                 LPARAM lparam) {
  if (message == kTrayMessage) {
    switch (LOWORD(lparam)) {
      case WM_LBUTTONUP:
      case WM_LBUTTONDBLCLK:
        Tray("open");
        break;
      case WM_RBUTTONUP:
      case WM_CONTEXTMENU:
        ShowTrayMenu();
        break;
    }
    return 0;
  }
  if (message == taskbar_created_ && tray_shown_) {
    // Explorer restarted: the icon has to be added again.
    tray_shown_ = false;
    AddTrayIcon();
    return 0;
  }
  if (message == WM_CLOSE && keep_running_ && !quitting_) {
    ::ShowWindow(hwnd, SW_HIDE);
    return 0;
  }
  if (message == kFirewallDone) {
    if (pending_firewall_) {
      pending_firewall_->Success(flutter::EncodableValue(wparam != 0));
      pending_firewall_.reset();
    }
    return 0;
  }
  return std::nullopt;
}

// ------------------------------------------------------- open at login

std::string DesktopHub::SetOpenAtLogin(bool on) {
  if (on) {
    const std::wstring command = RunCommand();
    ::RegSetKeyValueW(HKEY_CURRENT_USER, kRunKey, kRunValue, REG_SZ,
                      command.c_str(),
                      static_cast<DWORD>((command.size() + 1) * sizeof(wchar_t)));
  } else {
    ::RegDeleteKeyValueW(HKEY_CURRENT_USER, kRunKey, kRunValue);
  }
  return OpenAtLogin();
}

std::string DesktopHub::OpenAtLogin() {
  wchar_t current[MAX_PATH * 2] = {};
  DWORD size = sizeof(current);
  if (::RegGetValueW(HKEY_CURRENT_USER, kRunKey, kRunValue, RRF_RT_REG_SZ,
                     nullptr, current, &size) != ERROR_SUCCESS ||
      RunCommand() != current) {
    return "off";
  }
  // Task Manager's Startup apps keeps its switch apart: an odd first byte
  // is "disabled".
  BYTE approved[12] = {};
  DWORD approved_size = sizeof(approved);
  if (::RegGetValueW(HKEY_CURRENT_USER, kApprovedKey, kRunValue,
                     RRF_RT_REG_BINARY, nullptr, approved,
                     &approved_size) == ERROR_SUCCESS &&
      approved_size > 0 && (approved[0] & 1) == 1) {
    return "approval";
  }
  return "on";
}

// ------------------------------------------------------------- firewall

// Two inbound rules for this program, on private networks only (as the
// hub's own README says). The app runs its own copy as an administrator
// with --add-firewall-rules (firewall_rules.h), so Windows' one prompt (UAC)
// names Camstead, not cmd or netsh. Off the platform thread, which the
// prompt would hold; the answer comes back as a message.
void DesktopHub::AllowIncoming(int tcp, int udp, Result result) {
  const std::wstring exe = ExePath();
  if (pending_firewall_ || exe.empty() || tcp < 1 || tcp > 65535 || udp < 1 ||
      udp > 65535) {
    result->Success(flutter::EncodableValue(false));
    return;
  }
  pending_firewall_ = std::move(result);
  const std::wstring params = AddFirewallRulesParameters({tcp, udp});
  HWND window = window_;
  std::thread([window, exe, params]() {
    const HRESULT com =
        ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
    SHELLEXECUTEINFOW info = {};
    info.cbSize = sizeof(info);
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.hwnd = window;
    info.lpVerb = L"runas";
    info.lpFile = exe.c_str();
    info.lpParameters = params.c_str();
    info.nShow = SW_HIDE;
    bool ok = false;
    if (::ShellExecuteExW(&info) && info.hProcess != nullptr) {
      ::WaitForSingleObject(info.hProcess, 120000);
      DWORD code = 1;
      ::GetExitCodeProcess(info.hProcess, &code);
      ::CloseHandle(info.hProcess);
      ok = code == 0;
    }
    if (SUCCEEDED(com)) ::CoUninitialize();
    ::PostMessageW(window, kFirewallDone, ok ? 1 : 0, 0);
  }).detach();
}
