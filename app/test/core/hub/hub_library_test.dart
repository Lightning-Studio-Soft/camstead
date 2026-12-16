import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/hub/hub_keep_alive.dart';
import 'package:camstead/core/hub/hub_library.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_hub_key.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead_hub_native/camstead_hub_native.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

/// Stands in for `PhoneHubNative.load`: throws [error] the way a phone
/// without the library for its ABI does, and counts the tries.
class FakeLoader {
  FakeLoader([this.error]);
  final Error? error;
  int calls = 0;

  void call() {
    calls++;
    if (error case final e?) throw e;
  }
}

/// What dart:ffi throws at the first call when the build has no library for
/// this phone (Android 0.1.0 (12) on 32-bit ARM).
final _missing = ArgumentError(
  "Couldn't resolve native function 'camstead_hub_free' in "
  "'package:camstead_hub_native/camstead_hub_native.dart' : "
  'No asset with id found.',
);

/// Android: it could keep the hub running.
class _KeepAlive implements HubKeepAlive {
  final starts = <String>[];
  int stops = 0;

  @override
  bool get available => true;

  @override
  Future<void> start(String config) async => starts.add(config);

  @override
  Future<void> stop() async => stops++;

  @override
  Future<KeepAliveStatus> status() async => const KeepAliveStatus();

  @override
  Future<void> openBatterySettings() async {}

  @override
  Future<bool> setKeepAwake({required bool on}) async => false;

  @override
  Future<LoginItemState?> setOpenAtLogin({required bool on}) async => null;

  @override
  Future<bool> allowIncoming() async => true;
}

/// The phone hub is offered only where its library loads, asked once
/// (Android 0.1.0 (12) had Flutter for 32-bit ARM but no hub library).
void main() {
  late LocalPrefs prefs;
  late MemoryHubKeyVault vault;
  late _KeepAlive keepAlive;

  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    vault = MemoryHubKeyVault();
    keepAlive = _KeepAlive();
  });

  NativePhoneHub phoneWith(FakeLoader load) => NativePhoneHub(
    prefs: prefs,
    key: PhoneHubKey(vault: vault),
    keepAlive: keepAlive,
    library: HubLibrary(load: load.call),
  );

  group('HubLibrary', () {
    test('a library that loads: yes, asked once', () {
      final load = FakeLoader();
      final library = HubLibrary(load: load.call);
      expect(library.loads, isTrue);
      expect(library.loads, isTrue);
      expect(load.calls, 1);
    });

    test('one that does not: no, asked once, never thrown', () {
      // Missing for this ABI; one for another ABI (dlopen refuses it).
      final wrongAbi = ArgumentError(
        "Couldn't resolve native function 'camstead_hub_free': Failed to "
        "load dynamic library 'libcamstead_embed.so': dlopen failed: it is "
        'for EM_AARCH64 (183) instead of EM_ARM (40)',
      );
      for (final error in [_missing, wrongAbi, StateError('anything else')]) {
        final load = FakeLoader(error);
        final library = HubLibrary(load: load.call);
        expect(library.loads, isFalse, reason: '$error');
        expect(library.loads, isFalse);
        expect(load.calls, 1);
      }
    });
  });

  group('NativePhoneHub', () {
    test('where the library loads: offered, and Use as hub on Android', () {
      final load = FakeLoader();
      final phone = phoneWith(load);
      expect(phone.available, isTrue);
      expect(phone.unsupported, isFalse);
      expect(phone.canBeHome, isTrue);
      expect(load.calls, 1);
    });

    test("where it doesn't: unsupported, and every call refused", () async {
      // Set up before as the hub of the home (a backup, another build).
      await prefs.setString(LocalPrefs.kPhoneHub, 'phone-hub');
      await prefs.setBool(LocalPrefs.kPhoneHubHome, value: true);
      final load = FakeLoader(_missing);
      final phone = phoneWith(load);

      expect(phone.available, isFalse);
      expect(phone.unsupported, isTrue);
      expect(phone.canBeHome, isFalse, reason: 'no Use as hub');
      expect(phone.home, isFalse);
      expect(phone.hubId, 'phone-hub', reason: 'still known, to remove it');

      final refused = throwsA(isA<PhoneHubException>());
      await expectLater(phone.start(), refused);
      await expectLater(phone.setHome(home: true), refused);
      await expectLater(phone.setHome(home: false), refused);
      await expectLater(phone.pairLink(), refused);
      await expectLater(phone.unpairAll(), refused);
      await expectLater(phone.exportCameras(), refused);
      expect(await phone.revive(), isFalse);

      expect(load.calls, 1, reason: 'asked once');
      expect(vault.reads + vault.keeps, 0, reason: 'no key is made for it');
      expect(keepAlive.starts, isEmpty, reason: 'no service started');
    });
  });
}
