import 'package:camstead/core/design/design.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// Google Play's prominent disclosure for background location ("Notice
/// when I leave", automatic Home/Away). It comes before Android's location
/// prompts, every time the owner turns the setting on, and only Continue
/// goes on to them. Resolves true on Continue.
///
/// The body is a full sentence, past the one-line helper rule: Play wants
/// what is used, what for, and that it runs in the background, in the app's
/// own words.
Future<bool> showLocationDisclosure(BuildContext context) async =>
    await showCsSheet<bool>(
      context,
      title: context.l10n.settingsLocationDisclosureTitle,
      scrollable: true,
      builder: (_) => const LocationDisclosureView(),
    ) ??
    false;

/// The sentence, where the location goes, how to stop, and the two choices.
class LocationDisclosureView extends StatelessWidget {
  const LocationDisclosureView({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Column(
      key: const Key('location.disclosure'),
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          l.settingsLocationDisclosureBody,
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s16),
        CsGroup(
          children: [
            CsRow(
              icon: CsIconsFill.lock,
              title: l.settingsLocationDisclosureKept,
              showChevron: false,
            ),
            CsRow(
              icon: CsIconsFill.toggleRight,
              title: l.settingsLocationDisclosureOff,
              showChevron: false,
            ),
          ],
        ),
        const SizedBox(height: CsSpace.s20),
        CsButton(
          key: const Key('location.continue'),
          label: l.commonContinue,
          onPressed: () => Navigator.of(context).pop(true),
        ),
        const SizedBox(height: CsSpace.s8),
        CsButton.ghost(
          key: const Key('location.notNow'),
          label: l.settingsLocationDisclosureNotNow,
          expand: true,
          size: CsButtonSize.large,
          onPressed: () => Navigator.of(context).pop(false),
        ),
      ],
    );
  }
}
