import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/cloud_sign_in.dart';
import 'package:camstead/features/live/presentation/widgets/cloud_video.dart';
import 'package:camstead/l10n/app_localizations_en.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';

/// A demo hub that keeps what it was asked to add.
class _Recording extends FakeHubRepository {
  _Recording() : super(clock: testClock, bundle: DiskBundle());
  final requests = <AddCameraRequest>[];

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) {
    requests.add(request);
    return super.addCamera(request);
  }
}

/// Arlo through its cloud (ADR 0065): its sign-in line in Add camera (the
/// other line is the base station's HomeKit), the code, the account's
/// cameras as channels, and the copy that goes with it.
void main() {
  setUp(() async {
    SharedPreferences.setMockInitialValues({});
    await registerScreenDeps();
  });
  tearDown(GetIt.I.reset);

  final l = AppLocalizationsEn();

  Future<AddCameraCubit> atArlo(_Recording hub) async {
    final c = AddCameraCubit(hub);
    await c.discover();
    await c.other();
    c.chooseBrand(c.state.catalog!.names.firstWhere((n) => n.name == 'Arlo'));
    return c;
  }

  test('the maker reads as its name', () {
    expect(cloudMakerName('arlo'), 'Arlo');
    expect(cloudMakerName('ring'), 'Ring');
  });

  test('Arlo has two lines: its cloud sign-in and the base station by '
      'HomeKit', () async {
    final c = await atArlo(_Recording());
    addTearDown(c.close);
    expect(c.state.step, AddStep.lines);
    final presets = c.state.catalogBrand!.presets.map((p) => p.id).toList();
    expect(presets, containsAll(['arlo', 'arlo-homekit']));
    c.choosePreset(
      c.state.catalogBrand!.presets.firstWhere((p) => p.id == 'arlo'),
    );
    expect(c.state.step, AddStep.signIn);
    expect(c.state.cloudMaker, 'arlo');
    // Its sign-in says HomeKit works without Arlo's cloud, and where the
    // password is kept (Arlo gives no refresh token).
    expect(
      cloudSignInNote(l, 'arlo'),
      "Works without Arlo's cloud through HomeKit",
    );
    expect(
      cloudPasswordHelper(l, 'arlo'),
      'Kept on your hub, sent only to Arlo',
    );
    expect(cloudPasswordHelper(l, 'ring'), isNull);
    expect(cloudSignInNote(l, 'ring'), isNull);
  });

  test("sign in, the code, then the account: a base station's cameras and "
      'a doorbell, each added with its channel and no code', () async {
    final hub = _Recording();
    final c = await atArlo(hub);
    addTearDown(c.close);
    c.choosePreset(
      c.state.catalogBrand!.presets.firstWhere((p) => p.id == 'arlo'),
    );
    await c.submitSignIn(email: 'owner@example.com', password: 'pw-1');
    expect(c.state.step, AddStep.code);
    expect(hub.requests.single.preset, 'arlo');
    await c.submitCode('000000');
    expect(c.state.failure?.code, 'maker_code_wrong');
    await c.submitCode('246810');
    expect(c.state.step, AddStep.channels);
    expect(c.state.device!.kind, DeviceKind.account);
    expect(c.state.device!.name, 'Arlo');
    expect(c.state.device!.channels.first.model, 'Pro 3, Home Base');
    expect(c.state.toString(), isNot(contains('pw-1')));
    await c.addChannels();
    expect(c.state.step, AddStep.done);
    expect(c.state.added.map((a) => a.id), [
      DemoHub.arloYardId,
      DemoHub.arloGarageId,
      DemoHub.arloDoorId,
    ]);
    expect(c.state.added.map((a) => a.cloudVideo).toSet(), {CloudVideo.ask});
    expect(c.state.added.map((a) => a.cloudMaker).toSet(), {'arlo'});
    expect(hub.requests.skip(3).map((r) => r.brand).toSet(), {'arlo'});
  });

  group('Blink (ADR 0066)', () {
    test("one line: the sign-in, the PIN, then a Sync Module's cameras, a "
        'Mini and a doorbell', () async {
      final hub = _Recording();
      final c = AddCameraCubit(hub);
      addTearDown(c.close);
      await c.discover();
      await c.other();
      c.chooseBrand(
        c.state.catalog!.names.firstWhere((n) => n.name == 'Blink'),
      );
      expect(c.state.step, AddStep.signIn, reason: 'a single line');
      expect(c.state.cloudMaker, 'blink');
      // Blink's password isn't kept (a refresh token is), and it has no
      // way without its cloud.
      expect(cloudPasswordHelper(l, 'blink'), isNull);
      expect(cloudSignInNote(l, 'blink'), isNull);
      await c.submitSignIn(email: 'owner@example.com', password: 'pw-2');
      expect(c.state.step, AddStep.code);
      await c.submitCode('135790');
      expect(c.state.step, AddStep.channels);
      expect(c.state.device!.name, 'Blink');
      expect(c.state.device!.channels.map((ch) => ch.model), [
        'Outdoor 4, Home',
        'XT2, Home',
        'Mini',
        'Video Doorbell',
      ]);
      await c.addChannels();
      expect(c.state.added.map((a) => a.id), [
        DemoHub.blinkYardId,
        DemoHub.blinkDriveId,
        DemoHub.blinkHallId,
        DemoHub.blinkDoorId,
      ]);
      expect(c.state.added.map((a) => a.cloudMaker).toSet(), {'blink'});
    });

    test("the first view says what Blink's live view is, in one line", () {
      expect(cloudMakerName('blink'), 'Blink');
      expect(
        cloudVideoNote(l, 'blink'),
        'No Blink plan needed; 5 minutes a view',
      );
      expect(cloudVideoNote(l, 'arlo'), isNull);
      expect(cloudVideoNote(l, 'ring'), isNull);
    });
  });
}
