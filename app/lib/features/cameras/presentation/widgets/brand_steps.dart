import 'dart:async';

import 'package:camstead/core/api/dto/catalog_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/cameras/domain/stream_link.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_ready.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Add camera → Other camera (ADR 0052): the hub's brands, a brand's
/// lines, and the brand's form. Steps of `AddCameraView`.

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

/// The key of a brand row: its name as a slug (`add.brand.tp-link-tapo`).
String brandKey(String name) =>
    'add.brand.${name.toLowerCase().replaceAll(RegExp('[^a-z0-9]+'), '-')}';

/// "Other camera": the hub's brands by name (OEM names too), a search, and
/// Paste link for any camera with an RTSP link.
class BrandList extends StatefulWidget {
  const BrandList({required this.state, this.selected, super.key});
  final AddCameraState state;

  /// The brand open beside the list (two panes), marked in it.
  final String? selected;

  @override
  State<BrandList> createState() => _BrandListState();
}

class _BrandListState extends State<BrandList> {
  /// What was typed, kept when the list comes back from a brand.
  late final _search = TextEditingController(text: widget.state.query);

  @override
  void dispose() {
    _search.dispose();
    super.dispose();
  }

  /// The brands most owners pick, in the catalog's order. Their own names
  /// only: an OEM name (HiWatch) stays in A to Z.
  static List<BrandName> _popular(List<BrandName> names) => [
    for (final n in names)
      if (n.brand.popular != null && n.name == n.brand.name) n,
  ]..sort((a, b) => a.brand.popular!.compareTo(b.brand.popular!));

  /// A brand's row: "Get it ready" first, then its form (or its lines).
  Widget _row(BrandName n) => CsRow(
    key: Key(brandKey(n.name)),
    title: n.name,
    // One line says what it is; "Made by" and "3 kinds" helped nobody pick.
    subtitle: n.isAlias || n.brand.presets.length > 1
        ? null
        : n.brand.presets.single.line,
    selected: n.name == widget.selected,
    onTap: () => unawaited(_pick(n)),
  );

  /// Rows for a camera of any brand, found by what it speaks ("ONVIF",
  /// "RTSP") rather than its maker: the catalog has no brand by those
  /// names, so a search for them found nothing (v1 final pass, Linux).
  List<Widget> _generic(String query) {
    final l = context.l10n;
    final cubit = context.read<AddCameraCubit>();
    final q = query.trim().toLowerCase();
    bool finds(List<String> words) =>
        q.isNotEmpty && words.any((w) => w.startsWith(q));
    return [
      if (finds(const ['onvif', 'generic']))
        CsRow(
          key: const Key('add.generic.onvif'),
          title: l.brandPresetsGenericOnvif,
          subtitle: l.brandPresetsGenericOnvifLine,
          onTap: () => unawaited(_byAddress()),
        ),
      if (finds(const ['rtsp', 'generic']))
        CsRow(
          key: const Key('add.generic.rtsp'),
          title: l.brandPresetsGenericRtsp,
          subtitle: l.brandPresetsGenericRtspLine,
          onTap: cubit.paste,
        ),
    ];
  }

  /// An ONVIF camera of any brand: its address, then its login (the hub
  /// finds what it speaks), as Add camera's "Or type its address".
  Future<void> _byAddress() async {
    final l = context.l10n;
    final cubit = context.read<AddCameraCubit>();
    final typed = await showCsTextSheet(
      context,
      title: l.brandPresetsGenericOnvif,
      label: l.brandPresetsAddress,
      actionLabel: l.camerasContinue,
      capitalization: TextCapitalization.none,
      keyboardType: TextInputType.url,
      fieldKey: const Key('add.generic.address'),
      actionKey: const Key('add.generic.continue'),
    );
    if (typed == null || !mounted) return;
    if (!cubit.manual(typed)) {
      CsToast.show(context, l.camerasAddressInvalid, kind: CsToastKind.warning);
      return;
    }
    // A reset camera is added without asking for a password.
    unawaited(cubit.tryFactoryLogin());
  }

  Future<void> _pick(BrandName n) async {
    final cubit = context.read<AddCameraCubit>();
    if (!await askReady(context, n)) return;
    if (mounted) cubit.chooseBrand(n);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<AddCameraCubit>();
    final s = widget.state;
    final names = s.brandNames;
    final failure = s.catalogFailure;
    final popular = s.query.trim().isEmpty ? _popular(names) : <BrandName>[];
    final generic = _generic(s.query);
    final rest = [
      for (final n in names)
        if (!popular.contains(n)) n,
    ];
    return ListView(
      padding: _pad(context),
      children: [
        Text(l.brandPresetsTitle, style: t.text.title),
        const SizedBox(height: CsSpace.s4),
        Text(l.brandPresetsHelper, style: t.text.caption),
        const SizedBox(height: CsSpace.s16),
        TextField(
          key: const Key('add.brandSearch'),
          controller: _search,
          autocorrect: false,
          textInputAction: TextInputAction.search,
          decoration: InputDecoration(
            hintText: l.brandPresetsSearch,
            prefixIcon: const Icon(CsIcons.magnifyingGlass),
          ),
          onChanged: cubit.search,
        ),
        const SizedBox(height: CsSpace.s12),
        CsButton.secondary(
          key: const Key('add.paste'),
          label: l.brandPresetsPaste,
          icon: CsIcons.link,
          onPressed: cubit.paste,
        ),
        const SizedBox(height: CsSpace.s16),
        if (failure != null)
          Row(
            children: [
              Expanded(
                child: Text(
                  failure.kind == FailureKind.notFound
                      ? l.brandPresetsUnavailable
                      : l.brandPresetsFailed,
                  style: t.text.body.copyWith(color: t.colors.inkMuted),
                ),
              ),
              if (failure.kind != FailureKind.notFound)
                CsButton.ghost(
                  key: const Key('add.brandRetry'),
                  label: l.commonRetry,
                  onPressed: () => unawaited(cubit.retryCatalog()),
                ),
            ],
          )
        else if (s.catalog == null)
          const SizedBox.shrink()
        else if (names.isEmpty && generic.isNotEmpty)
          CsGroup(children: generic)
        else if (names.isEmpty)
          Text(
            l.brandPresetsNone,
            key: const Key('add.brandNone'),
            style: t.text.body.copyWith(color: t.colors.inkMuted),
          )
        else ...[
          // Popular first, then A to Z (a search shows its matches alone).
          if (popular.isNotEmpty) ...[
            CsSectionHeader(
              key: const Key('add.brandsPopular'),
              title: l.brandPresetsPopular,
              padding: const EdgeInsets.only(bottom: CsSpace.s8),
            ),
            CsGroup(children: [for (final n in popular) _row(n)]),
            CsSectionHeader(
              key: const Key('add.brandsAll'),
              title: l.brandPresetsAllBrands,
            ),
          ],
          CsGroup(children: [for (final n in rest) _row(n)]),
          if (generic.isNotEmpty) ...[
            const SizedBox(height: CsSpace.s12),
            CsGroup(children: generic),
          ],
        ],
      ],
    );
  }
}

IconData _kindIcon(PresetKind kind) => switch (kind) {
  PresetKind.recorder => CsIconsFill.hardDrives,
  PresetKind.doorbell => CsIconsFill.bell,
  PresetKind.camera => CsIconsFill.videoCamera,
};

/// A brand's product lines: cameras, recorders, doorbells.
class LinePicker extends StatelessWidget {
  const LinePicker({required this.state, super.key});
  final AddCameraState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<AddCameraCubit>();
    final brand = state.catalogBrand!;
    return ListView(
      padding: _pad(context),
      children: [
        Text(l.brandPresetsLineTitle, style: t.text.title),
        const SizedBox(height: CsSpace.s4),
        Text(state.brandLabel ?? brand.name, style: t.text.caption),
        const SizedBox(height: CsSpace.s16),
        CsGroup(
          children: [
            for (final p in brand.presets)
              CsRow(
                key: Key('add.line.${p.id}'),
                icon: _kindIcon(p.kind),
                title: p.line,
                subtitle: p.models,
                onTap: () => cubit.choosePreset(p),
              ),
          ],
        ),
      ],
    );
  }
}

/// A brand's form: what to do on the camera first, its address (or the
/// link its app shows), a recorder's channel, the login. A brand whose
/// keys come from its maker's cloud (ADR 0060) asks for the maker's
/// account and the owner's opt-in, off until switched on, and the code
/// the maker sends when it sends one.
class PresetForm extends StatefulWidget {
  const PresetForm({required this.state, super.key});
  final AddCameraState state;

  @override
  State<PresetForm> createState() => _PresetFormState();
}

class _PresetFormState extends State<PresetForm> {
  late final AddCameraCubit _cubit = context.read<AddCameraCubit>();
  late final CatalogPreset _preset = widget.state.preset!;
  late final _address = TextEditingController(
    text: _cubit.presetInput?.address ?? widget.state.host ?? '',
  );
  final _link = TextEditingController();
  late final _user = TextEditingController(
    text: _cubit.presetInput?.username ?? _preset.defaultUser ?? '',
  );
  // Back from a failed add: the password only when the camera didn't
  // refuse it (the same rule on every add-camera form).
  late final _password = TextEditingController(
    text: _cubit.presetInput == null ? '' : _cubit.passwordToRefill,
  );

  /// Tapo's TP-Link password (ADR 0059), never kept between visits.
  final _cloud = TextEditingController();
  late final _channel = TextEditingController(
    text: _preset.channels == null
        ? ''
        : '${_cubit.presetInput?.channel ?? _preset.channels!.first}',
  );
  late final _name = TextEditingController(
    text: _cubit.presetInput?.name ?? '',
  );
  final _code = TextEditingController();
  var _hidden = true;
  var _cloudHidden = true;

  /// "Uses the maker's servers to connect": off until the owner turns it on.
  late bool _makerCloud = _cubit.presetInput?.makerCloud ?? false;

  /// A pasted link's login went to the login's fields.
  var _moved = false;

  @override
  void initState() {
    super.initState();
    _link.addListener(_takeLogin);
  }

  @override
  void didUpdateWidget(covariant PresetForm old) {
    super.didUpdateWidget(old);
    // The camera refused the login: the password goes; any other failure
    // keeps it (one rule on every add-camera form).
    final code = widget.state.failure?.code;
    if (code == AddCameraCubit.authFailed && old.state.failure?.code != code) {
      _password.clear();
    }
  }

  /// A login inside the pasted link goes to the login's fields: the link
  /// shown and sent never holds a password.
  void _takeLogin() {
    final split = splitLink(_link.text);
    if (!split.hadLogin) return;
    _link.value = TextEditingValue(
      text: split.url,
      selection: TextSelection.collapsed(offset: split.url.length),
    );
    if (split.username != null) _user.text = split.username!;
    if (split.password != null) _password.text = split.password!;
    setState(() => _moved = true);
  }

  @override
  void dispose() {
    for (final c in [
      _address,
      _link,
      _user,
      _password,
      _cloud,
      _channel,
      _name,
      _code,
    ]) {
      c.dispose();
    }
    super.dispose();
  }

  /// What a missing or refused API key (or a server's token) says.
  static String? _keyError(AppLocalizations l, CatalogPreset p, String? code) {
    if (!p.apiKey) return null;
    return switch (code) {
      'no_key' => p.token ? l.bridgesTokenMissing : l.brandPresetsApiKeyMissing,
      'camera_auth_failed' =>
        p.token ? l.bridgesTokenRefused : l.brandPresetsApiKeyRefused,
      _ => null,
    };
  }

  /// Drivers whose address is a server's that holds cameras (ADR 0074;
  /// Flussonic, ADR 0092; Milestone XProtect, ADR 0098).
  static const _servers = {
    'homeassistant',
    'synology',
    'frigate',
    'blueiris',
    'flussonic',
    'xprotect',
  };

  /// The address field's label: a server's, a console's or a camera's.
  static String _addressLabel(AppLocalizations l, CatalogPreset p) =>
      p.token || _servers.contains(p.driver)
      ? l.bridgesServer
      : p.apiKey
      ? l.brandPresetsConsole
      : l.brandPresetsAddress;

  /// The user field's label: whose login it is (ADR 0074 to 0080).
  static String _userLabel(AppLocalizations l, CatalogPreset p) =>
      switch (p.driver) {
        'xprotect' => l.xprotectUser,
        final d? when _servers.contains(d) => l.bridgesServerUser,
        'kasa' => l.bridgesTpLinkEmail,
        'doorbird' => l.bridgesDoorbirdUser,
        _ => l.camerasUsername,
      };

  /// What a missing or refused TP-Link password says (ADR 0059). With a
  /// Camera Account beside it, a refusal could be either: it shows under
  /// the camera's password, as other failures do.
  static String? _cloudError(
    AppLocalizations l,
    CatalogPreset p,
    String? code,
  ) => switch ((p.cloudPassword, code)) {
    (_, 'no_cloud_password') => l.brandPresetsCloudPasswordMissing,
    (CloudPassword.only, 'camera_auth_failed') =>
      l.brandPresetsCloudPasswordRefused,
    _ => null,
  };

  /// What a maker-cloud failure says (ADR 0060), under the password.
  static String? _makerError(AppLocalizations l, String maker, String? code) =>
      switch (code) {
        'no_account' => l.makerCloudNoAccount,
        'maker_cloud_down' => l.makerCloudDown(maker),
        'maker_captcha' => l.makerCloudCaptcha(maker),
        'not_in_account' => l.makerCloudNotInAccount,
        'camera_auth_failed' => l.makerCloudRefused(maker),
        _ => null,
      };

  void _submit() => unawaited(
    _cubit.submitPreset(
      address: _address.text,
      link: _link.text,
      channel: int.tryParse(_channel.text.trim()),
      username: _user.text,
      password: _password.text,
      name: _name.text,
      cloudPassword: _cloud.text,
      makerCloud: _makerCloud,
      country: WidgetsBinding.instance.platformDispatcher.locale.countryCode,
    ),
  );

  /// The maker sent a code: just that field, and Add.
  Widget _codeStep(BuildContext context, String maker, MakerCodeNeeded sent) {
    final t = context.cs;
    final l = context.l10n;
    final code = widget.state.failure?.code;
    return ListView(
      padding: _pad(context),
      children: [
        Text(l.makerCloudCodeTitle, style: t.text.title),
        const SizedBox(height: CsSpace.s4),
        Text(l.makerCloudCodeSent(maker, sent.sentTo), style: t.text.caption),
        const SizedBox(height: CsSpace.s20),
        TextField(
          key: const Key('add.makerCode'),
          controller: _code,
          keyboardType: TextInputType.number,
          autocorrect: false,
          enableSuggestions: false,
          decoration: InputDecoration(
            labelText: l.makerCloudCode,
            errorText: _cubit.makerCodeRefused ? l.makerCloudCodeWrong : null,
          ),
          onSubmitted: (_) => unawaited(_cubit.submitMakerCode(_code.text)),
        ),
        if (code == 'no_code') ...[
          const SizedBox(height: CsSpace.s8),
          Text(
            l.makerCloudCodeEmpty,
            style: t.text.caption.copyWith(color: t.colors.danger),
          ),
        ],
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('add.makerCodeSubmit'),
          label: l.camerasAdd,
          onPressed: () => unawaited(_cubit.submitMakerCode(_code.text)),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final s = widget.state;
    final p = _preset;
    final f = s.failure;
    final code = f?.code;
    final range = p.channels;
    final lockout = p.lockout;
    final maker = p.makerCloud;
    final sent = f?.detail;
    if (maker != null && sent is MakerCodeNeeded) {
      return _codeStep(context, maker, sent);
    }
    // Failures of one field show under it; the rest under the password, as
    // on the other login steps.
    final fieldError =
        const {'bad_url', 'bad_address', 'bad_channel'}.contains(code) ||
        _cloudError(l, p, code) != null;
    // Battery cameras and hubs have no login but the TP-Link password.
    final cloudOnly = p.cloudPassword == CloudPassword.only;
    return ListView(
      padding: _pad(context),
      children: [
        Text(s.brandLabel ?? s.catalogBrand?.name ?? '', style: t.text.title),
        const SizedBox(height: CsSpace.s4),
        Text(joinDot([p.line, ?p.platform]), style: t.text.caption),
        if (p.setup.isNotEmpty) ...[
          const SizedBox(height: CsSpace.s16),
          CsCard(
            key: const Key('add.presetSetup'),
            flat: true,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Row(
                  children: [
                    Icon(CsIconsFill.info, size: 18, color: t.colors.primary),
                    const SizedBox(width: CsSpace.s8),
                    Expanded(
                      child: Text(l.brandPresetsFirst, style: t.text.label),
                    ),
                  ],
                ),
                for (final line in p.setup) ...[
                  const SizedBox(height: CsSpace.s6),
                  Text(line, style: t.text.body),
                ],
              ],
            ),
          ),
        ],
        const SizedBox(height: CsSpace.s20),
        if (p.link)
          TextField(
            key: const Key('add.presetLink'),
            controller: _link,
            keyboardType: TextInputType.url,
            autocorrect: false,
            decoration: InputDecoration(
              labelText: l.brandPresetsLink,
              hintText: p.linkHint,
              errorText: code == 'bad_url' ? l.camerasRtspInvalid : null,
              helperText: _moved ? l.brandPresetsLoginMoved : null,
              helperMaxLines: 2,
            ),
          )
        else
          TextField(
            key: const Key('add.presetAddress'),
            controller: _address,
            keyboardType: TextInputType.url,
            autocorrect: false,
            decoration: InputDecoration(
              labelText: _addressLabel(l, p),
              hintText: l.camerasAddressHint,
              errorText: code == 'bad_address'
                  ? l.brandPresetsAddressInvalid
                  : null,
            ),
          ),
        if (range != null) ...[
          const SizedBox(height: CsSpace.s12),
          TextField(
            key: const Key('add.presetChannel'),
            controller: _channel,
            keyboardType: TextInputType.number,
            decoration: InputDecoration(
              labelText: l.brandPresetsChannel,
              helperText: l.brandPresetsChannelHelper(range.first, range.max),
              helperMaxLines: 2,
              errorText: code == 'bad_channel'
                  ? l.brandPresetsChannelInvalid
                  : null,
            ),
          ),
        ],
        SizedBox(height: range == null ? CsSpace.s12 : CsSpace.s20),
        // A camera without a login (a GoPro, a Creality printer; ADR 0091,
        // 0093): its address is all.
        if (p.noLogin)
          Text(
            l.moreSourcesNoLogin,
            key: const Key('add.presetNoLogin'),
            style: t.text.caption.copyWith(color: t.colors.inkMuted),
          ),
        if (p.noLogin && f != null && !fieldError) ...[
          const SizedBox(height: CsSpace.s8),
          Text(
            failureText(l, f),
            key: const Key('add.presetError'),
            style: t.text.caption.copyWith(color: t.colors.danger),
          ),
        ],
        // A console's API key is the whole login (UniFi Protect, ADR 0056).
        if (!p.apiKey && !cloudOnly && !p.noLogin) ...[
          TextField(
            key: const Key('add.presetUser'),
            controller: _user,
            autocorrect: false,
            keyboardType: maker == null && p.driver != 'kasa'
                ? TextInputType.text
                : TextInputType.emailAddress,
            decoration: InputDecoration(
              labelText: maker == null
                  ? _userLabel(l, p)
                  : l.makerCloudEmail(maker),
              // XProtect takes a basic user or a Windows user (ADR 0098).
              helperText: p.driver == 'xprotect' ? l.xprotectUserHelper : null,
              helperMaxLines: 2,
            ),
          ),
          const SizedBox(height: CsSpace.s12),
        ],
        if (!cloudOnly && !p.noLogin)
          TextField(
            key: const Key('add.presetPassword'),
            controller: _password,
            obscureText: _hidden,
            autocorrect: false,
            enableSuggestions: false,
            decoration: InputDecoration(
              labelText: p.token
                  ? l.bridgesToken
                  : p.apiKey
                  ? l.brandPresetsApiKey
                  : maker != null
                  ? l.makerCloudPassword
                  : p.driver == 'kasa'
                  ? l.brandPresetsCloudPassword
                  : l.camerasPassword,
              helperMaxLines: 2,
              helperText: lockout == null
                  ? (!phoneOnlyActive()
                        ? l.camerasPasswordHelper
                        : onThisComputer()
                        ? l.desktopCamerasPasswordHelper
                        : l.camerasPasswordHelperPhone)
                  : l.brandPresetsLockout(lockout.tries, lockout.minutes),
              errorText: f == null || fieldError || code == 'maker_cloud_off'
                  ? null
                  : _keyError(l, p, code) ??
                        (maker == null ? null : _makerError(l, maker, code)) ??
                        failureText(l, f),
              suffixIcon: IconButton(
                tooltip: _hidden
                    ? l.camerasShowPassword
                    : l.camerasHidePassword,
                icon: Icon(_hidden ? CsIcons.eye : CsIcons.eyeSlash),
                onPressed: () => setState(() => _hidden = !_hidden),
              ),
            ),
            onSubmitted: (_) => _submit(),
          ),
        // Tapo (ADR 0059): the TP-Link password, which the camera checks.
        if (p.cloudPassword != null) ...[
          if (!cloudOnly) const SizedBox(height: CsSpace.s12),
          TextField(
            key: const Key('add.presetCloudPassword'),
            controller: _cloud,
            obscureText: _cloudHidden,
            autocorrect: false,
            enableSuggestions: false,
            decoration: InputDecoration(
              labelText: l.brandPresetsCloudPassword,
              helperText: l.brandPresetsCloudPasswordHelper,
              helperMaxLines: 2,
              errorMaxLines: 2,
              errorText:
                  _cloudError(l, p, code) ??
                  (cloudOnly && f != null && !fieldError
                      ? failureText(l, f)
                      : null),
              suffixIcon: IconButton(
                tooltip: _cloudHidden
                    ? l.camerasShowPassword
                    : l.camerasHidePassword,
                icon: Icon(_cloudHidden ? CsIcons.eye : CsIcons.eyeSlash),
                onPressed: () => setState(() => _cloudHidden = !_cloudHidden),
              ),
            ),
            onSubmitted: (_) => _submit(),
          ),
        ],
        // ADR 0060: the opt-in, off by default, in the maker's name.
        if (maker != null) ...[
          const SizedBox(height: CsSpace.s12),
          CsSwitchRow(
            key: const Key('add.makerCloud'),
            title: l.makerCloudSwitch(maker),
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
        const SizedBox(height: CsSpace.s20),
        TextField(
          key: const Key('add.presetName'),
          controller: _name,
          decoration: InputDecoration(labelText: l.camerasNameOptional),
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('add.presetSubmit'),
          label: l.camerasAdd,
          onPressed: _submit,
        ),
      ],
    );
  }
}
