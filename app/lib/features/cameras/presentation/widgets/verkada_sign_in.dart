import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Verkada (ADR 0073): Add camera's `signIn` step for the owner's Verkada
/// organization, its id and an API key an org admin made in Verkada
/// Command (the hub keeps the key to get Verkada's short-lived tokens). No
/// code is ever asked; video comes through Verkada's cloud, asked at the
/// first live view.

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

/// Whether [maker]'s cameras sign in with an organization's API key
/// (Verkada).
bool cloudMakerApiKey(String? maker) => maker == 'verkada';

/// The API key's helper: where it's kept.
String verkadaKeyHelper(AppLocalizations l) => !phoneOnlyActive()
    ? l.verkadaKeyKept
    : onThisComputer()
    ? l.desktopVerkadaKeyKept
    : l.verkadaKeyKeptPhone;

/// A failure of the Verkada form in plain words, or null for none.
String? verkadaSignInError(AppLocalizations l, AppFailure? f) =>
    switch (f?.code) {
      null => null,
      'no_email' => l.verkadaOrgIdMissing,
      'no_password' => l.verkadaKeyMissing,
      'camera_auth_failed' => l.verkadaRefused,
      'not_in_account' => l.verkadaNoCameras,
      _ => failureText(l, f),
    };

/// Add camera → Verkada: the organization's id and API key.
class VerkadaSignInForm extends StatefulWidget {
  const VerkadaSignInForm({required this.state, super.key});
  final AddCameraState state;

  @override
  State<VerkadaSignInForm> createState() => _VerkadaSignInFormState();
}

class _VerkadaSignInFormState extends State<VerkadaSignInForm> {
  final _org = TextEditingController();
  final _key = TextEditingController();
  var _hidden = true;

  @override
  void dispose() {
    _org.dispose();
    _key.dispose();
    super.dispose();
  }

  void _submit() => unawaited(
    context.read<AddCameraCubit>().submitSignIn(
      email: _org.text,
      password: _key.text.trim(),
    ),
  );

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final s = widget.state;
    final code = s.failure?.code;
    final error = verkadaSignInError(l, s.failure);
    return ListView(
      padding: _pad(context),
      children: [
        Text(
          l.verkadaSignInTitle,
          key: const Key('add.verkadaTitle'),
          style: t.text.title,
        ),
        const SizedBox(height: CsSpace.s4),
        Text(l.verkadaKeyLine, style: t.text.caption),
        const SizedBox(height: CsSpace.s12),
        Row(
          key: const Key('add.verkadaPermissions'),
          children: [
            Icon(CsIconsFill.info, size: 18, color: t.colors.primary),
            const SizedBox(width: CsSpace.s8),
            Expanded(
              child: Text(
                l.verkadaPermissionsNote,
                style: t.text.caption.copyWith(color: t.colors.inkMuted),
              ),
            ),
          ],
        ),
        const SizedBox(height: CsSpace.s20),
        TextField(
          key: const Key('add.verkadaOrgId'),
          controller: _org,
          autocorrect: false,
          enableSuggestions: false,
          textInputAction: TextInputAction.next,
          decoration: InputDecoration(
            labelText: l.verkadaOrgId,
            helperText: l.verkadaOrgIdHelper,
            helperMaxLines: 2,
            errorText: code == 'no_email' ? error : null,
          ),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.verkadaKey'),
          controller: _key,
          obscureText: _hidden,
          autocorrect: false,
          enableSuggestions: false,
          decoration: InputDecoration(
            labelText: l.verkadaApiKey,
            helperText: verkadaKeyHelper(l),
            helperMaxLines: 2,
            errorText: code == 'no_email' ? null : error,
            errorMaxLines: 2,
            suffixIcon: IconButton(
              tooltip: _hidden ? l.camerasShowPassword : l.camerasHidePassword,
              icon: Icon(_hidden ? CsIcons.eye : CsIcons.eyeSlash),
              onPressed: () => setState(() => _hidden = !_hidden),
            ),
          ),
          onSubmitted: (_) => _submit(),
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('add.verkadaSubmit'),
          label: l.verkadaConnect,
          onPressed: _submit,
        ),
      ],
    );
  }
}
