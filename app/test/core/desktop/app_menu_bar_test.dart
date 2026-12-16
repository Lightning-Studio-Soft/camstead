import 'package:camstead/core/desktop/app_menu_bar.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/themed.dart';

/// The Mac's menu bar (ADR 0109): the system draws it, so its items are
/// checked here rather than in a golden.
void main() {
  final l = lookupAppLocalizations(const Locale('en'));

  List<PlatformMenuItem> members(PlatformMenuItem menu) => [
    for (final group in (menu as PlatformMenu).menus)
      ...(group as PlatformMenuItemGroup).members,
  ];

  test('Camstead: About, Settings ⌘, Hide and Quit; Edit; Window', () {
    final opened = <String>[];
    var closed = 0;
    final menus = AppMenuBar.menus(l, opened.add, closeWindow: () => closed++);
    expect(menus.map((m) => m.label), ['Camstead', 'Edit', 'Window']);

    final app = members(menus.first);
    PlatformProvidedMenuItemType? typeOf(PlatformMenuItem i) =>
        i is PlatformProvidedMenuItem ? i.type : null;
    expect(app.map(typeOf), [
      PlatformProvidedMenuItemType.about,
      null,
      PlatformProvidedMenuItemType.hide,
      PlatformProvidedMenuItemType.hideOtherApplications,
      PlatformProvidedMenuItemType.showAllApplications,
      PlatformProvidedMenuItemType.quit,
    ]);
    final settings = app[1];
    expect(settings.label, 'Settings…');
    expect(
      settings.shortcut,
      const SingleActivator(LogicalKeyboardKey.comma, meta: true),
    );
    settings.onSelected!();
    expect(opened, [AppRoutes.settings]);

    final edit = members(menus[1]);
    expect(edit.map((i) => i.label), [
      'Undo',
      'Redo',
      'Cut',
      'Copy',
      'Paste',
      'Select All',
    ]);
    expect(
      edit.map((i) {
        final s = i.shortcut! as SingleActivator;
        return (s.trigger, s.meta, s.shift);
      }),
      [
        (LogicalKeyboardKey.keyZ, true, false),
        (LogicalKeyboardKey.keyZ, true, true),
        (LogicalKeyboardKey.keyX, true, false),
        (LogicalKeyboardKey.keyC, true, false),
        (LogicalKeyboardKey.keyV, true, false),
        (LogicalKeyboardKey.keyA, true, false),
      ],
    );

    // ⌘W: without it a Mac's window couldn't be closed from the keyboard.
    final close = members(menus.last).first;
    expect(close.label, 'Close');
    expect(
      close.shortcut,
      const SingleActivator(LogicalKeyboardKey.keyW, meta: true),
    );
    close.onSelected!();
    expect(closed, 1);
    expect(members(menus.last).skip(1).map(typeOf), [
      PlatformProvidedMenuItemType.minimizeWindow,
      PlatformProvidedMenuItemType.zoomWindow,
      PlatformProvidedMenuItemType.toggleFullScreen,
      PlatformProvidedMenuItemType.arrangeWindowsInFront,
    ]);
  });

  testWidgets("Edit's items act on the focused text field", (tester) async {
    final field = TextEditingController(text: 'camstead://pair?v=1');
    addTearDown(field.dispose);
    await tester.pumpWidget(
      themedApp(Material(child: TextField(controller: field, autofocus: true))),
    );
    await tester.pump();
    final edit = members(AppMenuBar.menus(l, (_) {})[1]);
    edit.singleWhere((i) => i.label == 'Select All').onSelected!();
    await tester.pump();
    expect(field.selection.textInside(field.text), field.text);
    // Nothing focused: nothing happens (no throw).
    FocusManager.instance.primaryFocus?.unfocus();
    await tester.pump();
    edit.singleWhere((i) => i.label == 'Paste').onSelected!();
  });

  testWidgets('elsewhere: the page alone, no menu bar', (tester) async {
    await tester.pumpWidget(
      themedApp(
        AppMenuBar(go: (_) {}, enabled: false, child: const Text('page')),
      ),
    );
    expect(find.text('page'), findsOneWidget);
    expect(find.byType(PlatformMenuBar), findsNothing);
  });

  testWidgets('on a Mac: the menus go to the system', (tester) async {
    // The system's own items exist on a Mac only.
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    final sent = <MethodCall>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
      SystemChannels.menu,
      (call) async {
        sent.add(call);
        return null;
      },
    );
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(
        SystemChannels.menu,
        null,
      ),
    );
    await tester.pumpWidget(
      themedApp(
        AppMenuBar(go: (_) {}, enabled: true, child: const Text('page')),
      ),
    );
    expect(find.text('page'), findsOneWidget);
    expect(find.byType(PlatformMenuBar), findsOneWidget);
    expect(sent.map((c) => c.method), contains('Menu.setMenus'));
    debugDefaultTargetPlatformOverride = null;
  });
}
