import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_zones_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/history/presentation/cubit/history_cubit.dart';
import 'package:camstead/features/history/presentation/cubit/history_search_cubit.dart';
import 'package:camstead/features/history/presentation/screens/history_screen.dart';
import 'package:camstead/features/local_ai/presentation/cubit/local_ai_cubit.dart';
import 'package:camstead/features/local_ai/presentation/screens/local_ai_screen.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/camera_settings_fixtures.dart';
import '../helpers/fakes.dart';
import '../helpers/golden_support.dart';
import '../helpers/themed.dart';

class _SeededAi extends LocalAiCubit {
  _SeededAi(super.hub, LocalAiState s) {
    emit(s);
  }
}

class _SeededHistory extends HistoryCubit {
  _SeededHistory(super.hub, HistoryState s) {
    emit(s);
  }
}

class _SeededSearch extends HistorySearchCubit {
  _SeededSearch(super.hub, HistorySearchState s) {
    emit(s);
  }
}

AiTaskStatus _task(
  String task,
  String id,
  int size, {
  bool on = false,
  bool allowed = true,
  String state = AiModelState.absent,
  int downloaded = 0,
}) => AiTaskStatus(
  task: task,
  on: on,
  allowed: allowed,
  state: state,
  downloaded: downloaded,
  model: AiModel(id: id, title: id, licence: 'Apache-2.0', size: size),
);

/// A computer: people found, search downloading, captions off.
const _desktop = AiStatus(
  tier: AiTier.desktop,
  tierReason: 'a computer',
  machine: AiMachine(cores: 8, memoryMib: 16384, arch: 'x86_64', os: 'linux'),
  tasks: [],
  queue: AiQueue(analysed: 128, lastMs: 85),
);

/// The hub inside the app: detection on event pictures only.
const _phone = AiStatus(
  tier: AiTier.phone,
  tierReason: 'the hub in the app',
  machine: AiMachine(cores: 6, memoryMib: 6144, arch: 'aarch64', os: 'ios'),
  tasks: [],
);

/// A demo event as a pet the hub saw.
HubEvent _withAi(HubEvent e, EventAi ai) => HubEvent(
  id: e.id,
  cameraId: e.cameraId,
  kind: Detection.pet,
  startedAt: e.startedAt,
  endedAt: e.endedAt,
  hasSnapshot: e.hasSnapshot,
  hasClip: e.hasClip,
  clipId: e.clipId,
  ai: ai,
);

/// Settings → AI on this hub on a computer and on a phone, an admin's
/// read-only page, and History's search with captions (ADR 0113).
void main() {
  late FakeHubRepository hub;

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    hub = fakeHub();
    await warmEventThumbs(hub);
  });
  tearDownAll(GetIt.I.reset);

  Widget ai(HubRepository hub, AiStatus status) => BlocProvider<LocalAiCubit>(
    create: (_) =>
        _SeededAi(hub, LocalAiState(load: LocalAiLoad.ready, status: status)),
    child: LocalAiView(hub: hub),
  );

  final desktop = _desktop.copyWith(
    tasks: [
      _task(
        AiTaskName.detection,
        'yolox-tiny',
        20219662,
        on: true,
        state: AiModelState.ready,
        downloaded: 20219662,
      ),
      _task(
        AiTaskName.search,
        'clip-vit-b32',
        155008455,
        on: true,
        state: AiModelState.downloading,
        downloaded: 62003382,
      ),
      _task(AiTaskName.captions, 'vit-gpt2', 244529555),
    ],
  );

  screenGolden(
    'local ai',
    (spec, scale) => phone(spec: spec, scale: scale, ai(hub, desktop)),
  );

  screenGolden(
    'local ai admin',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      ai(fakeHub(role: HubRole.admin), desktop),
    ),
  );

  // The hub inside the app with no hub at home (ADR 0018): the page is
  // "AI on this phone" with its "This phone" section, as Settings names it.
  group('in Phone only', () {
    setUpAll(registerPhoneOnly);
    tearDownAll(() async {
      await GetIt.I<HubSessions>().forget('phone-hub');
      GetIt.I
        ..unregister<PhoneHub>()
        ..registerSingleton<PhoneHub>(const UnavailablePhoneHub());
    });

    screenGolden(
      'local ai phone',
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        ai(
          hub,
          _phone.copyWith(
            tasks: [
              _task(
                AiTaskName.detection,
                'yolox-nano',
                3664080,
                on: true,
                state: AiModelState.ready,
                downloaded: 3664080,
              ),
              _task(
                AiTaskName.search,
                'clip-vit-b32',
                155008455,
                allowed: false,
              ),
              _task(AiTaskName.captions, 'vit-gpt2', 244529555, allowed: false),
            ],
          ),
        ),
      ),
    );
  });

  final cameras = {for (final c in DemoHub.cameras(testNow)) c.id: c};
  final events = DemoHub.events(testNow)
      .where((e) => e.hasSnapshot)
      .take(3)
      .toList();
  const dog = ZonePosition(
    kind: Detection.pet,
    x: 3000,
    y: 4000,
    width: 2000,
    height: 3000,
  );
  final found = EventSearch(
    by: SearchBy.pictures,
    results: [
      SearchHit(
        event: _withAi(
          events[0],
          const EventAi(
            byHub: true,
            labels: ['dog', 'person'],
            boxes: [dog],
            caption: 'A dog and a man on a beach',
          ),
        ),
        score: 0.31,
      ),
      SearchHit(
        event: _withAi(
          events[1],
          const EventAi(labels: ['dog'], caption: 'A dog lying on the grass'),
        ),
        score: 0.27,
      ),
      SearchHit(
        event: _withAi(events[2], const EventAi(labels: ['dog'])),
        score: 0.22,
      ),
    ],
  );

  screenGolden(
    'history search',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<HistoryCubit>(
          create: (_) => _SeededHistory(
            hub,
            HistoryState(status: HistoryStatus.ready, cameras: cameras),
          ),
        ),
        BlocProvider<HistorySearchCubit>(
          create: (_) => _SeededSearch(
            hub,
            HistorySearchState(
              query: 'dog',
              status: HistorySearchStatus.done,
              result: found,
            ),
          ),
        ),
      ],
      HistoryView(hub: hub),
    ),
  );
}
