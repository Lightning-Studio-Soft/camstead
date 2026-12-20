import 'dart:async';
import 'dart:typed_data';

import 'package:camstead/core/hub/event_thumbs.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  final jpeg = Uint8List.fromList([1, 2, 3]);

  group("an alert's picture", () {
    test('is there once it comes, and not before', () async {
      final thumbs = EventThumbs();
      final c = Completer<Uint8List?>();
      thumbs.preview('hub', 'e1', c.future);
      expect(thumbs.peekPreview('hub', 'e1'), isNull);
      expect(thumbs.previewOf('hub', 'e1'), isNotNull);
      c.complete(jpeg);
      expect(await thumbs.previewOf('hub', 'e1'), jpeg);
      expect(thumbs.peekPreview('hub', 'e1'), jpeg);
    });

    test("is never taken for the hub's own snapshot", () async {
      final thumbs = EventThumbs()..preview('hub', 'e1', Future.value(jpeg));
      await thumbs.previewOf('hub', 'e1');
      expect(thumbs.peek('hub', 'e1'), isNull);
      expect(thumbs.peekPreview('hub', 'e1other'), isNull);
      expect(thumbs.peekPreview('other', 'e1'), isNull);
    });

    test('that did not come is none, without an error', () async {
      final thumbs = EventThumbs()..preview('hub', 'e1', Future.value());
      expect(await thumbs.previewOf('hub', 'e1'), isNull);
      expect(thumbs.peekPreview('hub', 'e1'), isNull);
    });

    test('a second tap whose fetch failed keeps the first picture', () async {
      final thumbs = EventThumbs()..preview('hub', 'e1', Future.value(jpeg));
      await pumpEventQueue();
      thumbs.preview('hub', 'e1', Future.value());
      await pumpEventQueue();
      expect(thumbs.peekPreview('hub', 'e1'), jpeg);
      expect(await thumbs.previewOf('hub', 'e1'), jpeg);
    });

    test("forgetting a hub drops its pictures and no other hub's", () async {
      final thumbs = EventThumbs()
        ..preview('hub', 'e1', Future.value(jpeg))
        ..preview('other', 'e1', Future.value(jpeg));
      await pumpEventQueue();
      thumbs.clearHub('hub');
      expect(thumbs.peekPreview('hub', 'e1'), isNull);
      expect(thumbs.previewOf('hub', 'e1'), isNull);
      expect(thumbs.peekPreview('other', 'e1'), jpeg);
    });

    test('keeps only a few, in memory', () async {
      final thumbs = EventThumbs();
      for (var i = 0; i < 6; i++) {
        thumbs.preview('hub', 'e$i', Future.value(jpeg));
      }
      await Future<void>.delayed(Duration.zero);
      expect(thumbs.previewOf('hub', 'e0'), isNull);
      expect(thumbs.peekPreview('hub', 'e5'), jpeg);
      thumbs.clear();
      expect(thumbs.peekPreview('hub', 'e5'), isNull);
    });
  });
}
