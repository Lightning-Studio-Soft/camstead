import 'package:equatable/equatable.dart';

/// The Terms of Service this build asks people to agree to: their
/// effective date, as on mycamstead.com/terms. It moves in the same commit
/// as that page's date and the cloud's `TERMS_VERSION`; a test holds it
/// equal to `contracts/fixtures/auth/terms.json`'s `current`
/// (contracts/accounts.md "Accepting the terms").
const kTermsVersion = '2026-12-16';

/// Whether terms version [a] is newer than [b] (none counts as oldest).
/// Versions are dates (`YYYY-MM-DD`), so they compare as text.
bool termsNewer(String a, String? b) => b == null || a.compareTo(b) > 0;

/// An account's agreement to the terms (`Terms` in contracts/accounts.md):
/// the version in force, the one it last accepted and when.
class TermsRecord extends Equatable {
  const TermsRecord({required this.current, this.accepted, this.acceptedAt});

  factory TermsRecord.fromJson(Map<String, dynamic> j) => TermsRecord(
    current: j['current'] as String,
    accepted: j['accepted'] as String?,
    acceptedAt: switch (j['acceptedAt']) {
      final String s => DateTime.parse(s).toUtc(),
      _ => null,
    },
  );

  final String current;
  final String? accepted;
  final DateTime? acceptedAt;

  /// The version in force is newer than the one this account accepted.
  bool get due => termsNewer(current, accepted);

  Map<String, dynamic> toJson() => {
    'current': current,
    'accepted': accepted,
    'acceptedAt': acceptedAt?.toUtc().toIso8601String(),
  };

  @override
  List<Object?> get props => [current, accepted, acceptedAt];
}
