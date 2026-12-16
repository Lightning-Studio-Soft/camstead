import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/demo_hub.dart';
import 'package:camstead/core/hub/demo_media.dart';
import 'package:camstead/core/hub/fake_hub_repository.dart';
import 'package:camstead/features/card/presentation/cubit/card_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

/// The demo hub, whose format answers [answer] (the card isn't touched),
/// counting what reaches it.
class FormatFails extends FakeHubRepository {
  FormatFails(this.answer, {super.role})
    : super(clock: testClock, bundle: DiskBundle());
  final AppFailure answer;
  int formats = 0;
  int reads = 0;

  @override
  Future<Result<CameraCard>> cameraCard(String cameraId) async {
    reads++;
    return await super.cameraCard(cameraId);
  }

  @override
  Future<Result<CameraCard>> formatCameraCard(
    String cameraId,
    FormatRequest request,
  ) async {
    formats++;
    return Err(answer);
  }
}

void main() {
  const living = DemoHub.livingId;

  group('CardCubit', () {
    blocTest<CardCubit, CardViewState>(
      'loads the card: ready, its space, overwrite on, both streams',
      build: () => CardCubit(fakeHub(), living),
      act: (c) => c.load(),
      expect: () => [CardViewState(loading: false, card: demoCard(living))],
      verify: (c) {
        final card = c.state.view!;
        expect(card.state, CardState.ready);
        expect(card.overwrite, isTrue);
        expect(c.canFormat, isTrue);
      },
    );

    blocTest<CardCubit, CardViewState>(
      'a camera without a card slot says so',
      build: () => CardCubit(fakeHub(), DemoHub.doorId),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.unsupported, isTrue);
        expect(c.state.view, isNull);
      },
    );

    late FakeHubRepository hub;
    blocTest<CardCubit, CardViewState>(
      'the overwrite switch: pending, then what the hub read back',
      build: () {
        hub = fakeHub();
        return CardCubit(hub, living);
      },
      act: (c) async {
        await c.load();
        await c.setOverwrite(on: false);
      },
      skip: 1,
      expect: () => [
        isA<CardViewState>()
            .having((s) => s.pending?.overwrite, 'pending', isFalse)
            .having((s) => s.view?.overwrite, 'shown', isFalse),
        isA<CardViewState>()
            .having((s) => s.pending, 'pending', isNull)
            .having((s) => s.card?.overwrite, 'read back', isFalse)
            .having((s) => s.effect, 'effect', CardEffect.saved),
      ],
      verify: (_) => expect(
        hub.mediaWrites.single.$2,
        const CardPatch(revision: 'demo-card', overwrite: false),
      ),
    );

    test(
      'a format: the card the owner saw, once; then it reads empty',
      () async {
        final hub = fakeHub();
        final c = CardCubit(hub, living);
        addTearDown(c.close);
        await c.load();
        final before = c.state.card!;
        final states = <CardViewState>[];
        final sub = c.stream.listen(states.add);
        addTearDown(sub.cancel);
        await c.format();
        expect(states.first.formatting, isTrue);
        expect(c.state.formatting, isFalse);
        expect(c.state.effect, CardEffect.formatted);
        expect(c.state.card!.freeMib, before.capacityMib);
        expect(
          hub.mediaWrites.single.$2,
          FormatRequest(revision: before.revision),
        );
        // The activity log has it.
        final log = (await hub.audit()).valueOrNull!.entries;
        expect(log.first.action, AuditAction.cardFormatted);
        expect(log.first.subject, 'Living Room');
      },
    );

    test('a new card formats, and then records', () async {
      final hub = fakeHub()..putCard(living, demoCardUnformatted);
      final c = CardCubit(hub, living);
      addTearDown(c.close);
      await c.load();
      expect(c.state.card!.state, CardState.unformatted);
      await c.format();
      expect(c.state.card!.state, CardState.ready);
    });

    test(
      'another card or changed settings: reloaded, said, not formatted',
      () async {
        final hub = FormatFails(
          const AppFailure(
            FailureKind.unknown,
            code: 'setting_changed',
            status: 409,
          ),
        );
        final c = CardCubit(hub, living);
        addTearDown(c.close);
        await c.load();
        await c.format();
        expect(hub.formats, 1);
        expect(hub.reads, 2);
        expect(c.state.effect, CardEffect.changed);
        expect(c.state.card, demoCard(living));
        expect(hub.mediaWrites, isEmpty);
      },
    );

    test('no answer: reloaded, never sent again', () async {
      final hub = FormatFails(
        const AppFailure(
          FailureKind.cameraOffline,
          code: 'camera_offline',
          status: 409,
        ),
      );
      final c = CardCubit(hub, living);
      addTearDown(c.close);
      await c.load();
      await c.format();
      expect(c.state.effect, CardEffect.formatUnanswered);
      expect(c.state.failure?.code, 'camera_offline');
      // Reading again doesn't format again, nor does a reload.
      await c.load();
      expect(hub.formats, 1);
      expect(hub.reads, 3);
    });

    test('an admin changes the settings but never formats', () async {
      final hub = fakeHub(role: HubRole.admin);
      final c = CardCubit(hub, living);
      addTearDown(c.close);
      await c.load();
      expect(c.canEdit, isTrue);
      expect(c.canFormat, isFalse);
      await c.format();
      expect(hub.mediaWrites, isEmpty);
      await c.setOverwrite(on: false);
      expect(hub.mediaWrites.single.$2, isA<CardPatch>());
      // The hub agrees.
      final refused = await hub.formatCameraCard(
        living,
        const FormatRequest(revision: 'demo-card'),
      );
      expect(refused.failureOrNull?.kind, FailureKind.forbidden);
    });
  });
}
