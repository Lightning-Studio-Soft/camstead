import 'dart:convert';
import 'dart:io';

import 'package:crypto/crypto.dart';

/// The hub's identity is the SHA-256 fingerprint of its self-signed
/// certificate, pinned at pairing (the `fp` of the pairing link). Hostname
/// checks are skipped (LAN addresses change); the pin is the identity
/// (contracts/hub-api.md → Transport and security).

/// base64url (no padding) of SHA-256 over the certificate's DER bytes.
String certificateFingerprint(List<int> der) =>
    base64Url.encode(sha256.convert(der).bytes).replaceAll('=', '');

/// [pin] without padding or surrounding space, for comparison.
String normalizePin(String pin) => pin.trim().replaceAll('=', '');

/// Whether the certificate [der] is the pinned one. Constant time in the
/// fingerprint length.
bool matchesPin(List<int> der, String pin) {
  final a = certificateFingerprint(der);
  final b = normalizePin(pin);
  if (a.length != b.length) return false;
  var diff = 0;
  for (var i = 0; i < a.length; i++) {
    diff |= a.codeUnitAt(i) ^ b.codeUnitAt(i);
  }
  return diff == 0;
}

/// An [HttpClient] that trusts exactly one certificate: the pinned one.
///
/// It starts with no trusted roots, so every certificate (even one a public
/// CA signed) goes through [HttpClient.badCertificateCallback], which
/// accepts only a certificate whose fingerprint is [pin]. The TLS handshake
/// fails before any request (and its bearer token) is sent.
HttpClient pinnedHttpClient(
  String pin, {
  Duration connectionTimeout = const Duration(seconds: 5),
}) => HttpClient(context: SecurityContext(withTrustedRoots: false))
  ..connectionTimeout = connectionTimeout
  ..idleTimeout = const Duration(seconds: 20)
  ..badCertificateCallback = (cert, host, port) => matchesPin(cert.der, pin);
