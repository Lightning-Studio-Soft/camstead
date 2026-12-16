import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// Google Nest's sign-in (ADR 0064): Add camera's `oauth` step (the
/// owner's own Device Access project, OAuth client and Pub/Sub
/// subscription) and `consent` step (Google's page in the phone's browser,
/// then the address it ended on), and the consent fields a camera's sign-in
/// again reuses.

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

/// Whether [maker]'s cameras sign in through the maker's consent page
/// rather than a password (Google Nest; SimpliSafe's own sign-in page,
/// ADR 0068).
bool cloudMakerConsent(String? maker) =>
    maker == 'nest' || maker == 'simplisafe';

/// A failure of the OAuth form or the consent in plain words, or null.
String? oauthSignInError(AppLocalizations l, AppFailure? f) =>
    switch (f?.code) {
      null => null,
      'no_project' => l.oauthProjectMissing,
      'no_client' => l.oauthClientMissing,
      'no_secret' => l.oauthSecretMissing,
      'bad_subscription' => l.oauthSubscriptionInvalid,
      'no_address' => l.oauthAddressMissing,
      'camera_auth_failed' => l.oauthClientRefused,
      'maker_code_wrong' => l.oauthCodeWrong,
      _ => failureText(l, f),
    };

/// Add camera → Google Nest: the owner's project, client and subscription.
class OAuthSignInForm extends StatefulWidget {
  const OAuthSignInForm({required this.state, super.key});
  final AddCameraState state;

  @override
  State<OAuthSignInForm> createState() => _OAuthSignInFormState();
}

class _OAuthSignInFormState extends State<OAuthSignInForm> {
  final _project = TextEditingController();
  final _client = TextEditingController();
  final _secret = TextEditingController();
  final _subscription = TextEditingController();
  var _hidden = true;

  @override
  void dispose() {
    _project.dispose();
    _client.dispose();
    _secret.dispose();
    _subscription.dispose();
    super.dispose();
  }

  void _submit() => unawaited(
    context.read<AddCameraCubit>().submitOAuth(
      project: _project.text,
      clientId: _client.text,
      secret: _secret.text,
      subscription: _subscription.text,
    ),
  );

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final s = widget.state;
    final code = s.failure?.code;
    final error = oauthSignInError(l, s.failure);
    String? on(String field) => code == field ? error : null;
    InputDecoration field(String label, {String? errorText, String? hint}) =>
        InputDecoration(
          labelText: label,
          hintText: hint,
          errorText: errorText,
          errorMaxLines: 2,
        );
    return ListView(
      padding: _pad(context),
      children: [
        Text(
          l.cloudVideoSignInTitle(cloudMakerName(s.cloudMaker)),
          key: const Key('add.oauthTitle'),
          style: t.text.title,
        ),
        if (s.preset?.setup.firstOrNull case final line?) ...[
          const SizedBox(height: CsSpace.s4),
          Text(line, style: t.text.caption),
        ],
        const SizedBox(height: CsSpace.s20),
        TextField(
          key: const Key('add.oauthProject'),
          controller: _project,
          autocorrect: false,
          textInputAction: TextInputAction.next,
          decoration: field(l.oauthProject, errorText: on('no_project')),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.oauthClientId'),
          controller: _client,
          autocorrect: false,
          keyboardType: TextInputType.url,
          textInputAction: TextInputAction.next,
          decoration: field(l.oauthClientId, errorText: on('no_client')),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.oauthSecret'),
          controller: _secret,
          obscureText: _hidden,
          autocorrect: false,
          enableSuggestions: false,
          textInputAction: TextInputAction.next,
          decoration:
              field(
                l.oauthClientSecret,
                errorText: switch (code) {
                  'no_secret' || 'camera_auth_failed' => error,
                  _ => null,
                },
              ).copyWith(
                suffixIcon: IconButton(
                  tooltip: _hidden
                      ? l.camerasShowPassword
                      : l.camerasHidePassword,
                  icon: Icon(_hidden ? CsIcons.eye : CsIcons.eyeSlash),
                  onPressed: () => setState(() => _hidden = !_hidden),
                ),
              ),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.oauthSubscription'),
          controller: _subscription,
          autocorrect: false,
          keyboardType: TextInputType.url,
          decoration: field(
            l.oauthSubscription,
            hint: l.oauthSubscriptionHint,
            errorText: switch (code) {
              'bad_subscription' => error,
              // Anything else the hub said goes under the last field.
              'no_project' ||
              'no_client' ||
              'no_secret' ||
              'camera_auth_failed' ||
              null => null,
              _ => error,
            },
          ),
          onSubmitted: (_) => _submit(),
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('add.oauthSubmit'),
          label: l.oauthContinue,
          onPressed: _submit,
        ),
      ],
    );
  }
}

/// Google's consent page: Open Google, then the address the browser ended
/// on, pasted, and Verify.
class ConsentFields extends StatefulWidget {
  const ConsentFields({
    required this.url,
    required this.onSubmit,
    this.maker = 'nest',
    this.failure,
    this.busy = false,
    this.keyPrefix = 'add',
    super.key,
  });

  /// The consent page; null while the hub hasn't named it yet.
  final String? url;

  /// Whose page it is (`nest`, `simplisafe`): its words.
  final String maker;
  final AppFailure? failure;
  final bool busy;
  final ValueChanged<String> onSubmit;

  /// `add` in Add camera, `signIn` in the sheet (keys for tests).
  final String keyPrefix;

  @override
  State<ConsentFields> createState() => _ConsentFieldsState();
}

class _ConsentFieldsState extends State<ConsentFields> {
  final _address = TextEditingController();

  @override
  void initState() {
    super.initState();
    _address.addListener(() => setState(() {}));
  }

  @override
  void dispose() {
    _address.dispose();
    super.dispose();
  }

  Future<void> _paste() async {
    final data = await Clipboard.getData(Clipboard.kTextPlain);
    final text = data?.text?.trim() ?? '';
    if (!mounted || text.isEmpty) return;
    _address.text = text;
  }

  void _submit() {
    if (_address.text.trim().isEmpty || widget.busy) return;
    widget.onSubmit(_address.text);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final p = widget.keyPrefix;
    final url = widget.url;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          widget.maker == 'simplisafe'
              ? l.simplisafeConsentLine
              : l.oauthConsentLine,
          key: Key('$p.consentLine'),
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
        const SizedBox(height: CsSpace.s16),
        // SimpliSafe's page ends on its app's address, which a phone hands
        // to SimpliSafe's app (ADR 0068): the link goes to a computer.
        if (widget.maker == 'simplisafe') ...[
          // On a computer the page opens here: Copy is enough (ADR 0109).
          if (PlatformCaps.current.shareSheet) ...[
            CsButton.secondary(
              key: Key('$p.consentShare'),
              label: l.simplisafeShare,
              icon: CsIcons.shareNetwork,
              onPressed: url == null || widget.busy
                  ? null
                  : () => unawaited(GetIt.I<Sharer>().shareText(url)),
            ),
            const SizedBox(height: CsSpace.s8),
          ],
          CsButton.ghost(
            key: Key('$p.consentCopy'),
            label: l.simplisafeCopy,
            icon: CsIcons.copy,
            expand: true,
            size: CsButtonSize.large,
            onPressed: url == null || widget.busy
                ? null
                : () async {
                    await Clipboard.setData(ClipboardData(text: url));
                    if (context.mounted) {
                      CsToast.show(context, l.simplisafeCopied);
                    }
                  },
          ),
        ] else
          CsButton.secondary(
            key: Key('$p.consentOpen'),
            label: l.oauthOpen,
            icon: CsIcons.arrowSquareOut,
            onPressed: url == null || widget.busy
                ? null
                : () => unawaited(Links.openExternal(Uri.parse(url))),
          ),
        const SizedBox(height: CsSpace.s16),
        TextField(
          key: Key('$p.consentAddress'),
          controller: _address,
          autocorrect: false,
          enableSuggestions: false,
          keyboardType: TextInputType.url,
          decoration: InputDecoration(
            labelText: l.oauthAddress,
            errorText: oauthSignInError(l, widget.failure),
            errorMaxLines: 2,
            suffixIcon: TextButton(
              key: Key('$p.consentPaste'),
              onPressed: () => unawaited(_paste()),
              child: Text(l.oauthPaste),
            ),
          ),
          onSubmitted: (_) => _submit(),
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: Key('$p.consentSubmit'),
          label: l.cloudVideoVerify,
          loading: widget.busy,
          onPressed: _address.text.trim().isEmpty || widget.busy
              ? null
              : _submit,
        ),
      ],
    );
  }
}

/// Add camera → Google Nest → Google's consent page.
class ConsentStep extends StatelessWidget {
  const ConsentStep({required this.state, super.key});
  final AddCameraState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return ListView(
      padding: _pad(context),
      children: [
        Text(
          state.cloudMaker == 'simplisafe'
              ? l.simplisafeConsentTitle
              : l.oauthConsentTitle,
          key: const Key('add.consentTitle'),
          style: t.text.title,
        ),
        const SizedBox(height: CsSpace.s8),
        ConsentFields(
          url: state.consentUrl,
          maker: state.cloudMaker,
          failure: state.failure,
          onSubmit: (pasted) =>
              unawaited(context.read<AddCameraCubit>().submitConsent(pasted)),
        ),
      ],
    );
  }
}
