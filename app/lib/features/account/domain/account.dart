import 'package:camstead/core/legal/terms.dart';
import 'package:equatable/equatable.dart';

/// How someone signs in to their Camstead account.
enum SignInProvider {
  apple,
  google,
  email;

  static SignInProvider? parse(String? s) => switch (s) {
    'apple' => apple,
    'google' => google,
    'email' => email,
    _ => null,
  };
}

/// The signed-in Camstead account (`User` in the cloud's auth API,
/// contracts/accounts.md).
class Account extends Equatable {
  const Account({
    required this.id,
    required this.createdAt,
    this.email,
    this.providers = const [],
    this.displayName,
    this.terms,
  });

  factory Account.fromJson(Map<String, dynamic> j) => Account(
    id: j['id'] as String,
    email: j['email'] as String?,
    providers: [
      for (final p in (j['providers'] as List? ?? const []))
        ?SignInProvider.parse(p as String?),
    ],
    displayName: j['displayName'] as String?,
    createdAt: DateTime.parse(j['createdAt'] as String).toUtc(),
    terms: switch (j['terms']) {
      final Map<dynamic, dynamic> t => TermsRecord.fromJson(t.cast()),
      _ => null,
    },
  );

  final String id;
  final String? email;
  final List<SignInProvider> providers;
  final String? displayName;
  final DateTime createdAt;

  /// The terms in force and this account's agreement; null from a cloud
  /// older than "Accepting the terms" (contracts/accounts.md).
  final TermsRecord? terms;

  Account withTerms(TermsRecord t) => Account(
    id: id,
    createdAt: createdAt,
    email: email,
    providers: providers,
    displayName: displayName,
    terms: t,
  );

  Map<String, dynamic> toJson() => {
    'id': id,
    'kind': 'member',
    'email': email,
    'providers': [for (final p in providers) p.name],
    'displayName': displayName,
    'createdAt': createdAt.toUtc().toIso8601String(),
    'terms': ?terms?.toJson(),
  };

  @override
  List<Object?> get props => [
    id,
    email,
    providers,
    displayName,
    createdAt,
    terms,
  ];
}

/// A phone signed in to the account (`GET /v1/auth/sessions`).
class AccountDevice extends Equatable {
  const AccountDevice({
    required this.id,
    required this.createdAt,
    required this.lastUsedAt,
    this.deviceName,
    this.platform,
    this.current = false,
  });

  factory AccountDevice.fromJson(Map<String, dynamic> j) => AccountDevice(
    id: j['id'] as String,
    deviceName: j['deviceName'] as String?,
    platform: j['platform'] as String?,
    createdAt: DateTime.parse(j['createdAt'] as String).toUtc(),
    lastUsedAt: DateTime.parse(j['lastUsedAt'] as String).toUtc(),
    current: j['current'] as bool? ?? false,
  );

  final String id;
  final String? deviceName;

  /// `ios` | `android` | null.
  final String? platform;
  final DateTime createdAt;
  final DateTime lastUsedAt;

  /// This phone.
  final bool current;

  @override
  List<Object?> get props => [
    id,
    deviceName,
    platform,
    createdAt,
    lastUsedAt,
    current,
  ];
}

/// Tokens from a sign-in or refresh (`Session`).
class AccountSession extends Equatable {
  const AccountSession({
    required this.accessToken,
    required this.accessTokenExpiresAt,
    required this.refreshToken,
    required this.account,
    this.isNewUser = false,
  });

  factory AccountSession.fromJson(Map<String, dynamic> j) => AccountSession(
    accessToken: j['accessToken'] as String,
    accessTokenExpiresAt: DateTime.parse(j['accessTokenExpiresAt'] as String)
        .toUtc(),
    refreshToken: j['refreshToken'] as String,
    isNewUser: j['isNewUser'] as bool? ?? false,
    account: Account.fromJson((j['user'] as Map).cast<String, dynamic>()),
  );

  final String accessToken;
  final DateTime accessTokenExpiresAt;
  final String refreshToken;
  final bool isNewUser;
  final Account account;

  /// What this phone keeps (in the Keychain or Keystore).
  Map<String, dynamic> toJson() => {
    'accessToken': accessToken,
    'accessTokenExpiresAt': accessTokenExpiresAt.toUtc().toIso8601String(),
    'refreshToken': refreshToken,
    'isNewUser': false,
    'user': account.toJson(),
  };

  AccountSession withAccount(Account a) => AccountSession(
    accessToken: accessToken,
    accessTokenExpiresAt: accessTokenExpiresAt,
    refreshToken: refreshToken,
    account: a,
  );

  @override
  List<Object?> get props => [
    accessToken,
    accessTokenExpiresAt,
    refreshToken,
    isNewUser,
    account,
  ];
}

/// What the Apple sheet hands back, plus the raw nonce the cloud checks.
class AppleCredential {
  const AppleCredential({
    required this.identityToken,
    required this.rawNonce,
    this.authorizationCode,
    this.displayName,
  });

  final String identityToken;
  final String rawNonce;
  final String? authorizationCode;
  final String? displayName;

  Map<String, dynamic> toJson() => {
    'identityToken': identityToken,
    'rawNonce': rawNonce,
    'authorizationCode': ?authorizationCode,
    'displayName': ?displayName,
  };
}
