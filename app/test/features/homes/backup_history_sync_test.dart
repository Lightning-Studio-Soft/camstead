import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/hub_homes_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/features/homes/data/recovery_codes.dart';
import 'package:camstead/features/homes/domain/homes_crypto.dart';
import 'package:camstead/features/homes/domain/homes_dto.dart';
import 'package:camstead/features/homes/presentation/cubit/alert_history_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/backup_cubit.dart';
import 'package:camstead/features/homes/presentation/cubit/settings_sync_cubit.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import 'homes_fakes.dart';

Json _vector(String name) => asJson(
  jsonDecode(File('../contracts/fixtures/homes/$name').readAsStringSync()),
);

/// A hub with the backup vector's id (so keys derive as in the vector),
/// linked, with no cameras unless `cameras`.
class _Hub extends FakeHubRepository {
  _Hub({this.id = '0192a8f0-0000-7000-8000-000000000001', int cameras = 0})
    : _cameraCount = cameras,
      super(clock: testClock, bundle: DiskBundle()) {
    accountState = AccountLink(linked: true, linkedAt: testNow);
  }

  final String id;
  final int _cameraCount;
  RestoreRequest? restored;
  Result<RestoreResponse>? restoreAnswer;
  bool historyFails = false;
  bool setBackupFails = false;

  @override
  Future<Result<BackupSettings>> setBackup(BackupRequest request) async =>
      setBackupFails
      ? const Err(AppFailure(FailureKind.offline))
      : await super.setBackup(request);

  @override
  String get hubId => id;

  @override
  Future<Result<HubInfo>> hub() async =>
      (await super.hub()).map((h) => h.copyWith(cameraCount: _cameraCount));

  @override
  Future<Result<RestoreResponse>> restore(RestoreRequest request) async {
    restored = request;
    return restoreAnswer ??
        Ok(
          RestoreResponse.fromJson(
            asJson(
              jsonDecode(
                File('../contracts/fixtures/hub/restore_response.json')
                    .readAsStringSync(),
              ),
            ),
          ),
        );
  }

  @override
  Future<Result<HistoryAccess>> historyAccess() async => historyFails
      ? const Err(AppFailure(FailureKind.offline))
      : await super.historyAccess();
}

void main() {
  late FakeHomesRepository homes;
  late MemorySecretStore secrets;
  late RecoveryCodes codes;
  final backupVector = _vector('backup_vector.json');
  final vectorCode = RecoveryCode.tryParse(
    backupVector['recoveryCode'] as String,
  )!;

  setUp(() {
    homes = FakeHomesRepository();
    secrets = MemorySecretStore();
    codes = memoryCodes(secrets);
  });

  group('BackupCubit', () {
    late _Hub hub;
    final restoredWith = <RestoreResponse>[];

    BackupCubit build({String? account = 'acct'}) => BackupCubit(
      hub: hub,
      homes: homes,
      codes: codes,
      accountId: () async => account,
      swap: (r) async => restoredWith.add(r),
    );

    setUp(() {
      hub = _Hub();
      restoredWith.clear();
    });

    blocTest<BackupCubit, BackupState>(
      "loads the hub's backup, its link, its cameras and the account",
      build: build,
      act: (c) => c.load(),
      expect: () => const [
        BackupState(
          loading: false,
          settings: BackupSettings(enabled: false),
          linked: true,
          accountId: 'acct',
          cameraCount: 0,
        ),
      ],
      verify: (c) => expect(c.state.canRestore, isTrue),
    );

    blocTest<BackupCubit, BackupState>(
      'first time: a new code is shown; nothing is kept or sent before '
      '"Saved it"',
      build: build,
      act: (c) async {
        await c.load();
        await c.turnOn();
      },
      verify: (c) async {
        expect(c.state.effect, BackupEffect.showCode);
        expect(c.state.codeIsNew, isTrue);
        expect(c.state.code, isNotNull);
        expect(await codes.read('acct'), isNull);
        expect(hub.backupKey, isNull);
      },
    );

    blocTest<BackupCubit, BackupState>(
      '"Saved it": the code is kept and the hub gets the key derived from it',
      build: build,
      act: (c) async {
        await c.load();
        await c.turnOn();
        await c.codeSaved();
      },
      verify: (c) async {
        final code = (await codes.read('acct'))!;
        final key = await BackupKey.derive(code, hub.hubId);
        expect(hub.backupKey, key.key);
        expect(c.state.enabled, isTrue);
        expect(c.state.effect, BackupEffect.enabled);
        expect(c.state.storedCode, code);
        // The code itself is never sent: only the key.
        expect(hub.backupKey, isNot(code.plain));
      },
    );

    blocTest<BackupCubit, BackupState>(
      'closing the code without saving keeps everything off',
      build: build,
      act: (c) async {
        await c.load();
        await c.turnOn();
        c.codeDismissed();
      },
      verify: (c) async {
        expect(c.state.code, isNull);
        expect(c.state.enabled, isFalse);
        expect(await codes.read('acct'), isNull);
      },
    );

    blocTest<BackupCubit, BackupState>(
      "with the account's code already here: on at once",
      setUp: () => codes.save('acct', vectorCode),
      build: build,
      act: (c) async {
        await c.load();
        await c.turnOn();
      },
      verify: (c) {
        expect(hub.backupKey, backupVector['key']);
        expect(c.state.effect, BackupEffect.enabled);
      },
    );

    blocTest<BackupCubit, BackupState>(
      'signed out: sign in first',
      build: () => build(account: null),
      act: (c) async {
        await c.load();
        await c.turnOn();
      },
      verify: (c) => expect(c.state.effect, BackupEffect.needsSignIn),
    );

    blocTest<BackupCubit, BackupState>(
      'the plan doesn\'t include it: "Needs Plus"',
      setUp: () => hub.backupState = const BackupSettings(
        enabled: true,
        lastError: BackupError.planRequired,
      ),
      build: build,
      act: (c) => c.load(),
      verify: (c) => expect(c.state.needsPlus, isTrue),
    );

    blocTest<BackupCubit, BackupState>(
      'back up now, and off',
      setUp: () async {
        await codes.save('acct', vectorCode);
        hub
          ..backupKey = 'k'
          ..backupState = const BackupSettings(enabled: true);
      },
      build: build,
      act: (c) async {
        await c.load();
        await c.backUpNow();
        expect(c.state.effect, BackupEffect.backedUp);
        expect(c.state.settings?.lastAt, testNow);
        await c.turnOff(deleteCopy: false);
      },
      verify: (c) {
        expect(c.state.enabled, isFalse);
        expect(homes.calls, ['backups'], reason: 'nothing deleted');
        expect(
          c.state.copy,
          fixtureBackups.first,
          reason: 'the kept copy shows',
        );
      },
    );

    blocTest<BackupCubit, BackupState>(
      'off and delete: the hub stops first, then the copy goes',
      setUp: () =>
          hub.backupState = BackupSettings(enabled: true, lastAt: testNow),
      build: build,
      act: (c) async {
        await c.load();
        await c.turnOff(deleteCopy: true);
      },
      verify: (c) {
        expect(hub.backupState.enabled, isFalse);
        expect(c.state.enabled, isFalse);
        expect(homes.calls, ['deleteBackup ${hub.hubId}']);
        expect(c.state.copy, isNull);
        expect(c.state.effect, BackupEffect.copyDeleted);
      },
    );

    blocTest<BackupCubit, BackupState>(
      'the cloud out of reach: off, and the copy stays in sight to retry',
      setUp: () {
        hub.backupState = BackupSettings(enabled: true, lastAt: testNow);
        homes.deleteAnswer = const Err(AppFailure(FailureKind.offline));
      },
      build: build,
      act: (c) async {
        await c.load();
        await c.turnOff(deleteCopy: true);
        expect(c.state.enabled, isFalse);
        expect(c.state.copy, fixtureBackups.first);
        homes.deleteAnswer = const Ok(null);
        await c.deleteCopy();
      },
      verify: (c) {
        expect(c.state.copy, isNull);
        expect(c.state.effect, BackupEffect.copyDeleted);
      },
    );

    blocTest<BackupCubit, BackupState>(
      "another account's copy, or none: it says so",
      setUp: () {
        hub.backupState = BackupSettings(enabled: true, lastAt: testNow);
        homes.deleteAnswer = const Err(AppFailure(FailureKind.notFound));
      },
      build: build,
      act: (c) async {
        await c.load();
        await c.turnOff(deleteCopy: true);
      },
      verify: (c) => expect(c.state.effect, BackupEffect.noCopy),
    );

    blocTest<BackupCubit, BackupState>(
      'signed out: off, then sign in to delete the copy',
      setUp: () =>
          hub.backupState = BackupSettings(enabled: true, lastAt: testNow),
      build: () => build(account: null),
      act: (c) async {
        await c.load();
        await c.turnOff(deleteCopy: true);
      },
      verify: (c) {
        expect(c.state.enabled, isFalse);
        expect(c.state.effect, BackupEffect.needsSignIn);
        expect(homes.calls, isEmpty);
      },
    );

    blocTest<BackupCubit, BackupState>(
      'the hub out of reach: nothing changes, the copy stays',
      setUp: () {
        hub
          ..backupState = BackupSettings(enabled: true, lastAt: testNow)
          ..setBackupFails = true;
      },
      build: build,
      act: (c) async {
        await c.load();
        await c.turnOff(deleteCopy: true);
      },
      verify: (c) {
        expect(c.state.enabled, isTrue);
        expect(c.state.effect, BackupEffect.failed);
        expect(homes.calls, isEmpty);
      },
    );

    blocTest<BackupCubit, BackupState>(
      'restore with the wrong code: refused before anything is downloaded',
      build: build,
      act: (c) async {
        await c.load();
        await c.loadBackups();
        final code = RecoveryCode.generate();
        await c.restore(c.state.backups!.first, code.grouped);
        expect(c.state.restoreFailure?.code, 'bad_backup');
        await c.restore(c.state.backups!.first, 'not a code');
      },
      verify: (c) {
        expect(c.state.restoreFailure?.code, 'bad_backup');
        expect(homes.calls, ['backups']);
        expect(hub.restored, isNull);
      },
    );

    blocTest<BackupCubit, BackupState>(
      'restore: the backup and its key go to the hub, then the pairing '
      'moves to the restored hub',
      build: build,
      act: (c) async {
        await c.load();
        await c.loadBackups();
        await c.restore(
          c.state.backups!.first,
          (backupVector['recoveryCode'] as String).toLowerCase(),
        );
      },
      verify: (c) async {
        expect(homes.calls, ['backups', 'backup ${fixtureBackup.hubId}']);
        expect(
          hub.restored,
          RestoreRequest(
            hubId: fixtureBackup.hubId,
            sealed: fixtureBackup.sealed!,
            key: backupVector['key'] as String,
          ),
        );
        expect(c.state.effect, BackupEffect.restored);
        expect(restoredWith.single.token, isNotEmpty);
        // The code that opened it is now the account's code here.
        expect(await codes.read('acct'), vectorCode);
      },
    );

    blocTest<BackupCubit, BackupState>(
      'the hub refusing the backup says why; nothing moves',
      setUp: () => hub.restoreAnswer = const Err(
        AppFailure(FailureKind.unknown, code: 'not_fresh', status: 409),
      ),
      build: build,
      act: (c) async {
        await c.load();
        await c.loadBackups();
        await c.restore(
          c.state.backups!.first,
          backupVector['recoveryCode'] as String,
        );
      },
      verify: (c) {
        expect(c.state.restoreFailure?.code, 'not_fresh');
        expect(restoredWith, isEmpty);
      },
    );

    test("a hub with cameras can't restore", () async {
      hub = _Hub(cameras: 2);
      final c = build();
      await c.load();
      expect(c.state.canRestore, isFalse);
      await c.close();
    });
  });

  group('AlertHistoryCubit', () {
    final v = _vector('history_vector.json');
    final entry = HistoryEntry.fromJson(asJson(v['entry']));
    late _Hub hub;

    setUp(() {
      hub = _Hub(id: v['hubId'] as String)
        ..historyState = HistoryAccess(
          key: v['key'] as String,
          stream: v['stream'] as String,
          enabled: true,
        );
    });

    AlertHistoryCubit build() =>
        AlertHistoryCubit(hub: hub, homes: homes, secrets: secrets);

    blocTest<AlertHistoryCubit, AlertHistoryState>(
      'a free plan: the hub says the cloud keeps a day',
      setUp: () {
        hub.historyState = HistoryAccess(
          key: v['key'] as String,
          stream: v['stream'] as String,
          days: 1,
          enabled: true,
        );
        homes.historyPage = (s, b) => Ok(HistoryPage(entries: [entry]));
      },
      build: build,
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.days, 1);
        expect(c.state.off, isNull, reason: 'kept, for a day');
        expect(c.state.items, hasLength(1));
      },
    );

    blocTest<AlertHistoryCubit, AlertHistoryState>(
      "opens the sealed alerts with the hub's key",
      setUp: () =>
          homes.historyPage = (s, b) =>
              Ok(HistoryPage(entries: [entry], nextBefore: 'next')),
      build: build,
      act: (c) => c.load(),
      expect: () => [
        AlertHistoryState(
          loading: false,
          items: [
            HistoryItem(
              id: entry.id,
              at: DateTime.utc(2026, 10, 4, 20, 15, 12, 829),
              cameraName: 'Test camera',
              kind: 'person',
            ),
          ],
          nextBefore: 'next',
        ),
      ],
      verify: (_) => expect(homes.calls, ['history ${v['stream']} -']),
    );

    blocTest<AlertHistoryCubit, AlertHistoryState>(
      "pages on, and leaves out what doesn't open",
      setUp: () => homes.historyPage = (s, b) => Ok(
        b == null
            ? HistoryPage(entries: [entry], nextBefore: 'next')
            : HistoryPage(
                entries: [
                  HistoryEntry(id: 'forged', at: testNow, sealed: entry.sealed),
                ],
              ),
      ),
      build: build,
      act: (c) async {
        await c.load();
        await c.more();
      },
      verify: (c) {
        expect(c.state.items, hasLength(1));
        expect(c.state.hasMore, isFalse);
      },
    );

    blocTest<AlertHistoryCubit, AlertHistoryState>(
      'the hub down: the key kept on the phone still opens history',
      setUp: () async {
        // Read once while the hub answered.
        final c = build();
        await c.load();
        await c.close();
        hub.historyFails = true;
        homes.historyPage = (s, b) => Ok(HistoryPage(entries: [entry]));
      },
      build: build,
      act: (c) => c.load(),
      verify: (c) => expect(c.state.items, hasLength(1)),
    );

    blocTest<AlertHistoryCubit, AlertHistoryState>(
      'never read and the hub down: offline',
      setUp: () => hub.historyFails = true,
      build: build,
      act: (c) => c.load(),
      verify: (c) => expect(c.state.failure?.kind, FailureKind.offline),
    );

    blocTest<AlertHistoryCubit, AlertHistoryState>(
      'not kept: an unlinked hub, or a plan without it',
      setUp: () => hub.historyState = HistoryAccess(
        key: v['key'] as String,
        stream: v['stream'] as String,
      ),
      build: build,
      act: (c) async {
        await c.load();
        expect(c.state.off, HistoryOff.needsPlus);
        hub.accountState = const AccountLink(linked: false);
        await c.load();
      },
      verify: (c) => expect(c.state.off, HistoryOff.notLinked),
    );
  });

  group('SettingsSyncCubit', () {
    late LocalPrefs prefs;
    late FakeAppearance appearance;
    const sunrise = Appearance(themeId: 'sunrise', textScale: 1.15);

    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      prefs = await LocalPrefs.open();
      appearance = FakeAppearance();
    });

    String? account;
    setUp(() => account = 'acct');

    SettingsSyncCubit build() => SettingsSyncCubit(
      homes: homes,
      appearance: appearance,
      prefs: prefs,
      accountId: () async => account,
    );

    blocTest<SettingsSyncCubit, SettingsSyncState>(
      "off by default; on takes the account's appearance",
      setUp: () => homes.settingsDoc = Ok(
        SyncedSettings(
          settings: {'appearance': sunrise.toJson(), 'future': 1},
          revision: 4,
        ),
      ),
      build: build,
      act: (c) async {
        expect(c.state.enabled, isFalse);
        await c.setEnabled(on: true);
      },
      verify: (c) {
        expect(appearance.applied, [sunrise]);
        expect(c.state.revision, 4);
        expect(homes.puts, isEmpty, reason: 'nothing to send back');
        expect(prefs.getBool(SettingsSyncCubit.enabledKey), isTrue);
      },
    );

    blocTest<SettingsSyncCubit, SettingsSyncState>(
      "an account with nothing yet gets this phone's; changes go up, "
      'unknown keys kept',
      setUp: () => homes.settingsDoc = const Ok(
        SyncedSettings(settings: {'future': 1}, revision: 1),
      ),
      build: build,
      act: (c) async {
        await c.setEnabled(on: true);
        appearance.set(sunrise);
        await Future<void>.delayed(Duration.zero);
      },
      verify: (c) {
        expect(homes.puts.map((p) => p.revision), [1, 2]);
        expect(homes.puts.last.settings['appearance'], sunrise.toJson());
        expect(homes.puts.last.settings['future'], 1);
        expect(c.state.revision, 3);
      },
    );

    blocTest<SettingsSyncCubit, SettingsSyncState>(
      'another phone wrote first: read its revision, then this change',
      setUp: () {
        homes.settingsDoc = Ok(
          SyncedSettings(
            settings: {'appearance': const Appearance().toJson()},
            revision: 2,
          ),
        );
        homes.putAnswers.add(
          const Err(AppFailure(FailureKind.unknown, code: 'conflict')),
        );
      },
      build: build,
      act: (c) async {
        await c.setEnabled(on: true);
        homes.settingsDoc = Ok(
          SyncedSettings(
            settings: {'appearance': const Appearance().toJson()},
            revision: 5,
          ),
        );
        appearance.set(sunrise);
        await Future<void>.delayed(Duration.zero);
        await Future<void>.delayed(Duration.zero);
      },
      verify: (c) {
        expect(homes.puts.map((p) => p.revision), [2, 5]);
        expect(c.state.revision, 6);
      },
    );

    blocTest<SettingsSyncCubit, SettingsSyncState>(
      'a plan without it turns sync off: "Needs Plus"',
      setUp: () => homes.settingsDoc = const Err(planRequired),
      build: build,
      act: (c) => c.setEnabled(on: true),
      verify: (c) {
        expect(c.state.enabled, isFalse);
        expect(c.state.needsPlus, isTrue);
        expect(prefs.getBool(SettingsSyncCubit.enabledKey), isFalse);
      },
    );

    blocTest<SettingsSyncCubit, SettingsSyncState>(
      'signed out: sign in first',
      setUp: () => account = null,
      build: build,
      act: (c) => c.setEnabled(on: true),
      expect: () => const [SettingsSyncState(needsSignIn: true)],
    );

    blocTest<SettingsSyncCubit, SettingsSyncState>(
      "off deletes the account's copy and keeps this phone's settings",
      build: build,
      act: (c) async {
        await c.setEnabled(on: true);
        final gate = Completer<void>();
        homes.putGate = gate.future;
        appearance.set(sunrise);
        await Future<void>.delayed(Duration.zero);
        final off = c.setEnabled(on: false);
        await Future<void>.delayed(Duration.zero);
        expect(c.state.enabled, isFalse, reason: 'off at once');
        expect(homes.calls.last, 'put 1');
        gate.complete();
        await off;
        appearance.set(const Appearance());
        await Future<void>.delayed(Duration.zero);
      },
      verify: (c) {
        // After the change that was on its way up.
        expect(homes.calls, ['settings', 'put 0', 'put 1', 'deleteSettings']);
        expect(c.state.enabled, isFalse);
        expect(appearance.applied, isEmpty);
        expect(prefs.getString(SettingsSyncCubit.forgetKey), isNull);
      },
    );

    test('off while offline: deleted at the next start', () async {
      final c = build();
      await c.setEnabled(on: true);
      homes.deleteSettingsAnswer = const Err(AppFailure(FailureKind.offline));
      await c.setEnabled(on: false);
      expect(c.state.enabled, isFalse);
      await c.close();

      homes.calls.clear();
      homes.deleteSettingsAnswer = const Ok(null);
      // Another account signed in: its copy isn't the one to delete.
      account = 'other';
      final other = build();
      await other.start();
      expect(homes.calls, isEmpty);
      account = 'acct';
      await other.start();
      expect(homes.calls, ['deleteSettings']);
      await other.start();
      expect(homes.calls, ['deleteSettings'], reason: 'once');
      await other.close();
    });

    test('on again before it could be deleted: the copy stays', () async {
      final c = build();
      await c.setEnabled(on: true);
      homes.deleteSettingsAnswer = const Err(AppFailure(FailureKind.offline));
      await c.setEnabled(on: false);
      homes.deleteSettingsAnswer = const Ok(null);
      await c.setEnabled(on: true);
      homes.calls.clear();
      await c.start();
      expect(homes.calls, isNot(contains('deleteSettings')));
      await c.close();
    });

    test('on at start, it follows the account', () async {
      await prefs.setBool(SettingsSyncCubit.enabledKey, value: true);
      homes.settingsDoc = Ok(
        SyncedSettings(settings: {'appearance': sunrise.toJson()}, revision: 1),
      );
      final c = build();
      await c.start();
      expect(appearance.applied, [sunrise]);
      await c.close();
    });
  });
}
