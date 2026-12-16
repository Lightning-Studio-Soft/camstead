import 'package:alchemist/alchemist.dart';
import 'package:camstead/features/cameras/domain/camera_wifi_setup.dart';
import 'package:camstead/features/cameras/presentation/cubit/new_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/new_camera_screen.dart';
import 'package:camstead/features/cameras/provisioning/reolink_ble.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';

import '../features/cameras/new_camera_test.dart' show FakeWifiSetup;
import '../helpers/themed.dart';

/// Every cell shares one tree, so an autofocus field is focused in one
/// cell only: nobody has focus in any of them.
Future<void> noFocus(WidgetTester tester) async {
  await precacheImages(tester);
  FocusManager.instance.primaryFocus?.unfocus();
  await tester.pump();
}

/// A camera not on the Wi-Fi yet: the sticker, the Wi-Fi, Bluetooth setup
/// (ADR 0031) and the QR code fallback (ADR 0030).
void main() {
  setUp(() {
    GetIt.I
      ..registerSingleton<CameraWifiSetup>(FakeWifiSetup())
      ..registerSingleton<ScannerBuilder>(
        (context, onCode) => const ScannerUnavailable(),
      );
  });
  tearDown(GetIt.I.reset);

  Widget step(NewCameraState s) => BlocProvider<NewCameraCubit>(
    create: (_) => _Seeded(s),
    child: const NewCameraView(),
  );

  screenGolden(
    'new camera sticker',
    (spec, scale) =>
        phone(spec: spec, scale: scale, step(const NewCameraState())),
    pump: noFocus,
  );

  screenGolden(
    'new camera wifi',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      step(const NewCameraState(step: NewCameraStep.wifi, code: 'ID42')),
    ),
    pump: noFocus,
  );

  screenGolden(
    'new camera wifi detected',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      step(
        const NewCameraState(
          step: NewCameraStep.wifi,
          code: 'ID42',
          detectedSsid: 'HomeWiFi',
          wifiCheck: WifiCheck.found,
        ),
      ),
    ),
    pump: noFocus,
  );

  screenGolden(
    'new camera wifi denied',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      step(
        const NewCameraState(
          step: NewCameraStep.wifi,
          code: 'ID42',
          wifiCheck: WifiCheck.denied,
        ),
      ),
    ),
    pump: noFocus,
  );

  screenGolden(
    'new camera provisioning',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      step(
        const NewCameraState(
          step: NewCameraStep.provisioning,
          uid: '0000000TESTUID42',
          code: 'ID42',
          ssid: 'HomeWiFi',
          bleBusy: true,
          bleStage: BleStage.handshake,
        ),
      ),
    ),
    // The progress spinner animates forever; pump a few frames, don't settle.
    pump: precacheThenPump(2),
  );

  screenGolden(
    'new camera ble rejected',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      step(
        NewCameraState(
          step: NewCameraStep.provisioning,
          uid: '0000000TESTUID42',
          code: 'ID42',
          ssid: 'HomeWiFi',
          bleOutcome: BleOutcome.rejected,
          qr: FakeWifiSetup().reolink(
            ssid: 'HomeWiFi',
            password: 'test-pass-123',
            code: 'ID42',
          ),
        ),
      ),
    ),
    pump: noFocus,
  );

  screenGolden(
    'new camera joining',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      step(
        const NewCameraState(
          step: NewCameraStep.joining,
          code: 'ID42',
          ssid: 'HomeWiFi',
        ),
      ),
    ),
    // The spinner animates forever; pump a few frames, don't settle.
    pump: precacheThenPump(2),
  );

  screenGolden(
    'new camera join failed',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      step(
        const NewCameraState(
          step: NewCameraStep.joining,
          code: 'ID42',
          ssid: 'HomeWiFi',
          joinProblem: JoinProblem.notFound,
        ),
      ),
    ),
    pump: noFocus,
  );

  screenGolden(
    'new camera code',
    (spec, scale) => phone(
      spec: spec,
      scale: scale,
      step(
        NewCameraState(
          step: NewCameraStep.code,
          code: 'ID42',
          ssid: 'HomeWiFi',
          qr: FakeWifiSetup().reolink(
            ssid: 'HomeWiFi',
            password: 'test-pass-123',
            code: 'ID42',
          ),
        ),
      ),
    ),
    pump: noFocus,
  );
}

class _Seeded extends NewCameraCubit {
  _Seeded(NewCameraState s) : super(setup: FakeWifiSetup()) {
    emit(s);
  }
}
