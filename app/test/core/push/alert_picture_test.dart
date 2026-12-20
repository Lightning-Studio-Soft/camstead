import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/push/alert_picture.dart';
import 'package:camstead/core/push/push_delivery.dart';
import 'package:camstead/core/push/push_picture.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';

import 'push_picture_test.dart' show FakeHelper;

void main() {
  final fixture = (jsonDecode(
    File('../contracts/fixtures/push/picture.json').readAsStringSync(),
  ) as Map).cast<String, dynamic>();
  final picture = PushPicture.fromJson(fixture['picture'])!;
  final sealed = fixture['sealed'] as String;
  final plain = DeviceIdentity.unb64(fixture['plain'] as String);
  final event = HubEvent(
    id: 'e1',
    cameraId: 'c1',
    kind: Detection.person,
    startedAt: DateTime.utc(2026, 12, 20, 10),
    hasSnapshot: false,
  );

  group('the first try', () {
    test('comes at once from a tap and the rest keep their ten seconds', () {
      expect(PictureFetcher.tapWaits.first, Duration.zero);
      expect(
        PictureFetcher.tapWaits.fold(Duration.zero, (a, b) => a + b),
        const Duration(seconds: 10),
      );
      // The notification path keeps its half second before the first try.
      expect(
        PictureFetcher.defaultWaits.first,
        const Duration(milliseconds: 500),
      );
    });

    test('is not slept before, and a 404 is retried after the waits', () async {
      final slept = <Duration>[];
      final helper = FakeHelper([
        (404, null),
        (200, {'picture': sealed}),
      ]);
      final f = PictureFetcher(
        dio: Dio()..httpClientAdapter = helper,
        waits: PictureFetcher.tapWaits,
        sleep: (d) async => slept.add(d),
      );
      expect(await f.fetch('https://helper.example', picture), plain);
      expect(slept, [const Duration(milliseconds: 500)]);
      expect(helper.asked, hasLength(2));
    });

    test(
      'a picture already there is asked for once, without a sleep',
      () async {
        final slept = <Duration>[];
        final helper = FakeHelper([
          (200, {'picture': sealed}),
        ]);
        final f = PictureFetcher(
          dio: Dio()..httpClientAdapter = helper,
          waits: PictureFetcher.tapWaits,
          sleep: (d) async => slept.add(d),
        );
        expect(await f.fetch('https://helper.example', picture), plain);
        expect(slept, isEmpty);
        expect(helper.asked, hasLength(1));
      },
    );
  });

  group('the picture of a tapped alert', () {
    PictureFetcher fetcher(FakeHelper helper) => PictureFetcher(
      dio: Dio()..httpClientAdapter = helper,
      waits: PictureFetcher.tapWaits,
      sleep: (_) async {},
    );

    test(
      "an event's comes from the hub's helper, whatever the hub says",
      () async {
        final helper = FakeHelper([
          (200, {'picture': sealed}),
        ]);
        final asked = <String>[];
        final bytes = alertPicture(
          OpenEvent('hub-1', event, picture: picture),
          helper: (id) async {
            asked.add(id);
            return 'https://helper.example';
          },
          fetcher: fetcher(helper),
        );
        expect(await bytes, plain);
        expect(asked, ['hub-1']);
        expect(helper.asked.single, endsWith(picture.id));
      },
    );

    test("a ring's comes the same way", () async {
      final bytes = alertPicture(
        AnswerRing('hub-1', event, picture: picture),
        helper: (_) async => 'https://helper.example',
        fetcher: fetcher(
          FakeHelper([
            (200, {'picture': sealed}),
          ]),
        ),
      );
      expect(await bytes, plain);
    });

    test("none when the alert carried none or isn't an event", () {
      Future<String?> helper(String _) async => 'https://h';
      expect(alertPicture(OpenEvent('hub-1', event), helper: helper), isNull);
      expect(alertPicture(const OpenAlerts('hub-1'), helper: helper), isNull);
      expect(
        alertPicture(const OpenPairRequests('hub-1'), helper: helper),
        isNull,
      );
    });

    test('null when no helper is known, or it never leaves one', () async {
      expect(
        await alertPicture(
          OpenEvent('hub-1', event, picture: picture),
          helper: (_) async => null,
        ),
        isNull,
      );
      final none = await alertPicture(
        OpenEvent('hub-1', event, picture: picture),
        helper: (_) async => 'https://helper.example',
        fetcher: fetcher(FakeHelper([])),
      );
      expect(none, isNull);
    });
  });
}
