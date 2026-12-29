import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/cameras/presentation/widgets/switch_home_sheet.dart';
import 'package:camstead/features/pairing/presentation/cubit/phone_setup_cubit.dart';
import 'package:camstead/features/pairing/presentation/widgets/add_home.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../helpers/fake_phone_hub.dart';
import '../helpers/fakes.dart';
import '../helpers/themed.dart';

/// A sheet as it sits over a screen.
Widget _sheet(
  Widget child, {
  required String Function(AppLocalizations l) title,
}) => Builder(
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
            child: CsSheet(
              title: title(context.l10n),
              scrollable: true,
              child: child,
            ),
          ),
        ),
      ),
    );
  },
);

/// Another home on this phone (ADR 0018 §5): the two kinds, the new one's
/// name, and Switch home with both.
void main() {
  setUpAll(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps(prefs: await LocalPrefs.open());
    GetIt.I
      ..unregister<PhoneHub>()
      ..registerSingleton<PhoneHub>(
        FakePhoneHub(canBeHome: false)..hubId = 'phone-hub',
      );
    for (final (id, name) in [('phone-hub', 'Cabin'), ('home-hub', 'Home')]) {
      await GetIt.I<HubSessions>().addPaired(
        PairedHub(
          id: id,
          name: name,
          addresses: const [],
          fingerprint: fakeB64,
          publicKey: fakeB64,
          deviceId: 'd1',
          role: HubRole.owner,
          pairedAt: testNow,
        ),
        'token',
      );
    }
  });
  tearDownAll(GetIt.I.reset);

  const size = Size(390, 520);

  screenGolden(
    'add home choices',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: size,
      _sheet(const AddHomeChoices(), title: (l) => l.pairingAddHome),
    ),
  );

  screenGolden(
    'add home name',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: size,
      _sheet(
        BlocProvider(
          create: (_) => PhoneSetupCubit(
            phoneHub: GetIt.I<PhoneHub>(),
            sessions: GetIt.I<HubSessions>(),
            pair: (_) async => throw UnimplementedError(),
          ),
          child: const NameHomeForm(),
        ),
        title: (l) => l.pairingNameHome,
      ),
    ),
  );

  screenGolden(
    'switch home',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      size: size,
      _sheet(SwitchHomeBody(onAdd: () {}), title: (l) => l.camerasSwitchHub),
    ),
  );
}
