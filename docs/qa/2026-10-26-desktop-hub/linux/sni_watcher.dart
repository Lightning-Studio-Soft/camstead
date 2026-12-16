// A StatusNotifierWatcher for a headless D-Bus session (ADR 0109, the
// desktop hub's tray on Linux): what KDE, Xfce or GNOME's AppIndicator
// extension run, reduced to what a QA run needs. It takes the app's
// StatusNotifierItem (libayatana-appindicator), prints its title, icon,
// status and menu (com.canonical.dbusmenu), and once <click file> exists,
// clicks the menu item whose label is <label> ("Open Camstead").
//
// From app/ (package:dbus is in its lock), inside the run's own bus:
//   fvm dart --packages=.dart_tool/package_config.json ../docs/qa/2026-10-26-desktop-hub/linux/sni_watcher.dart <click file> <label>
// Lines start with SNI so the QA script can pick them out.
import 'dart:async';
import 'dart:io';

import 'package:dbus/dbus.dart';

const _watcher = 'org.kde.StatusNotifierWatcher';

class Watcher extends DBusObject {
  Watcher() : super(DBusObjectPath('/StatusNotifierWatcher'));

  final items = <({String sender, String path})>[];
  final registered =
      StreamController<({String sender, String path})>.broadcast();

  @override
  Future<DBusMethodResponse> handleMethodCall(DBusMethodCall call) async {
    if (call.interface != _watcher)
      return DBusMethodErrorResponse.unknownInterface();
    switch (call.name) {
      case 'RegisterStatusNotifierItem':
        final arg = call.values.first.asString();
        // A bus name, or an object path on the caller's connection.
        final item = arg.startsWith('/')
            ? (sender: call.sender!, path: arg)
            : (sender: arg, path: '/StatusNotifierItem');
        items.add(item);
        print('SNI registered ${item.sender} ${item.path}');
        registered.add(item);
        return DBusMethodSuccessResponse();
      case 'RegisterStatusNotifierHost':
        return DBusMethodSuccessResponse();
    }
    return DBusMethodErrorResponse.unknownMethod();
  }

  @override
  Future<DBusMethodResponse> getProperty(String interface, String name) async {
    return switch (name) {
      'RegisteredStatusNotifierItems' => DBusGetPropertyResponse(
        DBusArray.string([for (final i in items) '${i.sender}${i.path}']),
      ),
      'IsStatusNotifierHostRegistered' => DBusGetPropertyResponse(
        const DBusBoolean(true),
      ),
      'ProtocolVersion' => DBusGetPropertyResponse(const DBusInt32(0)),
      _ => DBusMethodErrorResponse.unknownProperty(),
    };
  }
}

Future<DBusValue> prop(
  DBusClient bus,
  String to,
  String path,
  String name,
) async {
  final r = await bus.callMethod(
    destination: to,
    path: DBusObjectPath(path),
    interface: 'org.freedesktop.DBus.Properties',
    name: 'Get',
    values: [const DBusString('org.kde.StatusNotifierItem'), DBusString(name)],
  );
  return (r.values.first as DBusVariant).value;
}

/// The menu's items: id → label.
Future<Map<int, String>> layout(DBusClient bus, String to, String path) async {
  final r = await bus.callMethod(
    destination: to,
    path: DBusObjectPath(path),
    interface: 'com.canonical.dbusmenu',
    name: 'GetLayout',
    values: [
      const DBusInt32(0),
      const DBusInt32(-1),
      DBusArray.string(const []),
    ],
  );
  final out = <int, String>{};
  void walk(DBusStruct node) {
    final id = node.children[0].asInt32();
    final props = node.children[1].asStringVariantDict();
    final label = props['label']?.asString();
    if (label != null) out[id] = label.replaceAll('_', '');
    for (final child in node.children[2].asArray()) {
      walk((child as DBusVariant).value as DBusStruct);
    }
  }

  walk(r.values[1] as DBusStruct);
  return out;
}

Future<void> main(List<String> args) async {
  final clickFile = args.isNotEmpty ? args[0] : null;
  final label = args.length > 1 ? args[1] : 'Open Camstead';
  final bus = DBusClient.session();
  final watcher = Watcher();
  await bus.registerObject(watcher);
  final reply = await bus.requestName(_watcher);
  print('SNI watcher $reply');
  final item = await watcher.registered.stream.first;
  // The item fills in its properties right after registering.
  await Future<void>.delayed(const Duration(seconds: 1));
  for (final p in ['Title', 'Id', 'Status', 'IconName']) {
    try {
      print(
        'SNI $p ${(await prop(bus, item.sender, item.path, p)).toNative()}',
      );
    } on Object catch (e) {
      print('SNI $p unavailable ($e)');
    }
  }
  Future<(String, Map<int, String>)> menuOf(
    ({String sender, String path}) item,
  ) async {
    final path = (await prop(
      bus,
      item.sender,
      item.path,
      'Menu',
    )).asObjectPath().value;
    return (path, await layout(bus, item.sender, path));
  }

  final (_, menu) = await menuOf(item);
  print('SNI menu ${menu.values.join(' | ')}');
  if (clickFile == null) return;
  while (!File(clickFile).existsSync()) {
    await Future<void>.delayed(const Duration(milliseconds: 300));
  }
  // The app sets its menu again at each start in home mode: the ids of
  // the menu it shows now.
  final (menuPath, now) = await menuOf(watcher.items.last);
  final id = now.entries.firstWhere((e) => e.value == label).key;
  await bus.callMethod(
    destination: item.sender,
    path: DBusObjectPath(menuPath),
    interface: 'com.canonical.dbusmenu',
    name: 'Event',
    values: [
      DBusInt32(id),
      const DBusString('clicked'),
      DBusVariant(const DBusString('')),
      const DBusUint32(0),
    ],
  );
  print('SNI clicked $label');
  await bus.close();
}
