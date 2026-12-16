import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/settings/presentation/cubit/activity_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/activity_screen.dart';
import 'package:camstead/l10n/app_localizations.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import '../../helpers/fakes.dart';

void main() {
  group('ActivityCubit', () {
    blocTest<ActivityCubit, ActivityState>(
      'loads the demo day, newest first',
      build: () => ActivityCubit(fakeHub()),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.entries, hasLength(7));
        expect(c.state.entries.first.action, AuditAction.watched);
        expect(c.state.hasMore, isFalse);
      },
    );

    test('pages through a long log', () async {
      final hub = fakeHub();
      for (var i = 0; i < 60; i++) {
        await hub.setMode(i.isEven ? HubMode.away : HubMode.home);
      }
      final c = ActivityCubit(hub);
      await c.load();
      expect(c.state.entries, hasLength(ActivityCubit.pageSize));
      expect(c.state.entries.first.actor, 'Pixel 9');
      expect(c.state.hasMore, isTrue);
      await c.loadMore();
      expect(c.state.entries, hasLength(67));
      expect(c.state.hasMore, isFalse);
      expect(c.state.entries.map((e) => e.id).toSet(), hasLength(67));
      await c.close();
    });

    blocTest<ActivityCubit, ActivityState>(
      'members cannot read it',
      build: () => ActivityCubit(fakeHub(role: HubRole.member)),
      act: (c) => c.load(),
      verify: (c) => expect(c.state.failure?.kind, FailureKind.forbidden),
    );
  });

  test('every action reads as a short line', () {
    final l = lookupAppLocalizations(const Locale('en'));
    String title(AuditAction a, {String? detail}) => activityTitle(
      l,
      AuditEntry(
        id: 'x',
        at: testNow,
        actor: 'Pixel 9',
        action: a,
        subject: 'Front Door',
        detail: detail,
      ),
    );
    for (final a in AuditAction.values) {
      expect(title(a), isNotEmpty, reason: a.name);
      expect(
        activityIcon(AuditEntry(id: 'x', at: testNow, actor: '', action: a)),
        isNotNull,
      );
    }
    expect(title(AuditAction.watched), 'Watched Front Door');
    // AI and sound alerts switched (2026-12-05).
    expect(
      title(AuditAction.aiSwitched, detail: 'off'),
      'Hub AI off for Front Door',
    );
    expect(
      activityTitle(
        l,
        AuditEntry(
          id: 'x',
          at: testNow,
          actor: 'Pixel 9',
          action: AuditAction.aiSwitched,
          detail: 'search on',
        ),
      ),
      'Turned on Smart search',
    );
    expect(
      title(AuditAction.soundSwitched, detail: 'cry off'),
      'Crying alerts off for Front Door',
    );
    expect(AuditAction.fromWire('soundSwitched'), AuditAction.soundSwitched);
    expect(title(AuditAction.mode, detail: 'away'), 'Set to Away');
    expect(title(AuditAction.siren, detail: 'on'), 'Siren on: Front Door');
    expect(
      title(AuditAction.privacy, detail: 'off'),
      'Privacy off: Front Door',
    );
    expect(title(AuditAction.unknown), 'Changed something');
    expect(
      AuditEntry.fromJson(const {
        'id': 'x',
        'at': '2026-10-09T08:00:00.000Z',
        'actor': 'Hub',
        'action': 'somethingNew',
      }).toJson()['action'],
      'somethingNew',
      reason: 'an action from a newer hub survives a round trip',
    );
  });
}
