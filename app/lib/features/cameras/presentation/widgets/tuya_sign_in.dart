import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Tuya's cloud (ADR 0067): Add camera's `signIn` step for the owner's own
/// Tuya cloud project, its Access ID and Access Secret (the hub keeps the
/// secret to sign every request to Tuya). The Smart Life account linked to
/// the project in Tuya's console has the cameras. No code is ever asked.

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

/// Whether [maker]'s cameras sign in with a cloud project's keys (Tuya).
bool cloudMakerProjectKeys(String? maker) => maker == 'tuya';

/// The Access Secret's helper: where it's kept, and why.
String tuyaSecretHelper(AppLocalizations l) => !phoneOnlyActive()
    ? l.tuyaSecretKept
    : onThisComputer()
    ? l.desktopTuyaSecretKept
    : l.tuyaSecretKeptPhone;

/// A failure of the Tuya form in plain words, or null for none.
String? tuyaSignInError(AppLocalizations l, AppFailure? f) => switch (f?.code) {
  null => null,
  'no_email' => l.tuyaAccessIdMissing,
  'no_password' => l.tuyaSecretMissing,
  'camera_auth_failed' => l.tuyaRefused,
  'not_in_account' => l.tuyaNoCameras,
  _ => failureText(l, f),
};

/// Add camera → Tuya → Cameras through Tuya's cloud: the project's keys.
class TuyaSignInForm extends StatefulWidget {
  const TuyaSignInForm({required this.state, super.key});
  final AddCameraState state;

  @override
  State<TuyaSignInForm> createState() => _TuyaSignInFormState();
}

class _TuyaSignInFormState extends State<TuyaSignInForm> {
  final _id = TextEditingController();
  final _secret = TextEditingController();
  var _hidden = true;

  @override
  void dispose() {
    _id.dispose();
    _secret.dispose();
    super.dispose();
  }

  void _submit() => unawaited(
    context.read<AddCameraCubit>().submitSignIn(
      email: _id.text,
      password: _secret.text,
    ),
  );

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final s = widget.state;
    final code = s.failure?.code;
    final error = tuyaSignInError(l, s.failure);
    Widget line(IconData icon, String text, Key key) => Row(
      key: key,
      children: [
        Icon(icon, size: 18, color: t.colors.primary),
        const SizedBox(width: CsSpace.s8),
        Expanded(
          child: Text(
            text,
            style: t.text.caption.copyWith(color: t.colors.inkMuted),
          ),
        ),
      ],
    );
    return ListView(
      padding: _pad(context),
      children: [
        Text(
          l.tuyaSignInTitle,
          key: const Key('add.tuyaTitle'),
          style: t.text.title,
        ),
        const SizedBox(height: CsSpace.s4),
        Text(l.tuyaLinkLine, style: t.text.caption),
        const SizedBox(height: CsSpace.s12),
        line(CsIconsFill.info, l.tuyaOnvifNote, const Key('add.tuyaOnvif')),
        const SizedBox(height: CsSpace.s20),
        TextField(
          key: const Key('add.tuyaAccessId'),
          controller: _id,
          autocorrect: false,
          enableSuggestions: false,
          textInputAction: TextInputAction.next,
          decoration: InputDecoration(
            labelText: l.tuyaAccessId,
            errorText: code == 'no_email' ? error : null,
          ),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.tuyaSecret'),
          controller: _secret,
          obscureText: _hidden,
          autocorrect: false,
          enableSuggestions: false,
          decoration: InputDecoration(
            labelText: l.tuyaAccessSecret,
            helperText: tuyaSecretHelper(l),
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
          key: const Key('add.tuyaSubmit'),
          label: l.tuyaConnect,
          onPressed: _submit,
        ),
      ],
    );
  }
}
