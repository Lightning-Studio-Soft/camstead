import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/hub_setup/presentation/cubit/hub_choice_cubit.dart';
import 'package:camstead/features/hub_setup/presentation/cubit/hub_setup_cubit.dart';
import 'package:camstead/features/hub_setup/presentation/screens/hub_setup_computer_screen.dart';
import 'package:camstead/features/hub_setup/presentation/screens/hub_setup_screen.dart';
import 'package:camstead/features/pairing/presentation/cubit/phone_setup_cubit.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../features/hub_setup/hub_setup_fakes.dart';
import '../helpers/fake_phone_hub.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// Set up a hub (ADR 0103): the guide on Android, in Phone only and away
/// from home, and On a computer signed in and signed out.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    GetIt.I
      ..unregister<PhoneHub>()
      ..registerSingleton<PhoneHub>(FakePhoneHub());
  });
  tearDownAll(GetIt.I.reset);

  Widget choices({
    required bool thisPhone,
    bool phoneOnly = false,
    HubChoice choice = HubChoice.computer,
  }) => MultiBlocProvider(
    providers: [
      BlocProvider(
        create: (_) => PhoneSetupCubit(
          phoneHub: GetIt.I<PhoneHub>(),
          sessions: GetIt.I<HubSessions>(),
          pair: (_) async => throw UnimplementedError(),
        ),
      ),
      BlocProvider(create: (_) => HubChoiceCubit(choice)),
    ],
    child: HubSetupView(
      thisPhone: thisPhone,
      phoneOnly: phoneOnly,
      sender: (message) => HubSetupCubit(
        mail: FakeHubSetupMail(),
        sharer: RecordingSharer(),
        message: message,
        accountEmail: () => null,
        openMail: (_) async => true,
        copy: (_) async {},
      ),
    ),
  );

  // The whole guide, its four steps.
  const guide = Size(390, 1300);

  Widget computer({String? account}) => BlocProvider(
    create: (_) => HubSetupCubit(
      mail: FakeHubSetupMail(),
      sharer: RecordingSharer(),
      message: testHubSetupMessage,
      accountEmail: () => account,
      openMail: (_) async => true,
      copy: (_) async {},
    ),
    child: const HubSetupComputerView(),
  );

  screenGolden(
    'hub setup android',
    (spec, scale) =>
        phone(spec: spec, scale: scale, size: guide, choices(thisPhone: true)),
  );

  // Phone only (2026-12-05): what a hub adds, an old Android phone
  // picked, and the cameras moving over after Scan code.
  screenGolden(
    'hub setup phone only',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: guide,
      choices(thisPhone: true, phoneOnly: true, choice: HubChoice.androidPhone),
    ),
  );

  // An iPhone, or Phone only away from home: another phone stays home.
  screenGolden(
    'hub setup away',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: guide,
      choices(thisPhone: false, choice: HubChoice.linux),
    ),
  );

  screenGolden(
    'hub setup computer signed in',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      computer(account: 'sam@example.com'),
    ),
  );

  screenGolden(
    'hub setup computer signed out',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: const Size(390, 1000),
      computer(),
    ),
  );
}
