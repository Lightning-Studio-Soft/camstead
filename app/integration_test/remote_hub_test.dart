import 'dart:io';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/hub_client.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/device_identity.dart';
import 'package:camstead/core/hub/hub_address.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/paired_hub.dart';
import 'package:camstead/core/hub/real_hub_repository.dart';
import 'package:camstead/core/remote/remote_peer.dart';
import 'package:camstead/core/remote/remote_session.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/live/data/webrtc_live_engine.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:clock/clock.dart';
import 'package:crypto/crypto.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';
import 'package:video_player/video_player.dart';

/// Native Android/iOS transport journey, no real-home screenshots. Pairing
/// is the only LAN operation; all repository calls must use signed WebRTC.
/// PAIR_URI is a short-lived link in a gitignored dart-define JSON file.
/// HUB_HOST=10.0.2.2 and RENDEZVOUS_URL=http://10.0.2.2:8787 on an emulator.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('remote fallback, API, clip download, trim, updates, reconnect', (
    tester,
  ) async {
    final link = PairLink.parse(const String.fromEnvironment('PAIR_URI'));
    final address = HubAddress(
      const String.fromEnvironment('HUB_HOST', defaultValue: '10.0.2.2'),
      link.addresses.first.port,
    );
    final identity = DeviceIdentity(secrets: MemorySecretStore());
    final pairing = HubClient(address: address, pin: link.fingerprint);
    final paired = await pairing.post(
      '/v1/pair',
      PairRequest(
        code: link.code,
        deviceName: 'Remote transport QA',
        platform: 'android',
        publicKey: await identity.publicKey(),
      ).toJson(),
      PairResponse.fromJson,
    );
    pairing.close();
    expect(paired.isOk, isTrue, reason: '${paired.failureOrNull}');
    final result = paired.valueOrNull!;
    if (const bool.fromEnvironment('REQUIRE_OWNER')) {
      expect(result.role, HubRole.owner, reason: 'Use a fresh isolated QA hub');
    }
    final hub = PairedHub(
      id: result.hub.id,
      name: result.hub.name,
      addresses: [address],
      fingerprint: link.fingerprint,
      publicKey: result.hub.publicKey,
      deviceId: result.deviceId,
      role: result.role,
      pairedAt: const Clock().now(),
    );
    final direct = HubClient(
      address: address,
      pin: link.fingerprint,
      token: result.token,
    );
    var connections = 0;
    RemoteSession? current;
    WebRtcRemotePeer? controlPeer;
    final repo = RealHubRepository(
      hub: hub,
      token: result.token,
      // Blackhole only the app's LAN transport, never the host or camera.
      clientFactory: (_, {token}) => HubClient(
        address: const HubAddress('127.0.0.1', 9),
        pin: link.fingerprint,
      ),
      connector: (_) async => throw const SocketException('QA LAN unavailable'),
      // As the app does (bootstrap.dart): the helper's rendezvous is where
      // the helper says (a hosted cloud's is on another host), its ICE
      // servers the hub's. Until 2026-12 the test passed neither, so a
      // hub with no helper of its own never went remote.
      defaultHelperUrl: const String.fromEnvironment('RENDEZVOUS_URL'),
      resolveRendezvous: discoverRendezvous,
      openRemote: (to) async {
        connections++;
        return current = await RemoteSession.open(
          hub: hub,
          identity: identity,
          clock: const Clock(),
          rendezvous: to.rendezvous,
          createPeer: () => controlPeer = WebRtcRemotePeer(to.iceServers),
        );
      },
    );
    addTearDown(() async {
      await repo.dispose();
      // Only the device created by this journey is removed.
      await direct.send('DELETE', '/v1/devices/${hub.deviceId}');
      direct.close();
    });
    final started = Stopwatch()..start();
    final online = repo.updates.firstWhere(
      (u) => u is LinkChanged && u.link == HubLink.online,
    );
    repo.connect();
    await online.timeout(const Duration(seconds: 25));
    expect(repo.isRemote, isTrue);
    final stats = await controlPeer!.stats();
    final selected = stats
        .where((s) => s.type == 'transport')
        .map((s) => s.values['selectedCandidatePairId'])
        .whereType<String>()
        .firstOrNull;
    final pair = stats.where((s) => s.id == selected).firstOrNull;
    if (pair != null) {
      final local = stats
          .where((s) => s.id == pair.values['localCandidateId'])
          .firstOrNull;
      final remote = stats
          .where((s) => s.id == pair.values['remoteCandidateId'])
          .firstOrNull;
      debugPrint(
        'CAMSTEAD_RESULT selected ICE: ${local?.values['candidateType']} -> ${remote?.values['candidateType']}, ${pair.values['state']}',
      );
    }
    debugPrint(
      'CAMSTEAD_RESULT remote channel open: ${started.elapsedMilliseconds} ms',
    );
    final calls = await Future.wait([
      repo.cameras(),
      repo.mode(),
      repo.storage(),
      repo.hub(),
      repo.clips(),
    ]);
    // Storage is the owner's and admins' (hub-api.md): a member's is 403.
    final manages =
        result.role == HubRole.owner || result.role == HubRole.admin;
    final storageAnswered = manages
        ? calls[2].isOk
        : calls[2].failureOrNull?.kind == FailureKind.forbidden;
    expect(
      [...calls.take(2), ...calls.skip(3)].every((r) => r.isOk) &&
          storageAnswered,
      isTrue,
      reason: '${calls.map((r) => r.failureOrNull).toList()}',
    );
    debugPrint(
      'CAMSTEAD_RESULT remote APIs: 5/5 (storage ${manages ? 'ok' : '403 for a member'}), '
      'connections=$connections',
    );
    if (const bool.fromEnvironment('REQUIRE_VIDEO')) {
      final cameras = (await repo.cameras()).valueOrNull!;
      final online = cameras.where((camera) => camera.isOnline).toList();
      expect(online, isNotEmpty, reason: 'Hardware video must not be skipped');
      for (final stream in ['sub', 'main']) {
        final live = WebRtcLiveEngine(repo)
            .open(cameraId: online.first.id, stream: stream);
        final timer = Stopwatch()..start();
        try {
          await tester.pumpWidget(
            Directionality(
              textDirection: TextDirection.ltr,
              child: Builder(builder: live.buildView),
            ),
          );
          while (timer.elapsed < const Duration(seconds: 25) &&
              live.phase.value == LivePhase.connecting) {
            await tester.pump(const Duration(milliseconds: 100));
            await Future<void>.delayed(const Duration(milliseconds: 100));
          }
          expect(
            live.phase.value,
            LivePhase.playing,
            reason: '${live.failure}',
          );
          debugPrint(
            'CAMSTEAD_RESULT remote live $stream: first frame ${timer.elapsedMilliseconds} ms',
          );
        } finally {
          await tester.pumpWidget(const SizedBox.shrink());
          await live.close();
        }
      }
    }
    final clips = (await repo.clips()).valueOrNull!.clips.where(
      (c) => !c.recording && c.sizeBytes > 0 && c.durationMs > 2000,
    );
    if (const bool.fromEnvironment('REQUIRE_CLIP')) {
      expect(clips, isNotEmpty, reason: 'A finished QA clip is required');
    }
    if (clips.isNotEmpty) {
      final clip = clips.first;
      debugPrint('CAMSTEAD_STEP clip download ${clip.sizeBytes} bytes');
      final video = await repo
          .clipVideo(clip)
          .timeout(const Duration(seconds: 60));
      debugPrint('CAMSTEAD_STEP clip downloaded');
      expect(video.isOk, isTrue, reason: '${video.failureOrNull}');
      final file = File((video.valueOrNull! as ClipFile).path);
      final expected = (await direct.bytes('/v1/clips/${clip.id}'))
          .valueOrNull!;
      expect(
        sha256.convert(await file.readAsBytes()),
        sha256.convert(expected),
      );
      // On Linux the player (media_kit) never answers outside the app's
      // widgets here; the app plays clips (desktop_journey_test.dart).
      if (Platform.isLinux) {
        debugPrint(
          'CAMSTEAD_RESULT remote clip: ${file.lengthSync()} bytes, checksum matches',
        );
      }
      final player = Platform.isLinux ? null : VideoPlayerController.file(file);
      if (player != null) {
        try {
          await player.initialize().timeout(const Duration(seconds: 15));
          expect(player.value.duration.inMilliseconds, greaterThan(0));
          debugPrint(
            'CAMSTEAD_RESULT remote clip: ${file.lengthSync()} bytes, checksum matches, playable',
          );
        } finally {
          await player.dispose();
        }
      }
      if (hub.role == HubRole.owner) {
        final trimmed = await repo.trimClip(
          clip.id,
          const TrimRequest(startMs: 0, endMs: 2000),
        );
        expect(trimmed.isOk, isTrue, reason: '${trimmed.failureOrNull}');
        final copy = trimmed.valueOrNull!;
        try {
          final removed = repo.updates.firstWhere(
            (u) => u is ClipRemoved && u.clipId == copy.id,
          );
          expect((await repo.deleteClip(copy.id)).isOk, isTrue);
          await removed.timeout(const Duration(seconds: 10));
          expect((await repo.clip(copy.id)).isOk, isFalse);
          expect((await repo.clip(clip.id)).isOk, isTrue);
          debugPrint(
            'CAMSTEAD_RESULT remote trim/delete: copy removed, update received, original retained',
          );
        } finally {
          await repo.deleteClip(copy.id);
        }
      } else {
        // Deletion is owner-only; trimming is allowed for any paired device.
        // Use an absent id so even a permissions regression cannot delete
        // an existing recording. Leave trim-copy cleanup to the owner branch.
        final forbidden = await repo.deleteClip(
          '00000000-0000-7000-8000-000000000000',
        );
        expect(forbidden.failureOrNull?.status, 403);
        debugPrint(
          'CAMSTEAD_RESULT owner edit journey skipped: member pairing; delete returns 403',
        );
      }
    } else {
      debugPrint('CAMSTEAD_RESULT remote clips skipped: no finished clips');
    }
    final resynced = repo.updates.firstWhere((u) => u is Resynced);
    await current!.close();
    repo.nudge();
    await resynced.timeout(const Duration(seconds: 25));
    expect((await repo.cameras()).isOk, isTrue);
    expect(connections, greaterThan(1));
    debugPrint('CAMSTEAD_RESULT remote reconnect: resynced, cameras loaded');
  });
}
