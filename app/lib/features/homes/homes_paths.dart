/// Homes routes (root navigator, over the tab bar). The restore pages sit
/// under Welcome: they open with no hub paired, and the router moves to
/// the camera grid once a rejoin pairs one.
abstract final class HomesPaths {
  /// Welcome → Restore: sign in, then rejoin the account's homes.
  static const restore = '/welcome/restore';

  /// Sign in with an email code from Restore (pops true once signed in).
  static const restoreEmail = '/welcome/restore/email';

  /// "Want to sign in?" while setting up (ADR 0126), before there's a hub
  /// or right after pairing one: under Pair, which opens either way. Pops
  /// true when setting up goes on.
  static const firstSignIn = '/pair/sign-in';
  static String firstSignInFor({required bool paired}) =>
      paired ? '$firstSignIn?paired=1' : firstSignIn;

  /// Sign in with an email code from there (pops true once signed in).
  static const firstSignInEmail = '/pair/sign-in/email';

  /// Settings → Account → Requests (asking to join, and asked).
  static const requests = '/settings/account/requests';

  /// Settings → Hub → Backup.
  static const backup = '/settings/hub/backup';

  /// Settings → Hub → Alert history.
  static const history = '/settings/hub/history';
}
