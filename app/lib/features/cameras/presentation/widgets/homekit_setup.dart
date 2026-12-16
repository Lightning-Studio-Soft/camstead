import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// A HomeKit camera's step on Add camera (ADR 0062): the setup code from
/// its label, scanned (its QR code) or typed; its address when discovery
/// didn't find it. The hub pairs with it.

EdgeInsetsGeometry _pad(BuildContext context) => CsLayout.inset(
  context,
  const EdgeInsets.fromLTRB(
    CsSpace.screen,
    CsSpace.s8,
    CsSpace.screen,
    CsSpace.s24,
  ),
  max: CsLayout.maxFocused,
);

/// The setup code step's error in its own words, or null for none.
String? homekitCodeError(AppLocalizations l, AppFailure? f) =>
    switch (f?.code) {
      null || 'bad_address' => null,
      'homekit_bad_code' => l.homekitBadCode,
      'camera_auth_failed' => l.homekitWrongCode,
      'already_paired' => l.homekitHelper,
      _ => failureText(l, f),
    };

class HomekitCodeStep extends StatefulWidget {
  const HomekitCodeStep({required this.state, super.key});
  final AddCameraState state;

  @override
  State<HomekitCodeStep> createState() => _HomekitCodeStepState();
}

class _HomekitCodeStepState extends State<HomekitCodeStep> {
  final _code = TextEditingController();
  final _address = TextEditingController();
  late final _name = TextEditingController(
    text: widget.state.suggestedName ?? '',
  );

  @override
  void dispose() {
    _code.dispose();
    _address.dispose();
    _name.dispose();
    super.dispose();
  }

  void _submit() => unawaited(
    context.read<AddCameraCubit>().submitHomekitCode(
      _code.text,
      address: _address.text,
      name: _name.text,
    ),
  );

  void _scanned(String raw) => unawaited(
    context.read<AddCameraCubit>().scanHomekitCode(raw, address: _address.text),
  );

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final s = widget.state;
    final error = homekitCodeError(l, s.failure);
    final scanner = GetIt.I.isRegistered<ScannerBuilder>()
        ? GetIt.I<ScannerBuilder>()
        : null;
    return ListView(
      padding: _pad(context),
      children: [
        Text(
          l.homekitTitle,
          key: const Key('add.homekitTitle'),
          style: t.text.title,
        ),
        const SizedBox(height: CsSpace.s4),
        Row(
          children: [
            Icon(
              CsIconsFill.houseLine,
              size: 16,
              color: s.inAppleHome ? t.colors.warning : t.colors.inkMuted,
            ),
            const SizedBox(width: CsSpace.s6),
            Expanded(
              child: Text(
                s.inAppleHome ? l.homekitInAppleHome : l.homekitHelper,
                key: const Key('add.homekitHelper'),
                style: t.text.caption.copyWith(
                  color: s.inAppleHome ? t.colors.warning : null,
                ),
              ),
            ),
          ],
        ),
        const SizedBox(height: CsSpace.s4),
        Text(
          joinDot([s.brandLabel ?? l.homekitBrand, ?s.host]),
          style: t.text.caption,
        ),
        if (scanner != null) ...[
          const SizedBox(height: CsSpace.s16),
          ClipRRect(
            borderRadius: t.radii.cardBr,
            child: AspectRatio(
              aspectRatio: 1,
              child: ScannerFallback(
                helper: l.homekitTypeInstead,
                child: scanner(context, _scanned),
              ),
            ),
          ),
          const SizedBox(height: CsSpace.s8),
          Text(
            l.homekitScanHelper,
            textAlign: TextAlign.center,
            style: t.text.caption,
          ),
        ],
        const SizedBox(height: CsSpace.s16),
        if (s.host == null) ...[
          TextField(
            key: const Key('add.homekitAddress'),
            controller: _address,
            keyboardType: TextInputType.url,
            autocorrect: false,
            decoration: InputDecoration(
              labelText: l.brandPresetsAddress,
              hintText: l.camerasAddressHint,
              errorText: s.failure?.code == 'bad_address'
                  ? l.brandPresetsAddressInvalid
                  : null,
            ),
          ),
          const SizedBox(height: CsSpace.s12),
        ],
        TextField(
          key: const Key('add.setupCode'),
          controller: _code,
          keyboardType: TextInputType.number,
          autocorrect: false,
          enableSuggestions: false,
          inputFormatters: [
            FilteringTextInputFormatter.allow(RegExp('[0-9 -]')),
            LengthLimitingTextInputFormatter(10),
          ],
          decoration: InputDecoration(
            labelText: l.homekitCode,
            hintText: l.homekitCodeHint,
            errorText: error,
            errorMaxLines: 2,
          ),
          onSubmitted: (_) => _submit(),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.homekitName'),
          controller: _name,
          decoration: InputDecoration(labelText: l.camerasNameOptional),
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('add.setupCodeSubmit'),
          label: l.homekitPair,
          onPressed: _submit,
        ),
      ],
    );
  }
}
