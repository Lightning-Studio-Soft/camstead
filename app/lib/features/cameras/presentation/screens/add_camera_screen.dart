import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubits.dart';
import 'package:camstead/features/admin/presentation/cubit/time_p2p_cubits.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_widgets.dart';
import 'package:camstead/features/cameras/domain/camera_wifi_setup.dart';
import 'package:camstead/features/cameras/domain/stream_link.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/new_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_ready.dart';
import 'package:camstead/features/cameras/presentation/widgets/brand_steps.dart';
import 'package:camstead/features/cameras/presentation/widgets/cloud_sign_in.dart';
import 'package:camstead/features/cameras/presentation/widgets/homekit_setup.dart';
import 'package:camstead/features/cameras/presentation/widgets/matter_apple.dart';
import 'package:camstead/features/cameras/presentation/widgets/matter_code.dart';
import 'package:camstead/features/cameras/presentation/widgets/oauth_sign_in.dart';
import 'package:camstead/features/cameras/presentation/widgets/room_chips.dart';
import 'package:camstead/features/cameras/presentation/widgets/tuya_sign_in.dart';
import 'package:camstead/features/cameras/presentation/widgets/verkada_sign_in.dart';
import 'package:camstead/features/detection/detection_paths.dart';
import 'package:camstead/features/homes/presentation/widgets/claim_sheet.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// A camera picked from a scan elsewhere (the empty Cameras home): Add
/// camera opens at its next step, with the rest of what was found behind it.
class AddCameraPick {
  const AddCameraPick({required this.found, required this.device});
  final List<DiscoveredDevice> found;
  final DiscoveredDevice device;
}

class AddCameraScreen extends StatelessWidget {
  const AddCameraScreen({super.key, this.firstRun = false, this.pick});

  /// Opened right after "Phone only" set this phone up ([AddCameraView]).
  final bool firstRun;

  /// Opens at this camera's next step instead of scanning.
  final AddCameraPick? pick;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<AddCameraCubit>(param1: hub);
        if (pick case final p?) {
          cubit.showFound(p.found);
          unawaited(() async {
            await cubit.pick(p.device);
            await cubit.tryFactoryLogin();
          }());
        } else {
          unawaited(cubit.discover());
        }
        return cubit;
      },
      child: AddCameraView(firstRun: firstRun),
    ),
  );
}

/// Owner adds a camera: network scan → pick → password → adding → done.
/// An NVR or Home Hub adds a step: choose its cameras. Steps slide like
/// pages (shared axis).
class AddCameraView extends StatelessWidget {
  const AddCameraView({super.key, this.firstRun = false});

  /// Right after "Phone only": back before a camera is added undoes that
  /// setup and returns to Welcome, so "Pair hub" is still a choice.
  final bool firstRun;

  /// Nothing was added yet, so nothing is lost: the hub this phone just
  /// set up goes, with its pairing, and Welcome shows again.
  static Future<void> backToWelcome(BuildContext context) async {
    final sessions = GetIt.I<HubSessions>();
    final phone = GetIt.I<PhoneHub>();
    final id = sessions.activeHub?.id;
    if (id != null && id == phone.hubId) {
      await sessions.forget(id);
      await phone.erase();
    }
    if (context.mounted) context.go(AppRoutes.welcome);
  }

  static bool _nothingAdded(AddCameraState s) =>
      s.step != AddStep.done && s.camera == null && s.added.isEmpty;

  /// Steps that Back leaves for the one before, inside this flow.
  static bool _inner(AddStep step) => const {
    AddStep.credentials,
    AddStep.rtsp,
    AddStep.channels,
    AddStep.brands,
    AddStep.lines,
    AddStep.preset,
    AddStep.signIn,
    AddStep.code,
    AddStep.setupCode,
    AddStep.homekitCode,
    AddStep.oauth,
    AddStep.consent,
  }.contains(step);

  /// The camera belongs to another home: ask to join, or take it over
  /// after a reset (contracts/homes.md §3).
  Future<void> _claimed(BuildContext context, ClaimDetail claim) async {
    final cubit = context.read<AddCameraCubit>();
    final choice = await showClaimSheet(context, claim);
    if (choice != null) await cubit.takeOver(password: choice.password);
  }

  /// Steps reached from the brand list (a brand's lines, its form, its
  /// sign-in, a pasted link): on a wide window they open beside the list
  /// (ADR 0108).
  @visibleForTesting
  static bool fromBrands(AddCameraState s) => switch (s.step) {
    AddStep.lines || AddStep.rtsp => true,
    AddStep.preset ||
    AddStep.signIn ||
    AddStep.code ||
    AddStep.setupCode ||
    AddStep.homekitCode ||
    AddStep.oauth ||
    AddStep.consent ||
    AddStep.channels => s.preset != null,
    _ => false,
  };

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocConsumer<AddCameraCubit, AddCameraState>(
      listenWhen: (a, b) => a.claimId != b.claimId && b.claim != null,
      listener: (context, s) => unawaited(_claimed(context, s.claim!)),
      builder: (context, s) {
        // Brands on the left, the brand's steps on the right.
        final panes =
            CsListDetail.twoPanes(context) &&
            (s.step == AddStep.brands || fromBrands(s));
        return PopScope(
          canPop: !_inner(s.step) && !(firstRun && _nothingAdded(s)),
          onPopInvokedWithResult: (didPop, _) {
            if (didPop) return;
            if (_inner(s.step)) {
              context.read<AddCameraCubit>().back();
            } else {
              unawaited(backToWelcome(context));
            }
          },
          child: Scaffold(
            appBar: CsAppBar(title: Text(l.camerasAddTitle)),
            body: SafeArea(
              left: false,
              right: false,
              child: _switcher(
                context,
                key: panes ? 'brandPanes' : s.step,
                child: panes ? _brandPanes(context, s) : _step(context, s),
              ),
            ),
          ),
        );
      },
    );
  }

  /// Fades and slides one step in for the next.
  Widget _switcher(
    BuildContext context, {
    required Object key,
    required Widget child,
  }) => AnimatedSwitcher(
    duration: CsMotion.of(context, CsMotion.slow),
    switchInCurve: CsMotion.slowCurve,
    transitionBuilder: (child, a) => FadeTransition(
      opacity: a,
      child: SlideTransition(
        position: Tween<Offset>(
          begin: const Offset(0.08, 0),
          end: Offset.zero,
        ).animate(a),
        child: child,
      ),
    ),
    child: KeyedSubtree(key: ValueKey(key), child: child),
  );

  /// The brand list and, beside it, the step a brand opened.
  Widget _brandPanes(BuildContext context, AddCameraState s) {
    final l = context.l10n;
    final open = s.step != AddStep.brands;
    return CsListDetail(
      list: BrandList(
        state: s,
        selected: open && s.step != AddStep.rtsp ? s.brandLabel : null,
      ),
      detail: open
          ? KeyedSubtree(
              key: const ValueKey('add.brandStep'),
              child: _switcher(context, key: s.step, child: _step(context, s)),
            )
          : null,
      empty: CsEmptyState(
        key: const Key('add.pickBrand'),
        icon: CsIconsFill.videoCamera,
        title: l.panesBrandTitle,
        helper: l.panesBrandHelper,
      ),
      onClose: ([_]) => context.read<AddCameraCubit>().back(),
    );
  }

  Widget _step(BuildContext context, AddCameraState s) {
    final l = context.l10n;
    return switch (s.step) {
      AddStep.discovering => _Searching(title: l.camerasSearching),
      AddStep.choose => _Choose(state: s),
      AddStep.credentials => _Credentials(state: s),
      AddStep.channels => ChannelPicker(state: s),
      AddStep.brands => BrandList(state: s),
      AddStep.lines => LinePicker(state: s),
      AddStep.preset => PresetForm(
        // A new form for each line (its fields start afresh).
        key: ValueKey('preset.${s.preset?.id}'),
        state: s,
      ),
      // Tuya's cloud project keys (ADR 0067).
      AddStep.signIn when cloudMakerProjectKeys(s.cloudMaker) => TuyaSignInForm(
        state: s,
      ),
      // A Verkada organization's API key (ADR 0073).
      AddStep.signIn when cloudMakerApiKey(s.cloudMaker) => VerkadaSignInForm(
        state: s,
      ),
      // A maker's cloud account (Ring, ADR 0061).
      AddStep.signIn => CloudSignInForm(state: s),
      AddStep.code => CloudCodeStep(state: s),
      // A Matter camera: Apple's sheet on iOS (ADR 0102), its setup code
      // elsewhere (ADR 0063).
      AddStep.setupCode when context.read<AddCameraCubit>().pairsWithApple =>
        MatterAppleStep(state: s),
      AddStep.setupCode => MatterCodeForm(state: s),
      // A HomeKit camera's setup code (ADR 0062).
      AddStep.homekitCode => HomekitCodeStep(state: s),
      // Google Nest's own project and consent (ADR 0064).
      AddStep.oauth => OAuthSignInForm(state: s),
      AddStep.consent => ConsentStep(state: s),
      AddStep.rtsp => _RtspForm(state: s),
      AddStep.adding => _Searching(
        title: s.device != null && s.selected.isNotEmpty
            ? l.camerasAddingMany(s.selected.length)
            : (s.preset?.signIn ?? false) ||
                  (s.preset?.oauth ?? false) ||
                  (s.preset?.consent ?? false)
            ? l.cloudVideoSigningIn(cloudMakerName(s.cloudMaker))
            // A Matter camera's (a HomeKit one's address is known: it says
            // it as any other).
            : (s.preset?.setupCode ?? false) && s.preset?.driver != 'homekit'
            ? l.matterAdding
            : l.camerasAdding(s.host ?? ''),
        helper: l.camerasAddingHelper,
      ),
      AddStep.done => _Done(state: s),
    };
  }
}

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

/// A radar sweep while the hub scans or adds.
class _Searching extends StatefulWidget {
  const _Searching({required this.title, this.helper});
  final String title;
  final String? helper;

  @override
  State<_Searching> createState() => _SearchingState();
}

class _SearchingState extends State<_Searching>
    with SingleTickerProviderStateMixin {
  late final AnimationController _c = AnimationController(
    vsync: this,
    duration: const Duration(milliseconds: 1800),
  );

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (!CsMotion.reduce(context) && !_c.isAnimating) _c.repeat();
  }

  @override
  void dispose() {
    _c.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Center(
      child: Padding(
        padding: _pad(context),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            SizedBox.square(
              dimension: 180,
              child: AnimatedBuilder(
                animation: _c,
                builder: (context, child) => CustomPaint(
                  painter: _RadarPainter(t: _c.value, color: t.colors.primary),
                  child: child,
                ),
                child: Center(
                  child: Container(
                    width: 64,
                    height: 64,
                    decoration: BoxDecoration(
                      color: t.colors.primary,
                      shape: BoxShape.circle,
                    ),
                    child: Icon(
                      CsIconsFill.videoCamera,
                      color: t.colors.onPrimary,
                      size: 30,
                    ),
                  ),
                ),
              ),
            ),
            const SizedBox(height: CsSpace.s24),
            Text(
              widget.title,
              style: t.text.headline,
              textAlign: TextAlign.center,
            ),
            if (widget.helper != null) ...[
              const SizedBox(height: CsSpace.s4),
              Text(
                widget.helper!,
                style: t.text.caption,
                textAlign: TextAlign.center,
              ),
            ],
          ],
        ),
      ),
    );
  }
}

class _RadarPainter extends CustomPainter {
  _RadarPainter({required this.t, required this.color});
  final double t;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final c = size.center(Offset.zero);
    final maxR = size.shortestSide / 2;
    for (var i = 0; i < 3; i++) {
      final k = (t + i / 3) % 1;
      canvas.drawCircle(
        c,
        maxR * (0.35 + 0.65 * k),
        Paint()
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2
          ..color = color.withValues(alpha: 0.5 * (1 - k)),
      );
    }
  }

  @override
  bool shouldRepaint(_RadarPainter old) => old.t != t || old.color != color;
}

class _Choose extends StatefulWidget {
  const _Choose({required this.state});
  final AddCameraState state;

  @override
  State<_Choose> createState() => _ChooseState();
}

class _ChooseState extends State<_Choose> {
  final _address = TextEditingController();
  var _invalid = false;

  @override
  void dispose() {
    _address.dispose();
    super.dispose();
  }

  void _useAddress() {
    final cubit = context.read<AddCameraCubit>();
    final ok = cubit.manual(_address.text);
    setState(() => _invalid = !ok);
    // A reset camera is added without asking for a password.
    if (ok) unawaited(cubit.tryFactoryLogin());
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<AddCameraCubit>();
    final s = widget.state;
    return ListView(
      padding: _pad(context),
      children: [
        CsSectionHeader(
          title: l.camerasFound,
          actionLabel: l.camerasScanAgain,
          onAction: () => unawaited(cubit.discover()),
        ),
        if (s.failure != null)
          Text(
            failureText(l, s.failure),
            style: t.text.body.copyWith(color: t.colors.danger),
          )
        else if (s.devices.isEmpty)
          Text(
            l.camerasNoneFound,
            style: t.text.body.copyWith(color: t.colors.inkMuted),
          )
        else
          CsGroup(
            children: [
              for (final (i, d) in s.devices.indexed)
                CsEntrance(
                  index: i,
                  child: CsRow(
                    key: Key('add.device.${d.host}'),
                    icon: CsIconsFill.videoCamera,
                    title: d.name ?? d.model ?? d.brandName ?? l.camerasUnknown,
                    // The brand its fingerprints say (ADR 0052), unless the
                    // title already names it.
                    subtitle: joinDot([
                      // A HomeKit camera (ADR 0062), and whether it's
                      // still in Apple Home.
                      if (d.homekit) l.homekitBrand,
                      if (d.homekit && (d.paired ?? false))
                        l.homekitInAppleHome,
                      if (d.brandName != null &&
                          !(d.name ?? d.model ?? d.brandName!)
                              .toLowerCase()
                              .contains(d.brandName!.toLowerCase()))
                        d.brandName!,
                      // The address only when nothing else says what it
                      // is; "Other camera" asks for it by hand.
                      if (d.name == null &&
                          d.model == null &&
                          d.brandName == null)
                        d.host,
                    ]),
                    trailing: d.added
                        ? Text(l.camerasAlreadyAdded, style: t.text.caption)
                        : null,
                    onTap: d.added
                        ? null
                        : () => unawaited(() async {
                            await cubit.pick(d);
                            await cubit.tryFactoryLogin();
                          }()),
                  ),
                ),
            ],
          ),
        const SizedBox(height: CsSpace.s24),
        if (GetIt.I.isRegistered<CameraWifiSetup>() &&
            GetIt.I<CameraWifiSetup>().available) ...[
          Center(
            child: CsButton.ghost(
              key: const Key('add.newCamera'),
              label: l.camerasNewCamera,
              icon: CsIcons.qrCode,
              onPressed: () async {
                final r = await context.push<NewCameraResult>(
                  AppRoutes.newCamera,
                );
                switch (r) {
                  case NewCameraAdded(:final camera):
                    cubit.showAdded(camera);
                  case NewCameraFound(:final host):
                    if (cubit.manual(host)) {
                      unawaited(cubit.tryFactoryLogin());
                    }
                  case null:
                    unawaited(cubit.discover());
                }
              },
            ),
          ),
          Text(
            l.camerasNewCameraHelper,
            textAlign: TextAlign.center,
            style: t.text.caption,
          ),
          const SizedBox(height: CsSpace.s16),
        ],
        Center(
          child: CsButton.ghost(
            key: const Key('add.other'),
            label: l.camerasOther,
            icon: CsIcons.plugs,
            onPressed: () => unawaited(cubit.other()),
          ),
        ),
        Text(
          l.brandPresetsOtherHelper,
          textAlign: TextAlign.center,
          style: t.text.caption,
        ),
        CsSectionHeader(title: l.camerasManual),
        TextField(
          key: const Key('add.address'),
          controller: _address,
          keyboardType: TextInputType.url,
          autocorrect: false,
          decoration: InputDecoration(
            hintText: l.camerasAddressHint,
            errorText: _invalid ? l.camerasAddressInvalid : null,
          ),
          onSubmitted: (_) => _useAddress(),
        ),
        const SizedBox(height: CsSpace.s12),
        CsButton.secondary(
          key: const Key('add.useAddress'),
          label: l.camerasContinue,
          onPressed: _useAddress,
        ),
      ],
    );
  }
}

class _Credentials extends StatefulWidget {
  const _Credentials({required this.state});
  final AddCameraState state;

  @override
  State<_Credentials> createState() => _CredentialsState();
}

class _CredentialsState extends State<_Credentials> {
  // A Tapo's login is its Camera Account, never admin: no guess there.
  late final _user = TextEditingController(
    text: widget.state.cameraAccount ? '' : 'admin',
  );
  final _password = TextEditingController();
  late final _name = TextEditingController(
    text: widget.state.suggestedName ?? '',
  );
  var _hidden = true;

  @override
  void initState() {
    super.initState();
    // Back from a failed try (offline, a wrong password): what was typed
    // stays, so a typo is one fix, not the whole form again; the password
    // only when the camera didn't refuse it.
    final cubit = context.read<AddCameraCubit>();
    final last = cubit.lastTriedFor(widget.state.host);
    if (last != null) {
      _user.text = last.username;
      _password.text = cubit.passwordToRefill;
      if (last.name case final name?) _name.text = name;
    }
  }

  @override
  void didUpdateWidget(covariant _Credentials old) {
    super.didUpdateWidget(old);
    // The camera refused the login: the password goes; any other failure
    // keeps it (one rule on every add-camera form).
    final code = widget.state.failure?.code;
    if (code == AddCameraCubit.authFailed && old.state.failure?.code != code) {
      _password.clear();
    }
  }

  @override
  void dispose() {
    _user.dispose();
    _password.dispose();
    _name.dispose();
    super.dispose();
  }

  /// The Tapo guide: the brand's "Get it ready" lines (the hub's catalog).
  Future<void> _guide() async {
    final name = await context.read<AddCameraCubit>().foundBrand();
    if (name == null || !mounted) return;
    await askReady(context, name);
  }

  void _submit() {
    // A Camera Account has a user name of its own (admin never works).
    if (widget.state.cameraAccount && _user.text.trim().isEmpty) return;
    _submitNow();
  }

  void _submitNow() => unawaited(
    context.read<AddCameraCubit>().submit(
      username: _user.text,
      password: _password.text,
      name: _name.text,
    ),
  );

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final s = widget.state;
    return ListView(
      padding: _pad(context),
      children: [
        Text(l.camerasPasswordTitle, style: t.text.title),
        const SizedBox(height: CsSpace.s4),
        Row(
          children: [
            Icon(CsIconsFill.lockKey, size: 16, color: t.colors.success),
            const SizedBox(width: CsSpace.s6),
            Expanded(
              child: Text(
                !phoneOnlyActive()
                    ? l.camerasPasswordHelper
                    : onThisComputer()
                    ? l.desktopCamerasPasswordHelper
                    : l.camerasPasswordHelperPhone,
                style: t.text.caption,
              ),
            ),
          ],
        ),
        const SizedBox(height: CsSpace.s4),
        // An ONVIF camera's brand, from its fingerprints (ADR 0052).
        Text(joinDot([?s.brandLabel, ?s.host]), style: t.text.caption),
        // A Tapo: the Camera Account from its app, and how to make one.
        // Side by side; Show how goes under the words at large text.
        if (s.cameraAccount)
          Wrap(
            key: const Key('add.cameraAccount'),
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: CsSpace.s8,
            children: [
              Text(
                l.camerasTapoAccountHint,
                style: t.text.caption.copyWith(color: t.colors.ink),
              ),
              CsButton.ghost(
                key: const Key('add.cameraAccountGuide'),
                label: l.camerasTapoGuide,
                onPressed: () => unawaited(_guide()),
              ),
            ],
          ),
        const SizedBox(height: CsSpace.s20),
        TextField(
          key: const Key('add.username'),
          controller: _user,
          autocorrect: false,
          autofocus: s.cameraAccount,
          decoration: InputDecoration(labelText: l.camerasUsername),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.password'),
          controller: _password,
          obscureText: _hidden,
          autocorrect: false,
          enableSuggestions: false,
          autofocus: !s.cameraAccount,
          decoration: InputDecoration(
            labelText: l.camerasPassword,
            // A reset Reolink's admin has no password (the factory login).
            hintText: s.brand == null || s.brand == 'reolink'
                ? l.camerasPasswordResetHint
                : null,
            errorText: s.failure == null ? null : failureText(l, s.failure),
            suffixIcon: IconButton(
              tooltip: _hidden ? l.camerasShowPassword : l.camerasHidePassword,
              icon: Icon(_hidden ? CsIcons.eye : CsIcons.eyeSlash),
              onPressed: () => setState(() => _hidden = !_hidden),
            ),
          ),
          onSubmitted: (_) => _submit(),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.name'),
          controller: _name,
          decoration: InputDecoration(labelText: l.camerasNameOptional),
        ),
        // A room names it in one tap (2026-12-04).
        const SizedBox(height: CsSpace.s12),
        RoomChips(controller: _name),
        const SizedBox(height: CsSpace.s24),
        ListenableBuilder(
          listenable: _user,
          builder: (context, _) => CsButton(
            key: const Key('add.submit'),
            label: l.camerasAdd,
            onPressed: s.cameraAccount && _user.text.trim().isEmpty
                ? null
                : _submitNow,
          ),
        ),
      ],
    );
  }
}

/// An NVR's or Home Hub's cameras: choose which to add (all that can be,
/// to start with). Empty channels aren't listed; offline and added ones
/// can't be chosen.
class ChannelPicker extends StatelessWidget {
  const ChannelPicker({required this.state, super.key});
  final AddCameraState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<AddCameraCubit>();
    final s = state;
    final device = s.device!;
    final shown = device.channels
        .where((c) => c.online || c.added || c.model != null)
        .toList();
    final addable = s.addable;
    final allChosen =
        addable.isNotEmpty &&
        s.selected.containsAll(addable.map((c) => c.channel));
    return ListView(
      padding: _pad(context),
      children: [
        Text(l.camerasChooseTitle, style: t.text.title),
        const SizedBox(height: CsSpace.s4),
        Text(l.camerasChooseHelper, style: t.text.caption),
        // A recorder's model and address; a cloud account has neither.
        if (joinDot([?device.model, ?s.host]) case final where
            when where.isNotEmpty) ...[
          const SizedBox(height: CsSpace.s4),
          Text(where, style: t.text.caption),
        ],
        CsSectionHeader(
          title: device.name,
          actionLabel: allChosen ? l.camerasChooseNone : l.camerasChooseAll,
          onAction: addable.isEmpty ? null : cubit.toggleAll,
          actionKey: const Key('add.channelsAll'),
        ),
        if (shown.isEmpty)
          Text(
            l.camerasChooseEmpty,
            style: t.text.body.copyWith(color: t.colors.inkMuted),
          )
        else
          CsGroup(
            children: [
              for (final (i, c) in shown.indexed)
                CsEntrance(
                  index: i,
                  child: _ChannelRow(
                    channel: c,
                    selected: s.selected.contains(c.channel),
                    onTap: c.addable ? () => cubit.toggle(c.channel) : null,
                  ),
                ),
            ],
          ),
        if (s.failure != null) ...[
          const SizedBox(height: CsSpace.s12),
          Text(
            failureText(l, s.failure),
            style: t.text.body.copyWith(color: t.colors.danger),
          ),
        ],
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('add.channelsSubmit'),
          label: l.camerasAddSelected(s.selected.length),
          onPressed: s.selected.isEmpty
              ? null
              : () => unawaited(cubit.addChannels()),
        ),
      ],
    );
  }
}

class _ChannelRow extends StatelessWidget {
  const _ChannelRow({
    required this.channel,
    required this.selected,
    required this.onTap,
  });
  final DeviceChannel channel;
  final bool selected;
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final c = channel;
    final details = [
      ?c.model,
      if (!c.online) l.camerasOffline,
      if (c.capabilities.battery) l.camerasChannelBattery,
      if (c.capabilities.canMove) l.camerasChannelPtz,
    ];
    return MergeSemantics(
      child: Semantics(
        checked: c.addable ? selected : null,
        // Offline: shown, but out of reach (as a disabled CsButton).
        child: Opacity(
          opacity: c.online ? 1 : 0.55,
          child: CsRow(
            key: Key('add.channel.${c.channel}'),
            icon: CsIconsFill.videoCamera,
            title: c.name,
            subtitle: joinDot(details).isEmpty ? null : joinDot(details),
            onTap: onTap,
            trailing: c.added
                ? Text(l.camerasAlreadyAdded, style: t.text.caption)
                : c.online
                ? _Check(on: selected)
                : const SizedBox.shrink(),
          ),
        ),
      ),
    );
  }
}

/// A round check that fills in when chosen.
class _Check extends StatelessWidget {
  const _Check({required this.on});
  final bool on;

  @override
  Widget build(BuildContext context) {
    final c = context.cs.colors;
    final duration = CsMotion.of(context, CsMotion.fast);
    final curve = CsMotion.curveOf(context, CsMotion.fastCurve);
    return AnimatedContainer(
      duration: duration,
      curve: curve,
      width: 26,
      height: 26,
      decoration: BoxDecoration(
        shape: BoxShape.circle,
        color: on ? c.primary : Colors.transparent,
        border: Border.all(color: on ? c.primary : c.line, width: 2),
      ),
      child: AnimatedScale(
        scale: on ? 1 : 0,
        duration: duration,
        curve: curve,
        child: Icon(CsIconsBold.check, size: 14, color: c.onPrimary),
      ),
    );
  }
}

class _Done extends StatelessWidget {
  const _Done({required this.state});
  final AddCameraState state;

  /// The cameras just added: each one's first picture says "… is live".
  void _markNew(BuildContext context) {
    if (!GetIt.I.isRegistered<LocalPrefs>()) return;
    final prefs = GetIt.I<LocalPrefs>();
    final hub = context.read<AddCameraCubit>().hub.hubId;
    for (final c in {...state.added, ?state.camera}) {
      unawaited(prefs.setBool(LocalPrefs.liveNew(hub, c.id), value: true));
    }
  }

  /// The owner, and a camera with settings or video to tune.
  bool _canTune(BuildContext context) {
    final camera = state.camera;
    return camera != null &&
        context.read<AddCameraCubit>().hub.role == HubRole.owner &&
        (camera.capabilities.detectionSettings || camera.streams.isNotEmpty);
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final s = state;
    final camera = s.camera;
    final count = s.added.isEmpty ? s.selected.length : s.added.length;
    // Scrolls when it can't fit: Secure's card at large text.
    return Center(
      child: SingleChildScrollView(
        padding: _pad(context),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            CsPop(
              child: Container(
                width: 96,
                height: 96,
                decoration: BoxDecoration(
                  color: t.colors.success,
                  shape: BoxShape.circle,
                ),
                child: Icon(
                  CsIconsBold.check,
                  size: 48,
                  color: t.colors.surfaceRaised,
                ),
              ),
            ),
            const SizedBox(height: CsSpace.s24),
            Text(
              s.device == null && camera != null
                  ? l.camerasReady(camera.name)
                  : l.camerasReadyMany(count),
              style: t.text.title,
              textAlign: TextAlign.center,
            ),
            if (s.failed > 0) ...[
              const SizedBox(height: CsSpace.s4),
              Text(
                l.camerasSomeFailed(s.failed),
                style: t.text.caption.copyWith(color: t.colors.danger),
                textAlign: TextAlign.center,
              ),
            ],
            // Phone only on a phone (2026-12-05): no hub, so alerts
            // stop with the app. Set up a hub is one tap away.
            if (phoneOnlyActive() && !PlatformCaps.current.desktop) ...[
              const SizedBox(height: CsSpace.s8),
              Text(
                l.camerasPhoneOnlyLimit,
                key: const Key('add.phoneOnlyLimit'),
                style: t.text.caption.copyWith(color: t.colors.inkMuted),
                textAlign: TextAlign.center,
              ),
              CsButton.ghost(
                key: const Key('add.setUpHub'),
                label: l.pairingSetUpHub,
                size: CsButtonSize.compact,
                expand: false,
                onPressed: () => unawaited(context.push(HubSetupPaths.root)),
              ),
            ],
            // Its factory login: let the hub set a strong password (ADR 0041).
            if (s.factoryLogin && camera != null) ...[
              const SizedBox(height: CsSpace.s24),
              MultiBlocProvider(
                providers: [
                  BlocProvider(
                    create: (_) => SecureCameraCubit(
                      context.read<AddCameraCubit>().hub,
                      camera.id,
                    ),
                  ),
                  // Reolink's cloud connection, offered off too (ADR 0043).
                  BlocProvider(
                    create: (_) {
                      final cloud = CloudOfferCubit(
                        context.read<AddCameraCubit>().hub,
                        camera.id,
                      );
                      unawaited(cloud.load());
                      return cloud;
                    },
                  ),
                ],
                child: const _SecureOffer(),
              ),
            ],
            const SizedBox(height: CsSpace.s24),
            // End on a camera (v1 review, finding 5): its live view, or the
            // live grid after several; Done is the quiet way out.
            CsButton(
              key: const Key('add.watch'),
              label: l.camerasWatchLive,
              icon: CsIconsFill.play,
              expand: false,
              onPressed: () {
                _markNew(context);
                context.pushReplacement(
                  s.device == null && camera != null && count <= 1
                      ? AppRoutes.camera(camera.id)
                      : AppRoutes.liveGrid,
                );
              },
            ),
            const SizedBox(height: CsSpace.s4),
            // Optional, and back here after (ADR 0123): what counts on it.
            if (_canTune(context) && s.device == null && count <= 1) ...[
              CsButton.ghost(
                key: const Key('add.tune'),
                label: l.detectionTuneShort,
                expand: false,
                onPressed: () =>
                    unawaited(context.push(DetectionPaths.tune(camera!.id))),
              ),
              const SizedBox(height: CsSpace.s4),
            ],
            CsButton.ghost(
              key: const Key('add.done'),
              label: l.commonDone,
              expand: false,
              onPressed: () {
                _markNew(context);
                // Opened with `go` (a link): nothing to pop, so Cameras.
                if (context.canPop()) {
                  context.pop();
                } else {
                  context.go(AppRoutes.cameras);
                }
              },
            ),
          ],
        ),
      ),
    );
  }
}

/// "Secure this camera" once it's added with its factory login; once done,
/// one line says only the hub knows the password (this phone, in Phone
/// only).
class _SecureOffer extends StatelessWidget {
  const _SecureOffer();

  @override
  Widget build(BuildContext context) =>
      BlocConsumer<SecureCameraCubit, (SecureStep, AppFailure?)>(
        listenWhen: (a, b) => a.$1 != b.$1 && b.$1 == SecureStep.failed,
        listener: (context, s) => showAdminFailure(context, s.$2),
        builder: (context, s) {
          final l = context.l10n;
          final t = context.cs;
          final phone = phoneOnlyActive();
          // Reolink's cloud connection with Secure (ADR 0043).
          final cloud = context.watch<CloudOfferCubit>();
          final offer = cloud.state;
          if (s.$1 == SecureStep.secured) {
            Widget line(Key key, IconData icon, String text) => Row(
              key: key,
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(icon, color: t.colors.success),
                const SizedBox(width: CsSpace.s8),
                Flexible(child: Text(text, style: t.text.caption)),
              ],
            );
            return Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                line(
                  const Key('add.secured'),
                  CsIconsFill.shieldCheck,
                  !phone
                      ? l.adminSecuredNote
                      : PlatformCaps.current.desktop
                      ? l.desktopAdminSecuredNote
                      : l.adminSecuredNotePhone,
                ),
                if (offer.done) ...[
                  const SizedBox(height: CsSpace.s4),
                  line(
                    const Key('add.cloudOff'),
                    CsIconsFill.cloudSlash,
                    l.timeP2pSecureCloudDone,
                  ),
                ],
              ],
            );
          }
          final cubit = context.read<SecureCameraCubit>();
          final securing = s.$1 == SecureStep.securing;
          return SecureCameraCard(
            // A strong suggestion, not a second main button: Watch live is
            // the main one (finding 5).
            outlined: true,
            busy: securing || offer.busy,
            phone: phone,
            cloudOff: offer.offered ? offer.turnOff : null,
            onCloudOff: (v) => cloud.choose(turnOff: v),
            onSecure: securing
                ? null
                : () => unawaited(() async {
                    await cubit.secure();
                    if (cubit.state.$1 == SecureStep.secured) {
                      await cloud.afterSecure();
                    }
                  }()),
          );
        },
      );
}

/// "Other camera": any brand, by RTSP link. Credentials go in their own
/// fields (the hub keeps them), never in the link.
class _RtspForm extends StatefulWidget {
  const _RtspForm({required this.state});
  final AddCameraState state;

  @override
  State<_RtspForm> createState() => _RtspFormState();
}

class _RtspFormState extends State<_RtspForm> {
  final _main = TextEditingController();
  final _sub = TextEditingController();
  final _user = TextEditingController(text: 'admin');
  final _password = TextEditingController();
  final _name = TextEditingController();
  var _hidden = true;

  /// A pasted link's login went to the login's fields (ADR 0052).
  var _moved = false;

  @override
  void initState() {
    super.initState();
    // Back from a refused add: what was typed; the password only when the
    // camera didn't refuse it.
    final cubit = context.read<AddCameraCubit>();
    final draft = cubit.rtspDraft;
    if (draft != null) {
      _password.text = cubit.passwordToRefill;
      _main.text = draft.mainUrl;
      _sub.text = draft.subUrl;
      _user.text = draft.username;
      _name.text = draft.name;
    }
    _main.addListener(() => _takeLogin(_main));
    _sub.addListener(() => _takeLogin(_sub));
  }

  /// Moves a login out of a pasted link into its own fields: the link
  /// shown and sent never holds a password.
  void _takeLogin(TextEditingController link) {
    final split = splitLink(link.text);
    if (!split.hadLogin) return;
    link.value = TextEditingValue(
      text: split.url,
      selection: TextSelection.collapsed(offset: split.url.length),
    );
    if (split.username != null) _user.text = split.username!;
    if (split.password != null) _password.text = split.password!;
    setState(() => _moved = true);
  }

  @override
  void dispose() {
    for (final c in [_main, _sub, _user, _password, _name]) {
      c.dispose();
    }
    super.dispose();
  }

  void _submit() => unawaited(
    context.read<AddCameraCubit>().submitRtsp(
      mainUrl: _main.text,
      subUrl: _sub.text,
      username: _user.text,
      password: _password.text,
      name: _name.text,
    ),
  );

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final f = widget.state.failure;
    final badUrl = f?.code == 'bad_url';
    return ListView(
      padding: _pad(context),
      children: [
        Text(l.camerasRtspTitle, style: t.text.title),
        const SizedBox(height: CsSpace.s4),
        Text(l.camerasRtspHelper, style: t.text.caption),
        const SizedBox(height: CsSpace.s20),
        TextField(
          key: const Key('add.rtspMain'),
          controller: _main,
          keyboardType: TextInputType.url,
          autocorrect: false,
          autofocus: true,
          decoration: InputDecoration(
            labelText: l.camerasRtspMain,
            hintText: l.camerasRtspHint,
            errorText: badUrl ? l.camerasRtspInvalid : null,
            helperText: _moved ? l.brandPresetsLoginMoved : null,
            helperMaxLines: 2,
          ),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.rtspSub'),
          controller: _sub,
          keyboardType: TextInputType.url,
          autocorrect: false,
          decoration: InputDecoration(labelText: l.camerasRtspSub),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.rtspUser'),
          controller: _user,
          autocorrect: false,
          decoration: InputDecoration(labelText: l.camerasUsername),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.rtspPassword'),
          controller: _password,
          obscureText: _hidden,
          autocorrect: false,
          enableSuggestions: false,
          decoration: InputDecoration(
            labelText: l.camerasPassword,
            errorText: f == null || badUrl ? null : failureText(l, f),
            suffixIcon: IconButton(
              tooltip: _hidden ? l.camerasShowPassword : l.camerasHidePassword,
              icon: Icon(_hidden ? CsIcons.eye : CsIcons.eyeSlash),
              onPressed: () => setState(() => _hidden = !_hidden),
            ),
          ),
        ),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('add.rtspName'),
          controller: _name,
          decoration: InputDecoration(labelText: l.camerasNameOptional),
        ),
        // A room names it in one tap (2026-12-04).
        const SizedBox(height: CsSpace.s12),
        RoomChips(controller: _name),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('add.rtspSubmit'),
          label: l.camerasAdd,
          onPressed: _submit,
        ),
      ],
    );
  }
}
