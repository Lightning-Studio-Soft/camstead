import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:mobile_scanner/mobile_scanner.dart';

import '../../helpers/themed.dart';

/// The phone's camera: refused, broken or working.
class _Camera extends MobileScannerPlatform {
  MobileScannerErrorCode? error;
  int starts = 0;

  @override
  Stream<BarcodeCapture?> get barcodesStream => const Stream.empty();
  @override
  Stream<TorchState> get torchStateStream => const Stream.empty();
  @override
  Stream<double> get zoomScaleStateStream => const Stream.empty();
  @override
  Widget buildCameraView() => const SizedBox(key: Key('camera'));
  @override
  Future<void> updateScanWindow(Rect? window) async {}
  @override
  Future<void> stop() async {}
  @override
  Future<void> dispose() async {}

  @override
  Future<MobileScannerViewAttributes> start(StartOptions startOptions) async {
    starts++;
    if (error case final code?) throw MobileScannerException(errorCode: code);
    return const MobileScannerViewAttributes(
      cameraDirection: CameraFacing.back,
      currentTorchMode: TorchState.off,
      size: Size(1280, 720),
    );
  }
}

void main() {
  late _Camera camera;
  late List<String> opened;
  const permissions = MethodChannel('flutter.baseflow.com/permissions/methods');

  Future<void> show(WidgetTester tester) async {
    addTearDown(PlatformCaps.debugOverride(const PlatformCaps(AppOs.ios)));
    final before = MobileScannerPlatform.instance;
    MobileScannerPlatform.instance = camera;
    addTearDown(() => MobileScannerPlatform.instance = before);
    opened = [];
    final messenger = tester.binding.defaultBinaryMessenger
      ..setMockMethodCallHandler(permissions, (call) async {
        opened.add(call.method);
        return true;
      });
    addTearDown(() => messenger.setMockMethodCallHandler(permissions, null));
    await tester.pumpWidget(
      themedApp(Scaffold(body: MobileScannerView(onCode: (_) {}))),
    );
    await tester.pumpAndSettle();
  }

  Future<void> leaveAndReturn(WidgetTester tester) async {
    const [
      AppLifecycleState.inactive,
      AppLifecycleState.hidden,
      AppLifecycleState.paused,
      AppLifecycleState.hidden,
      AppLifecycleState.inactive,
      AppLifecycleState.resumed,
    ].forEach(tester.binding.handleAppLifecycleStateChanged);
    await tester.pumpAndSettle();
  }

  setUp(() => camera = _Camera());

  testWidgets('refused: says so, and scans once it is allowed', (tester) async {
    camera.error = MobileScannerErrorCode.permissionDenied;
    await show(tester);
    expect(find.text('Camera access is off'), findsOneWidget);
    expect(find.text('Camera unavailable'), findsNothing);

    // Coming back from anywhere else doesn't ask again.
    await leaveAndReturn(tester);
    expect(camera.starts, 1);

    await tester.tap(find.byKey(const Key('scanner.settings')));
    await tester.pump();
    expect(opened, ['openAppSettings']);
    camera.error = null;
    await leaveAndReturn(tester);
    expect(camera.starts, 2);
    expect(find.text('Camera access is off'), findsNothing);
    expect(find.byKey(const Key('camera')), findsOneWidget);
  });

  testWidgets('refused still: it goes on saying so', (tester) async {
    camera.error = MobileScannerErrorCode.permissionDenied;
    await show(tester);
    await tester.tap(find.byKey(const Key('scanner.settings')));
    await leaveAndReturn(tester);
    expect(camera.starts, 2);
    expect(find.text('Camera access is off'), findsOneWidget);
  });

  testWidgets('no camera: nothing to allow', (tester) async {
    camera.error = MobileScannerErrorCode.genericError;
    await show(tester);
    expect(find.text('Camera unavailable'), findsOneWidget);
    expect(find.byKey(const Key('scanner.settings')), findsNothing);
  });
}
