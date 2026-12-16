/// A HomeKit camera's setup code (ADR 0062): eight digits on its label or
/// in its box (`123-45-678`), often beside a QR code whose text is a setup
/// payload: `X-HM://`, nine base-36 characters (version, category, flags,
/// then the 27-bit code) and a four-character setup id.
///
/// The same rules as the hub's (`camstead_homekit::setup`), checked
/// against `contracts/fixtures/setup/homekit_setup_codes.json` on both
/// sides.
library;

/// Why a code was refused, as the fixture names it.
enum HomekitSetupError {
  /// Not eight digits, or a payload that doesn't read.
  badCode('homekitSetup:badCode'),

  /// A code HAP forbids (all one digit, 12345678, 87654321).
  trivialCode('homekitSetup:trivialCode');

  HomekitSetupError(this.id);
  final String id;
}

/// What a setup payload says.
class HomekitPayload {
  const HomekitPayload({
    required this.code,
    required this.category,
    required this.flags,
    required this.setupId,
  });

  /// `123-45-678`.
  final String code;

  /// 17 IP camera, 18 video doorbell, 2 bridge.
  final int category;
  final int flags;
  final String setupId;
}

/// A code, or why it isn't one.
class SetupCodeResult {
  const SetupCodeResult.ok(String this.code) : error = null;
  const SetupCodeResult.error(HomekitSetupError this.error) : code = null;

  final String? code;
  final HomekitSetupError? error;
}

const _scheme = 'X-HM://';

bool _isPayload(String s) =>
    s.length > _scheme.length &&
    s.substring(0, _scheme.length).toUpperCase() == _scheme;

/// The setup code from what the owner typed or scanned: digits with dashes
/// or spaces or none, or a setup payload. Always `123-45-678`.
SetupCodeResult normalizeSetupCode(String input) {
  final s = input.trim();
  if (_isPayload(s)) {
    final raw = _read(s);
    return raw == null
        ? const SetupCodeResult.error(HomekitSetupError.badCode)
        : _format(raw.digits);
  }
  final digits = s.replaceAll(RegExp('[- ]'), '');
  if (!RegExp(r'^\d{8}$').hasMatch(digits)) {
    return const SetupCodeResult.error(HomekitSetupError.badCode);
  }
  return _format(digits);
}

SetupCodeResult _format(String digits) {
  final same = digits.split('').every((c) => c == digits[0]);
  if (same || digits == '12345678' || digits == '87654321') {
    return const SetupCodeResult.error(HomekitSetupError.trivialCode);
  }
  return SetupCodeResult.ok(
    '${digits.substring(0, 3)}-${digits.substring(3, 5)}-'
    '${digits.substring(5)}',
  );
}

/// A payload's fields, its code as eight digits.
({String digits, int category, int flags, String setupId})? _read(String s) {
  final rest = s.substring(_scheme.length);
  if (rest.length < 13) return null;
  final number = rest.substring(0, rest.length - 4).toUpperCase();
  final setupId = rest.substring(rest.length - 4).toUpperCase();
  if (!RegExp(r'^[0-9A-Z]+$').hasMatch(number) ||
      !RegExp(r'^[0-9A-Z]{4}$').hasMatch(setupId)) {
    return null;
  }
  var value = BigInt.zero;
  for (final c in number.split('')) {
    value = value * BigInt.from(36) + BigInt.from(int.parse(c, radix: 36));
  }
  if (value >> 46 != BigInt.zero) return null;
  final code = (value & BigInt.from(0x7ffffff)).toInt();
  if (code > 99999999) return null;
  return (
    digits: code.toString().padLeft(8, '0'),
    flags: ((value >> 27) & BigInt.from(0xf)).toInt(),
    category: ((value >> 31) & BigInt.from(0xff)).toInt(),
    setupId: setupId,
  );
}

/// Reads a setup payload (`X-HM://…`); null when it doesn't read.
HomekitPayload? decodeSetupPayload(String uri) {
  final s = uri.trim();
  if (!_isPayload(s)) return null;
  final raw = _read(s);
  final code = raw == null ? null : _format(raw.digits).code;
  if (raw == null || code == null) return null;
  return HomekitPayload(
    code: code,
    category: raw.category,
    flags: raw.flags,
    setupId: raw.setupId,
  );
}
