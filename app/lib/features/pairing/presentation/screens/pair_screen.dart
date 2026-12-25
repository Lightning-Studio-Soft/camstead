import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/homes/presentation/screens/first_sign_in_screen.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/pairing/data/pairing_repository.dart';
import 'package:camstead/features/pairing/domain/pair_link.dart';
import 'package:camstead/features/pairing/presentation/cubit/pairing_cubit.dart';
import 'package:camstead/features/pairing/presentation/widgets/move_cameras_card.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

class PairScreen extends StatelessWidget {
  const PairScreen({this.link, super.key});

  /// A camstead://pair link opened from outside the app. Any web page, QR
  /// code or app can open one, so nothing reaches the hub before a tap
  /// (2026-12-10; from 2026-12-09 a phone paired at once): a
  /// phone shows the hub's name and addresses with Pair
  /// ([PairingCubit.offer]); a computer prefills the link and waits for
  /// Pair (ADR 0109). The app's own scanner and Paste link still pair at
  /// once: the person pointed the scanner at the hub or pasted the link.
  final String? link;

  @override
  Widget build(BuildContext context) => BlocProvider(
    create: (_) {
      final cubit = GetIt.I<PairingCubit>();
      final link = this.link?.trim() ?? '';
      if (link.isEmpty) {
        // A request this phone waits on comes back (ADR 0107).
        cubit.resume().ignore();
      } else if (PlatformCaps.current.mobile) {
        cubit.offer(link);
      }
      return cubit;
    },
    child: PairView(initialLink: link),
  );
}

/// Scan the hub's QR code (or paste its link) and pair.
class PairView extends StatelessWidget {
  const PairView({this.initialLink, super.key});

  final String? initialLink;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final prefilled = initialLink != null && initialLink!.trim().isNotEmpty;
    // Windows and Linux have no scanner (ADR 0109): the link is pasted on
    // the page, or a camstead:// link opens it here for confirmation.
    final scanner = !prefilled && PlatformCaps.current.qrScanner
        ? GetIt.I<ScannerBuilder>()
        : null;
    // A phone shows what an outside link names before pairing.
    final confirms = prefilled && PlatformCaps.current.mobile;
    return BlocConsumer<PairingCubit, PairingState>(
      listenWhen: (a, b) => a.stage != b.stage,
      listener: (context, s) {
        if (s.stage == PairStage.paired) CsHaptics.medium();
        if (s.stage == PairStage.failed) CsHaptics.light();
      },
      builder: (context, s) => Scaffold(
        appBar: CsAppBar(title: Text(l.pairingTitle)),
        body: SafeArea(
          left: false,
          right: false,
          child: _layout(
            context,
            twoColumns: scanner != null,
            children: [
              if (confirms && s.link != null)
                _ConfirmCard(
                  link: s.link!,
                  enabled: s.stage == PairStage.confirming,
                  onPair: () =>
                      unawaited(context.read<PairingCubit>().confirm()),
                )
              else if (scanner == null)
                _LinkCard(
                  initialLink: initialLink,
                  enabled: s.stage == PairStage.idle,
                  onSubmit: (raw) =>
                      unawaited(context.read<PairingCubit>().submit(raw)),
                )
              else
                Viewfinder(
                  scanning: s.stage == PairStage.idle,
                  child: Stack(
                    fit: StackFit.expand,
                    children: [
                      scanner(
                        context,
                        (raw) =>
                            unawaited(context.read<PairingCubit>().submit(raw)),
                      ),
                      AnimatedSwitcher(
                        duration: CsMotion.of(context, CsMotion.base),
                        child: s.stage == PairStage.idle
                            ? const SizedBox.shrink()
                            : ColoredBox(
                                key: const ValueKey('veil'),
                                color: t.colors.scrim.withValues(alpha: 0.55),
                              ),
                      ),
                    ],
                  ),
                ),
              const SizedBox(height: CsSpace.s20),
              // What to do, then Paste link: one child, so a wide
              // window's right column (children.last) holds both.
              Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  AnimatedSwitcher(
                    duration: CsMotion.of(context, CsMotion.slow),
                    switchInCurve: CsMotion.slowCurve,
                    switchOutCurve: CsMotion.exitCurve,
                    transitionBuilder: (child, a) => FadeTransition(
                      opacity: a,
                      child: SlideTransition(
                        position: Tween<Offset>(
                          begin: const Offset(0, 0.12),
                          end: Offset.zero,
                        ).animate(a),
                        child: child,
                      ),
                    ),
                    child: KeyedSubtree(
                      key: ValueKey(s.stage),
                      child: switch (s.stage) {
                        PairStage.idle when scanner == null =>
                          const SizedBox.shrink(),
                        PairStage.idle => const _Idle(),
                        // The card above asks.
                        PairStage.confirming => const SizedBox.shrink(),
                        PairStage.connecting => _Status(
                          icon: null,
                          title: l.pairingConnecting(s.hubName ?? ''),
                        ),
                        PairStage.waiting => _Waiting(hubName: s.hubName ?? ''),
                        PairStage.paired => _Paired(hubName: s.hubName ?? ''),
                        PairStage.failed => _Failed(
                          failure: s.failure,
                          scanner: scanner != null,
                        ),
                      },
                    ),
                  ),
                  // Paste link in every state but these two (finding 14): the
                  // scanner may say to paste, and a waiting request can be
                  // swapped for another hub's link.
                  if (scanner != null &&
                      s.stage != PairStage.connecting &&
                      s.stage != PairStage.paired) ...[
                    const SizedBox(height: CsSpace.s8),
                    if (s.stage == PairStage.idle)
                      CsButton.secondary(
                        key: const Key('pair.paste'),
                        label: l.pairingPaste,
                        icon: CsIconsBold.link,
                        onPressed: () => unawaited(_paste(context)),
                      )
                    else
                      CsButton.ghost(
                        key: const Key('pair.paste'),
                        label: l.pairingPaste,
                        icon: CsIconsBold.link,
                        onPressed: () => unawaited(_paste(context)),
                      ),
                  ],
                  // Someone with no hub yet learns how to get one (ADR
                  // 0103), the mirror of Welcome's "I have a hub". Set up
                  // a hub's It's running comes back here.
                  if (s.stage == PairStage.idle) ...[
                    const SizedBox(height: CsSpace.s4),
                    Center(
                      child: CsButton.ghost(
                        key: const Key('pair.noHub'),
                        label: l.pairingNoHub,
                        size: CsButtonSize.large,
                        onPressed: () =>
                            unawaited(context.push(HubSetupPaths.fromPair)),
                      ),
                    ),
                  ],
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }

  /// [children] (the scanner or the link's card, a gap, then what to do
  /// with Paste link under it)
  /// in a phone's column. On a wide window (ADR 0108) the scanner goes on
  /// the left and what to do on the right; the link's card sits in the
  /// middle of the window.
  Widget _layout(
    BuildContext context, {
    required List<Widget> children,
    required bool twoColumns,
  }) {
    final wide = MediaQuery.sizeOf(context).width >= CsLayout.expanded;
    if (wide && twoColumns) {
      return Center(
        child: SingleChildScrollView(
          key: const Key('pair.columns'),
          padding: CsLayout.inset(
            context,
            const EdgeInsets.all(CsSpace.s24),
            max: CsLayout.maxFocused * 2,
          ),
          child: ConstrainedBox(
            constraints: const BoxConstraints(
              maxWidth: CsLayout.maxFocused * 2,
            ),
            child: Row(
              children: [
                Expanded(child: children.first),
                const SizedBox(width: CsSpace.s40),
                Expanded(child: children.last),
              ],
            ),
          ),
        ),
      );
    }
    final padding = CsLayout.inset(
      context,
      const EdgeInsets.fromLTRB(
        CsSpace.screen,
        CsSpace.s8,
        CsSpace.screen,
        CsSpace.s24,
      ),
      max: CsLayout.maxFocused,
    );
    if (wide) {
      return Center(
        child: SingleChildScrollView(
          padding: padding,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: children,
          ),
        ),
      );
    }
    return ListView(padding: padding, children: children);
  }

  Future<void> _paste(BuildContext context) async {
    final cubit = context.read<PairingCubit>();
    final link = await showCsSheet<String>(
      context,
      title: context.l10n.pairingPasteTitle,
      builder: (_) => const _PasteForm(),
    );
    if (link == null || link.trim().isEmpty || cubit.isClosed) return;
    // Another link replaces a request still waiting, or a failure.
    if (cubit.state.stage == PairStage.waiting) await cubit.cancel();
    if (cubit.state.stage == PairStage.failed) cubit.reset();
    await cubit.submit(link);
  }
}

class _Idle extends StatelessWidget {
  const _Idle();

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          l.pairingScanHelper,
          textAlign: TextAlign.center,
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s12),
      ],
    );
  }
}

class _Status extends StatelessWidget {
  const _Status({required this.icon, required this.title, this.helper});
  final Widget? icon;
  final String title;
  final String? helper;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return CsCard(
      child: Row(
        children: [
          SizedBox.square(
            dimension: 44,
            child:
                icon ??
                Padding(
                  padding: const EdgeInsets.all(CsSpace.s8),
                  child: CircularProgressIndicator(
                    strokeWidth: 3,
                    color: t.colors.primary,
                  ),
                ),
          ),
          const SizedBox(width: CsSpace.s16),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(title, style: t.text.headline),
                if (helper != null) Text(helper!, style: t.text.caption),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// An owner or admin must let this phone in (ADR 0107): it waits, and can
/// give up.
class _Waiting extends StatelessWidget {
  const _Waiting({required this.hubName});
  final String hubName;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      key: const Key('pair.waiting'),
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _Status(
          icon: null,
          title: l.pairingWaitingTitle,
          helper: l.pairingWaitingHelper(hubName),
        ),
        const SizedBox(height: CsSpace.s20),
        CsButton.secondary(
          key: const Key('pair.cancel'),
          label: l.commonCancel,
          onPressed: () => unawaited(context.read<PairingCubit>().cancel()),
        ),
      ],
    );
  }
}

class _Paired extends StatefulWidget {
  const _Paired({required this.hubName});
  final String hubName;

  @override
  State<_Paired> createState() => _PairedState();
}

class _PairedState extends State<_Paired> with SingleTickerProviderStateMixin {
  bool _offering = false;
  bool _opening = false;

  late final AnimationController _check = AnimationController(
    vsync: this,
    duration: CsSprings.pop.duration,
  );

  @override
  void initState() {
    super.initState();
    _check.forward();
  }

  /// The first time, on the way: whether to sign in, and for an owner who
  /// is, the hub's link (ADR 0126).
  Future<void> _open() async {
    if (_opening) return;
    setState(() => _opening = true);
    try {
      if (!await offerSignIn(context, paired: true) || !mounted) return;
      await offerHubLink(context);
      if (!mounted) return;
      // An owner sets up away access first (ADR 0014).
      context.go(
        GetIt.I<HubSessions>().activeHub?.role == HubRole.owner
            ? AppRoutes.awaySetup
            : AppRoutes.cameras,
      );
    } finally {
      if (mounted) setState(() => _opening = false);
    }
  }

  @override
  void dispose() {
    _check.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _Status(
          icon: ScaleTransition(
            scale: CurvedAnimation(parent: _check, curve: CsSprings.pop),
            child: Container(
              decoration: BoxDecoration(
                color: t.colors.success,
                shape: BoxShape.circle,
              ),
              child: Icon(
                CsIconsBold.check,
                color: t.colors.surfaceRaised,
                size: 24,
              ),
            ),
          ),
          title: l.pairingPaired(widget.hubName),
        ),
        const SizedBox(height: CsSpace.s20),
        MoveCamerasCard(
          hubName: widget.hubName,
          onOffer: (on) => setState(() => _offering = on),
        ),
        CsButton(
          key: const Key('pair.open'),
          label: l.pairingOpenCameras,
          // While the move is offered, it is the main action.
          variant: _offering
              ? CsButtonVariant.secondary
              : CsButtonVariant.primary,
          loading: _opening,
          onPressed: () => unawaited(_open()),
        ),
      ],
    );
  }
}

class _Failed extends StatelessWidget {
  const _Failed({required this.failure, required this.scanner});
  final AppFailure? failure;

  /// False on a computer with no scanner: "Paste again", not "Scan again".
  final bool scanner;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<PairingCubit>();
    final canRetry =
        failure?.kind != FailureKind.invalidLink &&
        failure?.kind != FailureKind.pairingCodeInvalid &&
        failure?.kind != FailureKind.hubMismatch &&
        // A request that was answered or ran out (ADR 0107): scan again.
        failure?.code != pairDenied.code &&
        failure?.code != pairExpired.code &&
        // A paired hub is never replaced: forget it first.
        failure?.code != hubPinnedElsewhere.code;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _Status(
          icon: Container(
            decoration: BoxDecoration(
              color: t.colors.danger.withValues(alpha: 0.12),
              shape: BoxShape.circle,
            ),
            child: Icon(CsIconsFill.warningCircle, color: t.colors.danger),
          ),
          title: failureText(l, failure),
          helper: failure?.kind == FailureKind.pinMismatch
              ? (scanner ? l.pairingPinHelper : l.pairingPinHelperLink)
              : failure?.code == hubPinnedElsewhere.code
              ? l.pairingPinnedElsewhereHelper
              : null,
        ),
        const SizedBox(height: CsSpace.s20),
        if (canRetry) ...[
          CsButton(
            key: const Key('pair.retry'),
            label: l.pairingTryAgain,
            onPressed: () => unawaited(cubit.retry()),
          ),
          const SizedBox(height: CsSpace.s8),
        ],
        CsButton.secondary(
          key: const Key('pair.scanAgain'),
          label: scanner ? l.pairingScanAgain : l.pairingPasteAgain,
          onPressed: cubit.reset,
        ),
      ],
    );
  }
}

/// A pairing link opened from outside the app, on a phone: the hub it
/// names and where, and Pair. Nothing is sent to the hub before the tap.
class _ConfirmCard extends StatelessWidget {
  const _ConfirmCard({
    required this.link,
    required this.enabled,
    required this.onPair,
  });

  final PairLink link;

  /// False once Pair was tapped: the card stays, the button goes.
  final bool enabled;
  final VoidCallback onPair;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('pair.confirmCard'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Icon(CsIconsFill.link, color: t.colors.primary),
              const SizedBox(width: CsSpace.s12),
              Expanded(
                // Once Pair is tapped (or it failed) it no longer asks.
                child: Text(
                  enabled ? l.pairingConfirmTitle(link.hubName) : link.hubName,
                  style: t.text.headline,
                ),
              ),
            ],
          ),
          if (enabled) ...[
            const SizedBox(height: CsSpace.s4),
            Text(
              l.pairingConfirmHelper,
              style: t.text.body.copyWith(color: t.colors.inkMuted),
            ),
          ],
          const SizedBox(height: CsSpace.s12),
          // Home network addresses, then the owner's VPN.
          for (final a in link.allAddresses)
            Padding(
              padding: const EdgeInsets.only(top: CsSpace.s4),
              child: Row(
                children: [
                  Icon(
                    link.vpnAddresses.contains(a)
                        ? CsIconsBold.globe
                        : CsIconsBold.wifiHigh,
                    size: 16,
                    color: t.colors.inkMuted,
                  ),
                  const SizedBox(width: CsSpace.s8),
                  Expanded(
                    child: Text(
                      '$a',
                      key: Key('pair.confirm.$a'),
                      style: t.text.body,
                    ),
                  ),
                ],
              ),
            ),
          if (enabled) ...[
            const SizedBox(height: CsSpace.s16),
            CsButton(
              key: const Key('pair.confirm'),
              label: l.pairingPair,
              onPressed: onPair,
            ),
          ],
        ],
      ),
    );
  }
}

/// A computer with no scanner (ADR 0109): the hub's link pasted here, the
/// clipboard's offered first.
class _LinkCard extends StatefulWidget {
  const _LinkCard({
    required this.enabled,
    required this.onSubmit,
    this.initialLink,
  });

  /// False while pairing: the field keeps its text and waits.
  final bool enabled;
  final ValueChanged<String> onSubmit;
  final String? initialLink;

  @override
  State<_LinkCard> createState() => _LinkCardState();
}

class _LinkCardState extends State<_LinkCard> {
  final _text = TextEditingController();

  @override
  void initState() {
    super.initState();
    final initial = widget.initialLink?.trim() ?? '';
    if (initial.isNotEmpty) {
      _text.text = initial;
    } else {
      unawaited(_prefill());
    }
  }

  Future<void> _prefill() async {
    try {
      final data = await Clipboard.getData(Clipboard.kTextPlain);
      final text = data?.text?.trim() ?? '';
      if (mounted && text.startsWith('camstead://') && _text.text.isEmpty) {
        _text.text = text;
      }
    } on Object {
      // No clipboard access: the field stays empty.
    }
  }

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  void _submit() {
    final raw = _text.text.trim();
    if (raw.isNotEmpty) widget.onSubmit(raw);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return CsCard(
      key: const Key('pair.linkCard'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Icon(CsIconsFill.link, color: t.colors.primary),
              const SizedBox(width: CsSpace.s12),
              Expanded(child: Text(l.pairingLinkTitle, style: t.text.headline)),
            ],
          ),
          const SizedBox(height: CsSpace.s4),
          Text(
            l.pairingLinkHelper,
            style: t.text.body.copyWith(color: t.colors.inkMuted),
          ),
          const SizedBox(height: CsSpace.s16),
          TextField(
            key: const Key('pair.link'),
            controller: _text,
            enabled: widget.enabled,
            autofocus: true,
            minLines: 1,
            maxLines: 3,
            keyboardType: TextInputType.url,
            autocorrect: false,
            decoration: InputDecoration(hintText: l.pairingPasteHint),
            onSubmitted: (_) => _submit(),
          ),
          const SizedBox(height: CsSpace.s16),
          CsButton(
            key: const Key('pair.submit'),
            label: l.pairingPair,
            onPressed: widget.enabled ? _submit : null,
          ),
        ],
      ),
    );
  }
}

class _PasteForm extends StatefulWidget {
  const _PasteForm();

  @override
  State<_PasteForm> createState() => _PasteFormState();
}

class _PasteFormState extends State<_PasteForm> {
  final _text = TextEditingController();

  @override
  void initState() {
    super.initState();
    unawaited(_prefill());
  }

  /// Offers the clipboard when it holds a pairing link.
  Future<void> _prefill() async {
    try {
      final data = await Clipboard.getData(Clipboard.kTextPlain);
      final text = data?.text?.trim() ?? '';
      if (mounted && text.startsWith('camstead://') && _text.text.isEmpty) {
        _text.text = text;
      }
    } on Object {
      // No clipboard access: the field stays empty.
    }
  }

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        TextField(
          key: const Key('pair.link'),
          controller: _text,
          autofocus: true,
          minLines: 2,
          maxLines: 4,
          keyboardType: TextInputType.url,
          autocorrect: false,
          decoration: InputDecoration(hintText: l.pairingPasteHint),
          onSubmitted: (v) => Navigator.of(context).pop(v),
        ),
        const SizedBox(height: CsSpace.s16),
        CsButton(
          key: const Key('pair.submit'),
          label: l.pairingPair,
          onPressed: () => Navigator.of(context).pop(_text.text),
        ),
      ],
    );
  }
}
