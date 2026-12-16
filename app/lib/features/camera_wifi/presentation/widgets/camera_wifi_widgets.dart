import 'package:camstead/core/api/dto/wifi_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_widgets.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';

/// Words for a signal's bars.
String barsLabel(AppLocalizations l, int bars) => switch (bars) {
  >= 4 => l.cameraWifiBars4,
  3 => l.cameraWifiBars3,
  2 => l.cameraWifiBars2,
  1 => l.cameraWifiBars1,
  _ => l.cameraWifiBars0,
};

String bandLabel(AppLocalizations l, WifiBand b) => switch (b) {
  WifiBand.ghz2_4 => l.cameraWifiBand24,
  WifiBand.ghz5 => l.cameraWifiBand5,
};

String linkLabel(AppLocalizations l, WifiLink link) => switch (link) {
  WifiLink.wifi => l.cameraWifiLinkWifi,
  WifiLink.lan => l.cameraWifiLinkCable,
};

/// The Wi-Fi icon for a number of bars.
IconData wifiIcon(int? bars) => switch (bars) {
  null => CsIcons.wifiSlash,
  >= 3 => CsIcons.wifiHigh,
  2 => CsIcons.wifiMedium,
  1 => CsIcons.wifiLow,
  _ => CsIcons.wifiNone,
};

/// The hub's refusals of a switch in words; the rest as on every
/// administration page. In Phone only the hub is this phone.
String wifiFailureText(AppLocalizations l, AppFailure? f) => switch (f?.code) {
  'wifi_test_failed' => l.cameraWifiTestFailed,
  'cant_follow' =>
    !phoneOnlyActive()
        ? l.cameraWifiCantFollow
        : onThisComputer()
        ? l.desktopCameraWifiCantFollow
        : l.cameraWifiCantFollowPhone,
  _ => adminFailureText(l, f),
};

/// Four bars, as many filled as the signal has.
class SignalBars extends StatelessWidget {
  const SignalBars({required this.bars, super.key});
  final int bars;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final scale = MediaQuery.textScalerOf(context).scale(1).clamp(1.0, 1.6);
    return Semantics(
      label: context.l10n.cameraWifiBarsLabel(bars),
      child: ExcludeSemantics(
        child: Row(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.end,
          children: [
            for (var i = 1; i <= wifiBarsMax; i++)
              Padding(
                padding: EdgeInsets.only(left: i == 1 ? 0 : CsSpace.s2),
                child: AnimatedContainer(
                  duration: CsMotion.of(context, CsMotion.base),
                  width: 4 * scale,
                  height: (4 + 4 * i) * scale,
                  decoration: BoxDecoration(
                    color: i <= bars ? t.colors.primary : t.colors.line,
                    borderRadius: t.radii.xsBr / 3,
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// Where a switch is: trying (the hub's answer isn't in yet), joining, or
/// how it ended. Lost has Find it.
class WifiStatusCard extends StatelessWidget {
  const WifiStatusCard({
    required this.wifi,
    this.trying,
    this.onFind,
    this.finding = false,
    super.key,
  });

  final CameraWifi wifi;

  /// The network a switch is on its way to.
  final String? trying;
  final VoidCallback? onFind;
  final bool finding;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final change = wifi.change;
    final phone = phoneOnlyActive();
    final (IconData icon, Color color, String title, String helper) = switch ((
      trying,
      change?.state,
    )) {
      (final ssid?, _) => (
        CsIcons.arrowsClockwise,
        t.colors.primary,
        l.cameraWifiTrying(ssid),
        l.cameraWifiTryingHelper,
      ),
      (_, WifiChangeState.switching) => (
        CsIcons.arrowsClockwise,
        t.colors.primary,
        l.cameraWifiSwitching(change!.ssid),
        l.cameraWifiSwitchingHelper,
      ),
      (_, WifiChangeState.joined) => (
        CsIconsFill.checkCircle,
        t.colors.success,
        l.cameraWifiJoined(change!.ssid),
        l.cameraWifiJoinedHelper(change.address ?? ''),
      ),
      (_, WifiChangeState.stayed) => (
        CsIconsFill.warningCircle,
        t.colors.warning,
        l.cameraWifiStayed(wifi.ssid),
        l.cameraWifiStayedHelper,
      ),
      (_, WifiChangeState.saved) => (
        CsIconsFill.checkCircle,
        t.colors.success,
        l.cameraWifiSaved,
        l.cameraWifiSavedHelper,
      ),
      (_, WifiChangeState.lost || null) => (
        CsIconsFill.warningCircle,
        t.colors.warning,
        l.cameraWifiLost,
        !phone
            ? l.cameraWifiLostHelper(change?.ssid ?? '')
            : onThisComputer()
            ? l.desktopCameraWifiLostHelper(change?.ssid ?? '')
            : l.cameraWifiLostHelperPhone(change?.ssid ?? ''),
      ),
    };
    final lost = trying == null && change?.state == WifiChangeState.lost;
    final joinedNoAddress =
        change?.state == WifiChangeState.joined && change?.address == null;
    // The button under the words: at large text a row would squeeze them.
    return CsCard(
      key: const Key('cameraWifi.status'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Icon(icon, color: color, size: 26),
              const SizedBox(width: CsSpace.s12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(title, style: t.text.label),
                    if (!joinedNoAddress) ...[
                      const SizedBox(height: CsSpace.s2),
                      Text(helper, style: t.text.caption),
                    ],
                  ],
                ),
              ),
            ],
          ),
          if (lost && onFind != null) ...[
            const SizedBox(height: CsSpace.s12),
            CsButton(
              key: const Key('cameraWifi.find'),
              label: l.adminFindIt,
              icon: CsIcons.magnifyingGlass,
              size: CsButtonSize.compact,
              loading: finding,
              onPressed: finding ? null : onFind,
            ),
          ],
        ],
      ),
    );
  }
}

/// What the person picked in the list: a network the camera sees, or one
/// to type.
class WifiPick {
  const WifiPick({this.network});

  /// Null: "Other network", typed.
  final WifiNetwork? network;
}

/// "Choose a network": what the camera sees (strongest first), and Other
/// network to type a name. One line says the hub must be on it too.
class WifiNetworkList extends StatelessWidget {
  const WifiNetworkList({
    required this.current,
    required this.networks,
    required this.scanning,
    required this.onPick,
    this.failure,
    this.onRetry,
    super.key,
  });

  /// The network it's on now.
  final String current;
  final List<WifiNetwork>? networks;
  final bool scanning;
  final AppFailure? failure;
  final ValueChanged<WifiPick> onPick;
  final VoidCallback? onRetry;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final list = networks;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (scanning && list == null)
          CsSkeleton(
            key: const Key('cameraWifi.scanning'),
            height: 180,
            radius: t.radii.cardBr,
          )
        else if (list == null && failure != null)
          CsEmptyState(
            key: const Key('cameraWifi.scanFailed'),
            icon: CsIcons.wifiSlash,
            title: l.cameraWifiScanFailed,
            actionLabel: l.commonRetry,
            onAction: onRetry,
          )
        else if (list != null && list.isNotEmpty)
          CsGroup(
            key: const Key('cameraWifi.networks'),
            children: [
              for (final n in list)
                CsRow(
                  key: Key('cameraWifi.network.${n.ssid}'),
                  icon: n.secured ? CsIcons.lockSimple : CsIcons.lockSimpleOpen,
                  title: n.ssid,
                  subtitle: n.ssid == current
                      ? l.cameraWifiCurrent
                      : (n.secured ? null : l.cameraWifiOpen),
                  trailing: SignalBars(bars: n.bars),
                  onTap: () => onPick(WifiPick(network: n)),
                ),
            ],
          ),
        if (list != null || failure != null || !scanning) ...[
          const SizedBox(height: CsSpace.s12),
          CsGroup(
            children: [
              CsRow(
                key: const Key('cameraWifi.other'),
                icon: CsIcons.pencilSimple,
                title: l.cameraWifiOther,
                subtitle: l.cameraWifiOtherHint,
                onTap: () => onPick(const WifiPick()),
              ),
            ],
          ),
        ],
        CsFootnote(
          !phoneOnlyActive()
              ? l.cameraWifiPickFootnote
              : onThisComputer()
              ? l.desktopCameraWifiPickFootnote
              : l.cameraWifiPickFootnotePhone,
        ),
      ],
    );
  }
}

/// "Join a network": its name (typed for Other network) and its password,
/// checked as the hub checks them. Pops `(ssid, password)`.
class WifiJoinForm extends StatefulWidget {
  const WifiJoinForm({this.network, this.autofocus = true, super.key});

  /// The network picked in the list; null to type one.
  final WifiNetwork? network;

  /// The keyboard opens on the field to fill (off in goldens).
  final bool autofocus;

  @override
  State<WifiJoinForm> createState() => _WifiJoinFormState();
}

class _WifiJoinFormState extends State<WifiJoinForm> {
  late final _name = TextEditingController(text: widget.network?.ssid ?? '');
  final _password = TextEditingController();
  var _show = false;
  var _tried = false;

  @override
  void dispose() {
    _name.dispose();
    _password.dispose();
    super.dispose();
  }

  WifiProblem? get _problem => WifiChange.problem(_name.text, _password.text);

  void _submit() {
    if (_problem != null) {
      setState(() => _tried = true);
      return;
    }
    Navigator.of(context).pop((_name.text, _password.text));
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final problem = _tried ? _problem : null;
    final picked = widget.network != null;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        TextField(
          key: const Key('cameraWifi.name'),
          controller: _name,
          readOnly: picked,
          autofocus: widget.autofocus && !picked,
          autocorrect: false,
          enableSuggestions: false,
          decoration: InputDecoration(
            labelText: l.cameraWifiName,
            errorText: problem == WifiProblem.name
                ? l.cameraWifiNameProblem
                : null,
          ),
        ),
        const SizedBox(height: CsSpace.s8),
        TextField(
          key: const Key('cameraWifi.password'),
          controller: _password,
          autofocus: widget.autofocus && picked,
          obscureText: !_show,
          autocorrect: false,
          enableSuggestions: false,
          keyboardType: TextInputType.visiblePassword,
          decoration: InputDecoration(
            labelText: l.cameraWifiPassword,
            helperText: l.cameraWifiPasswordOpen,
            helperMaxLines: 2,
            errorText: problem == WifiProblem.password
                ? l.cameraWifiPasswordProblem
                : null,
            suffixIcon: IconButton(
              key: const Key('cameraWifi.showPassword'),
              tooltip: _show
                  ? l.cameraWifiHidePassword
                  : l.cameraWifiShowPassword,
              icon: Icon(_show ? CsIcons.eyeSlash : CsIcons.eye),
              onPressed: () => setState(() => _show = !_show),
            ),
          ),
          onSubmitted: (_) => _submit(),
        ),
        const SizedBox(height: CsSpace.s16),
        CsButton(
          key: const Key('cameraWifi.join'),
          label: l.cameraWifiJoin,
          onPressed: _submit,
        ),
      ],
    );
  }
}
