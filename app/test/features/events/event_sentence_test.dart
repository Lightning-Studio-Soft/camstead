import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

/// Events as sentences with the camera as their subject (2026-12-04;
/// 2026-12-05).
void main() {
  final l = lookupAppLocalizations(const Locale('en'));

  test('each kind reads as a sentence with the camera as its subject', () {
    String saw(String kind, String camera) =>
        kindSentence(l, null, kind, camera);
    expect(saw(Detection.pet, 'Backyard'), 'Backyard saw a pet');
    expect(saw(Detection.person, 'Front Door'), 'Front Door saw someone');
    expect(saw(Detection.vehicle, 'Driveway'), 'Driveway saw a car');
    expect(saw(Detection.motion, 'Garage'), 'Garage saw movement');
    expect(saw(Detection.cry, 'Nursery'), 'Nursery heard crying');
    expect(saw(Detection.sound, 'Kitchen'), 'Kitchen heard a loud sound');
    // The doorbell.
    expect(saw(Detection.visitor, 'Front Door'), 'Someone rang Front Door');
    // A kind the app doesn't know yet is movement.
    expect(saw('smoke', 'Garage'), 'Garage saw movement');
  });

  test('while it goes on, the present tense (the Now chip says now)', () {
    String sees(String kind, String camera) =>
        kindSentence(l, null, kind, camera, now: true);
    expect(sees(Detection.person, 'Front Door'), 'Front Door sees someone');
    expect(sees(Detection.cry, 'Nursery'), 'Nursery hears crying');
    expect(sees(Detection.visitor, 'Porch'), 'Someone is ringing Porch');
    final live = HubEvent(
      id: 'e1',
      cameraId: 'c1',
      kind: Detection.person,
      startedAt: DateTime.utc(2026, 12, 5, 9),
      hasSnapshot: false,
    );
    expect(live.ongoing, isTrue);
    expect(eventSentence(l, live, 'Front Door'), 'Front Door sees someone');
  });

  test("the hub AI's word wins when the app knows it", () {
    expect(
      kindSentence(l, 'dog', Detection.pet, 'Backyard'),
      'Backyard saw a dog',
    );
    expect(
      kindSentence(l, 'truck', Detection.vehicle, 'Driveway'),
      'Driveway saw a truck',
    );
    // An unknown word: the kind.
    expect(
      kindSentence(l, 'kite', Detection.motion, 'Backyard'),
      'Backyard saw movement',
    );
  });

  test('with no camera name, the start alone', () {
    expect(kindSentence(l, null, Detection.person, null), 'Someone');
    expect(kindSentence(l, null, Detection.pet, '  '), 'A pet');
  });

  test('a clip is named after the kind that matters most', () {
    expect(leadKind(const ['motion', 'pet', 'person']), Detection.person);
    expect(leadKind(const ['motion', 'vehicle']), Detection.vehicle);
    expect(leadKind(const []), Detection.motion);
  });

  test('"Ongoing" reads "Now"', () {
    expect(durationLabel(l, null), 'Now');
  });
}
