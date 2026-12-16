import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/desktop/desktop_shell.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/widgets/device_icon.dart';
import 'package:camstead/core/widgets/hub_offline.dart';
import 'package:camstead/core/widgets/hub_status.dart';
import 'package:camstead/features/admin/admin_routes.dart';
import 'package:camstead/features/homes/presentation/cubit/account_link_cubit.dart';
import 'package:camstead/features/homes/presentation/widgets/hub_homes_rows.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/onboarding/presentation/widgets/os_prompts.dart';
import 'package:camstead/features/pairing/presentation/widgets/move_cameras_row.dart';
import 'package:camstead/features/plans/presentation/screens/get_more_sheet.dart';
import 'package:camstead/features/settings/presentation/cubit/cloud_alerts_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/hub_settings_cubit.dart';
import 'package:camstead/features/settings/presentation/cubit/use_as_hub_cubit.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/features/sharing/presentation/widgets/role_labels.dart';
import 'package:camstead/features/sharing/sharing_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';
import 'package:intl/intl.dart';

class HubSettingsScreen extends StatelessWidget {
  const HubSettingsScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final onPhone = isPhoneHub(
        GetIt.I<PhoneHub>(),
        GetIt.I<HubSessions>().activeHub?.id,
      );
      // The account's side of the hub (contracts/homes.md): a real hub of
      // the home, in a build with Camstead accounts.
      final homes = GetIt.I<Env>().accountsEnabled && !hub.isDemo && !onPhone;
      return MultiBlocProvider(
        providers: [
          BlocProvider(
            create: (_) {
              final cubit = GetIt.I<HubSettingsCubit>(param1: hub);
              unawaited(cubit.load());
              return cubit;
            },
          ),
          if (homes && hub.role == HubRole.owner)
            BlocProvider(
              create: (_) =>
                  GetIt.I<AccountLinkCubit>(param1: hub)..load().ignore(),
            ),
          // The hub inside the app: "Use as hub" and "Away alerts".
          if (isPhoneHub(
            GetIt.I<PhoneHub>(),
            GetIt.I<HubSessions>().activeHub?.id,
          )) ...[
            BlocProvider(
              create: (_) {
                final cubit = GetIt.I<UseAsHubCubit>(param1: hub);
                unawaited(cubit.load());
                return cubit;
              },
            ),
            BlocProvider(
              create: (_) {
                final cubit = GetIt.I<CloudAlertsCubit>(param1: hub);
                unawaited(cubit.load());
                return cubit;
              },
            ),
          ],
        ],
        child: HubSettingsView(homes: homes),
      );
    },
  );
}

/// Settings → Hub: name, version, paired phones, invite family, forget. On
/// the hub inside the app, "Use as hub" (Android) makes it the hub of the
/// home; until then it shows only what a phone's own hub needs.
class HubSettingsView extends StatelessWidget {
  const HubSettingsView({this.homes = false, super.key});

  /// The account rows (owner: Account and Backup; owners and admins:
  /// Alert history), with an [AccountLinkCubit] from the context for
  /// owners.
  final bool homes;

  Future<void> _rename(
    BuildContext context,
    String current, {
    required bool phone,
  }) async {
    final l = context.l10n;
    final cubit = context.read<HubSettingsCubit>();
    final name = await showCsTextSheet(
      context,
      title: phone ? l.commonRename : l.settingsRenameHub,
      label: l.commonName,
      actionLabel: l.commonSave,
      initial: current,
      fieldKey: const Key('hub.nameField'),
      actionKey: const Key('hub.nameSave'),
    );
    if (name != null) await cubit.rename(name);
  }

  Future<void> _useAsHub(BuildContext context, {required bool on}) async {
    final l = context.l10n;
    final cubit = context.read<UseAsHubCubit>();
    final settings = context.read<HubSettingsCubit>();
    final computer = PlatformCaps.current.desktop;
    final ok = await showCsConfirm(
      context,
      title: on
          ? (computer ? l.desktopHubTurnOnTitle : l.settingsUseAsHubTitle)
          : l.settingsUseAsHubOffTitle,
      helper: on
          ? (computer ? l.desktopHubTurnOnHelper : l.settingsUseAsHubHelper)
          : (computer
                ? l.desktopUseAsHubOffHelper
                : l.settingsUseAsHubOffHelper),
      confirmLabel: on ? l.settingsTurnOn : l.settingsTurnOff,
      cancelLabel: l.commonCancel,
      destructive: !on,
      confirmKey: const Key('hub.confirmUseAsHub'),
    );
    if (!ok || !context.mounted) return;
    if (!on) {
      await cubit.turnOff();
      await settings.load();
      return;
    }
    // A computer: says why before Windows or macOS asks.
    if (!await explainOsPrompt(context) || !context.mounted) return;
    final chooseAway = await cubit.turnOn();
    await settings.load();
    // As after pairing: how other phones reach it away from home.
    if (chooseAway && context.mounted) {
      unawaited(() async {
        await context.push(SettingsPaths.away);
        await settings.load();
      }());
    }
  }

  Future<void> _awayAlerts(BuildContext context, {required bool on}) async {
    final l = context.l10n;
    final cubit = context.read<CloudAlertsCubit>();
    if (on) {
      final ok = await showCsConfirm(
        context,
        title: l.settingsAwayAlertsTitle,
        helper: l.settingsAwayAlertsHelper,
        confirmLabel: l.settingsTurnOn,
        cancelLabel: l.commonCancel,
        destructive: false,
        confirmKey: const Key('hub.confirmAwayAlerts'),
      );
      if (!ok || !context.mounted) return;
    }
    await cubit.setEnabled(enabled: on);
  }

  Future<void> _forget(BuildContext context, {required bool onPhone}) async {
    final l = context.l10n;
    final sessions = GetIt.I<HubSessions>();
    final computer = PlatformCaps.current.desktop;
    final ok = await showCsConfirm(
      context,
      title: switch ((onPhone, computer)) {
        (true, true) => l.desktopHubForgetTitle,
        (true, false) => l.settingsPhoneForgetTitle,
        (false, _) => l.settingsForgetTitle,
      },
      helper: switch ((onPhone, computer)) {
        (true, true) => l.desktopHubForgetHelper,
        (true, false) => l.settingsPhoneForgetHelper,
        (false, _) => l.settingsForgetHelper,
      },
      confirmLabel: onPhone ? l.settingsPhoneForget : l.settingsForget,
      cancelLabel: l.commonCancel,
      confirmKey: const Key('hub.confirmForget'),
    );
    if (!ok || !context.mounted) return;
    if (sessions.isDemo) {
      await sessions.leaveDemo();
    } else {
      final id = sessions.activeHub?.id;
      if (id != null) await sessions.forget(id);
      // The hub inside the app goes with its cameras and their passwords.
      if (onPhone) await GetIt.I<PhoneHub>().erase();
    }
    if (context.mounted) {
      context.go(sessions.hasHub ? AppRoutes.cameras : AppRoutes.welcome);
    }
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<HubSettingsCubit>();
    final owner = cubit.role == HubRole.owner;
    final manages = cubit.role.manages;
    final sessions = GetIt.I<HubSessions>();
    final phone = GetIt.I<PhoneHub>();
    final onPhone = isPhoneHub(phone, sessions.activeHub?.id);
    final asHub = onPhone
        ? context.watch<UseAsHubCubit>().state
        : const UseAsHubState();
    final alerts = onPhone
        ? context.watch<CloudAlertsCubit>().state
        : const CloudAlertsState();
    // The phone's own hub, before "Use as hub": no people, no away access.
    final phoneOnly = onPhone && !asHub.on;
    // A computer as the hub (ADR 0109): its tray, login item and sleep in
    // place of Android's battery.
    final computer = PlatformCaps.current.desktop;
    final locale = Localizations.localeOf(context).toString();
    final now = GetIt.I<AppClock>().now();
    final view = BlocConsumer<HubSettingsCubit, HubSettingsState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        HubSettingsEffect.renamed => CsToast.show(
          context,
          l.settingsRenamed,
          kind: CsToastKind.success,
        ),
        HubSettingsEffect.deviceRemoved => CsToast.show(
          context,
          l.settingsDeviceRemoved,
          kind: CsToastKind.success,
        ),
        HubSettingsEffect.failed => showFailure(context, s.failure),
        null => null,
      },
      builder: (context, s) {
        final hub = s.hub;
        return Scaffold(
          // Phone only: Settings calls this page "This phone".
          appBar: CsAppBar(
            title: Text(
              !phoneOnly
                  ? l.settingsHub
                  : computer
                  ? l.desktopHubThisComputer
                  : l.commonThisPhone,
            ),
          ),
          body: ListView(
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
              // Its library doesn't load here: no Use as hub, nothing runs.
              if (onPhone && phone.unsupported)
                CsNotice(
                  !computer
                      ? l.commonPhoneCantRunHub
                      : phone.needsKeyring
                      ? l.desktopHubNeedsKeyring
                      : l.desktopHubCantRun,
                  icon: computer ? CsIcons.desktop : CsIcons.deviceMobile,
                  key: const Key('hub.phoneUnsupported'),
                ),
              // GNOME without the AppIndicator extension shows no tray:
              // the window still hides when closed.
              if (onPhone && computer && asHub.on && !asHub.tray)
                CsNotice(
                  l.desktopHubNoTray,
                  icon: CsIcons.info,
                  key: const Key('hub.noTray'),
                ),
              // Cameras still on this phone's own hub move here any time
              // (ADR 0018), not only right after pairing.
              // How the hub is reached, whatever loads (ADR 0121); "Can't
              // reach hub" says this page is this phone's copy (ADR 0120).
              if (!onPhone) HubStatusRow(hub: cubit.repository),
              if (!onPhone) const MoveCamerasRow(),
              if (s.loading && hub == null)
                CsSkeleton(height: 180, radius: t.radii.cardBr)
              else
                CsGroup(
                  children: [
                    CsRow(
                      key: const Key('hub.name'),
                      icon: CsIconsFill.houseLine,
                      title: l.commonName,
                      value: hub?.name ?? sessions.activeHub?.name,
                      onTap: owner && hub != null
                          ? () => unawaited(
                              _rename(context, hub.name, phone: phoneOnly),
                            )
                          : null,
                    ),
                    CsRow(
                      icon: CsIconsFill.shieldCheck,
                      title: l.settingsRole,
                      value: roleLabel(l, cubit.role),
                    ),
                    if (hub != null)
                      CsRow(
                        icon: CsIconsFill.info,
                        title: l.settingsVersion,
                        value: hub.version,
                      ),
                    if (manages)
                      CsRow(
                        key: const Key('hub.activity'),
                        icon: CsIconsFill.clockCounterClockwise,
                        title: l.settingsActivity,
                        onTap: () =>
                            unawaited(context.push(SettingsPaths.activity)),
                      ),
                    // Camera time from the hub (ADR 0043).
                    if (manages)
                      CsRow(
                        key: const Key('hub.cameraTime'),
                        icon: CsIconsFill.clock,
                        title: l.timeP2pHubTitle,
                        onTap: () =>
                            unawaited(context.push(AdminPaths.hubTime)),
                      ),
                    // Through the helper there is no direct address to show,
                    // and the hub inside the app has none of its own.
                    if (!onPhone &&
                        sessions.activeHub?.lastAddress != null &&
                        s.route != HubRoute.relay)
                      CsRow(
                        icon: CsIconsFill.wifiHigh,
                        title: l.settingsAddress,
                        value: sessions.activeHub!.lastAddress.toString(),
                      ),
                    if (onPhone && owner && phone.canBeHome) ...[
                      CsRow(
                        key: const Key('hub.useAsHub'),
                        icon: CsIconsFill.broadcast,
                        title: l.settingsUseAsHub,
                        subtitle: asHub.lan.isEmpty
                            ? null
                            : hostOf(asHub.lan.first),
                        value: asHub.on ? l.settingsOn : l.settingsOff,
                        onTap: asHub.busy
                            ? null
                            : () =>
                                  unawaited(_useAsHub(context, on: !asHub.on)),
                      ),
                      if (!asHub.on)
                        CsRow(
                          key: const Key('hub.awayAlerts'),
                          icon: CsIconsFill.bellRinging,
                          title: l.settingsAwayAlerts,
                          subtitle: switch (alerts.summary) {
                            CloudAlertsSummary.home => l.settingsAwayAlertsHome,
                            CloudAlertsSummary.noPhone =>
                              l.settingsAwayAlertsNoPhone,
                            CloudAlertsSummary.failed =>
                              l.settingsAwayAlertsFailed,
                            CloudAlertsSummary.unsupported =>
                              l.settingsAwayAlertsUnsupported,
                            CloudAlertsSummary.off ||
                            CloudAlertsSummary.armed => null,
                          },
                          value: alerts.enabled ? l.settingsOn : l.settingsOff,
                          onTap: alerts.busy
                              ? null
                              : () => unawaited(
                                  _awayAlerts(context, on: !alerts.enabled),
                                ),
                        ),
                      if (asHub.on && !computer)
                        CsRow(
                          key: const Key('hub.battery'),
                          icon: CsIconsFill.batteryCharging,
                          title: l.settingsBattery,
                          value: asHub.batteryUnrestricted
                              ? l.settingsBatteryUnrestricted
                              : l.settingsBatteryOptimized,
                          onTap: () => unawaited(
                            context.read<UseAsHubCubit>().openBatterySettings(),
                          ),
                        ),
                      if (asHub.on && computer) ...[
                        CsRow(
                          key: const Key('hub.openAtLogin'),
                          icon: CsIconsFill.power,
                          title: l.desktopHubOpenAtLogin,
                          value: switch (asHub.loginItem) {
                            LoginItemState.on => l.settingsOn,
                            LoginItemState.needsApproval =>
                              l.desktopHubNeedsApproval,
                            LoginItemState.off => l.settingsOff,
                            LoginItemState.unavailable ||
                            null => l.desktopHubUnavailable,
                          },
                          onTap:
                              asHub.loginItem == null ||
                                  asHub.loginItem == LoginItemState.unavailable
                              ? null
                              : () => unawaited(
                                  context
                                      .read<UseAsHubCubit>()
                                      .toggleOpenAtLogin(),
                                ),
                        ),
                        CsSwitchRow(
                          key: const Key('hub.keepAwake'),
                          icon: CsIconsFill.moon,
                          title: l.desktopHubKeepAwake,
                          subtitle: asHub.keepAwake
                              ? l.desktopHubKeepAwakeHelper
                              : l.desktopHubKeepAwakeOffHelper,
                          value: asHub.keepAwake,
                          onChanged: (on) => unawaited(
                            context.read<UseAsHubCubit>().setKeepAwake(on: on),
                          ),
                        ),
                        if (asHub.incoming case final allowed?)
                          CsRow(
                            key: const Key('hub.firewall'),
                            icon: CsIconsFill.shieldCheck,
                            title: l.desktopHubFirewall,
                            // The rules are Private-only: on a Public
                            // network phones still can't reach it.
                            subtitle: l.desktopHubFirewallPrivate,
                            value: allowed
                                ? l.desktopHubFirewallAllowed
                                : l.desktopHubFirewallBlocked,
                            onTap: allowed
                                ? null
                                : () async {
                                    // Says why before Windows asks.
                                    final cubit = context.read<UseAsHubCubit>();
                                    if (await explainOsPrompt(context)) {
                                      await cubit.allowIncoming();
                                    }
                                  },
                          ),
                        CsRow(
                          key: const Key('hub.pairPhone'),
                          icon: CsIconsFill.qrCode,
                          title: l.desktopHubPairPhone,
                          onTap: () =>
                              unawaited(context.push(SettingsPaths.pairPhone)),
                        ),
                      ],
                    ],
                    // A setting on the hub: shown offline with what this
                    // phone kept, changed only while the hub answers.
                    if ((hub != null || s.offline) &&
                        !cubit.isDemo &&
                        !phoneOnly)
                      CsRow(
                        key: const Key('hub.away'),
                        icon: CsIconsFill.globe,
                        title: l.settingsAway,
                        // What it runs on is one tap in.
                        value: hub == null
                            ? l.linkOffline
                            : awayWorks(l, hub, s.cloud),
                        onTap: !owner
                            ? null
                            : s.offline
                            ? () => CsToast.show(
                                context,
                                l.offlineChangeAtHome,
                                kind: CsToastKind.info,
                              )
                            : () => unawaited(() async {
                                await context.push(SettingsPaths.away);
                                await cubit.load();
                              }()),
                      ),
                    if (hub != null && !cubit.isDemo && !phoneOnly) ...[
                      if (s.relay case final relay?
                          when relay.state != RelayState.unavailable)
                        CsRow(
                          key: const Key('hub.relay'),
                          icon: CsIconsFill.arrowsDownUp,
                          title: l.settingsRelay,
                          subtitle: relay.resetsAt == null
                              ? null
                              : l.settingsRelayResets(
                                  DateFormat.MMMd(locale)
                                      .format(relay.resetsAt!.toUtc()),
                                ),
                          value: switch (relay.state) {
                            RelayState.limited => l.settingsRelayLimited,
                            RelayState.paused => l.settingsRelayPaused,
                            _ => l.settingsRelayUsage(
                              formatBytes(relay.usedBytes ?? 0),
                              formatBytes(relay.limitBytes ?? 0),
                            ),
                          },
                          // Nearly or all used: the owner can get more
                          // (ADR 0016).
                          onTap:
                              owner &&
                                  !cubit.isDemo &&
                                  GetIt.I<Env>().accountsEnabled &&
                                  (relay.state == RelayState.warning ||
                                      relay.state == RelayState.limited)
                              ? () => unawaited(
                                  showGetMoreSheet(context, relay: relay),
                                )
                              : null,
                        ),
                      if (homes && owner && !s.offline) ...const [
                        HubAccountRow(),
                        HubBackupRow(),
                      ],
                      if (homes && manages && !s.offline) const HubHistoryRow(),
                    ],
                    // The account's side goes through the hub: dimmed, not
                    // gone, while it can't be reached (ADR 0121).
                    if (s.offline && !cubit.isDemo && !phoneOnly) ...[
                      if (homes && owner) ...[
                        HubNeededRow(
                          key: const Key('hub.account'),
                          hub: cubit.repository,
                          icon: CsIconsFill.userCircleCheck,
                          title: l.homesAccount,
                        ),
                        HubNeededRow(
                          key: const Key('hub.backup'),
                          hub: cubit.repository,
                          icon: CsIconsFill.cloudArrowUp,
                          title: l.homesBackup,
                        ),
                      ],
                      if (homes && manages)
                        HubNeededRow(
                          key: const Key('hub.history'),
                          hub: cubit.repository,
                          icon: CsIconsFill.bellSimpleRinging,
                          title: l.homesHistory,
                        ),
                    ],
                  ],
                ),
              if (onPhone) ...[
                CsFootnote(
                  asHub.on
                      ? (computer
                            ? l.desktopHubFootnote
                            : l.settingsUseAsHubFootnote)
                      : l.settingsPhoneHubFootnote,
                ),
                const SizedBox(height: CsSpace.s16),
                CsButton.secondary(
                  key: const Key('hub.moveToHub'),
                  label: l.settingsMoveToHub,
                  icon: CsIconsBold.qrCode,
                  onPressed: () => unawaited(context.push(HubSetupPaths.root)),
                ),
              ],
              CsSectionHeader(title: l.sharingPeople),
              // Phone only (2026-12-05):
              // sharing is there once a hub is, so the guide to one.
              if (phoneOnly)
                CsGroup(
                  children: [
                    CsRow(
                      key: const Key('hub.inviteNeedsHub'),
                      icon: CsIconsFill.userPlus,
                      title: l.settingsInvite,
                      subtitle: l.settingsHubOnlyBadge,
                      onTap: () => unawaited(context.push(HubSetupPaths.root)),
                    ),
                  ],
                )
              else if (s.devices.isEmpty && s.loading)
                CsSkeleton(height: 120, radius: t.radii.cardBr)
              // Offline with nobody kept: never an empty group (ADR 0120).
              else if (s.devices.isEmpty && s.offline)
                HubOfflineState(onRetry: () => unawaited(cubit.load()))
              else
                CsGroup(
                  children: [
                    // Phones asking to join (ADR 0107).
                    if (manages && s.requests.isNotEmpty)
                      CsRow(
                        key: const Key('hub.requests'),
                        icon: CsIconsFill.userPlus,
                        title: l.pairRequestsTitle,
                        value: l.pairRequestsCount(s.requests.length),
                        onTap: () => unawaited(() async {
                          await context.push(SharingPaths.requests);
                          await cubit.load();
                        }()),
                      ),
                    for (final d in s.devices)
                      CsRow(
                        key: Key('device.${d.id}'),
                        icon: deviceIcon(d.platform),
                        title: d.current
                            ? l.settingsDeviceCurrent(d.name)
                            : d.name,
                        subtitle: joinDot([
                          roleLabel(l, d.role),
                          if (!d.role.manages) scopeLabel(l, d.scope, s.groups),
                          // Share device v2 (ADR 0042): live or history only,
                          // or by camera (ADR 0046).
                          ?accessLabel(l, d),
                          if (d.access == AccessState.outsideHours)
                            l.sharingOutsideHours
                          else if (d.watching.isNotEmpty)
                            l.shareDeviceWatchingNow
                          else if (d.lastSeenAt != null)
                            timeAgo(l, d.lastSeenAt!, now, locale),
                        ]),
                        onTap: manages && !d.current
                            ? () => unawaited(() async {
                                await context.push(SharingPaths.person(d.id));
                                await cubit.load();
                              }())
                            : null,
                        // Removing a person is on their own page.
                      ),
                  ],
                ),
              if (manages && !phoneOnly) ...[
                const SizedBox(height: CsSpace.s16),
                CsButton.secondary(
                  key: const Key('hub.invite'),
                  label: l.sharingInvite,
                  icon: CsIconsBold.userPlus,
                  onPressed: () => unawaited(() async {
                    await context.push(SharingPaths.invite);
                    await cubit.load();
                  }()),
                ),
              ],
              const SizedBox(height: CsSpace.s32),
              CsButton.destructive(
                key: const Key('hub.forget'),
                label: sessions.isDemo
                    ? l.settingsLeaveDemo
                    : onPhone
                    ? l.settingsPhoneForget
                    : l.settingsForget,
                onPressed: () => unawaited(_forget(context, onPhone: onPhone)),
              ),
            ],
          ),
        );
      },
    );
    if (!onPhone) return view;
    return MultiBlocListener(
      listeners: [
        BlocListener<UseAsHubCubit, UseAsHubState>(
          listenWhen: (a, b) => a.effectId != b.effectId,
          listener: (context, s) => switch (s.effect) {
            UseAsHubEffect.on => CsToast.show(
              context,
              PlatformCaps.current.desktop
                  ? l.desktopHubDone
                  : l.settingsUseAsHubDone,
              kind: CsToastKind.success,
            ),
            UseAsHubEffect.failed => showFailure(context, null),
            UseAsHubEffect.off || null => null,
          },
        ),
        BlocListener<CloudAlertsCubit, CloudAlertsState>(
          listenWhen: (a, b) => a.effectId != b.effectId,
          listener: (context, s) => switch (s.effect) {
            CloudAlertsEffect.on => CsToast.show(
              context,
              l.settingsAwayAlertsOn,
              kind: CsToastKind.success,
            ),
            CloudAlertsEffect.failed => showFailure(context, s.failure),
            null => null,
          },
        ),
      ],
      child: _OnResume(
        onResume: () =>
            unawaited(context.read<UseAsHubCubit>().refreshBattery()),
        child: view,
      ),
    );
  }
}

/// The host of a `host:port` address (`[v6]:port` too).
String hostOf(String address) {
  final colon = address.lastIndexOf(':');
  final host = colon < 0 ? address : address.substring(0, colon);
  return host.startsWith('[') && host.endsWith(']')
      ? host.substring(1, host.length - 1)
      : host;
}

/// Runs [onResume] when the app comes back (from Android's battery settings).
class _OnResume extends StatefulWidget {
  const _OnResume({required this.onResume, required this.child});
  final VoidCallback onResume;
  final Widget child;

  @override
  State<_OnResume> createState() => _OnResumeState();
}

class _OnResumeState extends State<_OnResume> {
  late final AppLifecycleListener _listener;

  @override
  void initState() {
    super.initState();
    _listener = AppLifecycleListener(onResume: () => widget.onResume());
  }

  @override
  void dispose() {
    _listener.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => widget.child;
}

/// Away from home in one word: it works through some way in, or it's off.
String awayWorks(AppLocalizations l, HubInfo hub, [CloudSettings? cloud]) =>
    awayAccess(l, hub, cloud) == l.settingsAwayOff
    ? l.settingsAwayOff
    : l.settingsAwayWorks;

/// How this hub is reached away from home: Camstead cloud, the owner's own
/// helper, their VPN, both, or not at all. [cloud] (owners) is what the hub
/// says; without it, the hub's reported helper is read.
String awayAccess(AppLocalizations l, HubInfo hub, [CloudSettings? cloud]) {
  final camstead = switch (cloud?.mode) {
    CloudMode.camstead => true,
    null => isCamsteadCloud(hub.helperUrl),
    _ => false,
  };
  if (camstead) return l.settingsAwayCamstead;
  final helper = switch (cloud?.mode) {
    CloudMode.custom => true,
    CloudMode.off => false,
    _ => helperHost(hub) != null,
  };
  final vpn = hub.vpnAddresses.isNotEmpty;
  return switch ((helper, vpn)) {
    (true, true) => l.settingsAwayBoth,
    (true, false) => l.settingsAwayHelper,
    (false, true) => l.settingsAwayVpn,
    (false, false) => l.settingsAwayOff,
  };
}

/// Camstead's hosted helpers (mycamstead.com).
bool isCamsteadCloud(String? helperUrl) {
  final host = Uri.tryParse(helperUrl ?? '')?.host ?? '';
  return host == 'mycamstead.com' || host.endsWith('.mycamstead.com');
}

/// The owner's own helper's host name (`helper.example.net`), if any.
String? helperHost(HubInfo hub, [CloudSettings? cloud]) {
  if (cloud?.mode == CloudMode.camstead || isCamsteadCloud(hub.helperUrl)) {
    return null;
  }
  final host = Uri.tryParse(hub.helperUrl ?? '')?.host ?? '';
  return host.isEmpty ? null : host;
}
