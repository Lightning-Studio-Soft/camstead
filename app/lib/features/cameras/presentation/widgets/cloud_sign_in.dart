import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/cloud_sign_in_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/oauth_sign_in.dart';
import 'package:camstead/features/cameras/presentation/widgets/tuya_sign_in.dart';
import 'package:camstead/features/cameras/presentation/widgets/verkada_sign_in.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Signing in to a maker's cloud account (Ring, ADR 0061; Google Nest's
/// consent, ADR 0064, in `oauth_sign_in.dart`): Add camera's
/// `signIn` and `code` steps, and the sheet that signs a camera in again
/// after Ring revoked its sign-in.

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

/// Where the code step says the code went (`maker_code_needed`'s
/// `sentTo`, ADR 0060's detail).
String cloudCodeHelper(AppLocalizations l, String maker, String? sentTo) {
  final name = cloudMakerName(maker);
  final to = sentTo?.trim() ?? '';
  // Wyze names no place for an authenticator app's code (ADR 0070).
  if (to.isEmpty && maker == 'wyze') return l.wyzeCodeFromApp;
  // Vivint names no address for an authenticator's code (ADR 0072).
  if (to.isEmpty && maker == 'vivint') return l.vivintCodeApp;
  return to.isEmpty
      ? l.cloudVideoCodeSent(name)
      : l.cloudVideoCodeSentTo(name, to);
}

/// Makers whose sign-in takes the developer API key the owner made on
/// their console, with its id (Wyze, ADR 0070): in Add camera and in the
/// sign-in again.
bool cloudMakerNeedsKey(String? maker) => maker == 'wyze';

/// The developer key's two fields (Wyze, ADR 0070), under the password.
class CloudKeyFields extends StatefulWidget {
  const CloudKeyFields({
    required this.keyId,
    required this.apiKey,
    this.error,
    this.keyPrefix = 'add',
    this.onSubmitted,
    super.key,
  });

  final TextEditingController keyId;
  final TextEditingController apiKey;
  final String? error;

  /// `add` in Add camera, `signIn` in the sheet (keys for tests).
  final String keyPrefix;
  final VoidCallback? onSubmitted;

  @override
  State<CloudKeyFields> createState() => _CloudKeyFieldsState();
}

class _CloudKeyFieldsState extends State<CloudKeyFields> {
  var _hidden = true;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final p = widget.keyPrefix;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        TextField(
          key: Key('$p.makerKeyId'),
          controller: widget.keyId,
          autocorrect: false,
          enableSuggestions: false,
          textInputAction: TextInputAction.next,
          decoration: InputDecoration(
            labelText: l.wyzeKeyId,
            helperText: l.wyzeKeyIdHelper,
            helperMaxLines: 2,
          ),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: Key('$p.makerApiKey'),
          controller: widget.apiKey,
          obscureText: _hidden,
          autocorrect: false,
          enableSuggestions: false,
          decoration: InputDecoration(
            labelText: l.wyzeApiKey,
            helperText: l.wyzeApiKeyHelper,
            helperMaxLines: 2,
            errorText: widget.error,
            errorMaxLines: 2,
            suffixIcon: IconButton(
              tooltip: _hidden ? l.camerasShowPassword : l.camerasHidePassword,
              icon: Icon(_hidden ? CsIcons.eye : CsIcons.eyeSlash),
              onPressed: () => setState(() => _hidden = !_hidden),
            ),
          ),
          onSubmitted: (_) => widget.onSubmitted?.call(),
        ),
      ],
    );
  }
}

/// Makers whose sign-in the hub keeps the password for (Arlo, ADR 0065:
/// two-hour tokens, no refresh token): their password field says so.
const cloudMakersKeepingPassword = {'arlo'};

/// The password field's helper for [maker]: where the password is kept,
/// or null when the hub doesn't keep it.
String? cloudPasswordHelper(AppLocalizations l, String maker) {
  if (!cloudMakersKeepingPassword.contains(maker)) return null;
  final name = cloudMakerName(maker);
  return !phoneOnlyActive()
      ? l.cloudVideoPasswordKept(name)
      : onThisComputer()
      ? l.desktopCloudPasswordKept(name)
      : l.cloudVideoPasswordKeptPhone(name);
}

/// One line under a maker's sign-in title, or null: a way without its
/// cloud (Arlo's base station through HomeKit).
String? cloudSignInNote(AppLocalizations l, String maker) => switch (maker) {
  'arlo' => l.cloudVideoArloHomekit,
  // Wyze's RTSP firmware, its own line (ADR 0070).
  'wyze' => l.wyzeRtspNote,
  // Vivint's sign-in gives the cameras' logins; video stays home (ADR 0072).
  // Roborock's gives its vacuums' keys; video stays home too (ADR 0094).
  'vivint' || 'roborock' => l.vivintVideoLocal,
  // Ivideon's cameras with RTSP on, by their address (ADR 0101).
  'ivideon' => l.ivideonRtspNote,
  _ => null,
};

/// A sign-in's failure in the account's words, or null for none.
String? cloudSignInError(AppLocalizations l, AppFailure? f) =>
    switch (f?.code) {
      null => null,
      'no_email' => l.cloudVideoEmailMissing,
      'no_password' => l.cloudVideoPasswordMissing,
      'camera_auth_failed' => l.cloudVideoAuthFailed,
      'maker_code_wrong' => l.cloudVideoCodeWrong,
      'no_key' => l.wyzeKeyMissing,
      _ => failureText(l, f),
    };

/// Add camera → Ring: the account's email and password.
class CloudSignInForm extends StatefulWidget {
  const CloudSignInForm({required this.state, super.key});
  final AddCameraState state;

  @override
  State<CloudSignInForm> createState() => _CloudSignInFormState();
}

class _CloudSignInFormState extends State<CloudSignInForm> {
  final _email = TextEditingController();
  final _password = TextEditingController();
  final _keyId = TextEditingController();
  final _apiKey = TextEditingController();
  var _hidden = true;

  /// "Uses Vivint's servers to connect" (ADR 0060, 0072): off until the
  /// owner turns it on.
  var _makerCloud = false;

  @override
  void initState() {
    super.initState();
    // Back from a failed sign-in (the add-camera forms' one rule,
    // 2026-12-05): what was typed stays; the password and API key only
    // when the maker didn't refuse the login.
    final cubit = context.read<AddCameraCubit>();
    if (cubit.signInDraft case final draft?) {
      _email.text = draft.username;
      _password.text = cubit.passwordToRefill;
      _keyId.text = draft.makerKey?.keyId ?? '';
      _apiKey.text = cubit.makerKeyToRefill;
      _makerCloud = draft.makerCloud;
    }
  }

  @override
  void didUpdateWidget(covariant CloudSignInForm old) {
    super.didUpdateWidget(old);
    // The maker refused the login while the form is shown: the password
    // goes, the rest stays.
    final code = widget.state.failure?.code;
    if (code == AddCameraCubit.authFailed && old.state.failure?.code != code) {
      _password.clear();
      _apiKey.clear();
    }
  }

  @override
  void dispose() {
    _email.dispose();
    _password.dispose();
    _keyId.dispose();
    _apiKey.dispose();
    super.dispose();
  }

  void _submit() => unawaited(
    context.read<AddCameraCubit>().submitSignIn(
      email: _email.text,
      password: _password.text,
      // Wyze (ADR 0070): the developer key beside the account.
      key: (widget.state.preset?.makerKey ?? false)
          ? MakerApiKey(keyId: _keyId.text, apiKey: _apiKey.text)
          : null,
      makerCloud: _makerCloud,
    ),
  );

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final s = widget.state;
    final name = cloudMakerName(s.cloudMaker);
    final code = s.failure?.code;
    // Vivint (ADR 0072): the opt-in's refusal shows under its switch.
    final optIn = s.preset?.makerCloud;
    final error = switch (code) {
      'maker_cloud_off' => null,
      'not_in_account' => l.vivintNoCameras,
      _ => cloudSignInError(l, s.failure),
    };
    // SimpliSafe (ADR 0068): the email here, the password on its own page.
    final pageSignIn = s.preset?.consent ?? false;
    // Wyze (ADR 0070): the developer key's two fields under the password.
    final withKey = s.preset?.makerKey ?? false;
    // Roborock (ADR 0094): an emailed code, no password; the field is the
    // camera's pattern, as digits.
    final codeOnly = cloudMakersCodeOnly.contains(s.cloudMaker);
    return AutofillGroup(
      child: ListView(
        padding: _pad(context),
        children: [
          Text(
            l.cloudVideoSignInTitle(name),
            key: const Key('add.signInTitle'),
            style: t.text.title,
          ),
          if (s.preset?.line case final line?) ...[
            const SizedBox(height: CsSpace.s4),
            Text(line, style: t.text.caption),
          ],
          if (cloudSignInNote(l, s.cloudMaker) case final note?) ...[
            const SizedBox(height: CsSpace.s12),
            Row(
              key: const Key('add.signInNote'),
              children: [
                Icon(CsIconsFill.info, size: 18, color: t.colors.primary),
                const SizedBox(width: CsSpace.s8),
                Expanded(
                  child: Text(
                    note,
                    style: t.text.caption.copyWith(color: t.colors.inkMuted),
                  ),
                ),
              ],
            ),
          ],
          const SizedBox(height: CsSpace.s20),
          TextField(
            key: const Key('add.signInEmail'),
            controller: _email,
            keyboardType: TextInputType.emailAddress,
            autocorrect: false,
            autofillHints: const [AutofillHints.email],
            textInputAction: pageSignIn
                ? TextInputAction.done
                : TextInputAction.next,
            onSubmitted: pageSignIn ? (_) => _submit() : null,
            decoration: InputDecoration(
              labelText: l.cloudVideoEmail,
              helperText: pageSignIn ? l.simplisafePasswordOnPage(name) : null,
              helperMaxLines: 2,
              // With no password field, every failure shows here.
              errorText: code == 'no_email' || pageSignIn ? error : null,
              errorMaxLines: 2,
            ),
          ),
          if (!pageSignIn) ...[
            const SizedBox(height: CsSpace.s12),
            TextField(
              key: const Key('add.signInPassword'),
              controller: _password,
              obscureText: _hidden,
              autocorrect: false,
              enableSuggestions: false,
              autofillHints: codeOnly
                  ? const <String>[]
                  : const [AutofillHints.password],
              keyboardType: codeOnly ? TextInputType.number : null,
              textInputAction: withKey
                  ? TextInputAction.next
                  : TextInputAction.done,
              decoration: InputDecoration(
                labelText: codeOnly ? l.moreSourcesPattern : l.camerasPassword,
                helperText: codeOnly
                    ? l.moreSourcesPatternHelper
                    : cloudPasswordHelper(l, s.cloudMaker),
                helperMaxLines: 2,
                errorText: code == 'no_email' || code == 'no_key'
                    ? null
                    : error,
                errorMaxLines: 2,
                suffixIcon: IconButton(
                  tooltip: _hidden
                      ? l.camerasShowPassword
                      : l.camerasHidePassword,
                  icon: Icon(_hidden ? CsIcons.eye : CsIcons.eyeSlash),
                  onPressed: () => setState(() => _hidden = !_hidden),
                ),
              ),
              onSubmitted: withKey ? null : (_) => _submit(),
            ),
          ],
          if (withKey) ...[
            const SizedBox(height: CsSpace.s12),
            CloudKeyFields(
              keyId: _keyId,
              apiKey: _apiKey,
              error: code == 'no_key' ? error : null,
              onSubmitted: _submit,
            ),
          ],
          // ADR 0060's opt-in, off by default, in the maker's name.
          if (optIn != null) ...[
            const SizedBox(height: CsSpace.s12),
            CsSwitchRow(
              key: const Key('add.makerCloud'),
              title: l.makerCloudSwitch(optIn),
              subtitle: l.makerCloudSwitchHelper,
              value: _makerCloud,
              onChanged: (on) => setState(() => _makerCloud = on),
            ),
            if (code == 'maker_cloud_off' && !_makerCloud)
              Text(
                l.makerCloudSwitchOff,
                key: const Key('add.makerCloudOff'),
                style: t.text.caption.copyWith(color: t.colors.danger),
              ),
          ],
          const SizedBox(height: CsSpace.s24),
          CsButton(
            key: const Key('add.signInSubmit'),
            label: pageSignIn ? l.oauthContinue : l.cloudVideoSignIn,
            onPressed: _submit,
          ),
        ],
      ),
    );
  }
}

/// The code the account sent: one field and Verify, with how it came.
class CloudCodeFields extends StatefulWidget {
  const CloudCodeFields({
    required this.maker,
    required this.sentTo,
    required this.onSubmit,
    this.failure,
    this.busy = false,
    this.keyPrefix = 'add',
    super.key,
  });

  final String maker;
  final String? sentTo;
  final AppFailure? failure;
  final bool busy;
  final ValueChanged<String> onSubmit;

  /// `add` in Add camera, `signIn` in the sheet (keys for tests).
  final String keyPrefix;

  @override
  State<CloudCodeFields> createState() => _CloudCodeFieldsState();
}

class _CloudCodeFieldsState extends State<CloudCodeFields> {
  final _code = TextEditingController();

  @override
  void initState() {
    super.initState();
    _code.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _code.dispose();
    super.dispose();
  }

  void _submit() {
    if (_code.text.trim().isEmpty || widget.busy) return;
    widget.onSubmit(_code.text);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final p = widget.keyPrefix;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          cloudCodeHelper(l, widget.maker, widget.sentTo),
          key: Key('$p.codeHelper'),
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s16),
        TextField(
          key: Key('$p.code'),
          controller: _code,
          autofocus: widget.keyPrefix == 'signIn',
          keyboardType: TextInputType.number,
          autofillHints: const [AutofillHints.oneTimeCode],
          inputFormatters: [
            FilteringTextInputFormatter.digitsOnly,
            LengthLimitingTextInputFormatter(8),
          ],
          decoration: InputDecoration(
            labelText: l.cloudVideoCode,
            errorText: cloudSignInError(l, widget.failure),
            errorMaxLines: 2,
          ),
          onSubmitted: (_) => _submit(),
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: Key('$p.codeSubmit'),
          label: l.cloudVideoVerify,
          loading: widget.busy,
          onPressed: _code.text.trim().isEmpty || widget.busy ? null : _submit,
        ),
      ],
    );
  }
}

/// Add camera → Ring → the code Ring sent.
class CloudCodeStep extends StatelessWidget {
  const CloudCodeStep({required this.state, super.key});
  final AddCameraState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final s = state;
    return ListView(
      padding: _pad(context),
      children: [
        Text(
          l.cloudVideoCodeTitle(cloudMakerName(s.cloudMaker)),
          key: const Key('add.codeTitle'),
          style: t.text.title,
        ),
        const SizedBox(height: CsSpace.s8),
        CloudCodeFields(
          maker: s.cloudMaker,
          sentTo: s.codeSentTo,
          failure: s.failure,
          onSubmit: (code) =>
              unawaited(context.read<AddCameraCubit>().submitCode(code)),
        ),
      ],
    );
  }
}

/// A Ring camera signs in to its account again (ADR 0061): the account's
/// password, then Ring's code. Resolves to the camera once signed in;
/// [cubit] is closed when the sheet goes.
Future<Camera?> showCloudSignIn(
  BuildContext context, {
  required CloudSignInCubit cubit,
  required Camera camera,
}) async {
  final maker = camera.signInMaker ?? '';
  // Google Nest (ADR 0064): no password; the hub names Google's page.
  if (cloudMakerConsent(maker)) unawaited(cubit.startConsent());
  final result = await showCsSheet<Camera>(
    context,
    title: context.l10n.cloudVideoSignInTitle(cloudMakerName(maker)),
    scrollable: true,
    builder: (ctx) => BlocProvider.value(
      value: cubit,
      child: BlocConsumer<CloudSignInCubit, CloudSignInState>(
        listenWhen: (a, b) =>
            a.step != b.step && b.step == CloudSignInStep.done,
        listener: (ctx, s) => Navigator.of(ctx).pop(s.camera),
        builder: (ctx, s) => CloudSignInBody(state: s, maker: maker),
      ),
    ),
  );
  await cubit.close();
  return result;
}

/// What [showCloudSignIn] shows: the account's password (the hub knows
/// its email), or the code.
class CloudSignInBody extends StatefulWidget {
  const CloudSignInBody({required this.state, required this.maker, super.key});

  final CloudSignInState state;
  final String maker;

  @override
  State<CloudSignInBody> createState() => _CloudSignInBodyState();
}

class _CloudSignInBodyState extends State<CloudSignInBody> {
  final _password = TextEditingController();
  final _keyId = TextEditingController();
  final _apiKey = TextEditingController();

  @override
  void dispose() {
    _password.dispose();
    _keyId.dispose();
    _apiKey.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final s = widget.state;
    final cubit = context.read<CloudSignInCubit>();
    // Google Nest (ADR 0064): its consent page, then the address.
    if (cloudMakerConsent(widget.maker)) {
      return ConsentFields(
        key: const Key('signIn.consentStep'),
        url: s.consentUrl,
        maker: widget.maker,
        failure: s.failure,
        busy: s.busy,
        keyPrefix: 'signIn',
        onSubmit: (pasted) => unawaited(cubit.submitConsent(pasted)),
      );
    }
    if (s.step == CloudSignInStep.code) {
      return CloudCodeFields(
        key: const Key('signIn.codeStep'),
        maker: widget.maker,
        sentTo: s.sentTo,
        failure: s.failure,
        busy: s.busy,
        keyPrefix: 'signIn',
        onSubmit: (code) => unawaited(cubit.submitCode(code)),
      );
    }
    // Wyze (ADR 0070): the developer key again, never kept by the hub.
    final withKey = cloudMakerNeedsKey(widget.maker);
    // Roborock (ADR 0094): the camera's pattern, then its emailed code.
    final codeOnly = cloudMakersCodeOnly.contains(widget.maker);
    void submit() => unawaited(
      cubit.submitPassword(
        _password.text,
        key: withKey
            ? MakerApiKey(keyId: _keyId.text, apiKey: _apiKey.text)
            : null,
        needsKey: withKey,
        optional: codeOnly,
      ),
    );
    // Tuya (ADR 0067): the project's new Access Secret.
    final keys = cloudMakerProjectKeys(widget.maker);
    // Verkada (ADR 0073): the organization's new API key.
    final apiKey = cloudMakerApiKey(widget.maker);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        TextField(
          key: const Key('signIn.password'),
          controller: _password,
          obscureText: true,
          autocorrect: false,
          enableSuggestions: false,
          autofocus: true,
          autofillHints: apiKey || codeOnly
              ? null
              : const [AutofillHints.password],
          keyboardType: codeOnly ? TextInputType.number : null,
          decoration: InputDecoration(
            labelText: keys
                ? l.tuyaAccessSecret
                : apiKey
                ? l.verkadaApiKey
                : codeOnly
                ? l.moreSourcesPattern
                : l.camerasPassword,
            helperText: keys
                ? tuyaSecretHelper(l)
                : apiKey
                ? verkadaKeyHelper(l)
                : codeOnly
                ? l.moreSourcesPatternHelper
                : cloudPasswordHelper(l, widget.maker),
            helperMaxLines: 2,
            errorText: keys
                ? tuyaSignInError(l, s.failure)
                : apiKey
                ? verkadaSignInError(l, s.failure)
                : s.failure?.code == 'no_key'
                ? null
                : cloudSignInError(l, s.failure),
            errorMaxLines: 2,
          ),
          textInputAction: withKey
              ? TextInputAction.next
              : TextInputAction.done,
          onSubmitted: withKey ? null : (_) => submit(),
        ),
        if (withKey) ...[
          const SizedBox(height: CsSpace.s12),
          CloudKeyFields(
            keyId: _keyId,
            apiKey: _apiKey,
            keyPrefix: 'signIn',
            error: s.failure?.code == 'no_key'
                ? cloudSignInError(l, s.failure)
                : null,
            onSubmitted: submit,
          ),
        ],
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('signIn.submit'),
          label: l.cloudVideoSignIn,
          loading: s.busy,
          onPressed: s.busy ? null : submit,
        ),
      ],
    );
  }
}
