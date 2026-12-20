import 'dart:typed_data';

import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/push_picture.dart';

/// The picture of an alert that was tapped (a ring's or an event's),
/// fetched from the hub's helper with the alert's own key, so the page it
/// opens shows it before the hub is reached (ADR 0023). Null when the alert
/// carried none; completes with null when it didn't come. [helper] is the
/// address this phone knows for the hub, never one from the push.
///
/// The first try is at once ([PictureFetcher.tapWaits]): from a tap the
/// picture has usually been at the helper for a while. Nothing is written
/// to disk.
Future<Uint8List?>? alertPicture(
  PushOpen open, {
  required Future<String?> Function(String hubId) helper,
  PictureFetcher? fetcher,
}) {
  final picture = switch (open) {
    AnswerRing(:final picture) => picture,
    OpenEvent(:final picture) => picture,
    _ => null,
  };
  if (picture == null) return null;
  return () async {
    final url = await helper(open.hubId);
    if (url == null) return null;
    return await (fetcher ?? PictureFetcher(waits: PictureFetcher.tapWaits))
        .fetch(url, picture);
  }();
}
