import 'dart:math';

import 'package:camstead/core/api/dto/cloud_recording_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/cloud_recording/data/clip_key_store.dart';
import 'package:camstead/features/cloud_recording/data/key_file_picker.dart';
import 'package:camstead/features/cloud_recording/domain/clip_key_dto.dart';
import 'package:camstead/features/cloud_recording/domain/clip_keys.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/cloud_recording/domain/recording_plans.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/clip_keys_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_clips_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_recording_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/plan_builder_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/cloud_clips_screen.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/cloud_recording_screen.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/plan_builder_screen.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/clip_keys_section.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/schedule_sheet.dart';
import 'package:camstead/features/homes/data/recovery_codes.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:camstead/features/homes/domain/homes_repository.dart';
import 'package:camstead/features/homes/presentation/cubit/hub_link_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/recovery_code_sheet.dart';
import 'package:camstead/features/plans/domain/entitlements.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

class _SeededOverview extends CloudRecordingCubit {
  _SeededOverview(HubRepository hub, DemoRecording demo, CloudRecordingState s)
    : super(hub: hub, cloud: demo.cloud, purchases: demo.purchases) {
    emit(s);
  }
}

class _SeededBuilder extends PlanBuilderCubit {
  _SeededBuilder(HubRepository hub, DemoRecording demo, PlanBuilderState s)
    : super(
        hub: hub,
        cloud: demo.cloud,
        purchases: demo.purchases,
        cameraId: s.cameraId,
      ) {
    emit(s);
  }
}

class _SeededLink extends HubLinkCubit {
  _SeededLink(HubRepository hub, HubLinkState s)
    : super(hub: hub, homes: _NoHomes(), account: () async => null) {
    emit(s);
  }
}

/// Goldens never ask the cloud.
class _NoHomes extends Fake implements HomesRepository;

class _SeededKeys extends ClipKeysCubit {
  _SeededKeys(DemoRecording demo, ClipKeysState s)
    : super(
        cloud: demo.cloud,
        store: ClipKeyStore(MemorySecretStore()),
        codes: RecoveryCodes(MemorySecretStore()),
        accountId: () async => _account,
        sharer: RecordingSharer(),
      ) {
    emit(s);
  }
}

const _account = '0192d3a4-0000-7000-8000-000000000a01';

class _SeededClips extends CloudClipsCubit {
  _SeededClips(super.hub, CloudClipsState s)
    : super(
        cameraId: DemoHub.livingId,
        clock: testClock,
        sharer: RecordingSharer(),
      ) {
    emit(s);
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
            child: CsSheet(title: title, child: child),
          ),
        ),
      ),
    );
  },
);

StreamPlan _plan(
  StreamKind s,
  RecordWhat w,
  int days, [
  RecordSchedule? schedule,
]) => StreamPlan(stream: s, record: w, retentionDays: days, schedule: schedule);

/// Phase 4b (ADR 0029): the plan builder, the account's cameras and a
/// camera's cloud clips, on the demo hub.
void main() {
  late FakeHubRepository hub;
  late DemoRecording demo;
  late RecordingEntitlement plans;
  late RecordingEntitlement withYard;
  late RecordingEntitlement yardPending;
  late ClipKeyring ring;

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    hub = fakeHub()
      ..cloudRecordingState = DemoHub.cloudRecording(testNow, doorEnded: true);
    demo = DemoRecording(testClock, doorEnded: true);
    plans = (await demo.cloud.plans()).valueOrNull!;
    // The yard records its events; the next change is an upgrade.
    final second = DemoRecording(testClock, doorEnded: true);
    await second.cloud.put(
      DemoHub.hubId,
      DemoHub.yardId,
      RecordingCameraRequest(
        name: 'Back Yard',
        streams: [_plan(StreamKind.sub, RecordWhat.events, 7)],
        usage: DemoHub.cloudUsage(DemoHub.yardId),
      ),
    );
    second.cloud.subscribe(second.cloud.subscription!.product);
    await second.purchases.switchTo(
      (await second.cloud.plans()).valueOrNull!.product!,
    );
    withYard = (await second.cloud.plans()).valueOrNull!;
    // The yard asked, the payment not done yet.
    final third = DemoRecording(testClock, doorEnded: true);
    third.purchases.completes = false;
    await third.cloud.put(
      DemoHub.hubId,
      DemoHub.yardId,
      RecordingCameraRequest(
        name: 'Back Yard',
        streams: [_plan(StreamKind.sub, RecordWhat.continuous, 7)],
        usage: DemoHub.cloudUsage(DemoHub.yardId),
      ),
    );
    yardPending = (await third.cloud.plans()).valueOrNull!;
    ring = ClipKeyring([
      await ClipKeyPair.generate(Random(1)),
      await ClipKeyPair.generate(Random(2)),
    ]);
  });
  tearDownAll(GetIt.I.reset);

  final yardUsage = DemoHub.cloudUsage(DemoHub.yardId);

  screenGolden(
    'cloud recording plan events',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1250),
      providers: [
        BlocProvider<PlanBuilderCubit>(
          create: (_) => _SeededBuilder(
            hub,
            demo,
            PlanBuilderState(
              cameraId: DemoHub.yardId,
              loading: false,
              cameraName: 'Back Yard',
              usage: yardUsage,
              entitlement: plans,
              draft: [_plan(StreamKind.sub, RecordWhat.events, 7)],
            ),
          ),
        ),
      ],
      const PlanBuilderView(),
    ),
  );

  screenGolden(
    'cloud recording plan all day',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1700),
      providers: [
        BlocProvider<PlanBuilderCubit>(
          create: (_) => _SeededBuilder(
            hub,
            demo,
            PlanBuilderState(
              cameraId: DemoHub.yardId,
              loading: false,
              cameraName: 'Back Yard',
              usage: yardUsage,
              entitlement: withYard,
              plan: withYard.camera(DemoHub.hubId, DemoHub.yardId),
              draft: [
                _plan(StreamKind.main, RecordWhat.continuous, 14),
                _plan(
                  StreamKind.sub,
                  RecordWhat.schedule,
                  30,
                  PlanBuilderCubit.nights,
                ),
              ],
            ),
          ),
        ),
      ],
      const PlanBuilderView(),
    ),
  );

  screenGolden(
    'cloud recording schedule sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 900),
      Builder(
        builder: (context) => _sheet(
          context.l10n.cloudRecordingScheduleTitle,
          const ScheduleSheet(initial: PlanBuilderCubit.nights),
        ),
      ),
    ),
  );

  screenGolden(
    'cloud recording overview',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1150),
      providers: [
        BlocProvider<CloudRecordingCubit>(
          create: (_) => _SeededOverview(
            hub,
            demo,
            CloudRecordingState(
              loading: false,
              hubId: DemoHub.hubId,
              cameras: DemoHub.cameras(testNow),
              recording: DemoHub.cloudRecording(testNow),
              plans: yardPending,
            ),
          ),
        ),
      ],
      const CloudRecordingView(),
    ),
  );

  // Phone only (ADR 0034): one stream the camera uploads itself, no
  // schedules, and its clips aren't sealed.
  screenGolden(
    'cloud recording plan phone only',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1250),
      providers: [
        BlocProvider<PlanBuilderCubit>(
          create: (_) => _SeededBuilder(
            hub,
            demo,
            PlanBuilderState(
              cameraId: DemoHub.livingId,
              loading: false,
              cameraName: 'Living Room',
              singleStream: true,
              selfUpload: true,
              usage: DemoHub.cloudUsage(DemoHub.livingId),
              entitlement: plans,
              draft: [_plan(StreamKind.sub, RecordWhat.continuous, 7)],
            ),
          ),
        ),
      ],
      const PlanBuilderView(),
    ),
  );

  // Cloud AI held (ADR 0118): every camera included, one left out, nothing
  // priced. "starting" and "late": the hub doesn't have the plan yet.
  CloudRecording hubHas(Set<String> ids) => CloudRecording(
    available: true,
    checkedAt: testNow,
    cameras: [
      for (final c in DemoHub.cloudRecording(testNow).cameras)
        CloudRecordingCamera(
          cameraId: c.cameraId,
          state: ids.contains(c.cameraId)
              ? CloudCameraState.active
              : CloudCameraState.off,
          usage: c.usage,
        ),
    ],
  );
  const bundleStorage = StorageUse(
    usedBytes: 120000000000,
    capBytes: 600000000000,
  );
  CoveredCamera covers(String id, String name, CoveredState state) =>
      CoveredCamera(
        hubId: DemoHub.hubId,
        cameraId: id,
        name: name,
        state: state,
        streams: [_plan(StreamKind.main, RecordWhat.events, 30)],
      );
  final bundle = RecordingEntitlement(
    storage: bundleStorage,
    covered: [
      covers(DemoHub.livingId, 'Living Room', CoveredState.active),
      covers(DemoHub.doorId, 'Front Door', CoveredState.active),
      covers(DemoHub.yardId, 'Back Yard', CoveredState.active),
      covers(DemoHub.garageId, 'Garage', CoveredState.off),
    ],
  );
  const recorded = {DemoHub.livingId, DemoHub.doorId, DemoHub.yardId};
  for (final (name, linked, has, late) in [
    ('cloud recording bundle', true, recorded, false),
    ('cloud recording bundle starting', true, <String>{}, false),
    ('cloud recording bundle late', true, <String>{}, true),
    ('cloud recording bundle unlinked', false, recorded, false),
  ]) {
    screenGolden(
      name,
      (spec, scale) => phone(
        spec: spec,
        scale: scale,
        size: const Size(390, 1250),
        providers: [
          BlocProvider<HubLinkCubit>(
            create: (_) => _SeededLink(
              hub,
              HubLinkState(
                status: linked ? HubLinkStatus.owned : HubLinkStatus.notLinked,
                email: 'sam@example.com',
              ),
            ),
          ),
          BlocProvider<CloudRecordingCubit>(
            create: (_) => _SeededOverview(
              hub,
              demo,
              CloudRecordingState(
                loading: false,
                hubId: DemoHub.hubId,
                late: late,
                cameras: DemoHub.cameras(testNow),
                recording: linked
                    ? hubHas(has)
                    : DemoHub.cloudRecording(testNow),
                plans: linked
                    ? bundle
                    : const RecordingEntitlement(storage: bundleStorage),
                tier: CloudTier.ai,
              ),
            ),
          ),
        ],
        const CloudRecordingView(),
      ),
    );
  }

  screenGolden(
    'cloud recording plan included',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      providers: [
        BlocProvider<PlanBuilderCubit>(
          create: (_) => _SeededBuilder(
            hub,
            demo,
            PlanBuilderState(
              cameraId: DemoHub.livingId,
              loading: false,
              cameraName: 'Living Room',
              usage: DemoHub.cloudUsage(DemoHub.livingId),
              entitlement: bundle,
              tier: CloudTier.ai,
              draft: [_plan(StreamKind.sub, RecordWhat.events, 7)],
            ),
          ),
        ),
      ],
      const PlanBuilderView(),
    ),
  );
  // Phone only (ADR 0034, ADR 0035): Your key, off.
  CloudRecordingState phoneOnlyOverview() => CloudRecordingState(
    loading: false,
    hubId: DemoHub.hubId,
    phoneOnly: true,
    cameras: DemoHub.cameras(testNow),
    recording: DemoHub.cloudRecording(testNow),
    plans: yardPending,
  );

  screenGolden(
    'cloud recording overview phone only',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1350),
      providers: [
        BlocProvider<CloudRecordingCubit>(
          create: (_) => _SeededOverview(hub, demo, phoneOnlyOverview()),
        ),
        BlocProvider<ClipKeysCubit>(
          create: (_) => _SeededKeys(
            demo,
            const ClipKeysState(
              available: true,
              loading: false,
              accountId: _account,
            ),
          ),
        ),
      ],
      const CloudRecordingView(),
    ),
  );

  // "Encrypt with your key" on: the key file, a new key, an import.
  screenGolden(
    'cloud recording your key',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1600),
      providers: [
        BlocProvider<CloudRecordingCubit>(
          create: (_) => _SeededOverview(hub, demo, phoneOnlyOverview()),
        ),
        BlocProvider<ClipKeysCubit>(
          create: (_) => _SeededKeys(
            demo,
            ClipKeysState(
              available: true,
              loading: false,
              accountId: _account,
              cloudKey: ClipKey(
                keyId: ring.current.keyId,
                publicKey: ring.current.publicKey,
                setAt: testNow,
              ),
              ring: ring,
              hasCopy: true,
            ),
          ),
        ),
      ],
      const CloudRecordingView(),
    ),
  );

  screenGolden(
    'cloud recording plan phone only encrypted',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1250),
      providers: [
        BlocProvider<PlanBuilderCubit>(
          create: (_) => _SeededBuilder(
            hub,
            demo,
            PlanBuilderState(
              cameraId: DemoHub.livingId,
              loading: false,
              cameraName: 'Living Room',
              singleStream: true,
              selfUpload: true,
              encrypted: true,
              usage: DemoHub.cloudUsage(DemoHub.livingId),
              entitlement: plans,
              draft: [_plan(StreamKind.sub, RecordWhat.continuous, 7)],
            ),
          ),
        ),
      ],
      const PlanBuilderView(),
    ),
  );

  screenGolden(
    'clip keys new key sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 700),
      Builder(
        builder: (context) => _sheet(
          context.l10n.cloudRecordingKeysRotateTitle,
          CsConfirmBody(
            helper: context.l10n.cloudRecordingKeysRotateHelper,
            confirmLabel: context.l10n.cloudRecordingKeysRotate,
            cancelLabel: context.l10n.commonCancel,
            destructive: false,
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'clip keys save sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 700),
      Builder(
        builder: (context) => _sheet(
          context.l10n.cloudRecordingKeysSaveTitle,
          CsConfirmBody(
            helper: context.l10n.cloudRecordingKeysAnyone,
            confirmLabel: context.l10n.cloudRecordingKeysSaveAction,
            cancelLabel: context.l10n.commonCancel,
            destructive: false,
          ),
        ),
      ),
    ),
  );

  screenGolden(
    'clip keys import sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 844),
      Builder(
        builder: (context) => _sheet(
          context.l10n.cloudRecordingKeysImport,
          ImportKeysView(picker: FakeKeyFilePicker()),
        ),
      ),
    ),
  );

  screenGolden(
    'clip keys code sheet',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 700),
      Builder(
        builder: (context) => _sheet(
          context.l10n.cloudRecordingKeysCodeTitle,
          CsTextForm(
            label: context.l10n.homesCodeLabel,
            actionLabel: context.l10n.cloudRecordingKeysCodeAction,
            capitalization: TextCapitalization.characters,
          ),
        ),
      ),
    ),
  );

  // Turning it on makes the account's recovery code: the backups' sheet,
  // saying what it opens here.
  screenGolden(
    'clip keys recovery code',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 900),
      Builder(
        builder: (context) => _sheet(
          context.l10n.homesCodeTitle,
          RecoveryCodeView(
            code: RecoveryCode.fromBytes(List.generate(20, (i) => i * 13)),
            isNew: true,
            helper: context.l10n.cloudRecordingKeysCodeHelper,
          ),
        ),
      ),
    ),
  );

  final day = DateTime(2026, 10, 4);
  final clips = DemoHub.cloudClips(DemoHub.livingId, day, testNow);
  screenGolden(
    'cloud clips',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1400),
      providers: [
        BlocProvider<CloudClipsCubit>(
          create: (_) => _SeededClips(
            hub,
            CloudClipsState(
              loading: false,
              days: [for (var d = 4; d >= 1; d--) DateTime(2026, 10, d)],
              day: day,
              clips: clips,
              selected: clips[1],
              progress: 0.6,
            ),
          ),
        ),
      ],
      const CloudClipsView(cameraName: 'Living Room'),
    ),
  );

  // Sealed with a key this phone doesn't have (ADR 0035).
  screenGolden(
    'cloud clips needs key',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1500),
      providers: [
        BlocProvider<CloudClipsCubit>(
          create: (_) => _SeededClips(
            hub,
            CloudClipsState(
              loading: false,
              days: [for (var d = 4; d >= 1; d--) DateTime(2026, 10, d)],
              day: day,
              clips: clips,
              selected: clips[1],
              failure: const AppFailure(
                FailureKind.unknown,
                code: RecordingErrors.needsKey,
                status: 409,
                detail: NeedsKey(keyId: '7t2IPaCpRRWT3Ao45YP7dw'),
              ),
            ),
          ),
        ),
      ],
      const CloudClipsView(cameraName: 'Living Room'),
    ),
  );
}
