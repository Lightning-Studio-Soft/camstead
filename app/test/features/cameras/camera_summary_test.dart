import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/api/dto/sound_dto.dart';
import 'package:camstead/core/api/dto/timeline_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/domain/camera_summary.dart';
import 'package:camstead/features/cameras/presentation/widgets/camera_summary_labels.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

/// The live view's tiles and Camera settings' row values come from the
/// camera's real settings (2026-12-04; finding 17).
void main() {
  final l = lookupAppLocalizations(const Locale('en'));
  Camera camera(String id) =>
      DemoHub.cameras(testNow).firstWhere((c) => c.id == id);

  test(
    'reads detection, sound, the local AI, the siren and recording',
    () async {
      final hub = fakeHub();
      final living = camera(DemoHub.livingId);
      hub.sounds[living.id] = const SoundDetection(
        loud: true,
        cry: true,
        sensitivity: 50,
      );
      final s = await CameraSummaryReader(hub).read(living);
      expect(s.kinds, isNotNull);
      expect(s.kinds, containsAll([Detection.sound, Detection.cry]));
      expect(s.sound, isTrue);
      expect(s.record, isNotNull);
      // Most telling first.
      final order = [for (final k in s.kinds!) kindOrder.indexOf(k)];
      expect(order, [...order]..sort());
    },
  );

  test("the hub's local AI adds people, cars and pets once it's on", () async {
    final hub = fakeHub();
    final yard = camera(DemoHub.yardId);
    final before = await CameraSummaryReader(hub).read(yard);
    hub.aiStatus = hub.aiStatus.copyWith(
      tasks: [
        for (final t in hub.aiStatus.tasks)
          if (t.task == AiTaskName.detection)
            AiTaskStatus(
              task: t.task,
              on: true,
              allowed: true,
              state: AiModelState.ready,
            )
          else
            t,
      ],
    );
    final after = await CameraSummaryReader(hub).read(yard);
    expect(
      after.kinds,
      containsAll([Detection.person, Detection.vehicle, Detection.pet]),
    );
    expect(after.kinds!.length, greaterThanOrEqualTo(before.kinds!.length));
  });

  test('a member reads nothing: every value stays unknown', () async {
    final hub = fakeHub(role: HubRole.member);
    final s = await CameraSummaryReader(hub).read(camera(DemoHub.livingId));
    expect(s.kinds, isNull);
    expect(s.record, isNull);
    expect(s.sirenAuto, isNull);
    expect(s.sound, isNull);
  });

  test('values read as a few words', () {
    expect(kindsValue(l, const []), 'Off');
    expect(kindsValue(l, const [Detection.person]), 'People');
    expect(
      kindsValue(l, const [Detection.person, Detection.pet]),
      'People, pets',
    );
    expect(
      kindsValue(l, const [Detection.person, Detection.pet, Detection.motion]),
      'People and 2 more',
    );
    expect(onOffValue(l, on: false), 'Off');
    expect(recordValue(l, LocalRecord.events), 'Events');
  });
}
