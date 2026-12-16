import 'package:camstead/core/api/dto/json.dart';
import 'package:equatable/equatable.dart';

/// `202` of `POST /v1/me/hub-setup-email` (contracts/homes.md §8): the
/// masked address Camstead cloud emailed the hub page to, which is always
/// the signed-in account's own.
class HubSetupEmailSent extends Equatable {
  const HubSetupEmailSent({required this.sentTo});

  factory HubSetupEmailSent.fromJson(Json j) =>
      HubSetupEmailSent(sentTo: j['sentTo'] as String);

  /// `o***@example.com`.
  final String sentTo;

  Json toJson() => {'sentTo': sentTo};

  @override
  List<Object?> get props => [sentTo];
}

/// The hub page's link and the words that go with it, for the mail draft
/// and the share sheet when nobody is signed in (no server involved).
class HubSetupMessage extends Equatable {
  const HubSetupMessage({
    required this.link,
    required this.subject,
    required this.body,
  });

  final Uri link;
  final String subject;

  /// The steps, with [link] in them (`hubSetupMailBody`).
  final String body;

  /// A new email to anyone, with [subject] and [body] filled in (RFC 6068:
  /// `%20` for spaces and CRLF line breaks, which every mail app reads).
  Uri get mailto {
    String enc(String s) => Uri.encodeComponent(
      s.replaceAll('\r\n', '\n').replaceAll('\n', '\r\n'),
    );
    return Uri.parse('mailto:?subject=${enc(subject)}&body=${enc(body)}');
  }

  @override
  List<Object?> get props => [link, subject, body];
}

/// Who "Email me" sends to: the signed-in Camstead account's address, or
/// null when nobody is signed in (or the build has no cloud). Journeys
/// register their own.
class HubSetupAccount {
  const HubSetupAccount(this.email);

  final String? Function() email;
}
