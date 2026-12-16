import 'dart:convert';
import 'dart:math';

import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/account/domain/account.dart';
import 'package:cryptography/cryptography.dart';
import 'package:google_sign_in/google_sign_in.dart';
import 'package:sign_in_with_apple/sign_in_with_apple.dart';

/// Seams over the platform sign-in sheets, so flows are testable.
abstract interface class AppleSignIn {
  Future<bool> isAvailable();

  /// Null when the person cancelled.
  Future<AppleCredential?> signIn();
}

abstract interface class GoogleSignInFlow {
  bool get configured;

  /// The Google ID token, or null when the person cancelled.
  Future<String?> signIn();
  Future<void> signOut();
}

/// Sign in with Apple's sheet, on iOS only. Computers sign in to Apple on
/// the cloud's page in the browser (ADR 0111, `BrowserSignIn`); Android
/// has neither. The cloud checks the nonce: Apple gets its SHA-256, the
/// cloud the raw value.
class PlatformAppleSignIn implements AppleSignIn {
  const PlatformAppleSignIn();

  @override
  Future<bool> isAvailable() async {
    if (!PlatformCaps.current.appleSignIn) return false;
    try {
      return await SignInWithApple.isAvailable();
    } on Object {
      return false;
    }
  }

  @override
  Future<AppleCredential?> signIn() async {
    final rand = Random.secure();
    final rawNonce = base64Url
        .encode(List<int>.generate(32, (_) => rand.nextInt(256)))
        .replaceAll('=', '');
    final digest = await Sha256().hash(utf8.encode(rawNonce));
    final hashedNonce = digest.bytes
        .map((b) => b.toRadixString(16).padLeft(2, '0'))
        .join();
    try {
      final c = await SignInWithApple.getAppleIDCredential(
        scopes: const [
          AppleIDAuthorizationScopes.email,
          AppleIDAuthorizationScopes.fullName,
        ],
        nonce: hashedNonce,
      );
      final token = c.identityToken;
      if (token == null) return null;
      final name = [
        c.givenName,
        c.familyName,
      ].whereType<String>().where((s) => s.isNotEmpty).join(' ');
      return AppleCredential(
        identityToken: token,
        rawNonce: rawNonce,
        authorizationCode: c.authorizationCode,
        displayName: name.isEmpty ? null : name,
      );
    } on SignInWithAppleAuthorizationException catch (e) {
      if (e.code == AuthorizationErrorCode.canceled) return null;
      rethrow;
    }
  }
}

/// Google sign-in. The ID token's audience is the web client
/// ([serverClientId]); iOS also names its own client.
class PlatformGoogleSignIn implements GoogleSignInFlow {
  PlatformGoogleSignIn({required this.serverClientId, this.iosClientId = ''});

  final String serverClientId;
  final String iosClientId;
  bool _initialized = false;

  @override
  bool get configured =>
      serverClientId.isNotEmpty &&
      PlatformCaps.current.googleSignInSheet &&
      (PlatformCaps.current.isAndroid || iosClientId.isNotEmpty);

  Future<void> _init() async {
    if (_initialized) return;
    await GoogleSignIn.instance.initialize(
      clientId: PlatformCaps.current.isIOS ? iosClientId : null,
      serverClientId: serverClientId,
    );
    _initialized = true;
  }

  @override
  Future<String?> signIn() async {
    await _init();
    try {
      final account = await GoogleSignIn.instance.authenticate();
      return account.authentication.idToken;
    } on GoogleSignInException catch (e) {
      if (e.code == GoogleSignInExceptionCode.canceled) return null;
      rethrow;
    }
  }

  @override
  Future<void> signOut() async {
    if (!_initialized) return;
    try {
      await GoogleSignIn.instance.signOut();
    } on Object catch (e) {
      Log.w('account', 'google sign-out failed', e);
    }
  }
}
