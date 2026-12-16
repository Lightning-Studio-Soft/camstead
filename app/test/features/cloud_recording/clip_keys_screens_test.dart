import 'dart:math';

import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_module.dart';
import 'package:camstead/features/cloud_recording/data/clip_key_store.dart';
import 'package:camstead/features/cloud_recording/data/key_file_picker.dart';
import 'package:camstead/features/cloud_recording/domain/clip_key_dto.dart';
import 'package:camstead/features/cloud_recording/domain/clip_keys.dart';
import 'package:camstead/features/cloud_recording/domain/recording_cloud.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/clip_keys_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_clips_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/cloud_recording_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/cubit/plan_builder_cubit.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/cloud_clips_screen.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/cloud_recording_screen.dart';
import 'package:camstead/features/cloud_recording/presentation/screens/plan_builder_screen.dart';
import 'package:camstead/features/cloud_recording/presentation/widgets/clip_keys_section.dart';
import 'package:camstead/features/homes/data/recovery_codes.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fake_video.dart';
import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';
import '../account/account_fakes.dart';
import '../settings/settings_screens_test.dart' show frames;

const _account = '0192d3a4-0000-7000-8000-000000000a01';

void main() {
  late ThemeCubit themes;
  late FakeHubRepository hub;
  late DemoRecording demo;
  late MemorySecretStore keySecrets;
  late MemorySecretStore codeSecrets;
  late RecordingSharer sharer;
  late FakeKeyFilePicker picker;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    final prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    themes = await themeCubit(prefs);
    hub = fakeHub();
    demo = DemoRecording(testClock);
    keySecrets = MemorySecretStore();
    codeSecrets = MemorySecretStore();
    sharer = GetIt.I<Sharer>() as RecordingSharer;
    picker = FakeKeyFilePicker();
    GetIt.I.registerSingleton<KeyFilePicker>(picker);
    FakeVideoPlatform.install();
  });
  tearDown(() async {
    await themes.close();
    await GetIt.I.reset();
  });

  void phoneView(WidgetTester tester) {
    tester.view
      ..physicalSize = const Size(1170, 7000)
      ..devicePixelRatio = 3;
    addTearDown(tester.view.reset);
  }

  ClipKeysCubit keysCubit() => ClipKeysCubit(
    cloud: demo.cloud,
    store: ClipKeyStore(keySecrets),
    codes: RecoveryCodes(codeSecrets),
    accountId: () async => _account,
    sharer: sharer,
    toHub: (ring) => hub.setCloudRecordingKeys(ring.toHub()),
    random: Random(4),
  );

  /// Lets the cubit's work (crypto, the fake cloud) finish, then draws.
  Future<void> work(WidgetTester tester) async {
    await tester.runAsync(
      () => Future<void>.delayed(const Duration(milliseconds: 100)),
    );
    await frames(tester);
  }

  Future<ClipKeysCubit> overview(WidgetTester tester) async {
    phoneView(tester);
    final overview = CloudRecordingCubit(
      hub: hub,
      cloud: demo.cloud,
      purchases: demo.purchases,
      phoneOnly: true,
    );
    final keys = keysCubit();
    addTearDown(overview.close);
    addTearDown(keys.close);
    await tester.runAsync(overview.load);
    await tester.pumpWidget(
      themedApp(
        const ClipKeysEffects(child: CloudRecordingView()),
        providers: [
          BlocProvider<ThemeCubit>.value(value: themes),
          BlocProvider<CloudRecordingCubit>.value(value: overview),
          BlocProvider<ClipKeysCubit>.value(value: keys),
        ],
      ),
    );
    // As the screen does: loaded under its listener (it may ask at once).
    await tester.runAsync(keys.load);
    await frames(tester);
    return keys;
  }

  testWidgets('Encrypt with your key: on with a new code, then the key '
      'file, a new key and an import', (tester) async {
    final keys = await overview(tester);
    expect(find.byKey(const Key('clipKeys.on')), findsOneWidget);
    expect(find.text('Sealed on arrival, not end to end'), findsOneWidget);
    expect(find.byKey(const Key('clipKeys.rotate')), findsNothing);

    // On: the account's first recovery code, saved, then the first key.
    await tester.tap(find.byKey(const Key('clipKeys.on')));
    await work(tester);
    expect(find.byKey(const Key('code.value')), findsOneWidget);
    expect(
      find.text('Only this code opens your keys on a new device'),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('code.saved')));
    await work(tester);
    expect(keys.state.on, isTrue);
    expect(demo.cloud.clipKeyState, isNotNull);
    expect(hub.cloudRecordingKeys, keys.state.ring!.toHub());
    expect(find.byKey(const Key('clipKeys.anyone')), findsOneWidget);

    // Save key file: what it can do first, then the share sheet.
    await tester.tap(find.byKey(const Key('clipKeys.save')));
    await frames(tester);
    expect(
      find.text('Anyone with the key file can open your clips'),
      findsNWidgets(2),
    );
    await tester.tap(find.byKey(const Key('clipKeys.saveConfirm')));
    await work(tester);
    expect(
      sharer.textFiles[ClipKeysCubit.keyFileName],
      keys.state.ring!.toKeyFile(),
    );

    // New key, once confirmed.
    await tester.tap(find.byKey(const Key('clipKeys.rotate')));
    await frames(tester);
    expect(
      find.text('New clips use it, older ones still open'),
      findsOneWidget,
    );
    await tester.tap(find.byKey(const Key('clipKeys.rotateConfirm')));
    await work(tester);
    expect(keys.state.ring!.keys, hasLength(2));
    expect(demo.cloud.clipKeyState!.keyId, keys.state.ring!.current.keyId);

    // Import: pasted text adds the key this phone lacked.
    final other = await tester.runAsync(() => ClipKeyPair.generate(Random(8)));
    await tester.tap(find.byKey(const Key('clipKeys.import')));
    await frames(tester);
    await tester.enterText(
      find.byKey(const Key('clipKeys.importField')),
      ClipKeyring([other!]).toKeyFile(),
    );
    await tester.tap(find.byKey(const Key('clipKeys.importGo')));
    await work(tester);
    expect(keys.state.ring!.keys, hasLength(3));
    expect(keys.state.ring!.has(other.keyId), isTrue);

    // ... or a file from the picker.
    final third = await tester.runAsync(() => ClipKeyPair.generate(Random(9)));
    picker.text = ClipKeyring([third!]).toKeyFile();
    await tester.tap(find.byKey(const Key('clipKeys.import')));
    await frames(tester);
    await tester.tap(find.byKey(const Key('clipKeys.importChoose')));
    await work(tester);
    expect(picker.picks, 1);
    expect(keys.state.ring!.has(third.keyId), isTrue);

    // Off: new clips plain, the keys stay.
    await tester.tap(find.byKey(const Key('clipKeys.on')));
    await work(tester);
    expect(keys.state.on, isFalse);
    expect(keys.state.ring!.keys, hasLength(4));
    expect(find.byKey(const Key('clipKeys.save')), findsNothing);
  });

  testWidgets('a new phone types the recovery code to get the keys back', (
    tester,
  ) async {
    // Another phone turned it on: the cloud has the key and the copy.
    final code = RecoveryCode.generate(Random(3));
    await tester.runAsync(() async {
      final first = ClipKeysCubit(
        cloud: demo.cloud,
        store: ClipKeyStore(MemorySecretStore()),
        codes: RecoveryCodes(
          MemorySecretStore()..values[RecoveryCodes.key(_account)] = code.plain,
        ),
        accountId: () async => _account,
        sharer: sharer,
      );
      await first.load();
      await first.setEnabled(on: true);
      await first.close();
    });
    final keys = await overview(tester);
    // It asks at once: this phone has no keys at all.
    expect(find.byKey(const Key('clipKeys.codeField')), findsOneWidget);
    await tester.enterText(
      find.byKey(const Key('clipKeys.codeField')),
      code.grouped,
    );
    await tester.tap(find.byKey(const Key('clipKeys.codeGo')));
    await work(tester);
    expect(keys.state.missingKey, isFalse);
    expect(find.byKey(const Key('clipKeys.restore')), findsNothing);
    expect(hub.cloudRecordingKeys?.has(demo.cloud.clipKeyState!.keyId), isTrue);
  });

  testWidgets('a cloud clip that needs the key: the code brings it', (
    tester,
  ) async {
    phoneView(tester);
    final code = RecoveryCode.generate(Random(3));
    late ClipKeyring ring;
    await tester.runAsync(() async {
      ring = ClipKeyring([await ClipKeyPair.generate(Random(6))]);
      final seal = await ClipKeysSeal.derive(code, _account);
      await demo.cloud.putClipKeys(
        ClipKeysRequest(
          sealed: await seal.seal(ring.toKeyFile()),
          codeKeyId: seal.id,
        ),
      );
      await demo.cloud.setClipKey(
        ClipKeyRequest(publicKey: ring.current.publicKey),
      );
    });
    hub.cloudClipsSealedWith = ring.current.keyId;
    final clips = CloudClipsCubit(
      hub,
      cameraId: DemoHub.livingId,
      clock: testClock,
      sharer: sharer,
    );
    final keys = keysCubit();
    addTearDown(clips.close);
    addTearDown(keys.close);
    await tester.runAsync(() async {
      await clips.load();
      await keys.load(prompt: false);
    });
    await tester.pumpWidget(
      themedApp(
        Builder(
          builder: (context) => ClipKeysEffects(
            onKeys: clips.retry,
            child: const CloudClipsView(cameraName: 'Living Room'),
          ),
        ),
        providers: [
          BlocProvider<ThemeCubit>.value(value: themes),
          BlocProvider<CloudClipsCubit>.value(value: clips),
          BlocProvider<ClipKeysCubit>.value(value: keys),
        ],
      ),
    );
    await frames(tester);
    await tester.tap(
      find.byKey(Key('cloudClips.${clips.state.clips.first.id}')),
    );
    await work(tester);
    expect(clips.state.needsKey, isTrue);
    expect(find.byKey(const Key('cloudClips.needsKey')), findsOneWidget);
    expect(find.text('This clip needs your key'), findsOneWidget);

    await tester.tap(find.byKey(const Key('cloudClips.useCode')));
    await work(tester);
    await tester.enterText(
      find.byKey(const Key('clipKeys.codeField')),
      code.plain,
    );
    await tester.tap(find.byKey(const Key('clipKeys.codeGo')));
    await work(tester);
    await work(tester);
    expect(hub.cloudRecordingKeys?.has(ring.current.keyId), isTrue);
    expect(clips.state.needsKey, isFalse);
    expect(clips.state.source, isA<ClipSource>());
    expect(find.byKey(const Key('cloudClips.needsKey')), findsNothing);
  });

  testWidgets('the plan builder says whether clips are sealed with your key', (
    tester,
  ) async {
    phoneView(tester);
    Future<void> show({required bool sealed}) async {
      final cubit = PlanBuilderCubit(
        hub: hub,
        cloud: demo.cloud,
        purchases: demo.purchases,
        cameraId: DemoHub.livingId,
        selfUpload: true,
      );
      addTearDown(cubit.close);
      await tester.runAsync(cubit.load);
      await tester.pumpWidget(
        themedApp(
          const PlanBuilderView(),
          providers: [
            BlocProvider<ThemeCubit>.value(value: themes),
            BlocProvider<PlanBuilderCubit>.value(value: cubit),
          ],
        ),
      );
      await frames(tester);
      expect(
        find.byKey(const Key('cloudRecording.encryptedNote')),
        sealed ? findsOneWidget : findsNothing,
      );
      expect(
        find.text("Without a hub, clips aren't end-to-end encrypted"),
        sealed ? findsNothing : findsOneWidget,
      );
    }

    await show(sealed: false);
    await tester.pumpWidget(const SizedBox());
    await tester.runAsync(
      () => demo.cloud.setClipKey(
        const ClipKeyRequest(
          publicKey: 'j0DFrbaPJWJK5bIU6nZ6bslNgp09e14a0bpvPiE4KF8',
        ),
      ),
    );
    await show(sealed: true);
    expect(find.text('Encrypted with your key'), findsOneWidget);
  });

  test('the module: keys for the hub inside the app only', () async {
    final g = GetIt.I
      ..unregister<Env>()
      ..registerSingleton<Env>(
        const Env(
          name: 'test',
          devMenu: false,
          demoLiveEvents: false,
          cloudUrl: 'https://cloud.test',
        ),
      )
      ..unregister<PhoneHub>()
      ..registerSingleton<PhoneHub>(FakePhoneHub()..hubId = 'phone-hub')
      ..registerSingleton<AccountRepository>(
        FakeAccountRepository()..stored = sam,
      )
      ..registerSingleton<RecordingCloud>(demo.cloud)
      ..registerSingleton<RecoveryCodes>(RecoveryCodes(codeSecrets))
      ..registerSingleton<ClipKeyStore>(ClipKeyStore(keySecrets));
    registerCloudRecording(g);
    final onPhone = _OnPhone();
    final keys = g<ClipKeysCubit>(param1: onPhone);
    await keys.load();
    expect(keys.state.available, isTrue);
    expect(keys.state.accountId, sam.id);
    await RecoveryCodes(codeSecrets).save(sam.id, RecoveryCode.generate());
    await keys.setEnabled(on: true);
    expect(keys.state.on, isTrue);
    expect(onPhone.cloudRecordingKeys, keys.state.ring!.toHub());
    await keys.close();
    // Another hub, or the demo: no keys, no section.
    for (final other in [fakeHub(), _OnPhone(id: 'home-hub')]) {
      final c = g<ClipKeysCubit>(param1: other);
      await c.load();
      expect(c.state.available, isFalse);
      await c.close();
    }
  });
}

/// The hub inside the app, as the module sees it (not the demo).
class _OnPhone extends FakeHubRepository {
  _OnPhone({this.id = 'phone-hub'})
    : super(clock: testClock, bundle: DiskBundle());

  final String id;

  @override
  String get hubId => id;

  @override
  bool get isDemo => false;
}
