import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/clip_storage_cubit.dart';
import 'package:camstead/features/settings/presentation/screens/clip_storage_screen.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get_it/get_it.dart';
import 'package:shared_preferences/shared_preferences.dart';

import '../../helpers/fakes.dart';
import '../../helpers/golden_support.dart';
import '../../helpers/themed.dart';

void main() {
  group('ClipStorageCubit', () {
    blocTest<ClipStorageCubit, ClipStorageState>(
      'loads the target and its status',
      build: () => ClipStorageCubit(fakeHub()),
      act: (c) => c.load(),
      verify: (c) {
        expect(
          c.state.saved?.target,
          const FolderTarget(path: '/mnt/nas/camstead'),
        );
        expect(c.state.saved?.status?.copied, 87);
        expect(c.state.kind, TargetKind.folder);
        expect(c.state.dirty, isFalse);
      },
    );

    test('a bucket needs its secret; saved, it never comes back', () async {
      final c = ClipStorageCubit(fakeHub());
      await c.load();
      c
        ..setKind(TargetKind.bucket)
        ..setBucketField(BucketField.bucket, ' family-clips ')
        ..setBucketField(BucketField.accessKey, 'AKIAQA');
      expect(c.state.dirty, isTrue);
      await c.save();
      expect(c.state.effect, ClipStorageEffect.unreachable);
      expect(c.state.problem, isNotNull);
      expect(
        c.state.saved?.target,
        isA<FolderTarget>(),
        reason: 'nothing saved',
      );

      c.setBucketField(BucketField.secret, 's3cr3t');
      expect(c.state.problem, isNull, reason: 'editing clears the problem');
      await c.save();
      expect(c.state.effect, ClipStorageEffect.saved);
      final saved = c.state.saved!.target as BucketTarget;
      expect(
        (saved.bucket, saved.hasSecret, saved.secretAccessKey),
        ('family-clips', true, null),
      );
      expect(c.state.dirty, isFalse);

      // A new access key needs a new secret.
      c.setBucketField(BucketField.accessKey, 'AKIAOTHER');
      expect((c.state.draft!.target as BucketTarget).hasSecret, isFalse);
      await c.close();
    });

    test('retention and the hub copy', () async {
      final hub = fakeHub();
      final c = ClipStorageCubit(hub);
      await c.load();
      c
        ..setRetention(90)
        ..setHubDays(0);
      await c.save();
      expect((c.state.saved?.retentionDays, c.state.saved?.hubDays), (90, 0));
      expect((await hub.storage()).valueOrNull?.retentionDays, 90);
      c.setKind(TargetKind.hub);
      await c.save();
      expect(c.state.saved?.target, const HubTarget());
      expect(c.state.saved?.status, isNull);
      await c.close();
    });

    blocTest<ClipStorageCubit, ClipStorageState>(
      'members cannot see it',
      build: () => ClipStorageCubit(fakeHub(role: HubRole.member)),
      act: (c) => c.load(),
      verify: (c) {
        expect(c.state.draft, isNull);
        expect(c.state.failure?.kind, FailureKind.forbidden);
      },
    );
  });

  group('screen', () {
    late ThemeCubit themes;
    setUp(() async {
      SharedPreferences.setMockInitialValues({});
      final prefs = await LocalPrefs.open();
      await registerScreenDeps(prefs: prefs);
      themes = await themeCubit(prefs);
    });
    tearDown(() async {
      await themes.close();
      await GetIt.I.reset();
    });

    Future<void> frames(WidgetTester t, [int n = 10]) async {
      for (var i = 0; i < n; i++) {
        await t.pump(const Duration(milliseconds: 100));
      }
    }

    testWidgets('moves clips to another folder', (tester) async {
      tester.view
        ..physicalSize = const Size(1170, 4000)
        ..devicePixelRatio = 3;
      addTearDown(tester.view.reset);
      final hub = fakeHub();
      await tester.pumpWidget(
        themedApp(
          BlocProvider(
            create: (_) {
              final c = ClipStorageCubit(hub);
              unawaited(c.load());
              return c;
            },
            child: const ClipStorageView(),
          ),
          providers: [BlocProvider<ThemeCubit>.value(value: themes)],
        ),
      );
      await frames(tester);
      expect(find.text('/mnt/nas/camstead'), findsOneWidget);
      expect(find.text('87'), findsOneWidget);

      await tester.tap(find.byKey(const Key('storage.path')));
      await frames(tester);
      await tester.enterText(
        find.byKey(const Key('storage.pathField')),
        '/share/clips',
      );
      await tester.tap(find.byKey(const Key('storage.fieldDone')));
      await frames(tester);
      await tester.tap(find.byKey(const Key('storage.retention.14')));
      await frames(tester);
      await tester.tap(find.byKey(const Key('storage.save')));
      await frames(tester, 40);
      final saved = (await hub.storageTarget()).valueOrNull!;
      expect(saved.target, const FolderTarget(path: '/share/clips'));
      expect(saved.retentionDays, 14);
      expect(
        tester
            .widget<CsButton>(find.byKey(const Key('storage.save')))
            .onPressed,
        isNull,
        reason: 'nothing left to save',
      );

      // The bucket form, with the secret hidden.
      await tester.tap(find.byKey(const Key('storage.kind.bucket')));
      await frames(tester);
      expect(find.text('Not set'), findsOneWidget);
      await tester.tap(find.byKey(const Key('storage.secret')));
      await frames(tester);
      final field = tester.widget<TextField>(
        find.byKey(const Key('storage.secretField')),
      );
      expect(field.obscureText, isTrue);
    });
  });
}
