import 'package:camstead/core/api/dto/sound_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/sound_alerts/presentation/cubit/sound_alerts_cubit.dart';
import 'package:camstead/features/sound_alerts/presentation/screens/sound_alerts_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _Seeded extends SoundAlertsCubit {
  _Seeded(HubRepository hub, SoundAlertsState s)
    : super(hub, DemoHub.livingId) {
    emit(s);
  }
}

Widget _screen(SoundAlertsState s) => BlocProvider<SoundAlertsCubit>(
  create: (_) => _Seeded(fakeHub(), s),
  child: const SoundAlertsView(),
);

/// Camera settings → Sound alerts (ADR 0117): on with crying, off, a hub
/// too slow for crying, a battery camera, and a hub from before it.
void main() {
  void golden(String name, SoundAlertsState s) => screenGolden(
    name,
    (spec, scale) => phone(spec: spec, scale: scale, _screen(s)),
  );

  golden(
    'sound alerts on',
    const SoundAlertsState(
      loading: false,
      settings: SoundDetection(loud: true, cry: true, sensitivity: 50),
    ),
  );
  golden(
    'sound alerts off',
    const SoundAlertsState(
      loading: false,
      settings: SoundDetection(loud: false, cry: false, sensitivity: 50),
    ),
  );
  golden(
    'sound alerts slow hub',
    const SoundAlertsState(
      loading: false,
      settings: SoundDetection(
        loud: true,
        cry: true,
        sensitivity: 70,
        cryUnavailable: 'slow',
      ),
    ),
  );
  golden(
    'sound alerts battery camera',
    const SoundAlertsState(
      loading: false,
      settings: SoundDetection(
        loud: false,
        cry: false,
        sensitivity: 50,
        unavailable: 'on_demand',
      ),
    ),
  );
  golden(
    'sound alerts old hub',
    const SoundAlertsState(
      loading: false,
      failure: AppFailure(FailureKind.notFound),
    ),
  );
}
