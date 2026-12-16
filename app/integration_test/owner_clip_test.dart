import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/router/route_args.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/history/presentation/cubit/clip_player_cubit.dart';
import 'package:camstead/features/history/presentation/screens/clip_player_screen.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:integration_test/integration_test.dart';

import 'support.dart';

/// Use a fresh isolated hub with a copied clip. Its first QA pairing owns
/// that hub; this test never resets ownership or deletes an original clip.
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  testWidgets('owner trims a copy, plays it, and deletes it through the UI', (
    tester,
  ) async {
    await launchApp(tester);
    final sessions = GetIt.I<HubSessions>();
    final paired = await GetIt.I<PairingRepository>().pair(
      PairLink.parse(const String.fromEnvironment('PAIR_URI')),
    );
    expect(paired.isOk, isTrue, reason: '${paired.failureOrNull}');
    final identity = paired.valueOrNull!;
    final hub = sessions.require;
    String? copyId;
    addTearDown(() async {
      if (copyId != null) await hub.deleteClip(copyId);
      await hub.removeDevice(identity.deviceId);
      await sessions.forget(identity.id);
    });
    expect(identity.role, HubRole.owner, reason: 'Use a fresh isolated QA hub');
    final clips = (await hub.clips()).valueOrNull!.clips;
    final original = clips.firstWhere(
      (c) => !c.recording && c.durationMs > 5000,
    );
    final router = GetIt.I<GoRouter>()..go(AppRoutes.history);
    await pumpFor(tester, const Duration(seconds: 1));
    unawaited(
      router.push<void>(
        AppRoutes.clip(original.id),
        extra: ClipRouteArgs(clip: original),
      ),
    );
    await waitFor(tester, find.bySemanticsLabel('Pause'));
    await shot(tester, 'owner_01_original');
    final player = tester
        .element(find.byType(ClipPlayerView))
        .read<ClipPlayerCubit>();
    final trim = find.byKey(const Key('clip.trim'));
    await tester.ensureVisible(trim);
    await tester.tap(trim);
    await waitFor(tester, find.byKey(const Key('trim.range')));
    await shot(tester, 'owner_02_trim');
    final range = tester.getRect(find.byKey(const Key('trim.range')));
    await tester.dragFrom(
      Offset(range.right - 10, range.center.dy),
      Offset(-range.width * 0.5, 0),
    );
    await pumpFor(tester, const Duration(milliseconds: 400));
    await tester.tap(find.byKey(const Key('trim.save')));
    await waitFor(
      tester,
      find.byKey(const Key('clip.openTrimmed')).hitTestable(),
    );
    final copy = player.state.trimmed!;
    copyId = copy.id;
    expect(copy.id, isNot(original.id));
    expect(copy.durationMs, greaterThan(0));
    expect(copy.durationMs, lessThan(original.durationMs));
    expect(copy.kept, isTrue);
    debugPrint(
      'CAMSTEAD_RESULT owner UI trim: ${original.durationMs} ms -> ${copy.durationMs} ms, new kept copy',
    );
    await tester.tap(find.byKey(const Key('clip.openTrimmed')).hitTestable());
    await waitFor(tester, find.bySemanticsLabel('Pause'));
    await pumpFor(tester, const Duration(seconds: 1));
    await shot(tester, 'owner_03_copy');
    final current = tester
        .element(find.byType(ClipPlayerView))
        .read<ClipPlayerCubit>();
    expect(current.state.clip.id, copy.id);
    final delete = find.byKey(const Key('clip.delete'));
    await tester.ensureVisible(delete);
    await tester.tap(delete);
    await waitFor(tester, find.byKey(const Key('clip.confirmDelete')));
    await shot(tester, 'owner_04_confirm');
    await tester.tap(find.byKey(const Key('clip.confirmDelete')));
    await waitFor(tester, find.byKey(const Key('history.list')));
    expect((await hub.clip(copy.id)).failureOrNull?.status, 404);
    final retained = (await hub.clip(original.id)).valueOrNull!;
    expect(retained.durationMs, original.durationMs);
    expect(retained.sizeBytes, original.sizeBytes);
    copyId = null;
    debugPrint(
      'CAMSTEAD_RESULT owner UI delete: copy 404, original retained unchanged',
    );
    await shot(tester, 'owner_05_history');
  });
}
