import 'package:camstead/core/api/dto/admin_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/admin/presentation/cubit/admin_cubit.dart';
import 'package:camstead/features/admin/presentation/widgets/admin_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

/// Words for the hub's refusals on these pages; the rest as everywhere.
/// In Phone only the hub is this phone's own, and they say so.
String adminFailureText(AppLocalizations l, AppFailure? f) {
  final phone = phoneOnlyActive();
  final computer = onThisComputer();
  return switch (f?.code) {
    'hub_login' =>
      !phone
          ? l.adminHubLogin
          : computer
          ? l.desktopAdminHubLogin
          : l.adminHubLoginPhone,
    'last_admin' => l.adminOnlyAdmin,
    'secure_failed' => l.adminSecureFailed,
    'not_hub_network' =>
      !phone
          ? l.adminNotHubNetwork
          : computer
          ? l.desktopAdminNotHubNetwork
          : l.adminNotHubNetworkPhone,
    'address_in_use' => l.adminAddressInUse,
    'cant_follow' => l.adminCantFollow,
    // Away from home the API goes through a data channel whose requests
    // stop at 60 KB: a firmware file goes on the home network.
    'request_too_large' => l.adminInstallAtHome,
    // Camera time from the hub (ADR 0043).
    'follows_hub' =>
      !phone
          ? l.timeP2pFollowsHub
          : computer
          ? l.desktopTimeFollowsHub
          : l.timeP2pFollowsHubPhone,
    _ => failureText(l, f),
  };
}

void showAdminFailure(BuildContext context, AppFailure? f) {
  if (f?.kind == FailureKind.offline) {
    showFailure(context, f);
    return;
  }
  CsToast.show(
    context,
    adminFailureText(context.l10n, f),
    kind: CsToastKind.error,
  );
}

/// One administration page: its title, a reload, the owner-only line for
/// admins, and the body once loaded (a skeleton before, Retry after a
/// failed load, one line for a camera without it).
class AdminPage<T> extends StatelessWidget {
  const AdminPage({
    required this.title,
    required this.state,
    required this.canEdit,
    required this.onReload,
    required this.body,
    required this.unsupportedIcon,
    this.keyPrefix = 'admin',
    super.key,
  });

  final String title;
  final AdminState<T> state;
  final bool canEdit;
  final VoidCallback onReload;
  final List<Widget> Function(T value) body;
  final IconData unsupportedIcon;
  final String keyPrefix;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final s = state;
    final value = s.value;
    final parts = <Widget>[
      if (!canEdit) CsNotice(l.adminOwnerOnly),
      ...?(value == null ? null : body(value)),
    ];
    return Scaffold(
      appBar: CsAppBar(
        title: Text(title),
        actions: [
          IconButton(
            key: Key('$keyPrefix.reload'),
            tooltip: l.commonRetry,
            icon: const Icon(CsIcons.arrowClockwise),
            onPressed: s.busy || s.loading ? null : onReload,
          ),
        ],
      ),
      body: ListView(
        key: Key('$keyPrefix.list'),
        padding: CsLayout.inset(
          context,
          const EdgeInsets.fromLTRB(
            CsSpace.screen,
            CsSpace.s8,
            CsSpace.screen,
            CsSpace.s40,
          ),
        ),
        children: [
          if (value == null && s.loading)
            CsSkeleton(height: 320, radius: t.radii.cardBr)
          else if (s.unsupported)
            CsEmptyState(
              key: Key('$keyPrefix.unsupported'),
              icon: unsupportedIcon,
              title: l.adminUnsupported,
            )
          else if (value == null)
            CsEmptyState(
              icon: CsIcons.wifiSlash,
              title: adminFailureText(l, s.failure),
              actionLabel: l.commonRetry,
              onAction: onReload,
            )
          else
            for (final (i, w) in parts.indexed) CsEntrance(index: i, child: w),
        ],
      ),
    );
  }
}

/// "Secure this camera": one line why, one button. On the Users page and
/// right after a camera is added with its factory login. In Phone only, a
/// second line says what it costs: only this app will know the password.
class SecureCameraCard extends StatelessWidget {
  const SecureCameraCard({
    required this.onSecure,
    this.busy = false,
    this.phone = false,
    this.cloudOff,
    this.onCloudOff,
    this.outlined = false,
    super.key,
  });

  final VoidCallback? onSecure;

  /// An outlined button: right after adding a camera, where Watch live is
  /// the main one.
  final bool outlined;
  final bool busy;

  /// Phone only: the hub is this app, so deleting it means a reset.
  final bool phone;

  // The maker's cloud connection is on (ADR 0043): turn it off too.
  /// Null: not offered. Otherwise whether Secure also turns it off.
  final bool? cloudOff;
  final ValueChanged<bool>? onCloudOff;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    // The button under the words: at large text a row would squeeze the
    // headline into a word a line.
    return CsCard(
      key: const Key('admin.secureCard'),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Icon(
                CsIconsFill.shieldWarning,
                color: t.colors.warning,
                size: 28,
              ),
              const SizedBox(width: CsSpace.s12),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(l.adminSecureTitle, style: t.text.label),
                    const SizedBox(height: CsSpace.s2),
                    Text(l.adminSecureWhy, style: t.text.caption),
                    if (phone) ...[
                      const SizedBox(height: CsSpace.s2),
                      Text(
                        l.adminSecurePhoneNote,
                        key: const Key('admin.secure.phoneNote'),
                        style: t.text.caption,
                      ),
                    ],
                  ],
                ),
              ),
            ],
          ),
          // Reolink cloud connection (ADR 0043).
          if (cloudOff case final off?) ...[
            const SizedBox(height: CsSpace.s8),
            Row(
              children: [
                Expanded(
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(l.timeP2pSecureCloud, style: t.text.body),
                      Text(l.timeP2pSecureCloudHint, style: t.text.caption),
                    ],
                  ),
                ),
                const SizedBox(width: CsSpace.s8),
                Switch(
                  key: const Key('admin.secure.cloud'),
                  value: off,
                  onChanged: busy ? null : onCloudOff,
                ),
              ],
            ),
          ],
          const SizedBox(height: CsSpace.s12),
          if (outlined)
            CsButton.secondary(
              key: const Key('admin.secure'),
              label: l.adminSecureAction,
              icon: CsIcons.shieldCheck,
              size: CsButtonSize.compact,
              loading: busy,
              onPressed: onSecure,
            )
          else
            CsButton(
              key: const Key('admin.secure'),
              label: l.adminSecureAction,
              icon: CsIcons.shieldCheck,
              size: CsButtonSize.compact,
              loading: busy,
              onPressed: onSecure,
            ),
        ],
      ),
    );
  }
}

/// The "New camera user" sheet: a name, a password, a level.
class NewUserForm extends StatefulWidget {
  const NewUserForm({required this.users, super.key});
  final CameraUsers users;

  @override
  State<NewUserForm> createState() => _NewUserFormState();
}

class _NewUserFormState extends State<NewUserForm> {
  final _name = TextEditingController();
  final _password = TextEditingController();
  UserLevel _level = UserLevel.guest;
  var _tried = false;

  @override
  void dispose() {
    _name.dispose();
    _password.dispose();
    super.dispose();
  }

  void _submit() {
    final u = widget.users;
    if (u.nameProblem(_name.text) != null ||
        u.passwordProblem(_password.text) != null) {
      setState(() => _tried = true);
      return;
    }
    Navigator.of(context).pop(
      NewCameraUser(
        name: _name.text.trim(),
        password: _password.text,
        level: _level,
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final u = widget.users;
    final nameBad = _tried && u.nameProblem(_name.text) != null;
    final passwordBad = _tried && u.passwordProblem(_password.text) != null;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        TextField(
          key: const Key('admin.user.name'),
          controller: _name,
          autofocus: true,
          autocorrect: false,
          enableSuggestions: false,
          maxLength: u.nameLength.max,
          inputFormatters: [
            FilteringTextInputFormatter.allow(RegExp('[A-Za-z0-9._-]')),
          ],
          decoration: InputDecoration(
            labelText: l.adminUserName,
            errorText: nameBad ? l.adminNameProblem : null,
          ),
        ),
        const SizedBox(height: CsSpace.s8),
        TextField(
          key: const Key('admin.user.password'),
          controller: _password,
          obscureText: true,
          autocorrect: false,
          enableSuggestions: false,
          maxLength: u.passwordLength.max,
          decoration: InputDecoration(
            labelText: l.adminPassword,
            errorText: passwordBad
                ? l.adminPasswordProblem(
                    u.passwordLength.min,
                    u.passwordLength.max,
                  )
                : null,
          ),
          onSubmitted: (_) => _submit(),
        ),
        const SizedBox(height: CsSpace.s12),
        if (u.levels.length > 1) ...[
          CsSegmented<UserLevel>(
            key: const Key('admin.user.level'),
            segments: [
              for (final level in u.levels)
                CsSegment(
                  value: level,
                  label: levelLabel(l, level),
                  key: Key('admin.user.level.${level.name}'),
                ),
            ],
            selected: _level,
            onChanged: (v) => setState(() => _level = v),
          ),
          const SizedBox(height: CsSpace.s16),
        ],
        CsButton(
          key: const Key('admin.user.add'),
          label: l.adminAddAction,
          onPressed: _submit,
        ),
      ],
    );
  }
}

/// A sheet with one field that must be an IPv4 address (or a port).
Future<String?> showAdminFieldSheet(
  BuildContext context, {
  required String title,
  required String label,
  required String initial,
  required bool Function(String v) valid,
  required String problem,
  bool port = false,
  Key? fieldKey,
}) => showCsSheet<String>(
  context,
  title: title,
  builder: (_) => _FieldForm(
    label: label,
    initial: initial,
    valid: valid,
    problem: problem,
    port: port,
    fieldKey: fieldKey,
  ),
);

class _FieldForm extends StatefulWidget {
  const _FieldForm({
    required this.label,
    required this.initial,
    required this.valid,
    required this.problem,
    required this.port,
    this.fieldKey,
  });

  final String label;
  final String initial;
  final bool Function(String v) valid;
  final String problem;
  final bool port;
  final Key? fieldKey;

  @override
  State<_FieldForm> createState() => _FieldFormState();
}

class _FieldFormState extends State<_FieldForm> {
  late final _text = TextEditingController(text: widget.initial);
  var _tried = false;

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  void _submit() {
    if (!widget.valid(_text.text.trim())) {
      setState(() => _tried = true);
      return;
    }
    Navigator.of(context).pop(_text.text.trim());
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      children: [
        TextField(
          key: widget.fieldKey,
          controller: _text,
          autofocus: true,
          autocorrect: false,
          keyboardType: widget.port
              ? TextInputType.number
              : const TextInputType.numberWithOptions(decimal: true),
          inputFormatters: [
            FilteringTextInputFormatter.allow(
              RegExp(widget.port ? '[0-9]' : '[0-9.]'),
            ),
          ],
          decoration: InputDecoration(
            labelText: widget.label,
            errorText: _tried ? widget.problem : null,
          ),
          onSubmitted: (_) => _submit(),
        ),
        const SizedBox(height: CsSpace.s16),
        CsButton(
          key: const Key('admin.field.save'),
          label: l.commonSave,
          onPressed: _submit,
        ),
      ],
    );
  }
}

/// Shows the effect a write ended with.
void showAdminEffect(
  BuildContext context,
  AdminState<Object?> s, {
  String? saved,
}) {
  final l = context.l10n;
  void ok(String text) =>
      CsToast.show(context, text, kind: CsToastKind.success);
  switch (s.effect) {
    case AdminEffect.saved:
      ok(saved ?? l.adminTimeSaved);
    case AdminEffect.secured:
      ok(l.adminSecureDone);
    case AdminEffect.synced:
      ok(l.adminClockSynced);
    case AdminEffect.userAdded:
      ok(l.adminUserAdded);
    case AdminEffect.passwordSaved:
      ok(l.adminPasswordSaved);
    case AdminEffect.userDeleted:
      ok(l.adminUserDeleted);
    case AdminEffect.restarting:
      ok(l.adminRestarting);
    case AdminEffect.reset:
      ok(l.adminResetDone);
    case AdminEffect.changed:
      CsToast.show(context, l.adminTimeChanged, kind: CsToastKind.warning);
    case AdminEffect.failed:
      showAdminFailure(context, s.failure);
    case AdminEffect.checked ||
        AdminEffect.installing ||
        AdminEffect.following ||
        null:
      break;
  }
}

/// Owners and admins only (the hub agrees); others see the lock.
Widget adminGate(
  BuildContext context,
  HubRepository hub, {
  required String title,
  required Widget child,
}) {
  if (hub.role.manages) return child;
  return Scaffold(
    appBar: CsAppBar(title: Text(title)),
    body: CsEmptyState(icon: CsIcons.lock, title: context.l10n.adminOwnerOnly),
  );
}
