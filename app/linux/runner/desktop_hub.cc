#include "desktop_hub.h"

#include <dlfcn.h>

#include <cstring>
#include <initializer_list>

namespace {

// libayatana-appindicator's (and libappindicator's) C API, loaded at run
// time: the app doesn't need the library to start.
typedef void* (*IndicatorNew)(const gchar* id, const gchar* icon,
                              gint category);
typedef void (*IndicatorSetStatus)(void* indicator, gint status);
typedef void (*IndicatorSetMenu)(void* indicator, GtkMenu* menu);
typedef void (*IndicatorSetTitle)(void* indicator, const gchar* title);
typedef void (*IndicatorSetIcon)(void* indicator, const gchar* icon,
                                 const gchar* description);

constexpr gint kCategoryApplicationStatus = 0;
constexpr gint kStatusPassive = 0;
constexpr gint kStatusActive = 1;

struct Indicator {
  void* lib = nullptr;
  IndicatorNew create = nullptr;
  IndicatorSetStatus set_status = nullptr;
  IndicatorSetMenu set_menu = nullptr;
  IndicatorSetTitle set_title = nullptr;
  IndicatorSetIcon set_icon = nullptr;

  bool Load() {
    if (lib != nullptr) return true;
    for (const char* name :
         {"libayatana-appindicator3.so.1", "libappindicator3.so.1"}) {
      lib = dlopen(name, RTLD_LAZY | RTLD_LOCAL);
      if (lib != nullptr) break;
    }
    if (lib == nullptr) return false;
    create = reinterpret_cast<IndicatorNew>(dlsym(lib, "app_indicator_new"));
    set_status = reinterpret_cast<IndicatorSetStatus>(
        dlsym(lib, "app_indicator_set_status"));
    set_menu =
        reinterpret_cast<IndicatorSetMenu>(dlsym(lib, "app_indicator_set_menu"));
    set_title = reinterpret_cast<IndicatorSetTitle>(
        dlsym(lib, "app_indicator_set_title"));
    set_icon = reinterpret_cast<IndicatorSetIcon>(
        dlsym(lib, "app_indicator_set_icon_full"));
    if (create == nullptr || set_status == nullptr || set_menu == nullptr) {
      dlclose(lib);
      lib = nullptr;
      return false;
    }
    return true;
  }
};

struct DesktopHub {
  FlMethodChannel* channel = nullptr;
  GtkWindow* window = nullptr;
  GApplication* app = nullptr;
  gboolean hidden = FALSE;
  gboolean keep_running = FALSE;
  Indicator indicator;
  void* tray = nullptr;
  GtkWidget* menu = nullptr;
};

DesktopHub hub;

// The app icon installed beside the binary (linux/CMakeLists.txt).
gchar* icon_path() {
  g_autofree gchar* exe = g_file_read_link("/proc/self/exe", nullptr);
  if (exe == nullptr) return g_strdup("camstead");
  g_autofree gchar* dir = g_path_get_dirname(exe);
  return g_build_filename(dir, "data", "camstead.png", nullptr);
}

// A StatusNotifierWatcher takes tray icons on this desktop (KDE, Xfce,
// Cinnamon, GNOME with the AppIndicator extension; not plain GNOME).
gboolean watcher_present() {
  g_autoptr(GError) error = nullptr;
  g_autoptr(GDBusConnection) bus =
      g_bus_get_sync(G_BUS_TYPE_SESSION, nullptr, &error);
  if (bus == nullptr) return FALSE;
  g_autoptr(GVariant) reply = g_dbus_connection_call_sync(
      bus, "org.freedesktop.DBus", "/org/freedesktop/DBus",
      "org.freedesktop.DBus", "NameHasOwner",
      g_variant_new("(s)", "org.kde.StatusNotifierWatcher"),
      G_VARIANT_TYPE("(b)"), G_DBUS_CALL_FLAGS_NONE, 1000, nullptr, &error);
  if (reply == nullptr) return FALSE;
  gboolean owned = FALSE;
  g_variant_get(reply, "(b)", &owned);
  return owned;
}

void tray_action(const char* action) {
  if (hub.channel == nullptr) return;
  fl_method_channel_invoke_method(hub.channel, "tray",
                                  fl_value_new_string(action), nullptr,
                                  nullptr, nullptr);
}

void on_open(GtkMenuItem*, gpointer) { tray_action("open"); }
void on_pair(GtkMenuItem*, gpointer) { tray_action("pair"); }
void on_quit(GtkMenuItem*, gpointer) { tray_action("quit"); }

const gchar* label(FlValue* labels, const char* key, const char* fallback) {
  FlValue* v = fl_value_lookup_string(labels, key);
  if (v == nullptr || fl_value_get_type(v) != FL_VALUE_TYPE_STRING) {
    return fallback;
  }
  return fl_value_get_string(v);
}

GtkWidget* menu_item(const gchar* text, GCallback activate) {
  GtkWidget* item = gtk_menu_item_new_with_label(text);
  g_signal_connect(item, "activate", activate, nullptr);
  return item;
}

// Shows the tray icon with these words, or hides it (null). TRUE when
// this desktop shows it.
gboolean set_tray(FlValue* labels) {
  if (labels == nullptr || fl_value_get_type(labels) != FL_VALUE_TYPE_MAP) {
    if (hub.tray != nullptr) hub.indicator.set_status(hub.tray, kStatusPassive);
    return FALSE;
  }
  if (!hub.indicator.Load()) {
    g_message("camstead desktop-hub: no libayatana-appindicator3: no tray");
    return FALSE;
  }
  if (hub.tray == nullptr) {
    g_autofree gchar* icon = icon_path();
    hub.tray = hub.indicator.create("com.mycamstead.app", icon,
                                    kCategoryApplicationStatus);
    if (hub.tray == nullptr) return FALSE;
  }
  GtkWidget* menu = gtk_menu_new();
  gtk_menu_shell_append(GTK_MENU_SHELL(menu),
                        menu_item(label(labels, "open", "Open"),
                                  G_CALLBACK(on_open)));
  gtk_menu_shell_append(GTK_MENU_SHELL(menu),
                        menu_item(label(labels, "pair", "Pair a phone"),
                                  G_CALLBACK(on_pair)));
  gtk_menu_shell_append(GTK_MENU_SHELL(menu), gtk_separator_menu_item_new());
  gtk_menu_shell_append(GTK_MENU_SHELL(menu),
                        menu_item(label(labels, "quit", "Quit"),
                                  G_CALLBACK(on_quit)));
  gtk_widget_show_all(menu);
  hub.indicator.set_menu(hub.tray, GTK_MENU(menu));
  if (hub.menu != nullptr) gtk_widget_destroy(hub.menu);
  hub.menu = menu;
  const gchar* tooltip = label(labels, "tooltip", "Camstead");
  if (hub.indicator.set_title != nullptr) {
    hub.indicator.set_title(hub.tray, tooltip);
  }
  hub.indicator.set_status(hub.tray, kStatusActive);
  return watcher_present();
}

void show_window() {
  if (hub.window == nullptr) return;
  gtk_widget_show(GTK_WIDGET(hub.window));
  gtk_window_present(hub.window);
}

gboolean on_delete(GtkWidget* widget, GdkEvent*, gpointer) {
  if (!hub.keep_running) return FALSE;
  gtk_widget_hide(widget);
  return TRUE;
}

void method_call_cb(FlMethodChannel*, FlMethodCall* call, gpointer) {
  const gchar* method = fl_method_call_get_name(call);
  FlValue* args = fl_method_call_get_args(call);
  auto flag = [args]() {
    return args != nullptr && fl_value_get_type(args) == FL_VALUE_TYPE_BOOL &&
           fl_value_get_bool(args);
  };
  g_autoptr(FlValue) answer = nullptr;
  if (strcmp(method, "setTray") == 0) {
    answer = fl_value_new_bool(set_tray(args));
  } else if (strcmp(method, "setKeepRunning") == 0) {
    hub.keep_running = flag();
  } else if (strcmp(method, "launchedHidden") == 0) {
    answer = fl_value_new_bool(hub.hidden);
  } else if (strcmp(method, "showWindow") == 0) {
    show_window();
  } else if (strcmp(method, "quit") == 0) {
    hub.keep_running = FALSE;
    if (hub.tray != nullptr) hub.indicator.set_status(hub.tray, kStatusPassive);
    g_autoptr(FlMethodResponse) done =
        FL_METHOD_RESPONSE(fl_method_success_response_new(nullptr));
    fl_method_call_respond(call, done, nullptr);
    if (hub.app != nullptr) g_application_quit(hub.app);
    return;
  } else if (strcmp(method, "openLoginItems") == 0) {
    // Nothing to open: the autostart file is the app's own.
  } else if (strcmp(method, "allowIncoming") == 0) {
    answer = fl_value_new_bool(TRUE);
  } else {
    g_autoptr(FlMethodResponse) none =
        FL_METHOD_RESPONSE(fl_method_not_implemented_response_new());
    fl_method_call_respond(call, none, nullptr);
    return;
  }
  g_autoptr(FlMethodResponse) response =
      FL_METHOD_RESPONSE(fl_method_success_response_new(answer));
  fl_method_call_respond(call, response, nullptr);
}

}  // namespace

void desktop_hub_watch_window(GtkWindow* window) {
  hub.window = window;
  g_signal_connect(window, "delete-event", G_CALLBACK(on_delete), nullptr);
}

void desktop_hub_attach(FlView* view, GtkWindow* window, GApplication* app,
                        gboolean hidden) {
  hub.window = window;
  hub.app = app;
  hub.hidden = hidden;
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  hub.channel = fl_method_channel_new(
      fl_engine_get_binary_messenger(fl_view_get_engine(view)),
      "camstead/desktop_hub", FL_METHOD_CODEC(codec));
  fl_method_channel_set_method_call_handler(hub.channel, method_call_cb,
                                            nullptr, nullptr);
}
