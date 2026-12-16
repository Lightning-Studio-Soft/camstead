import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/features/cameras/domain/camera_wifi_setup.dart';
import 'package:camstead/features/cameras/domain/phone_wifi.dart';
import 'package:camstead/features/cameras/presentation/cubit/new_camera_cubit.dart';
import 'package:camstead/features/cameras/provisioning/reolink_ble.dart';
import 'package:camstead/features/pairing/presentation/widgets/scanner_view.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:qr_flutter/qr_flutter.dart';

/// A camera that isn't on the Wi-Fi yet: Bluetooth setup (ADR 0031), or a QR
/// code shown to the lens (ADR 0030). Pops `true` once it's on, so Add
/// camera searches again.
class NewCameraScreen extends StatelessWidget {
  const NewCameraScreen({this.hub, super.key});

  /// The hub that adds the camera; the active one when null.
  final HubRepository? hub;

  @override
  Widget build(BuildContext context) => BlocProvider(
    create: (_) => NewCameraCubit(
      setup: GetIt.I<CameraWifiSetup>(),
      hub:
          hub ??
          (GetIt.I.isRegistered<HubSessions>()
              ? GetIt.I<HubSessions>().active
              : null),
      phoneWifi: GetIt.I.isRegistered<PhoneWifi>()
          ? GetIt.I<PhoneWifi>()
          : null,
      ble: GetIt.I.isRegistered<CameraBleSetup>()
          ? GetIt.I<CameraBleSetup>()
          : null,
    ),
    child: const NewCameraView(),
  );
}

/// The Wi-Fi regulatory country for the camera, from the phone's locale.
String _country() =>
    WidgetsBinding.instance.platformDispatcher.locale.countryCode ?? 'US';

class NewCameraView extends StatelessWidget {
  const NewCameraView({super.key});

  @override
  Widget build(BuildContext context) =>
      BlocListener<NewCameraCubit, NewCameraState>(
        // Added (or found, needing a login): back to Add camera with it.
        listenWhen: (a, b) =>
            (a.added == null && b.added != null) ||
            (a.foundHost == null && b.foundHost != null),
        listener: (context, s) {
          final camera = s.added;
          context.pop<NewCameraResult>(
            camera != null
                ? NewCameraAdded(camera)
                : NewCameraFound(s.foundHost!),
          );
        },
        child: _body(context),
      );

  Widget _body(BuildContext context) {
    final l = context.l10n;
    return BlocBuilder<NewCameraCubit, NewCameraState>(
      builder: (context, s) => PopScope(
        canPop: s.step == NewCameraStep.sticker,
        onPopInvokedWithResult: (didPop, _) {
          if (!didPop) context.read<NewCameraCubit>().back();
        },
        child: Scaffold(
          appBar: CsAppBar(title: Text(l.camerasNewCamera)),
          body: SafeArea(
            left: false,
            right: false,
            child: AnimatedSwitcher(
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
              child: KeyedSubtree(
                key: ValueKey(s.step),
                child: switch (s.step) {
                  NewCameraStep.sticker => _Sticker(state: s),
                  NewCameraStep.wifi => _Wifi(state: s),
                  NewCameraStep.provisioning => _Provisioning(state: s),
                  NewCameraStep.code => _Code(state: s),
                  NewCameraStep.joining => _Joining(state: s),
                },
              ),
            ),
          ),
        ),
      ),
    );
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

String problemText(AppLocalizations l, WifiQrProblem p) => switch (p) {
  WifiQrProblem.emptySsid => l.camerasWifiEmptySsid,
  WifiQrProblem.ssidTooLong => l.camerasWifiSsidTooLong,
  WifiQrProblem.passwordTooLong => l.camerasWifiPasswordTooLong,
  WifiQrProblem.notLatin1 => l.camerasWifiNotLatin1,
  WifiQrProblem.unsupported => l.camerasWifiUnsupported,
  WifiQrProblem.badCode => l.camerasStickerBad,
  WifiQrProblem.unavailable => l.camerasWifiUnavailable,
};

class _Heading extends StatelessWidget {
  const _Heading({required this.title, required this.helper});
  final String title;
  final String helper;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(title, style: t.text.title),
        const SizedBox(height: CsSpace.s4),
        Text(helper, style: t.text.body.copyWith(color: t.colors.inkMuted)),
      ],
    );
  }
}

class _Sticker extends StatefulWidget {
  const _Sticker({required this.state});
  final NewCameraState state;

  @override
  State<_Sticker> createState() => _StickerState();
}

class _StickerState extends State<_Sticker> {
  final _typed = TextEditingController();

  @override
  void dispose() {
    _typed.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<NewCameraCubit>();
    final problem = widget.state.problem;
    return ListView(
      padding: _pad(context),
      children: [
        _Heading(title: l.camerasStickerTitle, helper: l.camerasStickerHelper),
        // No scanner on Windows and Linux (ADR 0109): the code is typed.
        if (PlatformCaps.current.qrScanner) ...[
          const SizedBox(height: CsSpace.s16),
          ClipRRect(
            borderRadius: t.radii.cardBr,
            child: AspectRatio(
              aspectRatio: 1,
              child: ScannerFallback(
                helper: l.camerasStickerTypeInstead,
                child: GetIt.I<ScannerBuilder>()(context, cubit.useSticker),
              ),
            ),
          ),
        ],
        const SizedBox(height: CsSpace.s16),
        TextField(
          key: const Key('newCamera.typed'),
          controller: _typed,
          autocorrect: false,
          textCapitalization: TextCapitalization.characters,
          maxLength: 4,
          decoration: InputDecoration(
            labelText: l.camerasStickerCode,
            counterText: '',
            errorText: problem == null ? null : problemText(l, problem),
          ),
          onSubmitted: cubit.useSticker,
        ),
        const SizedBox(height: CsSpace.s12),
        CsButton.secondary(
          key: const Key('newCamera.useTyped'),
          label: l.camerasContinue,
          onPressed: () => cubit.useSticker(_typed.text),
        ),
      ],
    );
  }
}

class _Wifi extends StatefulWidget {
  const _Wifi({required this.state});
  final NewCameraState state;

  @override
  State<_Wifi> createState() => _WifiState();
}

class _WifiState extends State<_Wifi> {
  late final _ssid = TextEditingController(
    text: widget.state.ssid.isNotEmpty
        ? widget.state.ssid
        : (widget.state.detectedSsid ?? ''),
  );
  final _password = TextEditingController();
  var _hidden = true;

  @override
  void didUpdateWidget(covariant _Wifi old) {
    super.didUpdateWidget(old);
    // "Change" starts from the phone's network, so a small edit is enough.
    final s = widget.state;
    if (s.typingSsid && !old.state.typingSsid && _ssid.text.isEmpty) {
      _ssid.text = s.detectedSsid ?? '';
    }
  }

  @override
  void dispose() {
    _ssid.dispose();
    _password.dispose();
    super.dispose();
  }

  String get _network =>
      widget.state.usesDetectedSsid ? widget.state.detectedSsid! : _ssid.text;

  void _submit() {
    final s = widget.state;
    if (s.wifiCheck == WifiCheck.checking) return;
    final cubit = context.read<NewCameraCubit>();
    if (s.canBluetooth) {
      unawaited(
        cubit.submit(
          ssid: _network,
          password: _password.text,
          country: _country(),
        ),
      );
    } else {
      cubit.makeCode(ssid: _network, password: _password.text);
    }
  }

  Widget _networkPart(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final s = widget.state;
    final cubit = context.read<NewCameraCubit>();
    if (s.usesDetectedSsid) {
      return CsGroup(
        children: [
          CsRow(
            key: const Key('newCamera.detectedSsid'),
            icon: CsIconsFill.wifiHigh,
            title: s.detectedSsid!,
            subtitle: l.camerasWifiThisPhone,
            showChevron: false,
            trailing: CsButton.ghost(
              key: const Key('newCamera.changeSsid'),
              label: l.camerasWifiChange,
              onPressed: cubit.typeSsid,
            ),
          ),
        ],
      );
    }
    if (s.wifiCheck == WifiCheck.checking) {
      return CsGroup(
        children: [
          CsRow(
            key: const Key('newCamera.checkingSsid'),
            icon: CsIconsFill.wifiHigh,
            title: l.camerasWifiChecking,
            showChevron: false,
            trailing: SizedBox.square(
              dimension: CsSpace.s20,
              child: CircularProgressIndicator(
                strokeWidth: 2.4,
                color: t.colors.primary,
              ),
            ),
          ),
        ],
      );
    }
    final blocked = s.wifiCheck == WifiCheck.blocked;
    final denied = blocked || s.wifiCheck == WifiCheck.denied;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        TextField(
          key: const Key('newCamera.ssid'),
          controller: _ssid,
          autocorrect: false,
          enableSuggestions: false,
          // Focus the name only when it's the way in, not when a failed
          // read swaps it in while the password is being typed.
          autofocus: s.typingSsid || s.wifiCheck == WifiCheck.idle,
          decoration: InputDecoration(
            labelText: l.camerasWifiName,
            helperText: denied ? l.camerasWifiAllowLocation : null,
          ),
        ),
        if (denied) ...[
          const SizedBox(height: CsSpace.s4),
          Align(
            alignment: AlignmentDirectional.centerStart,
            child: CsButton.ghost(
              key: const Key('newCamera.detectSsid'),
              label: blocked ? l.camerasWifiOpenSettings : l.camerasWifiDetect,
              icon: CsIcons.wifiHigh,
              onPressed: blocked
                  ? () => unawaited(cubit.openWifiSettings())
                  : () => unawaited(cubit.detectWifi()),
            ),
          ),
        ],
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final s = widget.state;
    final problem = s.problem;
    final bluetooth = s.canBluetooth;
    final checking = s.wifiCheck == WifiCheck.checking;
    return ListView(
      padding: _pad(context),
      children: [
        _Heading(title: l.camerasWifiTitle, helper: l.camerasWifiHelper),
        const SizedBox(height: CsSpace.s20),
        _networkPart(context),
        const SizedBox(height: CsSpace.s12),
        TextField(
          key: const Key('newCamera.password'),
          controller: _password,
          obscureText: _hidden,
          autocorrect: false,
          enableSuggestions: false,
          // With the network filled in, the password is all that's left.
          autofocus: s.usesDetectedSsid || checking,
          decoration: InputDecoration(
            labelText: l.camerasWifiPassword,
            errorText: problem == null ? null : problemText(l, problem),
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
          key: const Key('newCamera.submit'),
          label: bluetooth ? l.camerasSetUp : l.camerasMakeCode,
          icon: bluetooth ? CsIcons.bluetooth : null,
          onPressed: checking ? null : _submit,
        ),
        // What the code is for (finding 28).
        if (!bluetooth) ...[
          const SizedBox(height: CsSpace.s6),
          Text(
            l.camerasMakeCodeHelper,
            key: const Key('newCamera.codeHelper'),
            textAlign: TextAlign.center,
            style: context.cs.text.caption.copyWith(
              color: context.cs.colors.inkMuted,
            ),
          ),
        ],
      ],
    );
  }
}

/// A spinner over one line of what's happening.
class _Progress extends StatelessWidget {
  const _Progress({required this.line, super.key});
  final String line;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Column(
      children: [
        SizedBox.square(
          dimension: 32,
          child: CircularProgressIndicator(
            strokeWidth: 3,
            color: t.colors.primary,
          ),
        ),
        const SizedBox(height: CsSpace.s16),
        Text(
          line,
          textAlign: TextAlign.center,
          style: t.text.body.copyWith(color: t.colors.inkMuted),
        ),
      ],
    );
  }
}

/// What went wrong, and what to do about it.
class _Problem extends StatelessWidget {
  const _Problem({required this.text, required this.actions});
  final String text;
  final List<Widget> actions;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Icon(CsIconsFill.wifiSlash, size: 44, color: t.colors.warning),
        const SizedBox(height: CsSpace.s12),
        Text(text, textAlign: TextAlign.center, style: t.text.body),
        const SizedBox(height: CsSpace.s24),
        for (final (i, a) in actions.indexed) ...[
          if (i > 0) const SizedBox(height: CsSpace.s8),
          a,
        ],
      ],
    );
  }
}

/// Setting the camera up over Bluetooth: a progress line while it runs
/// (the camera tries the Wi-Fi before it answers), and what to do when it
/// didn't work. Joined, it moves on to [_Joining] by itself.
class _Provisioning extends StatelessWidget {
  const _Provisioning({required this.state});
  final NewCameraState state;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<NewCameraCubit>();
    final outcome = state.bleOutcome;
    final rejected = outcome == BleOutcome.rejected;
    return ListView(
      padding: _pad(context),
      children: [
        _Heading(title: l.camerasBleTitle, helper: l.camerasBleHelper),
        const SizedBox(height: CsSpace.s32),
        if (state.bleBusy)
          _Progress(
            key: const Key('newCamera.bleBusy'),
            line: switch (state.bleStage) {
              BleStage.scanning || null => l.camerasBleScanning,
              BleStage.connecting => l.camerasBleConnecting,
              BleStage.handshake => l.camerasBleHandshake,
              BleStage.sending => l.camerasBleSending,
              BleStage.trying => l.camerasBleTrying,
            },
          )
        else
          _Problem(
            text: switch (outcome) {
              BleOutcome.rejected => l.camerasBleRejected,
              BleOutcome.bluetoothOff => l.camerasBleOff,
              BleOutcome.denied => l.camerasBleDenied,
              BleOutcome.notFound => l.camerasBleNotFound,
              _ => l.camerasBleFailed,
            },
            actions: [
              if (rejected)
                CsButton(
                  key: const Key('newCamera.editWifi'),
                  label: l.camerasCodeEdit,
                  onPressed: cubit.back,
                ),
              CsButton(
                key: const Key('newCamera.retryBle'),
                label: l.camerasBleRetry,
                variant: rejected
                    ? CsButtonVariant.secondary
                    : CsButtonVariant.primary,
                onPressed: () => unawaited(cubit.retryBluetooth()),
              ),
              if (state.qr != null)
                CsButton.ghost(
                  key: const Key('newCamera.showQr'),
                  label: l.camerasBleUseQr,
                  expand: true,
                  size: CsButtonSize.large,
                  onPressed: cubit.showQrInstead,
                ),
            ],
          ),
      ],
    );
  }
}

/// Waiting for the camera on the network, then adding it, all by itself.
/// Add camera takes over once it's added (or needs a login).
class _Joining extends StatelessWidget {
  const _Joining({required this.state});
  final NewCameraState state;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<NewCameraCubit>();
    final problem = state.joinProblem;
    return ListView(
      padding: _pad(context),
      children: [
        _Heading(title: l.camerasJoinTitle, helper: l.camerasJoinHelper),
        const SizedBox(height: CsSpace.s32),
        if (problem == null)
          _Progress(
            key: const Key('newCamera.joining'),
            line: state.joinStage == JoinStage.adding
                ? l.camerasJoinAdding
                : l.camerasJoinLooking,
          )
        else
          _Problem(
            text: problem == JoinProblem.notFound
                ? l.camerasJoinNotFound
                : (phoneOnlyActive()
                      ? l.errorOfflinePhone
                      : l.camerasJoinNoHub),
            actions: [
              CsButton(
                key: const Key('newCamera.lookAgain'),
                label: l.camerasJoinLookAgain,
                onPressed: () => unawaited(cubit.lookAgain()),
              ),
              CsButton.ghost(
                key: const Key('newCamera.joinEditWifi'),
                label: l.camerasCodeEdit,
                expand: true,
                size: CsButtonSize.large,
                onPressed: cubit.back,
              ),
            ],
          ),
      ],
    );
  }
}

class _Code extends StatelessWidget {
  const _Code({required this.state});
  final NewCameraState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final qr = state.qr!;
    final code = QrCode.fromUint8List(
      data: qr.bytes,
      errorCorrectLevel: QrErrorCorrectLevel.M,
    );
    return ListView(
      padding: _pad(context),
      children: [
        _Heading(
          title: l.camerasCodeTitle,
          helper: l.camerasCodeFor(qr.code, state.ssid),
        ),
        const SizedBox(height: CsSpace.s16),
        CsEntrance(
          child: Container(
            padding: const EdgeInsets.all(CsSpace.s16),
            decoration: BoxDecoration(
              // QR codes need dark modules on a light ground.
              color: t.colors.onScrim,
              borderRadius: t.radii.cardBr,
              boxShadow: t.shadowSoft,
            ),
            child: AspectRatio(
              aspectRatio: 1,
              child: QrImageView.withQr(
                key: const Key('newCamera.qr'),
                qr: code,
                padding: EdgeInsets.zero,
                eyeStyle: QrEyeStyle(
                  eyeShape: QrEyeShape.square,
                  color: t.colors.scrim,
                ),
                dataModuleStyle: QrDataModuleStyle(
                  dataModuleShape: QrDataModuleShape.square,
                  color: t.colors.scrim,
                ),
                semanticsLabel: l.camerasCodeQr,
              ),
            ),
          ),
        ),
        const SizedBox(height: CsSpace.s16),
        CsGroup(
          children: [
            CsRow(
              icon: CsIconsFill.plugs,
              title: l.camerasCodeStepUnplug,
              showChevron: false,
            ),
            CsRow(
              icon: CsIconsFill.deviceMobile,
              title: l.camerasCodeStepHold,
              showChevron: false,
            ),
            CsRow(
              icon: CsIconsFill.clock,
              title: l.camerasCodeStepPower,
              showChevron: false,
            ),
          ],
        ),
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('newCamera.find'),
          label: l.camerasCodeFind,
          onPressed: () =>
              unawaited(context.read<NewCameraCubit>().findCamera()),
        ),
        const SizedBox(height: CsSpace.s8),
        CsButton.ghost(
          key: const Key('newCamera.edit'),
          label: l.camerasCodeEdit,
          expand: true,
          size: CsButtonSize.large,
          onPressed: context.read<NewCameraCubit>().back,
        ),
      ],
    );
  }
}
