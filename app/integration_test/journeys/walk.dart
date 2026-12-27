import 'dart:async';
import 'dart:io';

import 'package:camstead/bootstrap.dart';
import 'package:camstead/core/design/cs_button.dart';
import 'package:camstead/core/design/cs_toast.dart';
import 'package:camstead/core/di/core_module.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/nearby_hubs.dart';
import 'package:camstead/core/hub/phone_hub_key.dart';
import 'package:camstead/core/legal/terms.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_permission.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:shared_preferences/shared_preferences.dart';
import 'package:video_player_media_kit/video_player_media_kit.dart';

import '../support.dart' hide waitFor;
import '../support.dart' as support;
import 'fakes.dart';
import 'world.dart';

/// One person with the app in their hand: what they tap and read. The app
/// is the real one (prepareApp: its get_it, router, repositories, database
/// and keyring); only [store], [permission] and [sharer] are stand-ins.
class Walk {
  Walk(this.tester, this.world);
  final WidgetTester tester;
  final World world;

  final store = FakeStore();
  final PhonePermission permission = PhonePermission();
  final sharer = RecordingSharer();

  /// Exceptions the app threw, whoever caught them (main.dart).
  final List<String> thrown = [];

  /// Web pages the app opened.
  final List<Uri> pages = [];

  /// Toasts shown, oldest first ("text" or "text x2" when repeated).
  final List<CsToastMessage> toasts = [];
  int _repeats = 1;

  /// The most times one toast was counted up.
  int get mostRepeats => _repeats;

  PlatformCaps caps = const PhoneCaps();

  /// The hubs on "this Wi-Fi" (contracts/homes.md §2a): none unless a
  /// journey says ([atHome]). Never this machine's real network.
  NearbyHubFinder nearby = NearbyHubFinder(hosts: () async => const []);

  /// This phone is on [hub]'s network.
  void atHome(TestHub hub) => nearby = NearbyHubFinder(
    ports: [hub.port],
    hosts: () async => const ['127.0.0.1'],
  );

  String? _step;
  DateTime _since = DateTime.now();

  /// Names what comes next; a failure is reported with it.
  void step(String name) {
    final took = DateTime.now().difference(_since).inMilliseconds;
    if (_step != null) debugPrint('  .. $_step ($took ms)');
    _step = name;
    _since = DateTime.now();
  }

  String? get currentStep => _step;

  /// Starts the app as a phone would: an iPhone 17 Pro's size. [terms] is
  /// the terms version this device agreed to (this build's unless said;
  /// null: none), so the agreement stays out of journeys about something
  /// else. [offerSignIn]: a first run, which asks whether to sign in.
  Future<void> launch({
    bool freeMonth = false,
    String? terms = kTermsVersion,
    bool offerSignIn = false,
  }) async {
    PlatformCaps.debugOverride(caps);
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = const Size(402, 874);
    VideoPlayerMediaKit.ensureInitialized(linux: true);
    FakeStore.offerFreeMonth(tester, eligible: freeMonth);
    Future<bool> opened(Uri uri) async {
      pages.add(uri);
      return true;
    }

    Links.opener = opened;
    Links.externalOpener = opened;
    await tester.pumpWidget(const SizedBox.shrink());
    await GetIt.I.reset();
    GetIt.I
      ..registerSingleton<AlertPermission>(permission)
      ..registerSingleton<NearbyHubFinder>(nearby);
    await (await SharedPreferences.getInstance()).setBool(
      LocalPrefs.kLockOffered,
      true,
    );
    await (await SharedPreferences.getInstance()).setBool(
      LocalPrefs.kSignInOffered,
      !offerSignIn,
    );
    final prefs = await SharedPreferences.getInstance();
    if (terms == null) {
      await prefs.remove(LocalPrefs.kTermsVersion);
    } else {
      await prefs.setString(LocalPrefs.kTermsVersion, terms);
    }
    final app = await prepareApp(
      Env(
        name: 'journeys',
        devMenu: true,
        demoLiveEvents: false,
        cloudUrl: Run.cloud,
        rendezvousUrl: Run.cloud,
      ),
      overrides: CoreOverrides(
        sharer: sharer,
        hubKeyVault: MemoryHubKeyVault(),
      ),
    );
    CsToastController.global
      ..reset()
      ..removeListener(_toast)
      ..addListener(_toast);
    await tester.pumpWidget(app);
    await wait(const Duration(seconds: 1));
  }

  void _toast() {
    final c = CsToastController.global;
    final now = c.current;
    if (now == null) return;
    if (toasts.isEmpty || toasts.last.id != now.id) {
      toasts.add(now);
      debugPrint(
        '  toast: ${now.text}'
        '${now.actionLabel == null ? '' : ' [${now.actionLabel}]'}',
      );
    }
    if (c.repeat > _repeats) _repeats = c.repeat;
  }

  /// Toasts that ask the person to do something and give no button for
  /// it: a dead end, unless [askAllowed] explains why.
  List<String> get asksWithoutWay => [
    for (final t in toasts)
      if (t.actionLabel == null &&
          asks(t.text) &&
          !askAllowed.any(t.text.startsWith))
        t.text,
  ];

  static String _said(CsToastMessage? t) => t == null
      ? 'none'
      : t.actionLabel == null
      ? '"${t.text}" (no button)'
      : '"${t.text}" [${t.actionLabel}]';

  // ---- where it is -----------------------------------------------------

  GoRouter get router => GetIt.I<GoRouter>();
  HubSessions get sessions => GetIt.I<HubSessions>();
  PlansCubit get plans => GetIt.I<PlansCubit>();

  String get location {
    final m = router.routerDelegate.currentConfiguration;
    return m.isEmpty ? '' : m.last.matchedLocation;
  }

  /// What a person can read on the screen now, top to bottom.
  List<String> get words {
    final size = tester.view.physicalSize / tester.view.devicePixelRatio;
    final found = <(double, String)>[];
    for (final e in find.byType(RichText).evaluate()) {
      final box = e.renderObject;
      if (box is! RenderBox || !box.attached || !box.hasSize) continue;
      final at = box.localToGlobal(Offset.zero);
      if (at.dy > size.height || at.dy + box.size.height < 0) continue;
      if (at.dx > size.width || at.dx + box.size.width < 0) continue;
      final text = (e.widget as RichText).text.toPlainText().trim();
      // Icons are text too: one private-use character.
      if (text.isEmpty || text.runes.every((r) => r >= 0xE000)) continue;
      found.add((at.dy, text));
    }
    found.sort((a, b) => a.$1.compareTo(b.$1));
    return [for (final f in found) f.$2];
  }

  // ---- what it does ----------------------------------------------------

  Future<void> wait(Duration d) => pumpFor(tester, d);

  static Finder key(String k) => find.byKey(Key(k));
  bool shows(String k) => key(k).evaluate().isNotEmpty;

  Never _fail(String what) => throw TestFailure(
    '$what\n  step: ${_step ?? 'start'}\n  at: $location\n'
    '  last toast: ${_said(toasts.lastOrNull)}\n'
    '  on screen: ${words.take(40).join(' | ')}',
  );

  Future<void> until(
    String what,
    FutureOr<bool> Function() test, {
    int seconds = 20,
  }) async {
    final end = DateTime.now().add(Duration(seconds: seconds));
    while (DateTime.now().isBefore(end)) {
      if (await test()) return;
      await wait(const Duration(milliseconds: 150));
    }
    _fail('waited $seconds s for $what');
  }

  Future<void> see(String k, {int seconds = 20}) =>
      until('"$k"', () => shows(k), seconds: seconds);

  Future<void> read(Pattern text, {int seconds = 20}) => until(
    'the words "${text is RegExp ? text.pattern : text}"',
    () => find.textContaining(text).evaluate().isNotEmpty,
    seconds: seconds,
  );

  /// [text] shows where a finger can reach it.
  bool isTappable(String text) =>
      find.text(text).hitTestable().evaluate().isNotEmpty;

  void expectThat(String what, {required bool holds}) {
    if (!holds) _fail(what);
  }

  /// Scrolls to [k] if it has to, then taps it where a finger would.
  Future<void> tap(String k, {int seconds = 20}) =>
      tapFinder(key(k), '"$k"', seconds: seconds);

  /// The button inside the card [k] (a plan's).
  Future<void> tapIn(String k, {int seconds = 20}) => tapFinder(
    find.descendant(of: key(k), matching: find.byType(CsButton)),
    'the button in "$k"',
    seconds: seconds,
  );

  Future<void> tapText(String text, {int seconds = 20}) =>
      tapFinder(find.text(text), 'the words "$text"', seconds: seconds);

  Future<void> tapFinder(Finder f, String what, {int seconds = 20}) async {
    final end = DateTime.now().add(Duration(seconds: seconds));
    var tries = 0;
    while (true) {
      if (f.evaluate().isNotEmpty) {
        await Scrollable.ensureVisible(f.evaluate().first, alignment: 0.5);
        await wait(const Duration(milliseconds: 350));
        final hit = f.hitTestable();
        if (hit.evaluate().isNotEmpty) {
          await tester.tap(hit.first, warnIfMissed: false);
          await wait(const Duration(milliseconds: 400));
          return;
        }
      } else if (++tries % 8 == 0) {
        await _scrollOn();
      }
      if (DateTime.now().isAfter(end)) _fail('could not tap $what');
      await wait(const Duration(milliseconds: 150));
    }
  }

  /// Lists build lazily: a screen further, and from the top at the end.
  Future<void> _scrollOn() async {
    final lists = find.byType(Scrollable).hitTestable().evaluate();
    for (final e in lists) {
      final s = (e as StatefulElement).state as ScrollableState;
      final p = s.position;
      if (p.axis != Axis.vertical || !p.hasContentDimensions) continue;
      if (p.maxScrollExtent <= 0) continue;
      p.jumpTo(
        p.pixels >= p.maxScrollExtent
            ? 0
            : (p.pixels + 400).clamp(0, p.maxScrollExtent),
      );
      await wait(const Duration(milliseconds: 250));
      return;
    }
  }

  /// Pulls the page's list down, as a thumb does to refresh it.
  Future<void> pullToRefresh() async {
    final list = find.byType(Scrollable).hitTestable();
    if (list.evaluate().isEmpty) return;
    await tester.fling(list.first, const Offset(0, 400), 1200);
    await wait(const Duration(seconds: 2));
  }

  Future<void> type(String k, String text) async {
    await see(k);
    await tester.enterText(key(k), text);
    await wait(const Duration(milliseconds: 250));
  }

  /// Opens a page over this one, as a row or a link does.
  Future<void> open(String route) async {
    unawaited(router.push<void>(route));
    await wait(const Duration(milliseconds: 900));
  }

  /// A tab, or the first page.
  Future<void> go(String route) async {
    router.go(route);
    await wait(const Duration(milliseconds: 900));
  }

  Future<void> back() async {
    if (router.canPop()) router.pop();
    await wait(const Duration(milliseconds: 700));
  }

  Future<void> shot(String name) =>
      saveFrame(tester, '${Run.dir}/shots/$name.png');

  // ---- what most journeys start with -----------------------------------

  /// Welcome, Pair hub, the link pasted: this phone is in.
  Future<void> pair(String link) async {
    step('pair with the hub');
    await go(AppRoutes.pair);
    await until('Pair', () => shows('pair.paste') || shows('pair.link'));
    // No camera to scan with: it opens on the link already.
    if (!shows('pair.link')) await tap('pair.paste');
    await type('pair.link', link);
    await wait(const Duration(milliseconds: 600));
    await tap('pair.submit');
    await see('pair.open', seconds: 40);
    await tap('pair.open');
  }

  /// The one question a new owner gets: away from home. [choice] is
  /// `camstead` or `off`.
  Future<void> answerAway(String choice) async {
    step('answer Away from home: $choice');
    await see('away.continue');
    await tap('away.$choice');
    await tap('away.continue');
    await until('the cameras', () => location == AppRoutes.cameras);
  }

  /// Settings, Account, an email code.
  Future<void> signIn(String email) async {
    step('sign in');
    await open(AccountPaths.account);
    await codeSignIn(email);
    await see('account.signedIn');
  }

  /// The email and its code, from wherever a sign-in shows.
  Future<void> codeSignIn(String email) async {
    await tap('account.email');
    await type('email.address', email);
    await tap('email.send');
    await type('email.code', World.code);
  }

  /// Settings, Hub, Account: the hub becomes this account's.
  Future<void> linkHub() async {
    step('link the hub to the account');
    await open('/settings/hub');
    // The row answers once the hub's account state has loaded.
    await until('the link question', () async {
      if (!shows('hub.accountConfirm')) await tap('hub.account');
      await wait(const Duration(seconds: 1));
      return shows('hub.accountConfirm');
    });
    await tap('hub.accountConfirm');
    await until(
      'the hub linked',
      () async =>
          (await sessions.active!.accountLink()).valueOrNull?.linked ?? false,
    );
    await back();
  }
}

/// Words that ask for something: "Link this hub…", "Turn on…", "Sign in…".
bool asks(String text) => RegExp(
  '^(Link|Sign in|Turn on|Set up|Add|Pair|Allow|Open|Update|Choose|Buy|'
  r'Upgrade|Ask|Enable|Subscribe)\b|\bfirst\b',
).hasMatch(text);

/// Asking without a button, on purpose. Each with its reason.
const askAllowed = <String>[
  // "Link" the noun: the link is on the clipboard.
  'Link copied',
  // Ask's own empty page: the question field is right under it.
  'Ask about your days',
];

/// A screenshot of what went wrong, next to the journey's log.
Future<void> failureShot(WidgetTester tester) =>
    support.saveFrame(tester, '${Run.dir}/failure.png');

/// Keeps `dart:io` used by journeys that read the hub's folder.
bool exists(String path) =>
    File(path).existsSync() || Directory(path).existsSync();
