import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/hub_setup/presentation/cubit/hub_setup_cubit.dart';
import 'package:flutter_test/flutter_test.dart';

import 'hub_setup_fakes.dart';

/// Set up a hub → On a computer (ADR 0103): Email me through Camstead cloud
/// when signed in, a mail draft (or the share sheet) when not; Copy, Share.
void main() {
  late FakeHubSetupMail mail;
  late RecordingSharer sharer;
  late List<Uri> opened;
  late List<String> copied;
  String? account;
  var mailApp = true;

  HubSetupCubit build() => HubSetupCubit(
    mail: mail,
    sharer: sharer,
    message: testHubSetupMessage,
    accountEmail: () => account,
    openMail: (uri) async {
      opened.add(uri);
      return mailApp;
    },
    copy: (text) async => copied.add(text),
  );

  setUp(() {
    mail = FakeHubSetupMail();
    sharer = RecordingSharer();
    opened = [];
    copied = [];
    account = null;
    mailApp = true;
  });

  group('signed in', () {
    setUp(() => account = 'sam@example.com');

    blocTest<HubSetupCubit, HubSetupState>(
      "emails the account's own address through the cloud, nothing opened",
      build: build,
      act: (c) => c.emailMe(),
      expect: () => [
        const HubSetupState(accountEmail: 'sam@example.com', sending: true),
        const HubSetupState(
          accountEmail: 'sam@example.com',
          sentTo: 's***@example.com',
          effect: HubSetupEffect.sent,
          effectId: 1,
        ),
      ],
      verify: (_) {
        expect(mail.calls, 1);
        expect(opened, isEmpty);
        expect(sharer.shared, isEmpty);
      },
    );

    test('a second tap while sending sends nothing more', () async {
      mail.hold = Completer<void>();
      final c = build();
      addTearDown(c.close);
      final first = c.emailMe();
      await c.emailMe();
      mail.hold!.complete();
      await first;
      expect(mail.calls, 1);
      expect(c.state.effect, HubSetupEffect.sent);
    });

    blocTest<HubSetupCubit, HubSetupState>(
      'an account with no email opens the mail draft instead',
      build: () {
        mail.result = const Err(
          AppFailure(FailureKind.unknown, code: 'no_email', status: 409),
        );
        return build();
      },
      act: (c) => c.emailMe(),
      skip: 2,
      expect: () => [
        const HubSetupState(
          accountEmail: 'sam@example.com',
          effect: HubSetupEffect.drafted,
          effectId: 1,
        ),
      ],
      verify: (_) => expect(opened.single.scheme, 'mailto'),
    );

    blocTest<HubSetupCubit, HubSetupState>(
      'a cloud without the route yet (404): the mail draft too',
      build: () {
        mail.result = const Err(
          AppFailure(FailureKind.notFound, code: 'not_found', status: 404),
        );
        return build();
      },
      act: (c) => c.emailMe(),
      skip: 2,
      expect: () => [
        isA<HubSetupState>().having(
          (s) => s.effect,
          'effect',
          HubSetupEffect.drafted,
        ),
      ],
      verify: (_) => expect(opened.single.scheme, 'mailto'),
    );

    blocTest<HubSetupCubit, HubSetupState>(
      'a few a day: the cloud says enough, nothing else opens',
      build: () {
        mail.result = const Err(
          AppFailure(
            FailureKind.rateLimited,
            code: 'rate_limited',
            status: 429,
          ),
        );
        return build();
      },
      act: (c) => c.emailMe(),
      skip: 1,
      expect: () => [
        isA<HubSetupState>()
            .having((s) => s.effect, 'effect', HubSetupEffect.limited)
            .having((s) => s.sending, 'sending', false),
      ],
      verify: (_) => expect(opened, isEmpty),
    );

    blocTest<HubSetupCubit, HubSetupState>(
      'offline: a failure to show, never retried',
      build: () {
        mail.result = const Err(AppFailure(FailureKind.offline));
        return build();
      },
      act: (c) => c.emailMe(),
      skip: 1,
      expect: () => [
        isA<HubSetupState>()
            .having((s) => s.effect, 'effect', HubSetupEffect.failed)
            .having((s) => s.failure?.kind, 'kind', FailureKind.offline),
      ],
      verify: (_) {
        expect(mail.calls, 1);
        expect(opened, isEmpty);
      },
    );
  });

  group('signed out', () {
    blocTest<HubSetupCubit, HubSetupState>(
      'opens a mail draft with the subject and steps, no server',
      build: build,
      act: (c) => c.emailMe(),
      expect: () => [
        const HubSetupState(effect: HubSetupEffect.drafted, effectId: 1),
      ],
      verify: (_) {
        expect(mail.calls, 0);
        final uri = opened.single.toString();
        expect(uri, startsWith('mailto:?subject=Set%20up%20your%20Camstead'));
        expect(uri, contains('%0D%0A'));
        expect(
          uri,
          contains(Uri.encodeComponent('https://mycamstead.com/hub')),
        );
        expect(uri, isNot(contains('+')));
      },
    );

    blocTest<HubSetupCubit, HubSetupState>(
      'no mail app: the share sheet, with the subject for mail apps',
      build: () {
        mailApp = false;
        return build();
      },
      act: (c) => c.emailMe(),
      expect: () => [
        const HubSetupState(effect: HubSetupEffect.shared, effectId: 1),
      ],
      verify: (_) {
        expect(sharer.shared.single, testHubSetupMessage.body);
        expect(sharer.subjects.single, 'Set up your Camstead hub');
      },
    );

    blocTest<HubSetupCubit, HubSetupState>(
      'signed out since the page opened: a draft, not the cloud',
      build: () {
        account = 'sam@example.com';
        final c = build();
        account = null;
        return c;
      },
      act: (c) => c.emailMe(),
      expect: () => [
        const HubSetupState(),
        const HubSetupState(effect: HubSetupEffect.drafted, effectId: 1),
      ],
      verify: (_) => expect(mail.calls, 0),
    );
  });

  blocTest<HubSetupCubit, HubSetupState>(
    'Copy puts the link on the clipboard',
    build: build,
    act: (c) => c.copy(),
    expect: () => [
      const HubSetupState(effect: HubSetupEffect.copied, effectId: 1),
    ],
    verify: (_) => expect(copied, ['https://mycamstead.com/hub']),
  );

  blocTest<HubSetupCubit, HubSetupState>(
    'Share hands the steps and the subject to the share sheet',
    build: () {
      account = 'sam@example.com';
      return build();
    },
    act: (c) => c.share(),
    expect: () => [
      const HubSetupState(
        accountEmail: 'sam@example.com',
        effect: HubSetupEffect.shared,
        effectId: 1,
      ),
    ],
    verify: (_) {
      expect(sharer.shared.single, contains('https://mycamstead.com/hub'));
      expect(sharer.subjects.single, 'Set up your Camstead hub');
      expect(mail.calls, 0);
    },
  );
}
