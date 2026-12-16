import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/storage/secret_store.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:get_it/get_it.dart';

/// Whether the app can keep its keys (ADR 0109). On Linux they live in the
/// Secret Service: without GNOME Keyring or KWallet running, the app shows
/// [KeyringScreen] instead of failing at pairing. Elsewhere it's always
/// there ([needed] false).
class KeyringStatus extends ChangeNotifier {
  KeyringStatus({required this.secrets, required this.needed});

  final SecretStore secrets;

  /// Only Linux asks; Keychain, DPAPI and the phones' stores are always
  /// there.
  final bool needed;
  bool _ok = true;
  bool _checking = false;

  bool get ok => _ok;
  bool get checking => _checking;

  /// Tries the store once; [onBack] runs when it answers after it didn't.
  Future<void> check({Future<void> Function()? onBack}) async {
    if (!needed || _checking) return;
    _checking = true;
    notifyListeners();
    final was = _ok;
    _ok = await keyringWorks(secrets);
    _checking = false;
    if (_ok && !was) await onBack?.call();
    notifyListeners();
  }
}

/// "Keyring needed": a Linux desktop with no Secret Service (ADR 0109).
class KeyringScreen extends StatelessWidget {
  const KeyringScreen({required this.onBack, super.key});

  /// The keyring answers again: load the hubs and go on.
  final Future<void> Function() onBack;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final status = GetIt.I<KeyringStatus>();
    return Scaffold(
      body: SafeArea(
        child: Center(
          child: SingleChildScrollView(
            padding: CsLayout.inset(
              context,
              const EdgeInsets.all(CsSpace.screen),
              max: CsLayout.maxFocused,
            ),
            child: ListenableBuilder(
              listenable: status,
              builder: (context, _) => Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  CsEmptyState(
                    key: const Key('keyring.needed'),
                    icon: CsIconsFill.key,
                    title: l.desktopKeyringTitle,
                    helper: l.desktopKeyringHelper,
                    actionLabel: l.commonRetry,
                    actionKey: const Key('keyring.retry'),
                    onAction: status.checking
                        ? null
                        : () => unawaited(status.check(onBack: onBack)),
                  ),
                  CsFootnote(
                    l.desktopKeyringFootnote,
                    textAlign: TextAlign.center,
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
