import 'dart:io';
import 'dart:ui' as ui;

import 'package:camstead/bootstrap.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/di/core_module.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub_key.dart';
import 'package:camstead/core/legal/terms.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:clock/clock.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// The demo hub's delay per call, as in the app (lib/core/di/core_module.dart).
const demoLatency = Duration(milliseconds: 280);

/// Starts the real app on the device and pumps it. No fakes unless a test
/// asks for one (the app itself is unchanged):
/// - [demoRole] (and [demoScope]) run demo mode as that role instead of the
///   owner.
/// - [openDemo] replaces the demo hub entirely.
/// - [sharer] stands in for the system share sheet.
/// - [offerLock] lets the once-only App lock offer show (it's marked as
///   shown otherwise).
/// - [termsAgreed] false leaves the terms to agree to (agreed to this build's
///   version otherwise, so "Before you start" and "We've updated our terms"
///   stay out of tests about something else).
Future<void> launchApp(
  WidgetTester tester, {
  Env? env,
  HubRole? demoRole,
  Scope demoScope = Scope.everything,
  HubRepository Function()? openDemo,
  Sharer? sharer,
  bool offerLock = false,
  bool offerSignIn = false,
  bool termsAgreed = true,
  SecretStore? secrets,
  HubKeyVault? hubKeyVault,
  DesktopShell? desktopShell,
}) async {
  // A second launch in one test is a fresh app: drop the old tree first, or
  // its widgets keep their state (and the services they took from GetIt).
  await tester.pumpWidget(const SizedBox.shrink());
  await GetIt.I.reset();
  // Signing in and App lock are offered once, over every journey that isn't
  // about them.
  await (await SharedPreferences.getInstance()).setBool(
    LocalPrefs.kSignInOffered,
    !offerSignIn,
  );
  if (!offerLock) {
    await (await SharedPreferences.getInstance()).setBool(
      LocalPrefs.kLockOffered,
      true,
    );
  }
  if (termsAgreed) {
    await (await SharedPreferences.getInstance()).setString(
      LocalPrefs.kTermsVersion,
      kTermsVersion,
    );
  }
  final role = demoRole;
  final app = await prepareApp(
    env ?? const Env(name: 'e2e', devMenu: true, demoLiveEvents: false),
    overrides: CoreOverrides(
      sharer: sharer,
      secrets: secrets,
      hubKeyVault: hubKeyVault,
      desktopShell: desktopShell,
      openDemo:
          openDemo ??
          (role == null
              ? null
              : () => FakeHubRepository(
                  clock: const Clock(),
                  role: role,
                  scope: demoScope,
                  latency: demoLatency,
                  liveEvents: false,
                )),
    ),
  );
  await tester.pumpWidget(app);
  await pumpFor(tester, const Duration(seconds: 2));
}

/// Shows the demo hub: taps "Try demo" on Welcome, or starts demo mode
/// when another hub is showing. Demo mode saved from before stays.
Future<void> enterDemo(WidgetTester tester) async {
  final sessions = GetIt.I<HubSessions>();
  if (!sessions.isDemo) {
    final demo = find.byKey(const Key('welcome.demo'));
    if (demo.evaluate().isNotEmpty) {
      // Below the fold on a shorter phone: scrolled into view first.
      await tapOn(tester, demo);
    } else {
      await sessions.startDemo();
      GetIt.I<GoRouter>().go(AppRoutes.cameras);
    }
  }
  await waitUntil(tester, 'demo mode', () => sessions.isDemo);
  await waitFor(tester, find.byKey(const Key('cameras.list')));
}

/// Pumps until [test] holds (or fails after [timeout]).
Future<void> waitUntil(
  WidgetTester tester,
  String what,
  bool Function() test, {
  Duration timeout = const Duration(seconds: 20),
  void Function()? onTimeout,
}) async {
  final end = DateTime.now().add(timeout);
  while (DateTime.now().isBefore(end)) {
    await tester.pump(const Duration(milliseconds: 100));
    if (test()) return;
    await Future<void>.delayed(const Duration(milliseconds: 100));
  }
  onTimeout?.call();
  fail('timed out waiting for $what');
}

/// Scrolls the page until [finder] is built (lists build lazily), then
/// into view.
Future<void> reveal(WidgetTester tester, Finder finder) async {
  for (var i = 0; i < 12 && finder.evaluate().isEmpty; i++) {
    await tester.drag(
      find.byType(Scrollable).hitTestable().first,
      const Offset(0, -300),
    );
    await pumpFor(tester, const Duration(milliseconds: 300));
  }
  await tester.ensureVisible(finder.first);
  await pumpFor(tester, const Duration(milliseconds: 400));
}

/// Jumps the page back to its top (no drag, so no joystick under the
/// finger moves). The live view's back button scrolls away with it.
Future<void> scrollToTop(WidgetTester tester) async {
  tester
      .state<ScrollableState>(find.byType(Scrollable).first)
      .position
      .jumpTo(0);
  await pumpFor(tester, const Duration(milliseconds: 300));
}

/// Waits for [finder], scrolls it into view and taps it where a finger
/// would.
Future<void> tapOn(WidgetTester tester, Finder finder) async {
  await waitFor(tester, finder);
  await tester.ensureVisible(finder.first);
  await pumpFor(tester, const Duration(milliseconds: 300));
  await tester.tap(finder.hitTestable().first);
  await pumpFor(tester, const Duration(milliseconds: 300));
}

/// "Get it ready" (the sheet a brand opens before its form): taps "It's
/// ready" to go on.
Future<void> readyUp(WidgetTester tester) async {
  await tapOn(tester, find.byKey(const Key('add.ready.done')));
  await pumpFor(tester, const Duration(milliseconds: 500));
}

/// Real time passes while frames are drawn (an integration binding only
/// draws pumped frames).
Future<void> pumpFor(WidgetTester tester, Duration d) async {
  final end = DateTime.now().add(d);
  while (DateTime.now().isBefore(end)) {
    await tester.pump(const Duration(milliseconds: 50));
    await Future<void>.delayed(const Duration(milliseconds: 50));
  }
}

/// The joystick: on a phone it's behind the Controls tile (2026-12-04),
/// opened here; a wide window has it in its side column already.
Future<void> openControls(WidgetTester tester) async {
  final tile = find.byKey(const Key('live.tile.controls'));
  final joystick = find.byKey(const Key('live.joystick'));
  // The camera page may still be building: wait for one or the other.
  for (
    var i = 0;
    i < 50 && tile.evaluate().isEmpty && joystick.evaluate().isEmpty;
    i++
  ) {
    await pumpFor(tester, const Duration(milliseconds: 100));
  }
  if (tile.evaluate().isEmpty || joystick.evaluate().isNotEmpty) return;
  await tester.ensureVisible(tile);
  await pumpFor(tester, const Duration(milliseconds: 300));
  await tester.tap(tile);
  await pumpFor(tester, const Duration(milliseconds: 500));
}

/// Pumps until [finder] finds something (or fails after [timeout]).
Future<void> waitFor(
  WidgetTester tester,
  Finder finder, {
  Duration timeout = const Duration(seconds: 20),
  void Function()? onTimeout,
}) async {
  final end = DateTime.now().add(timeout);
  while (DateTime.now().isBefore(end)) {
    await tester.pump(const Duration(milliseconds: 100));
    if (finder.evaluate().isNotEmpty) return;
    await Future<void>.delayed(const Duration(milliseconds: 100));
  }
  onTimeout?.call();
  fail('timed out waiting for $finder');
}

/// SHOT_DIR: [shot] also saves the app's own frame there as `<name>.png`,
/// for a screen the host can't capture (a Mac's over SSH while it is
/// locked: `screencapture` gives a black picture).
const shotDir = String.fromEnvironment('SHOT_DIR');

/// Asks the host (tool/capture_shots.sh) for a screenshot named [name] and
/// keeps drawing frames while it is taken; with [shotDir], saves the frame
/// the app drew as well.
Future<void> shot(
  WidgetTester tester,
  String name, {
  Duration before = const Duration(milliseconds: 900),
}) async {
  await pumpFor(tester, before);
  if (shotDir.isNotEmpty) await saveFrame(tester, '$shotDir/$name.png');
  debugPrint('CAMSTEAD_SHOT $name');
  await pumpFor(tester, const Duration(milliseconds: 1600));
}

/// Writes the frame the app last drew to [path] as a PNG, in the window's
/// pixels.
Future<void> saveFrame(WidgetTester tester, String path) async {
  final view = tester.binding.renderViews.first;
  // The root layer is in physical pixels: it scales the logical ones.
  // ignore: invalid_use_of_protected_member
  final layer = view.layer! as OffsetLayer;
  final image = await layer.toImage(
    Offset.zero & view.flutterView.physicalSize,
  );
  final png = await image.toByteData(format: ui.ImageByteFormat.png);
  image.dispose();
  if (png == null) return;
  File(path)
    ..parent.createSync(recursive: true)
    ..writeAsBytesSync(png.buffer.asUint8List());
}

/// Asks the host (tool/capture_shots.sh, Android) to press [keycode]: BACK
/// (4) closes a system sheet the app opened, like the share sheet.
Future<void> pressKey(WidgetTester tester, int keycode) async {
  debugPrint('CAMSTEAD_KEY $keycode');
  await pumpFor(tester, const Duration(milliseconds: 1500));
}

/// After "Open cameras": an owner of a fresh hub first sees "Away from home"
/// (ADR 0014). QA keeps the hub home only unless [mode] says otherwise.
Future<void> finishAwaySetup(
  WidgetTester tester, {
  String mode = 'away.off',
}) async {
  final end = DateTime.now().add(const Duration(seconds: 10));
  while (DateTime.now().isBefore(end)) {
    await tester.pump(const Duration(milliseconds: 100));
    if (find.byKey(const Key('away.continue')).evaluate().isNotEmpty) {
      await pumpFor(tester, const Duration(seconds: 1));
      await tester.tap(find.byKey(Key(mode)));
      await pumpFor(tester, const Duration(milliseconds: 500));
      await tester.tap(find.byKey(const Key('away.continue')));
      await pumpFor(tester, const Duration(seconds: 2));
      return;
    }
    // Not an owner (or an older flow): straight to the cameras.
    if (find.byKey(const Key('pair.open')).evaluate().isEmpty) return;
    await Future<void>.delayed(const Duration(milliseconds: 100));
  }
}

/// After a camera's address: one on its factory login (a reset Reolink:
/// admin, no password) is added at once; any other asks for its password.
/// True when it was added without asking.
Future<bool> addedOnFactoryLogin(
  WidgetTester tester, {
  Duration timeout = const Duration(seconds: 60),
}) async {
  await waitFor(
    tester,
    find.byWidgetPredicate(
      (w) =>
          w.key == const Key('add.password') || w.key == const Key('add.done'),
    ),
    timeout: timeout,
  );
  return find.byKey(const Key('add.done')).evaluate().isNotEmpty;
}

/// The camera's user in journeys against a real camera:
/// `--dart-define=CAM_USER=…` (default admin), with its `CAM_PASS`.
const camUser = String.fromEnvironment('CAM_USER', defaultValue: 'admin');

/// Add camera's password step, after [addedOnFactoryLogin] said no: the
/// user name when it isn't admin (the field starts as admin), the password
/// when there is one, then Add.
Future<void> submitCameraLogin(
  WidgetTester tester, {
  required String password,
  String user = camUser,
}) async {
  if (user.isNotEmpty && user != 'admin') {
    await tester.enterText(find.byKey(const Key('add.username')), user);
  }
  if (password.isNotEmpty) {
    await tester.enterText(find.byKey(const Key('add.password')), password);
  }
  await tester.tap(find.byKey(const Key('add.submit')));
}

/// Welcome's "Get started" on a computer that can be the hub. macOS first
/// says why it will ask for Local Network, Windows for its firewall
/// (os_prompts.dart); Continue, after a picture of the sheet as [shotName].
/// True when a sheet showed (once per computer: then it's remembered).
/// [onSheet] runs while the sheet shows, before Continue.
Future<bool> startThisComputer(
  WidgetTester tester, {
  String shotName = '01b_os_prompt',
  void Function()? onSheet,
}) async {
  await tapOn(tester, find.byKey(const Key('welcome.start')));
  final sheet = find.byKey(const Key('osPrompt.continue'));
  for (var i = 0; i < 30 && sheet.evaluate().isEmpty; i++) {
    await pumpFor(tester, const Duration(milliseconds: 100));
  }
  if (sheet.evaluate().isEmpty) return false;
  await pumpFor(tester, const Duration(milliseconds: 800));
  await shot(tester, shotName);
  onSheet?.call();
  await tapOn(tester, sheet);
  return true;
}
