import 'dart:convert';
import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/json.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/hub_settings_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// A paired hub (not the demo) that doesn't answer.
class _AwayHub extends FakeHubRepository {
  _AwayHub() : super(clock: testClock, bundle: DiskBundle());

  @override
  bool get isDemo => false;

  @override
  HubLink get link => HubLink.offline;

  @override
  DateTime? get lastSeen => testNow.subtract(const Duration(minutes: 10));
}

class _Seeded extends HubSettingsCubit {
  _Seeded(super._hub, HubSettingsState s) {
    emit(s);
  }
}

/// Settings → Hub on 5G with a home-only hub (ADR 0120): what this phone
/// kept with the offline line, and the offline state when it kept nothing.
void main() {
  late LocalPrefs prefs;
  final hub = _AwayHub();
  // The owner's: home only, no helper.
  final info = HubInfo.fromJson({
    ...asJson(
      jsonDecode(File('../contracts/fixtures/hub/hub.json').readAsStringSync()),
    ),
    'vpnAddresses': const <String>[],
    'helperUrl': null,
  });
  const homeOnly = CloudSettings(
    mode: CloudMode.off,
    chosen: true,
    locked: false,
    status: CloudStatus.off,
  );

  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    prefs = await LocalPrefs.open();
    await registerScreenDeps(prefs: prefs);
    await GetIt.I<HubSessions>().addPaired(
      PairedHub(
        id: info.id,
        name: info.name,
        addresses: const [HubAddress('192.168.1.102')],
        lastAddress: const HubAddress('192.168.1.102'),
        fingerprint: 'AbCdEfGhIjKlMnOpQrStUvWxYz0123456789-_AbCdE',
        publicKey: info.publicKey,
        deviceId: 'd1',
        role: HubRole.owner,
        pairedAt: testNow,
      ),
      'tok',
    );
  });
  tearDownAll(GetIt.I.reset);

  screenGolden(
    'hub settings offline kept',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1100),
      providers: [
        BlocProvider<HubSettingsCubit>(
          create: (_) => _Seeded(
            hub,
            HubSettingsState(
              loading: false,
              offline: true,
              staleSince: testNow.subtract(const Duration(minutes: 5)),
              hub: info,
              cloud: homeOnly,
              devices: DemoHub.devices(testNow),
              groups: DemoHub.groups(),
            ),
          ),
        ),
      ],
      const HubSettingsView(),
    ),
  );

  screenGolden(
    'hub settings offline nothing kept',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      providers: [
        BlocProvider<HubSettingsCubit>(
          create: (_) => _Seeded(
            hub,
            const HubSettingsState(loading: false, offline: true),
          ),
        ),
      ],
      const HubSettingsView(),
    ),
  );
}
