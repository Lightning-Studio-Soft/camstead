import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// Add camera → Matter (ADR 0063): the setup code the camera's other app
/// shows when the owner shares the camera, typed (11 digits) or scanned
/// (its QR code), and the camera's address when the owner knows it.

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

/// A Matter add's failure in the form's words, or null for none.
String? matterError(AppLocalizations l, AppFailure? f) => switch (f?.code) {
  null => null,
  'bad_setup_code' || 'bad_request' => l.matterBadCode,
  'camera_auth_failed' => l.matterRefused,
  'camera_offline' => l.matterNotFound,
  'unsupported' => l.matterNotCamera,
  // Apple's sheet on iOS (ADR 0102): it stopped before the hub had the
  // camera, or the add went out unanswered.
  'apple_failed' ||
  'apple_no_hub' ||
  'handoff' ||
  'no_result' => l.matterAppleStopped,
  'matter_no_answer' => l.matterNoAnswer,
  'apple_unsupported' => l.matterAppleUnavailable,
  _ => failureText(l, f),
};

class MatterCodeForm extends StatefulWidget {
  const MatterCodeForm({required this.state, super.key});
  final AddCameraState state;

  @override
  State<MatterCodeForm> createState() => _MatterCodeFormState();
}

class _MatterCodeFormState extends State<MatterCodeForm> {
  final _code = TextEditingController();
  late final _address = TextEditingController(text: widget.state.host ?? '');
  var _scanning = false;

  /// A scanned QR code's text: sent as it is, never shown.
  String? _scanned;

  @override
  void initState() {
    super.initState();
    _code.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _code.dispose();
    _address.dispose();
    super.dispose();
  }

  void _onScan(String raw) {
    final text = AddCameraCubit.setupCodeText(raw);
    if (text == null || !mounted) return;
    setState(() {
      _scanning = false;
      _scanned = text;
      _code.clear();
    });
    _submit();
  }

  void _submit() => unawaited(
    context.read<AddCameraCubit>().submitSetupCode(
      code: _scanned ?? _code.text,
      address: _address.text,
    ),
  );

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final s = widget.state;
    final error = matterError(l, s.failure);
    final ready = _scanned != null || _code.text.trim().isNotEmpty;
    return ListView(
      padding: _pad(context),
      children: [
        Text(
          l.matterTitle,
          key: const Key('add.matterTitle'),
          style: t.text.title,
        ),
        const SizedBox(height: CsSpace.s4),
        Text(
          l.matterSetup,
          key: const Key('add.matterSetup'),
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s20),
        if (_scanning) ...[
          ClipRRect(
            borderRadius: t.radii.cardBr,
            child: AspectRatio(
              aspectRatio: 1,
              child: ScannerFallback(
                helper: l.matterScanInstead,
                child: GetIt.I<ScannerBuilder>()(context, _onScan),
              ),
            ),
          ),
          const SizedBox(height: CsSpace.s16),
        ],
        TextField(
          key: const Key('add.matterCode'),
          controller: _code,
          keyboardType: TextInputType.number,
          autocorrect: false,
          enableSuggestions: false,
          inputFormatters: [
            FilteringTextInputFormatter.allow(RegExp(r'[0-9 \-]')),
            LengthLimitingTextInputFormatter(26),
          ],
          onChanged: (_) {
            if (_scanned != null) setState(() => _scanned = null);
          },
          decoration: InputDecoration(
            labelText: l.matterCode,
            hintText: _scanned == null ? l.matterCodeHint : l.matterScanned,
            errorText: error,
            errorMaxLines: 2,
          ),
          onSubmitted: (_) => _submit(),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.matterAddress'),
          controller: _address,
          keyboardType: TextInputType.url,
          autocorrect: false,
          decoration: InputDecoration(labelText: l.matterAddress),
          onSubmitted: (_) => _submit(),
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('add.matterSubmit'),
          label: l.matterAdd,
          onPressed: ready ? _submit : null,
        ),
        // No scanner on Windows and Linux (ADR 0109): the code is typed.
        if (PlatformCaps.current.qrScanner) ...[
          const SizedBox(height: CsSpace.s12),
          CsButton.secondary(
            key: const Key('add.matterScanButton'),
            label: l.matterScan,
            icon: CsIcons.qrCode,
            onPressed: () => setState(() => _scanning = !_scanning),
          ),
        ],
      ],
    );
  }
}
