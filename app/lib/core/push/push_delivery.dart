import 'dart:convert';
import 'dart:typed_data';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/db/app_database.dart';
import 'package:camstead/core/hub/hub_store.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_actions.dart';
import 'package:camstead/core/push/alert_launch.dart';
import 'package:camstead/core/push/push_cipher.dart';
import 'package:camstead/core/push/push_picture.dart';
import 'package:camstead/core/push/ring_sound.dart';
import 'package:camstead/core/push/unified_push.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:clock/clock.dart';
import 'package:crypto/crypto.dart';
import 'package:firebase_core/firebase_core.dart';
import 'package:firebase_messaging/firebase_messaging.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';

export 'package:camstead/core/push/ring_sound.dart' show RingAlerts;

/// Registered before runApp. A background isolate resolves only local
/// paired hubs and keys; it never opens cameras or sends their data to FCM.
@pragma('vm:entry-point')
Future<void> receiveBackgroundPush(RemoteMessage message) async {
  if (!const bool.fromEnvironment('ENABLE_PUSH')) return;
  WidgetsFlutterBinding.ensureInitialized();
  await Firebase.initializeApp();
  await _deliverInBackground(message.data);
}

/// `main(['--unifiedpush-bg'])`: the UnifiedPush plugin started the app for
/// a message while it was closed. Shows it, never draws the app.
Future<void> receiveUnifiedPushInBackground() async {
  WidgetsFlutterBinding.ensureInitialized();
  await UnifiedPushChannel.listen(onData: _deliverInBackground);
}

/// A notification button's engine (Android) stays in its process, and the
/// UnifiedPush plugin takes that process for an app that listens: make the
/// engine show alerts too. Nothing happens where there is no UnifiedPush.
Future<void> listenForUnifiedPushHere() async {
  if (!PlatformCaps.current.unifiedPush) return;
  try {
    await UnifiedPushChannel.listen(onData: _deliverInBackground);
  } on Object {
    Log.w('push', 'UnifiedPush unavailable in the button engine');
  }
}

Future<void> _deliverInBackground(Map<String, dynamic> data) async {
  final db = AppDatabase.open();
  try {
    final secrets = SecureSecretStore();
    final store = HubStore(dao: db.hubsDao, secrets: secrets);
    final delivery = PushDelivery(
      cipher: PushCipher(secrets, clock: const Clock()),
      hubIds: () async => (await store.all()).map((h) => h.id).toList(),
      helperOf: (id) => helperOf(store, id),
      hubName: (id) => hubNameOf(store, id),
      snoozes: (id) => snoozesOn(store, id),
      pictures: PictureFetcher(),
    );
    await delivery.initialize();
    await delivery.receive(data);
  } on Object {
    // Never print payloads or platform exceptions with registration tokens.
  } finally {
    await db.close();
  }
}

/// Settings → App lock → "Hide pictures on the lock screen" (ADR 0009),
/// `'false'` when off. In secure storage because background deliveries
/// already read it; unset means on, as before the setting existed.
const hideLockScreenPicturesKey = 'push.hideLockScreenPictures';

/// How a doorbell ring shows on Android: the Doorbell channel (the phone's
/// ringtone, or the [sound] this phone picked on that sound's own channel,
/// ADR 0119; on top of other alerts, category call), with Answer (opens
/// the app) and Dismiss. [quiet] in the phone's quiet hours: listed, no
/// sound. Pictures as [eventNotificationDetails].
AndroidNotificationDetails ringNotificationDetails({
  required String channelName,
  required String answer,
  required String dismiss,
  required bool hidePictures,
  bool quiet = false,
  Uint8List? picture,
  RingSound? sound,
}) {
  final own = sound != null && sound.onAndroid;
  return AndroidNotificationDetails(
    RingAlerts.channelFor(sound),
    channelName,
    importance: Importance.max,
    priority: Priority.max,
    category: AndroidNotificationCategory.call,
    sound: UriAndroidNotificationSound(own ? sound.uri! : RingAlerts.ringtone),
    audioAttributesUsage: AudioAttributesUsage.notificationRingtone,
    silent: quiet,
    onlyAlertOnce: true,
    visibility: hidePictures
        ? NotificationVisibility.private
        : NotificationVisibility.public,
    largeIcon: picture == null ? null : ByteArrayAndroidBitmap(picture),
    styleInformation: picture == null
        ? null
        : BigPictureStyleInformation(
            ByteArrayAndroidBitmap(picture),
            hideExpandedLargeIcon: true,
          ),
    actions: [
      AndroidNotificationAction(
        RingAlerts.answer,
        answer,
        showsUserInterface: true,
      ),
      AndroidNotificationAction(RingAlerts.dismiss, dismiss),
    ],
  );
}

/// What a tap on an alert, or one of its actions, opens.
sealed class PushOpen {
  const PushOpen(this.hubId);
  final String hubId;

  /// From an alert's payload ([PushDelivery.payloadOf]) and the action
  /// tapped (null: the alert itself). A ring opens its camera: talking from
  /// Answer, the microphone off from the alert; Dismiss and "Snooze 1 hour"
  /// open nothing.
  static PushOpen? parse(String payload, {String? action}) {
    if (action == RingAlerts.dismiss || action == EventAlerts.snooze) {
      return null;
    }
    try {
      final json = asJson(jsonDecode(payload));
      final hubId = json['hubId'] as String;
      if (json['open'] == PushDelivery.openPairRequests) {
        return OpenPairRequests(hubId);
      }
      final event = HubEvent.fromJson(asJson(json['event']));
      if (action == EventAlerts.settings ||
          json['open'] == PushDelivery.openCameraAlerts) {
        return OpenCameraAlerts(
          hubId,
          event.cameraId,
          cameraName: json['cameraName'] as String? ?? '',
        );
      }
      return json['ring'] == true
          ? AnswerRing(
              hubId,
              event,
              talk: action == RingAlerts.answer,
              picture: PushPicture.fromJson(json['picture']),
            )
          : OpenEvent(
              hubId,
              event,
              cameraName: json['cameraName'] as String? ?? '',
              picture: PushPicture.fromJson(json['picture']),
            );
    } on Object {
      return null;
    }
  }
}

/// An ordinary alert: its event, with the camera's name and the picture the
/// alert carried, both shown by the event page before the hub answers.
final class OpenEvent extends PushOpen {
  const OpenEvent(
    super.hubId,
    this.event, {
    this.cameraName = '',
    this.picture,
  });
  final HubEvent event;
  final String cameraName;

  /// The alert's picture at the helper (ADR 0019, 0023).
  final PushPicture? picture;
}

/// A doorbell ring: its camera's live view (ADR 0023). Answer talks at
/// once; a tap on the alert itself looks first, the microphone off
/// (2026-12-17).
final class AnswerRing extends PushOpen {
  const AnswerRing(super.hubId, this.event, {this.talk = true, this.picture});
  final HubEvent event;

  /// Answer was tapped: talk at once.
  final bool talk;

  /// The ring's picture at the helper, shown until the video comes.
  final PushPicture? picture;
}

/// Someone asks to join the hub (ADR 0107): its requests.
final class OpenPairRequests extends PushOpen {
  const OpenPairRequests(super.hubId);
}

/// "Alert settings" under an alert, or what a snooze from one said: that
/// camera's alerts.
final class OpenCameraAlerts extends PushOpen {
  const OpenCameraAlerts(super.hubId, this.cameraId, {this.cameraName = ''});
  final String cameraId;
  final String cameraName;
}

/// iOS Settings' "Camstead Notification Settings": every camera's alerts.
final class OpenAlerts extends PushOpen {
  const OpenAlerts(super.hubId);
}

/// A hub's notice (someone rejoined as owner): an ordinary alert on its own
/// channel, private on a secure lock screen.
AndroidNotificationDetails noticeNotificationDetails({
  required String channelName,
}) => AndroidNotificationDetails(
  'hub_notices',
  channelName,
  importance: Importance.high,
  priority: Priority.high,
  visibility: NotificationVisibility.private,
);

/// How an event notification shows, with its [picture] when one came
/// (ADR 0019). With [hidePictures] Android keeps it private on a secure lock
/// screen (no words, no picture there; all of it once unlocked); without it
/// the notification may show in full there. [actions]: "Snooze 1 hour" and
/// "Alert settings" ([EventAlerts.android]).
AndroidNotificationDetails eventNotificationDetails({
  required String channelName,
  required bool hidePictures,
  List<AndroidNotificationAction>? actions,
  Uint8List? picture,
}) {
  return AndroidNotificationDetails(
    'camera_events',
    channelName,
    importance: Importance.high,
    priority: Priority.high,
    // The picture replaces the alert without a second sound.
    onlyAlertOnce: true,
    visibility: hidePictures
        ? NotificationVisibility.private
        : NotificationVisibility.public,
    largeIcon: picture == null ? null : ByteArrayAndroidBitmap(picture),
    styleInformation: picture == null
        ? null
        : BigPictureStyleInformation(
            ByteArrayAndroidBitmap(picture),
            hideExpandedLargeIcon: true,
          ),
    actions: actions,
  );
}

class PushDelivery {
  PushDelivery({
    required this.cipher,
    required this.hubIds,
    this.helperOf,
    this.hubName,
    this.snoozes,
    this.pictures,
  });
  final PushCipher cipher;
  final Future<List<String>> Function() hubIds;

  /// A paired hub's name, for its notices.
  final Future<String?> Function(String hubId)? hubName;

  /// The helper this phone knows for a hub: where its alert pictures wait.
  final Future<String?> Function(String hubId)? helperOf;

  /// Whether a snooze holds on a hub ([EventAlerts.snoozes]): its alerts then
  /// have "Snooze 1 hour".
  final Future<bool> Function(String hubId)? snoozes;
  final PictureFetcher? pictures;
  final notifications = FlutterLocalNotificationsPlugin();

  /// Android: the plugin, and what a tap (or a button) opens. iOS: only the
  /// buttons ([iosCategories]: a ring's, an alert's); the notification
  /// extension shows alerts, and Firebase reports the taps.
  ///
  /// [launch]: the alert that started the app, opened already. When Android
  /// makes the closed app's screen again for a tap, the plugin keeps that tap
  /// as what started the app and reports it too: the report waits in the
  /// engine until this listens, so it comes before this ends, and is dropped.
  /// A tap after that is a new one, the same alert's included. Without a
  /// [launch] the report is the only one read: what the plugin says started
  /// the app may be a tap it has reported.
  Future<void> initialize({
    void Function(PushOpen open)? onTap,
    AlertLaunch? launch,
    List<DarwinNotificationCategory> iosCategories = const [],
  }) async {
    var opened = launch;
    void open(NotificationResponse response) {
      final payload = response.payload;
      if (payload == null) return;
      if (opened?.isResponse(response) ?? false) {
        opened = null;
        return;
      }
      final what = PushOpen.parse(payload, action: response.actionId);
      if (what != null) onTap?.call(what);
    }

    await notifications.initialize(
      settings: InitializationSettings(
        android: const AndroidInitializationSettings('ic_stat_camstead'),
        // Only the categories: Firebase asks for permission, and the
        // extension shows the alerts.
        iOS: DarwinInitializationSettings(
          requestAlertPermission: false,
          requestBadgePermission: false,
          requestSoundPermission: false,
          notificationCategories: iosCategories,
        ),
      ),
      onDidReceiveNotificationResponse: open,
      onDidReceiveBackgroundNotificationResponse: alertActionInBackground,
    );
    opened = null;
  }

  /// The alert's id on Android: stable per hub and event, so a duplicate
  /// delivery replaces it and the ring sheet can clear it.
  static int notificationId(String hubId, String eventId) {
    final digest = sha256.convert(utf8.encode('$hubId:$eventId')).bytes;
    return ((digest[0] << 24) |
            (digest[1] << 16) |
            (digest[2] << 8) |
            digest[3]) &
        0x7fffffff;
  }

  /// Whether the event's alert is still in the shade.
  Future<bool> _shown(PushEvent event) async {
    try {
      final id = notificationId(event.hubId, event.event.id);
      final active = await notifications.getActiveNotifications();
      return active.any((n) => n.id == id);
    } on Object {
      return true;
    }
  }

  /// Clears an event's alert (a ring answered or dismissed in the app).
  Future<void> clear(String hubId, String eventId) =>
      notifications.cancel(id: notificationId(hubId, eventId));

  /// Android 13+ asks before showing notifications (UnifiedPush; FCM asks
  /// through Firebase). Only after the app said why.
  Future<void> requestPermission() async {
    await notifications
        .resolvePlatformSpecificImplementation<
          AndroidFlutterLocalNotificationsPlugin
        >()
        ?.requestNotificationsPermission();
  }

  Future<bool> receive(Map<String, dynamic> data) async {
    if (data['v'] != '1' || data['ciphertext'] is! String) return false;
    for (final id in await hubIds()) {
      final event = await cipher.decrypt(data['ciphertext'] as String, id);
      if (event == null) {
        final notice = await cipher.notice(data['ciphertext'] as String, id);
        if (notice == null) continue;
        await _showNotice(notice);
        return true;
      }
      // Only paired hubs decrypt, including after the user forgets a hub.
      if (!(await hubIds()).contains(event.hubId)) return false;
      final l = AppLocalizationsEn();
      final hidePictures =
          await cipher.secrets.read(hideLockScreenPicturesKey) != 'false';
      final ring = event.ring;
      final actions = EventAlerts.android(
        l,
        snooze: await snoozes?.call(event.hubId) ?? false,
      );
      final sound = ring == null
          ? null
          : await RingSoundStore(cipher.secrets).read();
      Future<void> show([Uint8List? picture]) => notifications.show(
        id: notificationId(event.hubId, event.event.id),
        title: event.title(l),
        body: event.body,
        notificationDetails: NotificationDetails(
          android: ring != null
              ? ringNotificationDetails(
                  channelName: l.doorbellChannel,
                  answer: l.doorbellAnswer,
                  dismiss: l.doorbellDismiss,
                  hidePictures: hidePictures,
                  quiet: ring.quiet,
                  picture: picture,
                  sound: sound,
                )
              : eventNotificationDetails(
                  channelName: l.navHistory,
                  hidePictures: hidePictures,
                  picture: picture,
                  actions: actions,
                ),
        ),
        payload: payloadOf(event),
      );
      // The words at once; the picture, when it comes, in the same alert.
      await show();
      final (picture, fetcher) = (event.picture, pictures);
      if (picture != null && fetcher != null) {
        final helper = await helperOf?.call(event.hubId);
        final bytes = helper == null
            ? null
            : await fetcher.fetch(helper, picture);
        // Dismissed (or answered) while the picture came: showing it again
        // would bring the alert back, ringing.
        if (bytes != null && await _shown(event)) {
          await show(bytes);
          Log.i('push', 'alert picture shown (${bytes.length} bytes)');
        }
      }
      return true;
    }
    return false;
  }

  /// Android: what "Snooze 1 hour" did, where its alert was, without a
  /// sound. Done, it goes by itself; a tap opens the camera's alerts.
  Future<void> showSnooze(
    SnoozeAnswer answer, {
    required int id,
    required String payload,
  }) => notifications.show(
    id: id,
    title: answer.title,
    body: answer.body,
    notificationDetails: NotificationDetails(
      android: AndroidNotificationDetails(
        'camera_events',
        AppLocalizationsEn().navHistory,
        importance: Importance.high,
        priority: Priority.high,
        silent: true,
        timeoutAfter: answer.ok ? 15000 : null,
      ),
    ),
    payload: alertsPayload(payload),
  );

  /// An alert's payload ([payloadOf]) that opens its camera's alerts.
  static String alertsPayload(String payload) =>
      jsonEncode({...asJson(jsonDecode(payload)), 'open': openCameraAlerts});

  /// A payload's `open`: the camera's alerts.
  static const openCameraAlerts = 'cameraAlerts';

  /// "Owner rejoined" with who and which hub (contracts/push.md → Notices).
  Future<void> _showNotice(PushNotice notice) async {
    final l = AppLocalizationsEn();
    final hub = await hubName?.call(notice.hubId);
    await notifications.show(
      id: notificationId(notice.hubId, 'notice:${notice.at.toIso8601String()}'),
      title: noticeTitle(l, notice),
      body: noticeBody(l, notice, hub),
      notificationDetails: NotificationDetails(
        android: noticeNotificationDetails(channelName: l.homesNoticeChannel),
      ),
      payload: noticePayload(notice),
    );
  }

  /// What a tap on a notice opens: someone asking to join opens the hub's
  /// requests (ADR 0107); the others, the app.
  static String? noticePayload(PushNotice notice) =>
      notice.notice == PushNotice.pairRequest
      ? jsonEncode({'hubId': notice.hubId, 'open': openPairRequests})
      : null;

  /// A notice payload's `open`: the hub's access requests.
  static const openPairRequests = 'pairRequests';

  /// The words for a notice (unknown ones from a newer hub: generic).
  static String noticeTitle(AppLocalizations l, PushNotice notice) =>
      switch (notice.notice) {
        PushNotice.rejoined => l.homesNoticeRejoined,
        PushNotice.memberRejoined => l.homesNoticeMemberRejoined,
        // Access requests (ADR 0107).
        PushNotice.pairRequest => l.pairRequestsNotice,
        // Automations (ADR 0038): the rule's name.
        PushNotice.automation when notice.deviceName.isNotEmpty =>
          notice.deviceName,
        PushNotice.automation => l.automationsNoticeTitle,
        // The setup guide's test.
        PushNotice.test => l.onboardingTestTitle,
        _ => l.homesNoticeOther,
      };

  /// Under the title: who, and which hub; an automation's is the hub.
  static String noticeBody(
    AppLocalizations l,
    PushNotice notice,
    String? hub,
  ) => switch (notice.notice) {
    PushNotice.automation => hub ?? l.automationsNoticeTitle,
    PushNotice.test => hub ?? l.onboardingTestBody,
    _ => hub == null ? notice.deviceName : '${notice.deviceName} · $hub',
  };

  /// iOS: the system showed the alert (the notification extension wrote
  /// it); a tap gives back the encrypted message. The tap payload, or null
  /// when no paired hub can read it. Any age, the alert may be old.
  Future<String?> opened(Map<String, dynamic> data) async {
    if (data['v'] != '1' || data['ciphertext'] is! String) return null;
    for (final id in await hubIds()) {
      final event = await cipher.decrypt(
        data['ciphertext'] as String,
        id,
        anyAge: true,
      );
      if (event != null) return payloadOf(event);
      // A notice: someone asking to join opens the requests (ADR 0107).
      final notice = await cipher.notice(
        data['ciphertext'] as String,
        id,
        anyAge: true,
      );
      if (notice != null) return noticePayload(notice);
    }
    return null;
  }

  /// What a tap on an alert opens ([PushOpen.parse]).
  static String payloadOf(PushEvent event) => jsonEncode({
    'hubId': event.hubId,
    'event': event.event.toJson(),
    'cameraName': event.cameraName,
    if (event.ring != null) 'ring': true,
    // The picture, shown at once by the page the tap opens (a ring's
    // while its video connects, an event's while the hub is reached); the
    // alert that holds this already shows it.
    if (event.picture != null)
      'picture': {'id': event.picture!.id, 'key': event.picture!.key},
  });
}

/// A paired hub's name on this phone, or null.
Future<String?> hubNameOf(HubStore store, String hubId) async {
  for (final h in await store.all()) {
    if (h.id == hubId) return h.name;
  }
  return null;
}

/// Whether a paired hub's alerts can be snoozed from their buttons.
Future<bool> snoozesOn(HubStore store, String hubId) async {
  for (final h in await store.all()) {
    if (h.id == hubId) return EventAlerts.snoozes(h);
  }
  return false;
}

/// The helper this phone learned from a paired hub (where its alert
/// pictures wait), or null.
Future<String?> helperOf(HubStore store, String hubId) async {
  for (final h in await store.all()) {
    if (h.id == hubId) return h.helperUrl;
  }
  return null;
}
