import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/phone_only.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/cameras/presentation/cubit/add_camera_cubit.dart';
import 'package:camstead/features/cameras/presentation/screens/add_camera_screen.dart';
import 'package:camstead/features/onboarding/presentation/widgets/os_prompts.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// Cameras with none yet, for owners and admins (v1 review, finding 6):
/// the network scan starts here, and what it finds shows in place. A tap
/// on one opens Add camera at its next step (the password); Add camera
/// covers everything else.
class EmptyScan extends StatelessWidget {
  const EmptyScan({required this.hub, super.key});

  final HubRepository hub;

  @override
  Widget build(BuildContext context) => BlocProvider(
    create: (_) {
      final cubit = GetIt.I<AddCameraCubit>(param1: hub);
      unawaited(cubit.discover());
      return cubit;
    },
    child: const EmptyScanView(),
  );
}

/// [EmptyScan] under an [AddCameraCubit] from the context.
class EmptyScanView extends StatelessWidget {
  const EmptyScanView({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    return BlocBuilder<AddCameraCubit, AddCameraState>(
      builder: (context, s) {
        final cubit = context.read<AddCameraCubit>();
        final searching = s.step == AddStep.discovering;
        final found = s.step == AddStep.choose && s.failure == null
            ? [
                for (final d in s.devices)
                  if (!d.added) d,
              ]
            : const <DiscoveredDevice>[];
        Future<void> open(DiscoveredDevice? device) async {
          await context.push(
            AppRoutes.addCamera,
            extra: device == null
                ? null
                : AddCameraPick(found: s.devices, device: device),
          );
          // Back from Add camera: look again (the list may have changed).
          if (!cubit.isClosed) unawaited(cubit.discover());
        }

        return Padding(
          padding: const EdgeInsets.all(CsSpace.screen),
          child: Column(
            mainAxisAlignment: MainAxisAlignment.center,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Icon(CsIconsFill.videoCamera, size: 48, color: t.colors.inkMuted),
              const SizedBox(height: CsSpace.s12),
              Text(
                l.camerasEmptyTitle,
                style: t.text.title,
                textAlign: TextAlign.center,
              ),
              const SizedBox(height: CsSpace.s4),
              Text(
                searching
                    ? l.camerasEmptyLooking
                    : found.isEmpty
                    ? l.camerasEmptyOwner
                    : l.camerasEmptyFound,
                key: const Key('cameras.emptyHelper'),
                style: t.text.body.copyWith(color: t.colors.inkMuted),
                textAlign: TextAlign.center,
              ),
              const SizedBox(height: CsSpace.s16),
              if (searching)
                Column(
                  key: const Key('cameras.emptyScanning'),
                  children: [
                    for (var i = 0; i < 2; i++) ...[
                      CsSkeleton(height: 56, radius: t.radii.cardBr),
                      const SizedBox(height: CsSpace.s8),
                    ],
                  ],
                )
              else if (found.isNotEmpty)
                CsGroup(
                  children: [
                    for (final (i, d) in found.indexed)
                      CsEntrance(
                        index: i,
                        child: CsRow(
                          key: Key('cameras.found.${d.host}'),
                          icon: CsIconsFill.videoCamera,
                          title:
                              d.name ??
                              d.model ??
                              d.brandName ??
                              l.camerasUnknown,
                          subtitle: d.brandName,
                          onTap: () => unawaited(open(d)),
                        ),
                      ),
                  ],
                ),
              const SizedBox(height: CsSpace.s16),
              Center(
                child: found.isEmpty
                    ? CsButton(
                        key: const Key('cameras.emptyAdd'),
                        label: l.camerasAdd,
                        icon: CsIconsBold.plus,
                        expand: false,
                        onPressed: () => unawaited(open(null)),
                      )
                    : CsButton.ghost(
                        key: const Key('cameras.emptyAdd'),
                        label: l.camerasOther,
                        onPressed: () => unawaited(open(null)),
                      ),
              ),
              if (_mayHaveAHome()) ...[
                const SizedBox(height: CsSpace.s12),
                const Center(child: _SignIn()),
              ],
              // macOS refused Local Network: nothing can be found.
              if (PlatformCaps.current.isMacOS && !searching && found.isEmpty)
                Center(
                  child: CsButton.ghost(
                    key: const Key('cameras.localNetwork'),
                    label: l.onboardingLocalNetworkHelp,
                    onPressed: () => unawaited(showLocalNetworkOff(context)),
                  ),
                ),
            ],
          ),
        );
      },
    );
  }
}

/// Only this device's own hub, and it has no camera: someone back on a new
/// phone who tapped "Get started" first. The first page and its "Sign in"
/// don't come back once this hub is set up (ADR 0126).
bool _mayHaveAHome() {
  final g = GetIt.I;
  return g.isRegistered<Env>() &&
      g<Env>().accountsEnabled &&
      g.isRegistered<AccountCubit>() &&
      phoneOnlyActive();
}

/// "Sign in", or "Your homes" once signed in: Settings → Account, which lists
/// the account's homes with Rejoin.
class _SignIn extends StatelessWidget {
  const _SignIn();

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocBuilder<AccountCubit, AccountState>(
      bloc: GetIt.I<AccountCubit>(),
      buildWhen: (a, b) => a.signedIn != b.signedIn,
      builder: (context, s) => CsButton.secondary(
        key: const Key('cameras.emptySignIn'),
        label: s.signedIn ? l.homesTitle : l.accountSignIn,
        expand: false,
        onPressed: () => unawaited(context.push(AccountPaths.account)),
      ),
    );
  }
}
