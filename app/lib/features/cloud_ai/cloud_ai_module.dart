import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/account/data/cloud_account_repository.dart';
import 'package:camstead/features/account/data/cloud_api.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/cloud_ai/data/cloud_ai_repository.dart';
import 'package:camstead/features/cloud_ai/data/fake_ai_cloud.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:camstead/features/cloud_ai/domain/ai_offer.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/ask_cubit.dart';
import 'package:camstead/features/cloud_ai/presentation/cubit/cloud_ai_cubit.dart';
import 'package:clock/clock.dart';
import 'package:get_it/get_it.dart';

/// No Cloud AI in this build (no `CLOUD_URL`).
class UnavailableAiCloud implements AiCloud {
  const UnavailableAiCloud();

  static const _off = AppFailure(
    FailureKind.server,
    code: AiErrors.unavailable,
  );

  @override
  Future<Result<AiStatus>> status() async => const Err(_off);

  @override
  Future<Result<AiHome>> setHome(
    String hubId, {
    required bool enabled,
    required int utcOffsetMinutes,
  }) async => const Err(_off);

  @override
  Future<Result<Map<String, EventCaption>>> captions(
    String hubId, {
    required DateTime since,
  }) async => const Err(_off);

  @override
  Future<Result<AiSummary>> summary(String hubId, {String? day}) async =>
      const Err(_off);

  @override
  Future<Result<ChatAnswer>> ask({
    required String question,
    String? hubId,
    List<ChatTurn> history = const [],
  }) async => const Err(_off);
}

/// Demo mode's Cloud AI: off until turned on in Settings (store shots stay
/// as they are until Cloud AI launches, rule 6), then with captions for the
/// demo hub's events.
class DemoAi {
  DemoAi(Clock clock)
    : cloud = FakeAiCloud(
        answers: const [
          'Two people came to the front door today, at 9:12 and 15:40.',
          'Yes. A box was left at the front door at 15:42.',
        ],
      ) {
    final now = clock.now();
    final utc = now.toUtc();
    cloud.resetsAt = DateTime.utc(utc.year, utc.month, utc.day + 1);
    final events = DemoHub.events(now);
    cloud.seed(
      DemoHub.hubId,
      enabled: false,
      captions: {for (final e in events) e.id: captionFor(e.kind)},
      summary: AiSummary(
        day: '',
        state: SummaryState.ready,
        text:
            'A box was left at the front door in the afternoon. A cat '
            'crossed the backyard a few times, otherwise a quiet day.',
        events: events
            .where((e) => now.difference(e.startedAt).inHours < 24)
            .length,
        updatedAt: now,
      ),
    );
  }

  final FakeAiCloud cloud;

  static String captionFor(String kind) => switch (kind) {
    'person' => 'A person walks across the frame.',
    'animal' || 'pet' => 'A cat crosses the yard.',
    'vehicle' => 'A car pulls into the driveway.',
    'visitor' => 'Someone rings the doorbell.',
    'package' => 'A box is left at the door.',
    _ => 'Branches move in the wind.',
  };
}

/// Cloud AI (ADR 0116): the settings page, History's captions and Today
/// card, and Ask. Tests may register their own [AiCloud] or [DemoAi].
void registerCloudAi(GetIt getIt) {
  if (!getIt.isRegistered<AiCloud>()) {
    getIt.registerLazySingleton<AiCloud>(() {
      final account = getIt<AccountRepository>();
      if (getIt<Env>().accountsEnabled && account is CloudAccountRepository) {
        // The account's one token holder.
        return CloudAiRepository(dio: getIt<CloudApi>().dio, account: account);
      }
      return const UnavailableAiCloud();
    });
  }
  // Whether the cloud offers Cloud AI at all (key and `ai/enabled`): the
  // plan tab, the upsell and the settings page show only then.
  if (!getIt.isRegistered<AiOffer>()) {
    getIt.registerLazySingleton<AiOffer>(() {
      final offer = AiOffer(
        getIt<AiCloud>(),
        accountChanges: getIt.isRegistered<AccountCubit>()
            ? getIt<AccountCubit>().stream.map((s) => s.account?.id).distinct()
            : null,
        resumes: appResumes(),
      );
      unawaited(offer.refresh());
      return offer;
    }, dispose: (o) => o.dispose());
  }
  if (!getIt.isRegistered<DemoAi>()) {
    getIt.registerLazySingleton<DemoAi>(() => DemoAi(getIt<AppClock>().clock));
  }
  AiCloud cloudFor(HubRepository hub) =>
      hub.isDemo ? getIt<DemoAi>().cloud : getIt<AiCloud>();
  // `param2` true: Settings → Cloud AI, which also reads and switches the
  // hub's own yes (`/v1/ai/cloud`).
  getIt
    ..registerFactoryParam<CloudAiCubit, HubRepository, bool?>(
      (hub, withHub) => CloudAiCubit(
        hubId: hub.hubId,
        cloud: cloudFor(hub),
        clock: getIt<AppClock>().clock,
        owner: hub.isDemo || hub.role == HubRole.owner,
        hub: withHub ?? false ? hub : null,
      ),
    )
    ..registerFactoryParam<AskCubit, HubRepository, int?>(
      (hub, left) =>
          AskCubit(cloud: cloudFor(hub), hubId: hub.hubId, questionsLeft: left),
    );
}
