import 'dart:async';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/push/alert_actions.dart';
import 'package:camstead/core/router/transitions.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_local_notifications/flutter_local_notifications.dart';

/// The alert whose tap (or button) started the closed app. Asked before
/// anything is drawn, so the alert's page can be the first thing on screen
/// ([openFromLaunch]); Firebase and the plugins report the same tap later,
/// after their own setup.
final class AlertLaunch {
  const AlertLaunch({this.push, this.payload, this.action});

  /// iOS: the push, still encrypted.
  final Map<String, dynamic>? push;

  /// Android: the alert's own payload (`PushDelivery.payloadOf`).
  final String? payload;

  /// The button tapped; null: the alert itself.
  final String? action;

  /// Null when no alert started the app. It reads what the system already
  /// told the app: no Firebase, no permission, no token.
  ///
  /// iOS may report a button (a ring's Answer) after the first ask, so it is
  /// asked again before anything is drawn, and a [last] time as Firebase's
  /// taps are listened to: after that they come through Firebase alone.
  static Future<AlertLaunch?> ask({bool last = false}) async {
    try {
      if (PlatformCaps.current.isIOS) {
        final push = await alertActionsChannel.invokeMapMethod<String, dynamic>(
          'launch',
          last,
        );
        return push == null
            ? null
            : AlertLaunch(push: push, action: push['action'] as String?);
      }
      final details = await FlutterLocalNotificationsPlugin()
          .getNotificationAppLaunchDetails();
      final response = details?.notificationResponse;
      if (details == null ||
          !details.didNotificationLaunchApp ||
          response?.payload == null) {
        return null;
      }
      return AlertLaunch(payload: response!.payload, action: response.actionId);
    } on Object {
      Log.w('push', 'what started the app is unavailable');
      return null;
    }
  }

  /// Android: whether a tap the plugin reports is this one.
  bool isResponse(NotificationResponse response) =>
      payload != null &&
      payload == response.payload &&
      action == response.actionId;

  /// iOS: whether a tap reported later, with its push [data], is this one.
  bool isFor(Map<String, dynamic> data) =>
      push?['ciphertext'] != null && push!['ciphertext'] == data['ciphertext'];
}

/// How long the launch screen may wait for an alert's page, at most.
@visibleForTesting
Duration launchLimit = const Duration(milliseconds: 1500);

/// Opens an alert's page while the launch screen is still up, so nothing of
/// the app shows before it: [open] puts the page over the first one (Back
/// goes there) and says whether it did, [onTop] whether it is drawn there.
/// Called before `runApp`. The launch screen goes at once when there is
/// nothing to open, and after [launchLimit] whatever happens.
///
/// With [hold] false (the app is locked) the app draws as always, and [open]
/// waits for the person by itself.
void openFromLaunch({
  required Future<bool> Function() open,
  required bool Function() onTop,
  required bool hold,
}) {
  final binding = WidgetsBinding.instance;
  var held = hold;
  Timer? timer;
  void show() {
    if (!held) return;
    held = false;
    timer?.cancel();
    pagesOpenAtOnce = false;
    binding.allowFirstFrame();
  }

  if (held) {
    binding.deferFirstFrame();
    pagesOpenAtOnce = true;
    timer = Timer(launchLimit, () {
      Log.w('push', "the alert's page took too long: Home shows first");
      show();
    });
  }
  // After the router's first location: a page pushed before it is replaced.
  binding.addPostFrameCallback((_) async {
    try {
      if (!await open()) return;
      while (held && !onTop()) {
        await binding.endOfFrame;
      }
    } finally {
      show();
    }
  });
}
