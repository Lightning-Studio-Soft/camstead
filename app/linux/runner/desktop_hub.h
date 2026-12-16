#ifndef RUNNER_DESKTOP_HUB_H_
#define RUNNER_DESKTOP_HUB_H_

#include <flutter_linux/flutter_linux.h>
#include <gtk/gtk.h>

// The desktop hub's side of the runner (ADR 0109), on the
// `camstead/desktop_hub` channel (lib/core/desktop/desktop_shell.dart): a
// StatusNotifierItem tray icon through libayatana-appindicator (or
// libappindicator), loaded when it's there, so a desktop without it still
// runs the app; the window that hides instead of closing; Quit. Opening at
// login (an XDG autostart file) and keeping awake (systemd-inhibit) are
// done in Dart.

// Before the window gets its view: its close button hides it while this
// computer is the hub (ahead of the Flutter view's own handler).
void desktop_hub_watch_window(GtkWindow* window);

// Once the view exists: the channel. `hidden`: started at login (--hidden).
void desktop_hub_attach(FlView* view, GtkWindow* window, GApplication* app,
                        gboolean hidden);

#endif  // RUNNER_DESKTOP_HUB_H_
