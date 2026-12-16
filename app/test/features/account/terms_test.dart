import 'package:bloc_test/bloc_test.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/legal/terms.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/features/account/data/account_tokens.dart';
import 'package:camstead/features/account/data/cloud_account_repository.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/cubit/terms_cubit.dart';
import 'package:clock/clock.dart';
import 'package:dio/dio.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:shared_preferences/shared_preferences.dart';

import 'account_fakes.dart';

final _now = DateTime.utc(2026, 12, 16, 21);

/// An account whose record says [accepted] (none: never agreed).
Account _account({String? accepted, String current = kTermsVersion}) =>
    sam.withTerms(TermsRecord(current: current, accepted: accepted));

Future<LocalPrefs> _prefs([Map<String, Object> values = const {}]) async {
  SharedPreferences.setMockInitialValues(values);
  return await LocalPrefs.open();
}

void main() {
  group('the version and the fixtures', () {
    test("the app's version is the contract's current one", () {
      expect(kTermsVersion, authFixture('terms.json')['current']);
    });

    test('terms.json and user.json parse; an older user has no terms', () {
      final t = TermsRecord.fromJson(authFixture('terms.json'));
      expect(t.accepted, kTermsVersion);
      expect(t.acceptedAt, DateTime.utc(2026, 12, 16, 21));
      expect(t.due, isFalse);
      final u = Account.fromJson(authFixture('user.json'));
      expect(u.terms, const TermsRecord(current: kTermsVersion));
      expect(u.terms!.due, isTrue);
      final older = Map<String, dynamic>.of(authFixture('user.json'))
        ..remove('terms');
      expect(Account.fromJson(older).terms, isNull);
      // Kept in the Keychain and read back the same.
      expect(Account.fromJson(u.toJson()), u);
    });

    test('versions compare as dates', () {
      expect(termsNewer('2026-12-16', null), isTrue);
      expect(termsNewer('2026-12-16', '2026-01-01'), isTrue);
      expect(termsNewer('2026-12-16', '2026-12-16'), isFalse);
      expect(termsNewer('2026-01-01', '2026-12-16'), isFalse);
    });

    test('POST /v1/me/terms sends terms_accept_request.json', () async {
      final cloud = FakeCloud(
        (r) => switch (r.path) {
          '/v1/me/terms' => (200, authFixture('terms.json')),
          _ => (404, null),
        },
      );
      final secrets = MemorySecretStore();
      final dio = Dio(BaseOptions(baseUrl: 'https://api.example'))
        ..httpClientAdapter = cloud;
      final tokens = AccountTokens(
        secrets: secrets,
        refreshDio: dio,
        clock: Clock.fixed(_now),
      );
      final repo = CloudAccountRepository(
        dio: dio,
        tokens: tokens,
        apple: FakeApple(),
        google: FakeGoogle(),
      );
      final r = await repo.acceptTerms(kTermsVersion);
      expect(r.valueOrNull, TermsRecord.fromJson(authFixture('terms.json')));
      expect(cloud.requests.single.method, 'POST');
      expect(
        cloud.requests.single.data,
        authFixture('terms_accept_request.json'),
      );
    });
  });

  group('TermsCubit', () {
    late FakeAccountRepository repo;
    late LocalPrefs prefs;
    final shown = <TermsAsk>[];
    var answer = true;

    Future<TermsCubit> cubit({
      Map<String, Object> device = const {},
      Account? signedIn,
    }) async {
      prefs = await _prefs(device);
      repo = FakeAccountRepository()..stored = signedIn;
      final c = TermsCubit(
        prefs: prefs,
        clock: AppClock(Clock.fixed(_now)),
        repository: repo,
        presenter: (ask) async {
          shown.add(ask);
          return answer;
        },
      );
      await c.start();
      return c;
    }

    setUp(() {
      shown.clear();
      answer = true;
    });

    test('no account, nothing agreed: due, asked before setting up', () async {
      final c = await cubit();
      expect(c.state.due, isTrue);
      answer = false;
      expect(await c.ensureAgreedFirst(), isFalse);
      expect(shown, [TermsAsk.firstRun]);
      expect(prefs.getString(LocalPrefs.kTermsVersion), isNull);
    });

    test(
      'agreeing with no account is kept on the device, with its time',
      () async {
        final c = await cubit();
        await c.agree();
        expect(c.state.due, isFalse);
        expect(prefs.getString(LocalPrefs.kTermsVersion), kTermsVersion);
        expect(
          prefs.getString(LocalPrefs.kTermsAcceptedAt),
          _now.toIso8601String(),
        );
        expect(repo.calls, isNot(contains(startsWith('terms'))));
        expect(await c.ensureAgreed(), isTrue);
        expect(shown, isEmpty);
      },
    );

    test('an older device record is due again; this one is not', () async {
      final old = await cubit(device: {LocalPrefs.kTermsVersion: '2026-01-01'});
      expect(old.state.due, isTrue);
      final now = await cubit(
        device: {LocalPrefs.kTermsVersion: kTermsVersion},
      );
      expect(now.state.due, isFalse);
    });

    blocTest<TermsCubit, TermsState>(
      'an account that never agreed meets the gate once',
      build: () => TermsCubit(
        prefs: prefs,
        clock: AppClock(Clock.fixed(_now)),
        repository: repo,
      ),
      setUp: () async {
        prefs = await _prefs();
        repo = FakeAccountRepository()
          ..stored = _account()
          ..me = Ok(_account());
      },
      act: (c) async {
        await c.start();
        await c.check();
      },
      expect: () => [
        const TermsState(signedIn: true),
        TermsState(signedIn: true, account: _account().terms),
      ],
      verify: (c) {
        expect(c.state.due, isTrue);
        expect(repo.calls, ['me']);
      },
    );

    test('Agree posts the version and records it on the device', () async {
      final c = await cubit(signedIn: _account());
      repo.me = Ok(_account());
      await c.check();
      expect(c.state.due, isTrue);
      expect(await c.ensureAgreed(), isTrue);
      expect(shown, [TermsAsk.updated]);
      await c.agree();
      expect(repo.calls, contains('terms $kTermsVersion'));
      expect(c.state.account!.accepted, kTermsVersion);
      expect(c.state.due, isFalse);
      expect(prefs.getString(LocalPrefs.kTermsVersion), kTermsVersion);
    });

    test('offline: no block, and the check runs again next time', () async {
      final c = await cubit(signedIn: _account());
      repo.me = const Err(AppFailure(FailureKind.offline));
      await c.check();
      expect(c.state.due, isFalse);
      expect(await c.ensureAgreed(), isTrue);
      repo.me = Ok(_account());
      await c.check();
      expect(c.state.due, isTrue);
      expect(repo.calls, ['me', 'me', 'me'], reason: 'the purchase asked too');
    });

    test(
      'a post that fails keeps the agreement and posts it next start',
      () async {
        final c = await cubit(signedIn: _account());
        repo
          ..me = Ok(_account())
          ..termsAnswer = const Err(AppFailure(FailureKind.offline));
        await c.check();
        await c.agree();
        expect(c.state.due, isFalse, reason: 'the device agreed');
        // The next run: the account still says not accepted; the device's
        // agreement is posted without asking.
        final next = await cubit(
          device: {LocalPrefs.kTermsVersion: kTermsVersion},
          signedIn: _account(),
        );
        repo.me = Ok(_account());
        await next.check();
        expect(repo.calls, ['me', 'terms $kTermsVersion']);
        expect(next.state.account!.accepted, kTermsVersion);
        expect(shown, isEmpty);
      },
    );

    test('a newer version in force is asked again', () async {
      final c = await cubit(
        device: {LocalPrefs.kTermsVersion: kTermsVersion},
        signedIn: _account(accepted: kTermsVersion),
      );
      repo.me = Ok(_account(accepted: kTermsVersion, current: '2099-01-01'));
      await c.check();
      expect(c.state.due, isTrue);
      expect(c.state.version, '2099-01-01');
    });

    test('one sheet at a time', () async {
      final c = await cubit();
      await Future.wait([c.ensureAgreed(), c.ensureAgreed()]);
      expect(shown, hasLength(1));
    });

    test('signing in posts the agreement, kept on the device too', () async {
      final terms = await cubit();
      final account = AccountCubit(repository: repo, terms: terms);
      await account.signInWithGoogle();
      expect(repo.calls, contains('terms $kTermsVersion'));
      expect(terms.state.signedIn, isTrue);
      expect(terms.state.account!.accepted, kTermsVersion);
      expect(prefs.getString(LocalPrefs.kTermsVersion), kTermsVersion);
      await account.signOut();
      expect(terms.state.signedIn, isFalse);
      await account.close();
    });
  });
}
