#ifndef RUNNER_DESKTOP_HUB_H_
#define RUNNER_DESKTOP_HUB_H_

#include <flutter/binary_messenger.h>
#include <flutter/encodable_value.h>
#include <flutter/method_channel.h>
#include <windows.h>

#include <memory>
#include <optional>
#include <string>

// The desktop hub's side of the runner (ADR 0109), on the
// `camstead/desktop_hub` channel (lib/core/desktop/desktop_shell.dart): the
// tray icon (Open, Pair a phone, Quit), opening at login (the current
// user's Run key, with --hidden), the window that hides instead of
// closing, keeping the PC awake, and Windows Firewall's rules for the
// hub's ports (an administrator asked once).
class DesktopHub {
 public:
  DesktopHub(flutter::BinaryMessenger* messenger, HWND window);
  ~DesktopHub();

  // Started at login (--hidden): no window until it's opened.
  static bool launched_hidden;

  // The window's messages it takes (the tray's, WM_CLOSE while it's the
  // hub); nullopt for the rest.
  std::optional<LRESULT> HandleMessage(HWND hwnd, UINT message, WPARAM wparam,
                                       LPARAM lparam);

 private:
  using Result = std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>>;

  void Handle(const flutter::MethodCall<flutter::EncodableValue>& call,
              Result result);
  bool SetTray(const flutter::EncodableValue* labels);
  void RemoveTray();
  bool AddTrayIcon();
  void ShowTrayMenu();
  void Tray(const char* action);
  void ShowMainWindow();
  std::string SetOpenAtLogin(bool on);
  std::string OpenAtLogin();
  void AllowIncoming(int tcp, int udp, Result result);

  HWND window_;
  std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>> channel_;
  bool keep_running_ = false;
  bool tray_shown_ = false;
  bool quitting_ = false;
  std::wstring tooltip_, open_, pair_, quit_;
  UINT taskbar_created_;
  Result pending_firewall_;
};

#endif  // RUNNER_DESKTOP_HUB_H_
