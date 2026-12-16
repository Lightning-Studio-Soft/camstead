import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/legal/terms.dart';
import 'package:camstead/features/account/data/social_sign_in.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/features/account/domain/account_repository.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/account/presentation/cubit/email_sign_in_cubit.dart';
import 'package:dio/dio.dart';

/// A cloud auth fixture (contracts/fixtures/auth).
Map<String, dynamic> authFixture(String name) => (jsonDecode(
  File('../contracts/fixtures/auth/$name').readAsStringSync(),
) as Map).cast<String, dynamic>();

final sam = Account(
  id: '0192d3a4-0000-7000-8000-000000000a01',
  email: 'sam@example.com',
  providers: const [SignInProvider.apple],
  displayName: 'Sam',
  createdAt: DateTime.utc(2026, 9, 30, 12),
);

final samDevices = [
  AccountDevice(
    id: 's1',
    deviceName: 'iPhone',
    platform: 'ios',
    createdAt: DateTime.utc(2026, 9, 30, 12),
    lastUsedAt: DateTime.utc(2026, 10, 4, 20, 10),
    current: true,
  ),
  AccountDevice(
    id: 's2',
    deviceName: 'Pixel 9',
    platform: 'android',
    createdAt: DateTime.utc(2026, 10, 1, 8),
    lastUsedAt: DateTime.utc(2026, 10, 4, 18, 5),
  ),
];

typedef CloudHandler = FutureOr<(int, Object?)> Function(
  RequestOptions request,
);

/// Answers dio requests from [handler] and records them.
class FakeCloud implements HttpClientAdapter {
  FakeCloud(this.handler);

  CloudHandler handler;
  final requests = <RequestOptions>[];

  @override
  Future<ResponseBody> fetch(
    RequestOptions options,
    Stream<Uint8List>? requestStream,
    Future<void>? cancelFuture,
  ) async {
    requests.add(options);
    final (status, body) = await handler(options);
    return ResponseBody.fromBytes(
      utf8.encode(body == null ? '' : jsonEncode(body)),
      status,
      headers: {
        Headers.contentTypeHeader: [Headers.jsonContentType],
      },
    );
  }

  @override
  void close({bool force = false}) {}
}

class FakeApple implements AppleSignIn {
  bool available = true;
  AppleCredential? credential = const AppleCredential(
    identityToken: 'apple-id-token',
    rawNonce: 'raw-nonce',
    authorizationCode: 'c0de',
    displayName: 'Sam',
  );
  Exception? error;

  @override
  Future<bool> isAvailable() async => available;

  @override
  Future<AppleCredential?> signIn() async {
    if (error case final Exception e) throw e;
    return credential;
  }
}

class FakeGoogle implements GoogleSignInFlow {
  @override
  bool configured = true;
  String? idToken = 'google-id-token';
  Exception? error;
  int signOuts = 0;

  @override
  Future<String?> signIn() async {
    if (error case final Exception e) throw e;
    return idToken;
  }

  @override
  Future<void> signOut() async => signOuts++;
}

/// An [AccountRepository] with canned answers, for cubits and screens.
class FakeAccountRepository implements AccountRepository {
  Account? stored;
  bool apple = true;
  bool google = true;

  /// A computer's browser sign-in (ADR 0111): Apple and Google wait until
  /// [cancelSignIn] or [hold] ends them.
  @override
  bool browserSignIn = false;
  int cancels = 0;
  Completer<SignInOutcome>? _browserWait;

  Result<int> emailStart = const Ok(30);
  SignInOutcome Function(String email, String code) verify = (e, c) =>
      c == '123456'
      ? SignedIn(sam)
      : const SignInFailed(
          AppFailure(
            FailureKind.invalidRequest,
            code: 'invalid_code',
            status: 400,
          ),
        );
  SignInOutcome appleOutcome = SignedIn(sam, isNew: true);
  SignInOutcome googleOutcome = SignedIn(sam);
  Result<Account>? me;
  Result<List<AccountDevice>> deviceList = Ok(samDevices);
  Result<void> deleteResult = const Ok(null);
  Result<void> signOutDeviceResult = const Ok(null);

  /// Completes sign-ins later (to see the spinner).
  Completer<void>? hold;

  final calls = <String>[];
  final _revoked = StreamController<void>.broadcast();

  void revoke() => _revoked.add(null);

  @override
  Future<Account?> load() async => stored;

  @override
  Stream<void> get revoked => _revoked.stream;

  @override
  Future<bool> appleAvailable() async => apple;

  @override
  Future<bool> googleAvailable() async => google;

  @override
  void cancelSignIn() {
    cancels++;
    final wait = _browserWait;
    _browserWait = null;
    if (wait != null && !wait.isCompleted) {
      wait.complete(const SignInCancelled());
    }
  }

  /// In the browser: waits for [cancelSignIn], or for [hold] and then
  /// [outcome].
  Future<SignInOutcome> _maybeInBrowser(SignInOutcome outcome) async {
    if (!browserSignIn) {
      await hold?.future;
      return outcome;
    }
    final wait = _browserWait = Completer<SignInOutcome>();
    unawaited(
      hold?.future.then((_) {
        if (!wait.isCompleted) wait.complete(outcome);
      }),
    );
    return await wait.future;
  }

  @override
  Future<Result<int>> startEmail(String email) async {
    calls.add('start $email');
    return emailStart;
  }

  @override
  Future<SignInOutcome> verifyEmail(String email, String code) async {
    calls.add('verify $email $code');
    await hold?.future;
    final out = verify(email, code);
    if (out is SignedIn) stored = out.account;
    return out;
  }

  @override
  Future<SignInOutcome> signInWithApple() async {
    calls.add('apple');
    final out = await _maybeInBrowser(appleOutcome);
    if (out case SignedIn(:final account)) stored = account;
    return out;
  }

  @override
  Future<SignInOutcome> signInWithGoogle() async {
    calls.add('google');
    final out = await _maybeInBrowser(googleOutcome);
    if (out case SignedIn(:final account)) stored = account;
    return out;
  }

  @override
  Future<Result<Account>> refreshAccount() async {
    calls.add('me');
    return me ??
        (stored == null
            ? const Err(AppFailure(FailureKind.unauthorized))
            : Ok(stored!));
  }

  /// What `POST /v1/me/terms` answers; by default the version accepted
  /// now (the cloud only takes its current one).
  Result<TermsRecord>? termsAnswer;

  @override
  Future<Result<TermsRecord>> acceptTerms(String version) async {
    calls.add('terms $version');
    return termsAnswer ??
        Ok(
          TermsRecord(
            current: version,
            accepted: version,
            acceptedAt: DateTime.utc(2026, 12, 16, 21),
          ),
        );
  }

  @override
  Future<Result<List<AccountDevice>>> devices() async {
    calls.add('devices');
    return deviceList;
  }

  @override
  Future<Result<void>> signOutDevice(String id) async {
    calls.add('signOutDevice $id');
    return signOutDeviceResult;
  }

  @override
  Future<void> signOut() async {
    calls.add('signOut');
    stored = null;
  }

  @override
  Future<Result<void>> deleteAccount() async {
    calls.add('delete');
    await hold?.future;
    if (deleteResult.isOk) stored = null;
    return deleteResult;
  }
}

/// An account cubit showing [state].
class SeededAccount extends AccountCubit {
  SeededAccount(AccountState state)
    : super(repository: FakeAccountRepository()) {
    emit(state);
  }

  @override
  Future<void> refresh() async {}

  /// Shows [s] (another account signed in, signed out).
  void push(AccountState s) => emit(s);
}

class SeededEmail extends EmailSignInCubit {
  SeededEmail(EmailSignInState state)
    : super(repository: FakeAccountRepository()) {
    emit(state);
  }
}
