import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/widgets.dart';

String providerLabel(AppLocalizations l, SignInProvider p) => switch (p) {
  SignInProvider.apple => l.accountProviderApple,
  SignInProvider.google => l.accountProviderGoogle,
  SignInProvider.email => l.accountProviderEmail,
};

/// Words for a failed account call (the cloud's `error.code` first). The
/// hub's wording ("Can't reach your hub") doesn't fit the cloud.
String accountFailureText(AppLocalizations l, AppFailure f) => switch (f.code) {
  'invalid_email' => l.accountInvalidEmail,
  'invalid_code' => l.accountInvalidCode,
  'provider' || 'invalid_token' || 'provider_error' => l.accountSignInFailed,
  'browser' => l.accountBrowserFailed,
  _ => switch (f.kind) {
    FailureKind.offline || FailureKind.server => l.accountOffline,
    FailureKind.unauthorized => l.accountSessionEnded,
    FailureKind.rateLimited => l.errorRateLimited,
    _ => l.errorGeneric,
  },
};

/// A toast for a failed account call: offline is a warning, the rest errors.
void showAccountFailure(BuildContext context, AppFailure f) {
  final offline = f.kind == FailureKind.offline;
  CsToast.show(
    context,
    accountFailureText(context.l10n, f),
    kind: offline ? CsToastKind.warning : CsToastKind.error,
    icon: offline ? CsIconsFill.wifiSlash : null,
  );
}
