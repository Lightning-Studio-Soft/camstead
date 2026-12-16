#include <flutter/dart_project.h>
#include <flutter/flutter_view_controller.h>
#include <windows.h>
#include <shobjidl.h>

#include <string>

#include "app_links/app_links_plugin_c_api.h"
#include "desktop_hub.h"
#include "firewall_rules.h"
#include "flutter_window.h"
#include "utils.h"

namespace {

// The window's first size (ADR 0109). The Dart side (window_manager) keeps
// it at least 400 by 600 and restores the size and place it was left at.
constexpr int kDefaultWidth = 1280;
constexpr int kDefaultHeight = 800;

// camstead:// links open this app (pairing links, ADR 0109): the current
// user's own registration, no administrator needed. Written again only when
// it names another program (a moved or reinstalled app); the installer
// (phase 5) writes the same keys.
void RegisterLinkScheme() {
  wchar_t exe[MAX_PATH];
  DWORD len = ::GetModuleFileNameW(nullptr, exe, MAX_PATH);
  if (len == 0 || len == MAX_PATH) return;
  const std::wstring command = L"\"" + std::wstring(exe) + L"\" \"%1\"";
  const wchar_t* key = L"Software\\Classes\\camstead";
  const wchar_t* open = L"Software\\Classes\\camstead\\shell\\open\\command";

  wchar_t current[MAX_PATH * 2] = {};
  DWORD size = sizeof(current);
  if (::RegGetValueW(HKEY_CURRENT_USER, open, nullptr, RRF_RT_REG_SZ, nullptr,
                     current, &size) == ERROR_SUCCESS &&
      command == current) {
    return;
  }
  const std::wstring name = L"URL:Camstead";
  const std::wstring icon = L"\"" + std::wstring(exe) + L"\",0";
  auto set = [](const wchar_t* path, const wchar_t* value_name,
                const std::wstring& value) {
    ::RegSetKeyValueW(HKEY_CURRENT_USER, path, value_name, REG_SZ,
                      value.c_str(),
                      static_cast<DWORD>((value.size() + 1) * sizeof(wchar_t)));
  };
  set(key, nullptr, name);
  set(key, L"URL Protocol", L"");
  set(L"Software\\Classes\\camstead\\DefaultIcon", nullptr, icon);
  set(open, nullptr, command);
}

}  // namespace

int APIENTRY wWinMain(_In_ HINSTANCE instance, _In_opt_ HINSTANCE prev,
                      _In_ wchar_t *command_line, _In_ int show_command) {
  // The app's own copy as an administrator (DesktopHub::AllowIncoming):
  // adds the hub's firewall rules and exits, before anything else (no
  // window, no link hand-off, no registry).
  // The uninstaller's --remove-firewall-rules (app/release/camstead.iss)
  // removes this program's rules the same way.
  {
    const std::vector<std::string> args = GetCommandLineArguments();
    const auto ports = ParseAddFirewallRules(args);
    const bool remove = ParseRemoveFirewallRules(args);
    if (ports || remove) {
      wchar_t exe[MAX_PATH];
      const DWORD len = ::GetModuleFileNameW(nullptr, exe, MAX_PATH);
      if (len == 0 || len == MAX_PATH) return 1;
      ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);
      const std::wstring program(exe, len);
      const int code = ports ? AddFirewallRules(program, *ports)
                             : RemoveFirewallRules(program);
      ::CoUninitialize();
      return code;
    }
  }

  // One app at a time: a second launch (a camstead:// link from the
  // browser, or the shortcut again) hands its link to the running app and
  // brings its window forward (app_links), then exits.
  if (SendAppLinkToInstance()) {
    return EXIT_SUCCESS;
  }

  // Attach to console when present (e.g., 'flutter run') or create a
  // new console when running with a debugger.
  if (!::AttachConsole(ATTACH_PARENT_PROCESS) && ::IsDebuggerPresent()) {
    CreateAndAttachConsole();
  }

  // Initialize COM, so that it is available for use in the library and/or
  // plugins.
  ::CoInitializeEx(nullptr, COINIT_APARTMENTTHREADED);

  // The app id of the installer's Start menu shortcut (app/release/camstead.iss),
  // which alerts carry too (DesktopAlertSink.windowsAppId): the taskbar
  // shows this window as that shortcut's app.
  ::SetCurrentProcessExplicitAppUserModelID(L"LightningStudio.Camstead");

  RegisterLinkScheme();

  flutter::DartProject project(L"data");

  std::vector<std::string> command_line_arguments =
      GetCommandLineArguments();
  // The Run key starts it with --hidden while it's the hub (ADR 0109).
  for (const auto& arg : command_line_arguments) {
    if (arg == "--hidden") DesktopHub::launched_hidden = true;
  }

  project.set_dart_entrypoint_arguments(std::move(command_line_arguments));

  FlutterWindow window(project);
  Win32Window::Point origin(10, 10);
  Win32Window::Size size(kDefaultWidth, kDefaultHeight);
  if (!window.Create(L"Camstead", origin, size)) {
    return EXIT_FAILURE;
  }
  window.SetQuitOnClose(true);

  ::MSG msg;
  while (::GetMessage(&msg, nullptr, 0, 0)) {
    ::TranslateMessage(&msg);
    ::DispatchMessage(&msg);
  }

  ::CoUninitialize();
  return EXIT_SUCCESS;
}
