import 'dart:async';

import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/cubit/email_sign_in_cubit.dart';
import 'package:fake_async/fake_async.dart';
import 'package:flutter_test/flutter_test.dart';

import 'account_fakes.dart';

void main() {
  late FakeAccountRepository repo;

  setUp(() => repo = FakeAccountRepository());

  group('AccountCubit', () {
    blocTest<AccountCubit, AccountState>(
      'loads the stored account and the sign-ins this phone offers',
      setUp: () => repo
        ..stored = sam
        ..apple = false,
      build: () => AccountCubit(repository: repo),
      act: (c) => c.load(),
      expect: () => [
        AccountState(loaded: true, account: sam, googleAvailable: true),
      ],
    );

    blocTest<AccountCubit, AccountState>(
      'apple: busy, then signed in',
      build: () => AccountCubit(repository: repo),
      seed: () => const AccountState(loaded: true, appleAvailable: true),
      act: (c) async => expect(await c.signInWithApple(), isA<SignedIn>()),
      expect: () => [
        const AccountState(
          loaded: true,
          appleAvailable: true,
          busy: SignInProvider.apple,
        ),
        AccountState(loaded: true, appleAvailable: true, account: sam),
        AccountState(
          loaded: true,
          appleAvailable: true,
          account: sam,
          devices: samDevices,
        ),
      ],
      verify: (_) => expect(repo.calls, ['apple', 'devices']),
    );

    // ADR 0111: a computer signs in to Apple and Google in the browser.
    blocTest<AccountCubit, AccountState>(
      'a computer: loads what the browser offers',
      setUp: () => repo
        ..browserSignIn = true
        ..apple = true
        ..google = false,
      build: () => AccountCubit(repository: repo),
      act: (c) => c.load(),
      expect: () => [
        const AccountState(loaded: true, appleAvailable: true, browser: true),
      ],
    );

    blocTest<AccountCubit, AccountState>(
      'a computer: Google waits in the browser until Cancel',
      setUp: () => repo.browserSignIn = true,
      build: () => AccountCubit(repository: repo),
      seed: () => const AccountState(
        loaded: true,
        googleAvailable: true,
        browser: true,
      ),
      act: (c) async {
        final out = c.signInWithGoogle();
        await Future<void>.delayed(Duration.zero);
        expect(c.state.waitingInBrowser, isTrue);
        // A second press while it waits starts nothing.
        expect(await c.signInWithApple(), isA<SignInCancelled>());
        c.cancelSignIn();
        expect(await out, isA<SignInCancelled>());
      },
      expect: () => [
        const AccountState(
          loaded: true,
          googleAvailable: true,
          browser: true,
          busy: SignInProvider.google,
        ),
        const AccountState(loaded: true, googleAvailable: true, browser: true),
      ],
      verify: (c) {
        expect(repo.calls, ['google']);
        expect(repo.cancels, 1);
        expect(c.state.waitingInBrowser, isFalse);
      },
    );

    blocTest<AccountCubit, AccountState>(
      'a computer: Apple signs in once the browser hands over',
      setUp: () => repo
        ..browserSignIn = true
        ..hold = Completer<void>(),
      build: () => AccountCubit(repository: repo),
      seed: () =>
          const AccountState(loaded: true, appleAvailable: true, browser: true),
      act: (c) async {
        final out = c.signInWithApple();
        await Future<void>.delayed(Duration.zero);
        expect(c.state.waitingInBrowser, isTrue);
        repo.hold!.complete();
        expect(await out, isA<SignedIn>());
      },
      skip: 1,
      expect: () => [
        AccountState(
          loaded: true,
          appleAvailable: true,
          browser: true,
          account: sam,
        ),
        AccountState(
          loaded: true,
          appleAvailable: true,
          browser: true,
          account: sam,
          devices: samDevices,
        ),
      ],
    );

    test('a phone never waits in the browser', () {
      expect(
        const AccountState(busy: SignInProvider.google).waitingInBrowser,
        isFalse,
      );
      expect(
        const AccountState(
          browser: true,
          busy: SignInProvider.email,
        ).waitingInBrowser,
        isFalse,
      );
    });

    blocTest<AccountCubit, AccountState>(
      'a computer signed out asks again which sign-ins there are',
      setUp: () => repo
        ..browserSignIn = true
        ..google = true,
      build: () => AccountCubit(repository: repo),
      seed: () => const AccountState(loaded: true, browser: true),
      act: (c) => c.refresh(),
      expect: () => [
        const AccountState(
          loaded: true,
          browser: true,
          appleAvailable: true,
          googleAvailable: true,
        ),
      ],
    );

    blocTest<AccountCubit, AccountState>(
      'after the email flow: the account, then its phones',
      build: () => AccountCubit(repository: repo),
      seed: () => const AccountState(loaded: true),
      act: (c) => c.signedIn(sam),
      expect: () => [
        AccountState(loaded: true, account: sam),
        AccountState(loaded: true, account: sam, devices: samDevices),
      ],
    );

    blocTest<AccountCubit, AccountState>(
      'a second tap while signing in does nothing',
      setUp: () => repo.hold = Completer<void>(),
      build: () => AccountCubit(repository: repo),
      act: (c) async {
        final first = c.signInWithGoogle();
        expect(await c.signInWithApple(), isA<SignInCancelled>());
        repo.hold!.complete();
        await first;
      },
      verify: (_) => expect(repo.calls, ['google', 'devices']),
    );

    blocTest<AccountCubit, AccountState>(
      'a failed sign-in stays signed out',
      setUp: () => repo.googleOutcome = const SignInFailed(
        AppFailure(FailureKind.offline),
      ),
      build: () => AccountCubit(repository: repo),
      act: (c) => c.signInWithGoogle(),
      expect: () => [
        const AccountState(busy: SignInProvider.google),
        const AccountState(),
      ],
    );

    blocTest<AccountCubit, AccountState>(
      'refresh reads the profile and the phones',
      setUp: () => repo.stored = sam,
      build: () => AccountCubit(repository: repo),
      seed: () => AccountState(loaded: true, account: sam),
      act: (c) => c.refresh(),
      expect: () => [
        AccountState(loaded: true, account: sam, devices: samDevices),
      ],
    );

    blocTest<AccountCubit, AccountState>(
      'phones that fail to load say so; the account stays',
      setUp: () => repo
        ..stored = sam
        ..deviceList = const Err(AppFailure(FailureKind.offline)),
      build: () => AccountCubit(repository: repo),
      seed: () => AccountState(loaded: true, account: sam),
      act: (c) => c.refresh(),
      expect: () => [
        AccountState(loaded: true, account: sam, devicesFailed: true),
      ],
    );

    blocTest<AccountCubit, AccountState>(
      'signed out: refresh asks nothing',
      build: () => AccountCubit(repository: repo),
      act: (c) => c.refresh(),
      expect: () => <AccountState>[],
      verify: (_) => expect(repo.calls, isEmpty),
    );

    blocTest<AccountCubit, AccountState>(
      'signing out another phone drops it from the list',
      build: () => AccountCubit(repository: repo),
      seed: () => AccountState(loaded: true, account: sam, devices: samDevices),
      act: (c) => c.signOutDevice('s2'),
      expect: () => [
        AccountState(loaded: true, account: sam, devices: [samDevices.first]),
      ],
    );

    blocTest<AccountCubit, AccountState>(
      'sign out',
      build: () => AccountCubit(repository: repo),
      seed: () => AccountState(loaded: true, account: sam, devices: samDevices),
      act: (c) => c.signOut(),
      expect: () => [const AccountState(loaded: true)],
      verify: (_) => expect(repo.calls, ['signOut']),
    );

    blocTest<AccountCubit, AccountState>(
      'delete: deleting, then signed out',
      build: () => AccountCubit(repository: repo),
      seed: () => AccountState(loaded: true, account: sam),
      act: (c) async => expect((await c.deleteAccount()).isOk, isTrue),
      expect: () => [
        AccountState(loaded: true, account: sam, deleting: true),
        const AccountState(loaded: true),
      ],
    );

    blocTest<AccountCubit, AccountState>(
      'delete offline keeps the account',
      setUp: () =>
          repo.deleteResult = const Err(AppFailure(FailureKind.offline)),
      build: () => AccountCubit(repository: repo),
      seed: () => AccountState(loaded: true, account: sam),
      act: (c) async => expect((await c.deleteAccount()).isOk, isFalse),
      expect: () => [
        AccountState(loaded: true, account: sam, deleting: true),
        AccountState(loaded: true, account: sam),
      ],
    );

    blocTest<AccountCubit, AccountState>(
      'the cloud ending the session signs out and says so once',
      build: () => AccountCubit(repository: repo),
      seed: () => AccountState(loaded: true, account: sam, devices: samDevices),
      act: (c) async {
        repo.revoke();
        await Future<void>.delayed(Duration.zero);
        c.sessionEndedSeen();
      },
      expect: () => [
        const AccountState(loaded: true, sessionEnded: true),
        const AccountState(loaded: true),
      ],
    );
  });

  group('EmailSignInCubit', () {
    blocTest<EmailSignInCubit, EmailSignInState>(
      'a malformed address never reaches the cloud',
      build: () => EmailSignInCubit(repository: repo),
      act: (c) => c.send('sam@'),
      expect: () => [
        const EmailSignInState(
          failure: AppFailure(
            FailureKind.invalidRequest,
            code: 'invalid_email',
          ),
        ),
      ],
      verify: (_) => expect(repo.calls, isEmpty),
    );

    blocTest<EmailSignInCubit, EmailSignInState>(
      'address, code, signed in',
      build: () => EmailSignInCubit(repository: repo),
      act: (c) async {
        await c.send(' sam@example.com ');
        await c.verify('123 456');
      },
      expect: () => [
        const EmailSignInState(email: 'sam@example.com', sending: true),
        const EmailSignInState(step: EmailStep.code, email: 'sam@example.com'),
        const EmailSignInState(
          step: EmailStep.code,
          email: 'sam@example.com',
          verifying: true,
        ),
        EmailSignInState(
          step: EmailStep.code,
          email: 'sam@example.com',
          account: sam,
        ),
      ],
      verify: (_) => expect(repo.calls, [
        'start sam@example.com',
        'verify sam@example.com 123456',
      ]),
    );

    blocTest<EmailSignInCubit, EmailSignInState>(
      'a wrong code shows the cloud error and allows another try',
      build: () => EmailSignInCubit(repository: repo),
      seed: () => const EmailSignInState(
        step: EmailStep.code,
        email: 'sam@example.com',
      ),
      act: (c) => c.verify('000000'),
      skip: 1,
      expect: () => [
        const EmailSignInState(
          step: EmailStep.code,
          email: 'sam@example.com',
          failure: AppFailure(
            FailureKind.invalidRequest,
            code: 'invalid_code',
            status: 400,
          ),
        ),
      ],
    );

    blocTest<EmailSignInCubit, EmailSignInState>(
      'fewer than 6 digits is checked on the phone',
      build: () => EmailSignInCubit(repository: repo),
      seed: () => const EmailSignInState(
        step: EmailStep.code,
        email: 'sam@example.com',
      ),
      act: (c) => c.verify('12345'),
      expect: () => [
        const EmailSignInState(
          step: EmailStep.code,
          email: 'sam@example.com',
          failure: AppFailure(FailureKind.invalidRequest, code: 'invalid_code'),
        ),
      ],
      verify: (_) => expect(repo.calls, isEmpty),
    );

    blocTest<EmailSignInCubit, EmailSignInState>(
      'offline sending stays on the address',
      setUp: () => repo.emailStart = const Err(AppFailure(FailureKind.offline)),
      build: () => EmailSignInCubit(repository: repo),
      act: (c) => c.send('sam@example.com'),
      expect: () => [
        const EmailSignInState(email: 'sam@example.com', sending: true),
        const EmailSignInState(
          email: 'sam@example.com',
          failure: AppFailure(FailureKind.offline),
        ),
      ],
    );

    test('resend unlocks after the cloud cooldown', () {
      fakeAsync((async) {
        final c = EmailSignInCubit(repository: repo);
        unawaited(c.send('sam@example.com'));
        async.flushMicrotasks();
        expect(c.state.step, EmailStep.code);
        expect(c.state.canResend, isFalse);
        async.elapse(const Duration(seconds: 29));
        expect(c.state.canResend, isFalse);
        async.elapse(const Duration(seconds: 1));
        expect(c.state.canResend, isTrue);
        c.changeEmail();
        expect(c.state.step, EmailStep.email);
        expect(c.state.canResend, isFalse);
        unawaited(c.close());
      });
    });
  });
}
