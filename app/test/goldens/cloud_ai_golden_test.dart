import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cloud_ai/cloud_ai_module.dart';
import 'package:camstead/features/cloud_ai/data/fake_ai_cloud.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/ask_cubit.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/cloud_ai_cubit.dart';
import 'package:camstead/features/cloud_ai/presentation/screens/ask_screen.dart';
import 'package:camstead/features/cloud_ai/presentation/screens/cloud_ai_screen.dart';
import 'package:camstead/features/cloud_ai/presentation/widgets/cloud_ai_consent.dart';
import 'package:camstead/features/cloud_ai/presentation/widgets/today_card.dart';
import 'package:camstead/features/events/presentation/widgets/event_tile.dart';
import 'package:camstead/features/history/presentation/widgets/clip_card.dart';
import 'package:camstead/features/plans/presentation/cubit/plans_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/plans/plans_fakes.dart';
import '../helpers/fakes.dart';
import '../helpers/golden_support.dart';
import '../helpers/themed.dart';

class _SeededAi extends CloudAiCubit {
  _SeededAi(CloudAiState s)
    : super(hubId: s.hubId, cloud: FakeAiCloud(), clock: testClock) {
    emit(s);
  }
}

class _SeededAsk extends AskCubit {
  _SeededAsk(AskState s) : super(cloud: FakeAiCloud()) {
    emit(s);
  }
}

final _usage = AiUsage(
  described: 37,
  describedCap: 500,
  questions: 3,
  questionCap: 50,
  resetsAt: DateTime.utc(2026, 12, 5),
);

/// All of today's descriptions made (ADR 0123).
final _full = AiUsage(
  described: 500,
  describedCap: 500,
  questions: 12,
  questionCap: 50,
  resetsAt: DateTime.utc(2026, 12, 5),
  limitReached: true,
);

CloudAiState _state({
  bool entitled = true,
  bool enabled = true,
  bool owner = true,
  bool available = true,
  HubAiSwitch hubSwitch = HubAiSwitch.unknown,
  AiUsage? usage,
}) => CloudAiState(
  hubId: DemoHub.hubId,
  loading: false,
  owner: owner,
  hubSwitch: hubSwitch,
  status: AiStatus(
    entitled: entitled,
    available: available,
    homes: [AiHome(hubId: DemoHub.hubId, enabled: enabled)],
    usage: usage ?? _usage,
  ),
  summary: const AiSummary(
    day: '2026-12-04',
    state: SummaryState.ready,
    text:
        'A box was left at the front door in the afternoon. A cat crossed '
        'the backyard a few times, otherwise a quiet day.',
    events: 14,
  ),
);

/// ADR 0116: Settings → Cloud AI (on, and the upsell), Ask, and History's
/// Today card over events with their captions.
void main() {
  late List<HubClip> clips;
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    final hub = fakeHub();
    clips = (await hub.clips(limit: 2)).valueOrNull!.clips;
    await warmClipThumbs(hub, clips);
    GetIt.I.registerSingleton<PlansCubit>(
      SeededPlans(
        plansState(entitlements: cloudAi, products: usProductsWithMax),
      ),
    );
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'cloud ai settings',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 580),
      providers: [
        BlocProvider<CloudAiCubit>(create: (_) => _SeededAi(_state())),
      ],
      const CloudAiView(),
    ),
  );

  // The day's limit, and the higher plan the store sells (ADR 0123).
  screenGolden(
    'cloud ai limit',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 720),
      providers: [
        BlocProvider<CloudAiCubit>(
          create: (_) => _SeededAi(_state(usage: _full)),
        ),
      ],
      const CloudAiView(),
    ),
  );

  // On in the cloud, off on the hub (2026-12-10): an owner who turned it on
  // before the hub had its own switch. Off, with a line saying so.
  screenGolden(
    'cloud ai paused',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 580),
      providers: [
        BlocProvider<CloudAiCubit>(
          create: (_) => _SeededAi(_state(hubSwitch: HubAiSwitch.off)),
        ),
      ],
      const CloudAiView(),
    ),
  );

  // Turning it on: the consent sheet that names Anthropic (App Store
  // guideline 5.1.2(i)), over the page with the switch still off.
  screenGolden(
    'cloud ai consent',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 580),
      providers: [
        BlocProvider<CloudAiCubit>(
          create: (_) => _SeededAi(_state(enabled: false)),
        ),
      ],
      Builder(
        builder: (context) {
          final t = context.cs;
          return Stack(
            children: [
              const CloudAiView(),
              Positioned.fill(
                child: Container(
                  color: t.colors.scrim.withValues(alpha: 0.45),
                  alignment: Alignment.bottomCenter,
                  child: Material(
                    color: t.colors.surfaceRaised,
                    shape: RoundedRectangleBorder(
                      borderRadius: t.radii.sheetTopBr,
                    ),
                    child: const Padding(
                      padding: EdgeInsets.only(top: CsSpace.s24),
                      child: CloudAiConsentBody(),
                    ),
                  ),
                ),
              ),
            ],
          );
        },
      ),
    ),
  );

  // The cloud has Cloud AI switched off: a calm "Not available" (2026-12-05).
  screenGolden(
    'cloud ai not available',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 580),
      providers: [
        BlocProvider<CloudAiCubit>(
          create: (_) => _SeededAi(_state(available: false)),
        ),
      ],
      const CloudAiView(),
    ),
  );

  screenGolden(
    'cloud ai upsell',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 800),
      providers: [
        BlocProvider<CloudAiCubit>(
          create: (_) => _SeededAi(_state(entitled: false, enabled: false)),
        ),
      ],
      const CloudAiView(),
    ),
  );

  screenGolden(
    'cloud ai ask',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 700),
      providers: [
        BlocProvider<AskCubit>(
          create: (_) => _SeededAsk(
            const AskState(
              turns: [
                ChatTurn(ChatRole.user, 'Was anything delivered today?'),
                ChatTurn(
                  ChatRole.assistant,
                  'Yes. A box was left at the front door at 15:42.',
                ),
              ],
              questionsLeft: 47,
            ),
          ),
        ),
      ],
      const AskView(),
    ),
  );

  final hub = fakeHub();
  final events = DemoHub.events(testNow).take(3).toList();
  screenGolden(
    'cloud ai today',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 760),
      providers: [
        BlocProvider<CloudAiCubit>(create: (_) => _SeededAi(_state())),
      ],
      Scaffold(
        body: ListView(
          padding: const EdgeInsets.all(CsSpace.screen),
          children: [
            const TodayCard(),
            const SizedBox(height: CsSpace.s12),
            for (final e in events) ...[
              EventTile(
                hub: hub,
                event: e,
                compact: true,
                cameraName: 'Front Door',
                caption: DemoAi.captionFor(e.kind),
                onTap: () {},
              ),
              const SizedBox(height: CsSpace.s12),
            ],
          ],
        ),
      ),
    ),
  );

  // The same line on History's clip cards; a clip without one stays short.
  screenGolden(
    'cloud ai clip caption',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 760),
      Scaffold(
        body: ListView(
          padding: const EdgeInsets.all(CsSpace.screen),
          children: [
            for (final (i, c) in clips.indexed) ...[
              ClipCard(
                hub: hub,
                clip: c,
                cameraName: 'Front Door',
                caption: i == 0
                    ? 'A dog crosses the backyard, past the two garden chairs.'
                    : null,
                onTap: () {},
              ),
              const SizedBox(height: CsSpace.s12),
            ],
          ],
        ),
      ),
    ),
    pump: precacheThenPump(8),
  );
}
