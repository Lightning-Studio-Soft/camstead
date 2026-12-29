import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/account/presentation/cubit/terms_cubit.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/pairing/presentation/cubit/phone_setup_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// What "Add another home" adds.
enum HomeKind { hub, phoneOnly }

/// Whether "Add another home" offers Phone only (ADR 0018 §5): a phone with
/// a hub paired, that can run the cameras itself and doesn't yet. A computer
/// finds "Use this computer" in Set up a hub, as before.
bool offersPhoneOnlyHome(HubSessions sessions) {
  final phone = GetIt.I<PhoneHub>();
  return PlatformCaps.current.mobile &&
      phone.available &&
      HubSetupPaths.addsAnother(sessions) &&
      !sessions.hubs.any((h) => isPhoneHub(phone, h.id));
}

/// "Add another home" (Settings, Switch home): a hub to pair, or the cameras
/// of a place with no hub, run by this phone. Where only a hub can be added
/// it goes straight there.
Future<void> addHome(BuildContext context) async {
  final sessions = GetIt.I<HubSessions>();
  if (!offersPhoneOnlyHome(sessions)) {
    unawaited(context.push(HubSetupPaths.pairOrGuide(sessions)));
    return;
  }
  final l = context.l10n;
  final kind = await showCsSheet<HomeKind>(
    context,
    title: l.pairingAddHome,
    scrollable: true,
    builder: (_) => const AddHomeChoices(),
  );
  if (kind == null || !context.mounted) return;
  if (kind == HomeKind.hub) {
    unawaited(context.push(AppRoutes.pair));
    return;
  }
  if (!await agreeToTermsBeforeSetup() || !context.mounted) return;
  final added = await showCsSheet<bool>(
    context,
    title: l.pairingNameHome,
    scrollable: true,
    builder: (_) => BlocProvider(
      create: (_) => thisDeviceSetup(),
      child: const NameHomeForm(),
    ),
  );
  if (added != true) return;
  // As from Welcome: back before a camera is added undoes the new home.
  final router = GetIt.I<GoRouter>()..go(AppRoutes.cameras);
  unawaited(router.push(AppRoutes.addCameraFirstRun));
}

/// The two kinds of home; the sheet closes with the one tapped.
class AddHomeChoices extends StatelessWidget {
  const AddHomeChoices({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsGroup(
      children: [
        CsRow(
          key: const Key('addHome.hub'),
          icon: CsIconsBold.qrCode,
          title: l.settingsPairHub,
          subtitle: l.pairingAddHomeHubHelper,
          onTap: () => Navigator.of(context).pop(HomeKind.hub),
        ),
        CsRow(
          key: const Key('addHome.phoneOnly'),
          icon: CsIconsFill.deviceMobile,
          title: l.pairingPhoneOnly,
          subtitle: l.pairingAddHomePhoneHelper,
          onTap: () => Navigator.of(context).pop(HomeKind.phoneOnly),
        ),
      ],
    );
  }
}

/// The new home's name, then Phone only's setup under a [PhoneSetupCubit]:
/// every hub starts as "Home", and two of them can't be told apart. The
/// sheet closes with true once the home is there.
class NameHomeForm extends StatefulWidget {
  const NameHomeForm({super.key});

  @override
  State<NameHomeForm> createState() => _NameHomeFormState();
}

class _NameHomeFormState extends State<NameHomeForm> {
  final _name = TextEditingController();

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  void _add() {
    final name = _name.text.trim();
    if (name.isEmpty) return;
    unawaited(context.read<PhoneSetupCubit>().setUp(name: name));
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocConsumer<PhoneSetupCubit, PhoneSetupState>(
      listenWhen: (a, b) => a.status != b.status,
      listener: (context, s) {
        if (s.status == PhoneSetupStatus.done) Navigator.of(context).pop(true);
        if (s.status == PhoneSetupStatus.failed) {
          CsToast.show(context, l.pairingPhoneFailed, kind: CsToastKind.error);
        }
      },
      builder: (context, s) {
        final working = s.status == PhoneSetupStatus.working;
        return PopScope(
          // The hub is starting: Back waits for it.
          canPop: !working,
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            mainAxisSize: MainAxisSize.min,
            children: [
              TextField(
                key: const Key('addHome.name'),
                controller: _name,
                autofocus: true,
                enabled: !working,
                textCapitalization: TextCapitalization.words,
                decoration: InputDecoration(labelText: l.commonName),
                onSubmitted: (_) => _add(),
              ),
              const SizedBox(height: CsSpace.s16),
              ValueListenableBuilder(
                valueListenable: _name,
                builder: (context, name, _) => CsButton(
                  key: const Key('addHome.add'),
                  label: l.pairingAddHomeAction,
                  loading: working,
                  onPressed: name.text.trim().isEmpty ? null : _add,
                ),
              ),
            ],
          ),
        );
      },
    );
  }
}
