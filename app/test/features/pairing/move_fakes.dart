import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/pairing/presentation/cubit/pairing_cubit.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fake_phone_hub.dart';
import '../../helpers/fakes.dart';
import 'pair_flow_fake.dart';

/// A camera on the phone hub, as its export gives it (ADR 0018).
const movingGarden = AddCameraRequest(
  host: '',
  username: 'qa',
  password: 'test-pattern',
  name: 'Garden',
  brand: 'rtsp',
  mainUrl: 'rtsp://10.0.0.5:8554/garden',
  moved: MovedCamera(id: 'garden-on-phone', info: {'model': 'Garden Cam'}),
);

/// Garden with a password the hub refuses (the fake hub: "wrong").
const refusedGarden = AddCameraRequest(
  host: '192.168.1.121',
  username: 'admin',
  password: 'wrong',
  name: 'Garden',
  moved: MovedCamera(id: 'garden-on-phone', info: {}),
);

/// A camera that's turned off, which a hub before 1.0.3 refuses.
const movingC100 = AddCameraRequest(
  host: '192.168.1.120',
  username: 'admin',
  password: 'test-pattern',
  name: 'C100',
  brand: 'onvif',
  moved: MovedCamera(id: 'c100-on-phone', info: {}),
);

/// A hub that keeps what it was asked to add and remove. A camera named in
/// [offline] doesn't answer; one it already has answers `already_added`.
class MovingHub extends FakeHubRepository {
  MovingHub({this.offline = const {}})
    : super(clock: testClock, bundle: DiskBundle());

  final Set<String> offline;
  final added = <AddCameraRequest>[];
  final removed = <String>[];

  /// The phone hub's ids of the cameras it added.
  final _kept = <String?>{};

  @override
  Future<Result<Camera>> addCamera(AddCameraRequest request) async {
    added.add(request);
    if (offline.contains(request.name)) {
      return const Err(
        AppFailure(FailureKind.cameraOffline, code: 'camera_offline'),
      );
    }
    if (_kept.contains(request.moved?.id)) {
      return const Err(
        AppFailure(FailureKind.unknown, code: 'already_added', status: 409),
      );
    }
    final r = await super.addCamera(request);
    if (r is Ok) _kept.add(request.moved?.id);
    return r;
  }

  @override
  Future<Result<void>> removeCamera(String id) async {
    removed.add(id);
    return const Ok(null);
  }
}

/// A phone set up with "Phone only" (Garden and C100, which is turned off)
/// that just paired with Home as owner: the hubs each paired hub opens.
Future<Map<String, MovingHub>> phonePairedWithHome({
  List<AddCameraRequest> cameras = const [movingGarden, movingC100],
}) async {
  SharedPreferences.setMockInitialValues({});
  final hubs = <String, MovingHub>{};
  await registerScreenDeps(
    prefs: await LocalPrefs.open(),
    openHub: (h) =>
        hubs.putIfAbsent(h.id, () => MovingHub(offline: const {'C100'})),
  );
  final phone = FakePhoneHub()
    ..hubId = 'phone-hub'
    ..cameras = cameras;
  GetIt.I
    ..unregister<PhoneHub>()
    ..registerSingleton<PhoneHub>(phone)
    ..registerSingleton<ScannerBuilder>(
      (context, onCode) => const ScannerUnavailable(),
    );
  PairedHub hub(String id) => PairedHub(
    id: id,
    name: id == 'phone-hub' ? 'This phone' : 'Home',
    addresses: const [],
    fingerprint: fakeB64,
    publicKey: fakeB64,
    deviceId: 'd1',
    role: HubRole.owner,
    pairedAt: testNow,
  );
  final sessions = GetIt.I<HubSessions>();
  await sessions.addPaired(hub('phone-hub'), 'token');
  await sessions.addPaired(hub('home-hub'), 'token');
  return hubs;
}

/// The pair screen as it is once paired.
class PairedCubit extends PairingCubit {
  PairedCubit() : super(FakePairFlow()) {
    emit(const PairingState(stage: PairStage.paired, hubName: 'Home'));
  }
}
