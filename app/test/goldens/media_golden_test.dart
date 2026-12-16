import 'package:camstead/core/api/dto/clip_export_dto.dart';
import 'package:camstead/core/api/dto/delivery_dto.dart';
import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_camera_settings.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/demo_media.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/card/presentation/cubit/card_cubit.dart';
import 'package:camstead/features/card/presentation/screens/card_screen.dart';
import 'package:camstead/features/card/presentation/widgets/format_sheets.dart';
import 'package:camstead/features/sd_card/presentation/cubit/sd_schedule_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/camera_controls_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/camera_controls_screen.dart';
import 'package:camstead/features/sounds/presentation/cubit/sounds_cubit.dart';
import 'package:camstead/features/sounds/presentation/screens/sounds_screen.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../features/settings/display_test.dart' show displayFixture;
import '../features/sounds/sounds_cubit_test.dart' show fullSounds;
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededCard extends CardCubit {
  _SeededCard(HubRepository hub, CardViewState s)
    : super(hub, DemoHub.livingId) {
    emit(s);
  }
}

class _SeededSounds extends SoundsCubit {
  _SeededSounds(HubRepository hub, SoundsState s) : super(hub, DemoHub.doorId) {
    emit(s);
  }
}

class _SeededDisplay extends CameraControlsCubit {
  _SeededDisplay(HubRepository hub) : super(hub, DemoHub.livingId, 'display') {
    emit(CameraControlsState(loading: false, settings: displayFixture()));
  }
}

/// A sheet as it sits over a screen.
Widget _sheet(String title, Widget child) => Builder(
  builder: (context) {
    final t = context.cs;
    return Scaffold(
      body: Container(
        color: t.colors.scrim.withValues(alpha: 0.45),
        alignment: Alignment.bottomCenter,
        child: Material(
          color: t.colors.surfaceRaised,
          shape: RoundedRectangleBorder(borderRadius: t.radii.sheetTopBr),
          child: Padding(
            padding: const EdgeInsets.only(top: CsSpace.s24),
            child: CsSheet(title: title, scrollable: true, child: child),
          ),
        ),
      ),
    );
  },
);

class _SeededRecording extends CameraControlsCubit {
  _SeededRecording(HubRepository hub)
    : super(hub, DemoHub.livingId, 'recording') {
    emit(
      CameraControlsState(
        loading: false,
        settings: demoCameraSettings('recording'),
      ),
    );
  }
}

class _SeededWeek extends SdScheduleCubit {
  _SeededWeek(HubRepository hub) : super(hub, DemoHub.livingId) {
    final nights = [
      for (var d = 0; d < 7; d++)
        for (var h = 0; h < 24; h++)
          if (h >= 22 || h < 6) '1' else '0',
    ].join();
    emit(
      SdScheduleState(
        loading: false,
        schedule: SdSchedule(
          revision: 'demo-sd',
          schedule: [
            AlarmWeek.always(Trigger.motion),
            AlarmWeek.always(Trigger.person),
            AlarmWeek(trigger: Trigger.timer, hours: nights),
          ],
        ),
      ),
    );
  }
}

/// The SD card page: the card, the camera's recording settings and the
/// card's week, as loaded (a card that can't record has only the first).
Widget _card(CameraCard card) {
  final hub = fakeHub();
  return MultiBlocProvider(
    providers: [
      BlocProvider<CardCubit>(
        create: (_) =>
            _SeededCard(hub, CardViewState(loading: false, card: card)),
      ),
      BlocProvider<CameraControlsCubit>(create: (_) => _SeededRecording(hub)),
      BlocProvider<SdScheduleCubit>(create: (_) => _SeededWeek(hub)),
    ],
    child: const CardView(),
  );
}

Widget _sounds(CameraSounds sounds) => BlocProvider<SoundsCubit>(
  create: (_) =>
      _SeededSounds(fakeHub(), SoundsState(loading: false, sounds: sounds)),
  child: const SoundsView(),
);

/// The camera's card, its sounds and its picture and video settings
/// (contracts/hub-api.md, 2026-10-17): every screen and both format steps.
void main() {
  screenGolden(
    'card page',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      // The whole page: the card, recording, week, storage, format.
      size: Size(390, scale > 1 ? 2400 : 1240),
      _card(demoCard(DemoHub.livingId)),
    ),
  );

  screenGolden(
    'card unformatted',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      _card(demoCardUnformatted),
    ),
  );

  screenGolden(
    'card format confirm',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 600),
      Builder(
        builder: (context) {
          final l = context.l10n;
          return _sheet(
            l.cardFormatConfirm1,
            CsConfirmBody(
              helper: l.cardFormatConfirm1Helper,
              confirmLabel: l.cardContinue,
              cancelLabel: l.commonCancel,
            ),
          );
        },
      ),
    ),
  );

  screenGolden(
    'card format hold',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 600),
      Builder(
        builder: (context) =>
            _sheet(context.l10n.cardFormatConfirm2, const FormatHoldBody()),
      ),
    ),
  );

  screenGolden(
    'sounds page',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 2300),
      _sounds(fullSounds()),
    ),
  );

  screenGolden(
    'sounds speaker',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      _sounds(
        const CameraSounds(
          revision: '2a3344acd1e231bb',
          volumes: [
            SoundVolume(
              kind: VolumeKind.speaker,
              level: DetectionLevel(value: 90, min: 0, max: 100),
            ),
          ],
        ),
      ),
    ),
  );

  screenGolden(
    'sounds tune picker',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      Builder(
        builder: (context) => _sheet(
          context.l10n.soundsEventVisitor,
          TuneChoices(
            current: 'citybird',
            choices: Tunes.forEvents,
            onPick: (_) {},
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'display section',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 2900),
      BlocProvider<CameraControlsCubit>(
        create: (_) => _SeededDisplay(fakeHub()),
        child: const CameraControlsView(section: 'display'),
      ),
    ),
  );

  screenGolden(
    'display resolution confirm',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 600),
      Builder(
        builder: (context) {
          final l = context.l10n;
          return _sheet(
            l.displayResolutionConfirm,
            CsConfirmBody(
              helper: l.displayResolutionConfirmHelper,
              confirmLabel: l.displayResolutionChange,
              cancelLabel: l.commonCancel,
              destructive: false,
            ),
          );
        },
      ),
    ),
  );
}
