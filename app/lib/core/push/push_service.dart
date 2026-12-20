import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_actions.dart';
import 'package:camstead/core/push/alert_launch.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/push_picture.dart';
import 'package:camstead/core/push/push_share.dart';
import 'package:camstead/core/push/ring_sound.dart';
import 'package:camstead/core/push/unified_push.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:firebase_core/firebase_core.dart';
import 'package:firebase_messaging/firebase_messaging.dart';
import 'package:flutter/widgets.dart';

/// Optional, account-free push. Startup never waits for Google or a hub.
/// Android: with a UnifiedPush distributor installed (ntfy…) the hub sends
/// to it directly and Google isn't used; otherwise FCM through the helper's
/// relay when the build has it ([fcm]). iOS: FCM (APNs underneath), and the
/// notification extension writes each alert from what [share] holds.
/// Failed registration retries, and a new token or endpoint updates every
/// hub.
class PushService with WidgetsBindingObserver {
  PushService({
    required this.sessions,
    required this.store,
    required this.cipher,
    required this.openHub,
    required this.onTap,
    this.fcm = true,
    this.unifiedPush,
    this.share,
    this.firebaseOptions,
    this.launch,
    this.retryDelay = const Duration(seconds: 30),
    @visibleForTesting Future<bool> Function()? startFcm,
    @visibleForTesting Future<String?> Function()? fcmToken,
    @visibleForTesting Future<void> Function()? askFcm,
  }) {
    _startFcm = startFcm ?? _startFirebase;
    _fcmToken = fcmToken ?? _firebaseToken;
    _askFcm = askFcm ?? _askFirebase;
    delivery = PushDelivery(
      cipher: cipher,
      hubIds: () async => (await store.all()).map((h) => h.id).toList(),
      helperOf: (id) => helperOf(store, id),
      hubName: (id) => hubNameOf(store, id),
      snoozes: (id) => snoozesOn(store, id),
      pictures: PictureFetcher(),
    );
  }
  final HubSessions sessions;
  final HubStore store;
  final PushCipher cipher;
  final HubRepository Function(PairedHub hub, String token) openHub;

  /// A tap on an alert or its Answer: the event, or a ring's camera.
  final void Function(PushOpen open) onTap;

  /// The build has Firebase (`ENABLE_PUSH`).
  final bool fcm;
  final UnifiedPushChannel? unifiedPush;

  /// iOS: what the notification extension reads; kept in step with the
  /// paired hubs. Null on Android.
  final PushShare? share;

  /// iOS: Firebase's identifiers (no config file in the bundle).
  final FirebaseOptions? firebaseOptions;

  /// The alert that started the app, if one did ([opensAtLaunch]). The
  /// plugins report its tap too, later: it isn't opened again.
  final AlertLaunch? launch;

  /// iOS: the alert found by the last ask ([listenForTaps]).
  AlertLaunch? _missed;
  final Duration retryDelay;
  late final PushDelivery delivery;
  late final Future<bool> Function() _startFcm;
  late final Future<String?> Function() _fcmToken;
  late final Future<void> Function() _askFcm;
  final _received = StreamController<bool>.broadcast();

  /// A push arrived while the app was open: true when it was for a paired
  /// hub and is showing.
  Stream<bool> get received => _received.stream;
  final _subscriptions = <StreamSubscription<Object?>>[];
  final _registered = <String, PushAddress>{};
  Future<void>? _starting;
  Timer? _retry;
  PushAddress? _address;
  bool _closed = false;
  bool _ready = false;
  bool _usingUnifiedPush = false;
  bool _syncing = false;
  bool _syncAgain = false;
  bool _started = false;
  Future<void> _sharing = Future.value();

  void start() {
    if (!PlatformCaps.current.fcmPush || _closed || _started) {
      return;
    }
    _started = true;
    WidgetsBinding.instance.addObserver(this);
    sessions.addListener(_changed);
    if (share != null) unawaited(_listenIos());
    _changed();
  }

  void _changed() {
    if (_closed) return;
    if (share != null) unawaited(updateShare());
    if (sessions.hubs.isEmpty) return;
    if (_starting != null) _syncAgain = true;
    unawaited(_ensureStarted());
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.resumed) _changed();
  }

  Future<void> _show(Map<String, dynamic> data) async {
    try {
      // iOS shows it itself (the extension wrote it), in the foreground too.
      final shown = PlatformCaps.current.isIOS
          ? await delivery.opened(data) != null
          : await delivery.receive(data);
      if (!_received.isClosed) _received.add(shown);
    } on Object {
      Log.w('push', 'notification unavailable');
    }
  }

  /// What the alert that started the app opens: null when none did, or when
  /// it opens nothing (a hub forgotten since).
  Future<PushOpen?> opensAtLaunch() => _opens(launch);

  Future<PushOpen?> _opens(AlertLaunch? launch) async {
    if (launch == null) return null;
    try {
      final push = launch.push;
      final payload = push == null
          ? launch.payload
          : await delivery.opened(push);
      return payload == null
          ? null
          : PushOpen.parse(payload, action: launch.action);
    } on Object {
      Log.w('push', 'notification unavailable');
      return null;
    }
  }

  /// iOS: a tap on an alert (or a ring's Answer, its action identifier)
  /// gives back the encrypted message. The one that started the app is open
  /// already ([launch], or the last ask's).
  @visibleForTesting
  Future<void> tapped(RemoteMessage message) async {
    if (_openedAtLaunch(message.data)) return;
    try {
      final payload = await delivery.opened(message.data);
      final open = payload == null
          ? null
          : PushOpen.parse(payload, action: message.actionIdentifier);
      if (open != null) onTap(open);
    } on Object {
      Log.w('push', 'notification unavailable');
    }
  }

  /// iOS: the taps Firebase reports from now on, and before them one that
  /// came too late to be [launch] but before this listened. iOS may name the
  /// launch's own alert again there (the scene does, then the notification
  /// delegate): that one is open already.
  @visibleForTesting
  Future<void> listenForTaps(Stream<RemoteMessage> opened) async {
    final missed = await AlertLaunch.ask(last: true);
    if (_closed) return;
    _subscriptions.add(opened.listen(tapped));
    if (missed == null || _openedAtLaunch(missed.push ?? const {})) return;
    _missed = missed;
    if (await _opens(missed) case final open?) onTap(open);
  }

  bool _openedAtLaunch(Map<String, dynamic> push) =>
      (launch?.isFor(push) ?? false) || (_missed?.isFor(push) ?? false);

  /// iOS: "Snooze 1 hour" under an alert while the app runs, and iOS
  /// Settings' way in to the alerts (`ios/Runner/AlertActions.swift`; with
  /// the app closed, [alertActionsHeadless] snoozes).
  Future<void> _listenIos() async {
    alertActionsChannel.setMethodCallHandler((call) async {
      final data = (call.arguments as Map?)?.cast<String, dynamic>() ?? {};
      switch (call.method) {
        case 'snooze':
          final payload = await delivery.opened(data);
          return answerForIos(
            payload == null
                ? null
                : await snoozeFromAlert(store, payload, openHub: openHub),
          );
        case 'settings':
          await openAlertSettings(data);
      }
      return null;
    });
    try {
      // Asked for before this was listening: iOS Settings started the app.
      final data = await alertActionsChannel.invokeMapMethod<String, dynamic>(
        'takeSettings',
      );
      if (data != null) await openAlertSettings(data);
    } on Object {
      Log.w('push', 'alert settings unavailable');
    }
  }

  /// iOS Settings' "Camstead Notification Settings": the alerts of the
  /// camera whose alert it came from ([data], its push), else every camera's.
  Future<void> openAlertSettings(Map<String, dynamic> data) async {
    if (_openedAtLaunch(data)) return;
    final payload = await delivery.opened(data);
    final camera = payload == null
        ? null
        : PushOpen.parse(payload, action: EventAlerts.settings);
    if (camera != null) return onTap(camera);
    if (sessions.active?.hubId case final id?) onTap(OpenAlerts(id));
  }

  /// iOS: the push key and paired hubs, for the notification extension
  /// ([PushShare]). Cleared when no hub is left.
  Future<void> updateShare() => _sharing = _sharing.then((_) async {
    final share = this.share;
    if (share == null || _closed) return;
    try {
      final hubs = await store.all();
      final ids = hubs.map((h) => h.id).toList();
      await share.write(
        seed: ids.isEmpty ? '' : await cipher.seed(),
        hubIds: ids,
        l: AppLocalizationsEn(),
        helpers: {for (final h in hubs) h.id: ?h.helperUrl},
        noSnooze: [
          for (final h in hubs)
            if (!EventAlerts.snoozes(h)) h.id,
        ],
        hidePictures:
            await cipher.secrets.read(hideLockScreenPicturesKey) != 'false',
        ringSound: (await RingSoundStore(cipher.secrets).read())?.file,
      );
    } on Object {
      Log.w('push', 'alert details unavailable to the extension');
    }
  });

  Future<void> _ensureStarted() => _starting ??= () async {
    try {
      if (!_ready) {
        if (PlatformCaps.current.isAndroid) {
          await delivery.initialize(onTap: onTap, launch: launch);
        } else if (share != null) {
          // iOS: a ring's buttons and an alert's (the extension marks each).
          final l = AppLocalizationsEn();
          await delivery.initialize(
            iosCategories: [
              RingAlerts.iosCategory(
                answer: l.doorbellAnswer,
                dismiss: l.doorbellDismiss,
              ),
              ...EventAlerts.ios(l),
            ],
          );
        }
        if (_closed) return;
        if (await unifiedPush?.start(
              onAddress: (a) => unawaited(updateAddress(a)),
              onData: _show,
            ) ??
            false) {
          _usingUnifiedPush = true;
          _ready = true;
          // Asked only after the app says why ([askPermission]).
          Log.i('push', 'alerts through UnifiedPush');
        } else if (fcm) {
          if (!await _startFcm()) {
            // No token before the person allows alerts: asking for one makes
            // it. Allowing (here or in the system's settings) comes back
            // through [_changed].
            if (_syncAgain) _scheduleRetry();
            _syncAgain = false;
            return;
          }
        } else {
          return;
        }
      }
      if (!_usingUnifiedPush && _address == null) {
        final token = await _fcmToken();
        if (token != null) _address = PushAddress.fcm(token);
      }
      // UnifiedPush hands the endpoint over in a callback.
      if (_address == null && !_usingUnifiedPush) _scheduleRetry();
      await _sync();
    } on Object {
      Log.w('push', 'push setup unavailable; local cameras still work');
      _scheduleRetry();
    } finally {
      _starting = null;
    }
  }();

  Future<String?> _firebaseToken() async {
    if (PlatformCaps.current.isIOS) await _apnsReady();
    return await FirebaseMessaging.instance.getToken().timeout(
      const Duration(seconds: 15),
    );
  }

  /// iOS: FCM's token needs the APNs one, which comes shortly after
  /// permission. Without it getToken fails, and setup retries later.
  Future<void> _apnsReady() async {
    for (var i = 0; i < 20; i++) {
      if (await FirebaseMessaging.instance.getAPNSToken() != null) return;
      await Future<void>.delayed(const Duration(milliseconds: 500));
    }
  }

  /// Shows the system's "Allow notifications" (the setup guide's alerts
  /// sheet, Settings → Alerts: never at start), then carries on
  /// setting push up.
  Future<void> askPermission() async {
    if (fcm && !_usingUnifiedPush) {
      await _askFcm();
    } else {
      await delivery.requestPermission();
    }
    _changed();
  }

  Future<void> _askFirebase() async {
    await _firebase();
    await FirebaseMessaging.instance.requestPermission(
      providesAppNotificationSettings: true,
    );
  }

  Future<void> _firebase() async {
    if (Firebase.apps.isNotEmpty) return;
    await Firebase.initializeApp(options: firebaseOptions)
        .timeout(const Duration(seconds: 10));
  }

  /// False while the person hasn't allowed alerts. Until then Firebase makes
  /// no token by itself either (`FirebaseMessagingAutoInitEnabled` in
  /// `ios/Runner/Info.plist`, `firebase_messaging_auto_init_enabled` in
  /// the Android manifest).
  Future<bool> _startFirebase() async {
    await _firebase();
    if (_closed) return false;
    // Read, not asked: the app asks after saying why ([askPermission]).
    final settings = await FirebaseMessaging.instance.getNotificationSettings();
    if (settings.authorizationStatus != AuthorizationStatus.authorized &&
        settings.authorizationStatus != AuthorizationStatus.provisional) {
      return false;
    }
    // Allowed before the app offered iOS Settings a way in to its alerts:
    // asked again, iOS adds it and shows nothing.
    if (PlatformCaps.current.isIOS &&
        settings.providesAppNotificationSettings !=
            AppleNotificationSetting.enabled) {
      await FirebaseMessaging.instance.requestPermission(
        providesAppNotificationSettings: true,
      );
    }
    await FirebaseMessaging.instance.setAutoInitEnabled(true);
    if (_closed) return false;
    if (PlatformCaps.current.isIOS) {
      await FirebaseMessaging.instance
          .setForegroundNotificationPresentationOptions(
            alert: true,
            sound: true,
          );
      await listenForTaps(FirebaseMessaging.onMessageOpenedApp);
      final initial = await FirebaseMessaging.instance.getInitialMessage();
      if (initial != null) unawaited(tapped(initial));
    }
    _subscriptions
      ..add(FirebaseMessaging.onMessage.listen((m) => _show(m.data)))
      ..add(
        FirebaseMessaging.instance.onTokenRefresh.listen(
          (token) => unawaited(updateToken(token)),
          onError: (Object _) => Log.w('push', 'token refresh unavailable'),
        ),
      );
    _ready = true;
    return true;
  }

  void _scheduleRetry() {
    if (_closed) return;
    _retry?.cancel();
    _retry = Timer(retryDelay, () {
      if (_address != null) {
        unawaited(_sync());
      } else {
        _changed();
      }
    });
  }

  /// The provider the hubs were last told about (null before any).
  String? get registeredWith =>
      _registered.isEmpty ? null : _registered.values.last.provider;

  /// FCM token rotation updates registrations without generating a new
  /// device key.
  Future<void> updateToken(String token) async {
    if (token.isEmpty) return;
    await updateAddress(PushAddress.fcm(token));
  }

  /// A new token or UnifiedPush endpoint: tell every hub.
  Future<void> updateAddress(PushAddress address) async {
    if (_closed) return;
    _address = address;
    await _sync();
  }

  Future<void> _sync() async {
    if (_closed || _address == null) return;
    if (_syncing) {
      _syncAgain = true;
      return;
    }
    _syncing = true;
    _syncAgain = false;
    try {
      final address = _address!;
      final key = await cipher.publicKey();
      final hubs = await store.all();
      final targets = hubs.map((h) => '${h.id}:${h.deviceId}').toSet();
      _registered.removeWhere((target, _) => !targets.contains(target));
      for (final hub in hubs) {
        if (_closed) return;
        final target = '${hub.id}:${hub.deviceId}';
        if (_registered[target] == address) continue;
        final secret = await store.token(hub.id);
        if (secret == null) continue;
        // The hub this app has open registers on its own connection: a
        // repository of its own here opened a second session through the
        // helper at every launch away from home, beside the one the screens
        // were waiting for (2026-12-17).
        final active = sessions.active;
        final shared =
            !sessions.isDemo &&
            active != null &&
            active.hubId == hub.id &&
            sessions.activeHub?.deviceId == hub.deviceId;
        final repo = shared ? active : openHub(hub, secret);
        try {
          // Resolve LAN/remote with a read before the registration mutation.
          final reachable = await repo.hub();
          if (!reachable.isOk) {
            _scheduleRetry();
            continue;
          }
          final response = await repo.registerPush(
            PushRegistration(
              provider: address.provider,
              token: address.token,
              publicKey: key,
              webPush: address.webPush,
            ),
          );
          if (response.isOk) {
            _registered[target] = address;
            Log.i('push', 'device registered for alerts (${address.provider})');
          } else {
            _scheduleRetry();
          }
        } finally {
          if (!shared) await repo.dispose();
        }
      }
    } on Object {
      Log.w('push', 'registration unavailable');
      _scheduleRetry();
    } finally {
      _syncing = false;
      if (_syncAgain) _scheduleRetry();
      if (_address != null && _registered.values.any((a) => a != _address)) {
        _scheduleRetry();
      }
    }
  }

  Future<void> dispose() async {
    _closed = true;
    if (_started) WidgetsBinding.instance.removeObserver(this);
    sessions.removeListener(_changed);
    _retry?.cancel();
    for (final subscription in _subscriptions) {
      await subscription.cancel();
    }
    await _received.close();
  }
}
