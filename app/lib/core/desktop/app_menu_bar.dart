import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

/// The Mac's menu bar (ADR 0109): Camstead (About, Settings ⌘, Hide, Quit),
/// Edit and Window. The system names and runs the items it provides;
/// Settings opens the Settings tab, as ⌘, does in `AppShortcuts` elsewhere
/// (on a Mac the menu takes the key first). Edit's items act on the focused
/// text field (a pair link, a camera's address), and Window's Close (⌘W) is
/// the close button's. Flutter's menu replaces the runner's whole menu, so
/// without these ⌘W did nothing and there was no Edit menu. Other
/// platforms get [child] alone.
class AppMenuBar extends StatelessWidget {
  const AppMenuBar({
    required this.go,
    required this.child,
    this.closeWindow,
    this.enabled,
    super.key,
  });

  /// Opens a location (the router's `go`).
  final void Function(String location) go;
  final Widget child;

  /// The window's close button (DesktopShell.closeWindow).
  final VoidCallback? closeWindow;

  /// Overrides [PlatformCaps.menuBar] (tests).
  final bool? enabled;

  static const settingsKey = SingleActivator(
    LogicalKeyboardKey.comma,
    meta: true,
  );

  /// The menus, for [PlatformMenuBar] (and tests).
  static List<PlatformMenuItem> menus(
    AppLocalizations l,
    void Function(String location) go, {
    VoidCallback? closeWindow,
  }) => [
    PlatformMenu(
      label: l.appName,
      menus: [
        const PlatformMenuItemGroup(
          members: [
            PlatformProvidedMenuItem(type: PlatformProvidedMenuItemType.about),
          ],
        ),
        PlatformMenuItemGroup(
          members: [
            PlatformMenuItem(
              label: l.desktopMenuSettings,
              shortcut: settingsKey,
              onSelected: () => go(AppRoutes.settings),
            ),
          ],
        ),
        const PlatformMenuItemGroup(
          members: [
            PlatformProvidedMenuItem(type: PlatformProvidedMenuItemType.hide),
            PlatformProvidedMenuItem(
              type: PlatformProvidedMenuItemType.hideOtherApplications,
            ),
            PlatformProvidedMenuItem(
              type: PlatformProvidedMenuItemType.showAllApplications,
            ),
          ],
        ),
        const PlatformMenuItemGroup(
          members: [
            PlatformProvidedMenuItem(type: PlatformProvidedMenuItemType.quit),
          ],
        ),
      ],
    ),
    PlatformMenu(
      label: l.desktopMenuEdit,
      menus: [
        PlatformMenuItemGroup(
          members: [
            _edit(l.desktopMenuUndo, LogicalKeyboardKey.keyZ, () {
              return const UndoTextIntent(SelectionChangedCause.keyboard);
            }),
            _edit(
              l.desktopMenuRedo,
              LogicalKeyboardKey.keyZ,
              () => const RedoTextIntent(SelectionChangedCause.keyboard),
              shift: true,
            ),
          ],
        ),
        PlatformMenuItemGroup(
          members: [
            _edit(
              l.desktopMenuCut,
              LogicalKeyboardKey.keyX,
              () => const CopySelectionTextIntent.cut(
                SelectionChangedCause.keyboard,
              ),
            ),
            _edit(
              l.desktopMenuCopy,
              LogicalKeyboardKey.keyC,
              () => CopySelectionTextIntent.copy,
            ),
            _edit(
              l.desktopMenuPaste,
              LogicalKeyboardKey.keyV,
              () => const PasteTextIntent(SelectionChangedCause.keyboard),
            ),
            _edit(
              l.desktopMenuSelectAll,
              LogicalKeyboardKey.keyA,
              () => const SelectAllTextIntent(SelectionChangedCause.keyboard),
            ),
          ],
        ),
      ],
    ),
    PlatformMenu(
      label: l.desktopMenuWindow,
      menus: [
        PlatformMenuItemGroup(
          members: [
            PlatformMenuItem(
              label: l.desktopMenuClose,
              shortcut: const SingleActivator(
                LogicalKeyboardKey.keyW,
                meta: true,
              ),
              onSelected: closeWindow,
            ),
          ],
        ),
        const PlatformMenuItemGroup(
          members: [
            PlatformProvidedMenuItem(
              type: PlatformProvidedMenuItemType.minimizeWindow,
            ),
            PlatformProvidedMenuItem(
              type: PlatformProvidedMenuItemType.zoomWindow,
            ),
            PlatformProvidedMenuItem(
              type: PlatformProvidedMenuItemType.toggleFullScreen,
            ),
          ],
        ),
        const PlatformMenuItemGroup(
          members: [
            PlatformProvidedMenuItem(
              type: PlatformProvidedMenuItemType.arrangeWindowsInFront,
            ),
          ],
        ),
      ],
    ),
  ];

  /// An Edit item: ⌘[key] (⇧⌘ with [shift]) sends [intent] to the focused
  /// widget, as the key itself would; nothing when it has no such action.
  static PlatformMenuItem _edit(
    String label,
    LogicalKeyboardKey key,
    Intent Function() intent, {
    bool shift = false,
  }) => PlatformMenuItem(
    label: label,
    shortcut: SingleActivator(key, meta: true, shift: shift),
    onSelected: () {
      final context = FocusManager.instance.primaryFocus?.context;
      if (context != null) Actions.maybeInvoke(context, intent());
    },
  );

  @override
  Widget build(BuildContext context) {
    if (!(enabled ?? PlatformCaps.current.menuBar)) return child;
    return PlatformMenuBar(
      menus: menus(context.l10n, go, closeWindow: closeWindow),
      child: child,
    );
  }
}
