import 'dart:async';

import 'package:camstead/core/errors/result.dart';
import 'package:camstead/features/hub_setup/data/hub_setup_mail.dart';
import 'package:camstead/features/hub_setup/domain/hub_setup_email.dart';

/// Camstead cloud's Email me, answering [result] (or later, with [hold]).
class FakeHubSetupMail implements HubSetupMail {
  FakeHubSetupMail([this.result = const Ok('s***@example.com')]);

  Result<String> result;
  Completer<void>? hold;
  int calls = 0;

  @override
  Future<Result<String>> emailMe() async {
    calls++;
    await hold?.future;
    return result;
  }
}

/// The message the On a computer page builds from its strings.
final testHubSetupMessage = HubSetupMessage(
  link: Uri.parse('https://mycamstead.com/hub'),
  subject: 'Set up your Camstead hub',
  body:
      'Your hub, on a computer at home\n\n'
      '1. On a computer that stays on at home, open https://mycamstead.com/hub',
);
