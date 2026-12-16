import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/widgets.dart';

/// Cloud AI's consent sheet (App Store guideline 5.1.2(i)): it names
/// Anthropic before the first picture can leave the home. True only for
/// Turn on; Not now, a tap outside or back is false.
Future<bool> showCloudAiConsent(BuildContext context) {
  final l = context.l10n;
  return showCsConfirm(
    context,
    title: l.cloudAiConsentTitle,
    helper: l.cloudAiConsentHelper,
    confirmLabel: l.cloudAiConsentTurnOn,
    cancelLabel: l.cloudAiConsentNotNow,
    destructive: false,
    confirmKey: const Key('cloudAi.consent.turnOn'),
  );
}

/// The sheet's body, for goldens: the same strings as [showCloudAiConsent].
class CloudAiConsentBody extends StatelessWidget {
  const CloudAiConsentBody({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsSheet(
      title: l.cloudAiConsentTitle,
      child: CsConfirmBody(
        helper: l.cloudAiConsentHelper,
        confirmLabel: l.cloudAiConsentTurnOn,
        cancelLabel: l.cloudAiConsentNotNow,
        destructive: false,
      ),
    );
  }
}
