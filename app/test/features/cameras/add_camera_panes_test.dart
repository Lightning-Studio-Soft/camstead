import 'package:camstead/core/hub/demo_catalog.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:flutter_test/flutter_test.dart';

/// Add camera on a wide window (ADR 0108): which steps open beside the
/// brand list.
void main() {
  final preset = demoCatalog().preset('hikvision-nvr');

  bool beside(AddStep step, {bool fromPreset = false}) =>
      AddCameraView.fromBrands(
        AddCameraState(step: step, preset: fromPreset ? preset : null),
      );

  test("a brand's lines and a pasted link open beside the list", () {
    expect(beside(AddStep.lines), isTrue);
    expect(beside(AddStep.rtsp), isTrue);
  });

  test("a brand's form, sign-in and codes when a line was picked", () {
    for (final step in [
      AddStep.preset,
      AddStep.signIn,
      AddStep.code,
      AddStep.setupCode,
      AddStep.homekitCode,
      AddStep.oauth,
      AddStep.consent,
      AddStep.channels,
    ]) {
      expect(beside(step, fromPreset: true), isTrue, reason: '$step');
    }
  });

  test("a found camera's steps take the whole page", () {
    expect(beside(AddStep.homekitCode), isFalse);
    expect(beside(AddStep.channels), isFalse);
    for (final step in [
      AddStep.discovering,
      AddStep.choose,
      AddStep.credentials,
      AddStep.brands,
      AddStep.adding,
      AddStep.done,
    ]) {
      expect(beside(step, fromPreset: true), isFalse, reason: '$step');
    }
  });
}
