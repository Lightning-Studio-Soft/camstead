import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/legal/terms.dart';
import 'package:camstead/features/account/domain/account.dart';

/// How a sign-in attempt ended.
sealed class SignInOutcome {
  const SignInOutcome();
}

final class SignedIn extends SignInOutcome {
  const SignedIn(this.account, {this.isNew = false});
  final Account account;
  final bool isNew;
}

final class SignInCancelled extends SignInOutcome {
  const SignInCancelled();
}

final class SignInFailed extends SignInOutcome {
  const SignInFailed(this.failure);
  final AppFailure failure;
}

/// The optional Camstead account (ADR 0014): Apple, Google or an email
/// code against the cloud's auth API (contracts/accounts.md). Nothing about
/// hubs or cameras goes through it.
abstract interface class AccountRepository {
  /// The account this phone is signed in to, from secure storage (works
  /// offline). Null when signed out.
  Future<Account?> load();

  /// Emits when the cloud ended this phone's session.
  Stream<void> get revoked;

  /// Whether this device offers Apple and Google: their sheets on phones,
  /// what the cloud's browser page offers on a computer (ADR 0111; false
  /// while the cloud can't be reached).
  Future<bool> appleAvailable();
  Future<bool> googleAvailable();

  /// Apple and Google sign in on the cloud's page in the browser here (a
  /// computer): the screen shows "Finish in your browser" while one waits.
  bool get browserSignIn;

  /// Stops a browser sign-in that waits; it ends [SignInCancelled].
  void cancelSignIn();

  /// Emails a 6-digit code. Returns seconds until a new one can be sent.
  Future<Result<int>> startEmail(String email);
  Future<SignInOutcome> verifyEmail(String email, String code);
  Future<SignInOutcome> signInWithApple();
  Future<SignInOutcome> signInWithGoogle();

  /// Re-reads `GET /v1/me`.
  Future<Result<Account>> refreshAccount();

  /// Records that the signed-in account agreed to the terms [version]
  /// (`POST /v1/me/terms`); the answer is the account's new record.
  Future<Result<TermsRecord>> acceptTerms(String version);

  /// The phones signed in to this account, most recent first.
  Future<Result<List<AccountDevice>>> devices();
  Future<Result<void>> signOutDevice(String id);

  /// Signs this phone out. Never fails: offline, the session just expires.
  Future<void> signOut();

  /// Deletes the account in the cloud (online only), then signs out.
  Future<Result<void>> deleteAccount();
}
