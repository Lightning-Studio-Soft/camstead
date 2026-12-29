import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/env/env.dart';
import 'package:camstead/core/hub/hub_sessions.dart';
import 'package:camstead/core/hub/hub_status.dart';
import 'package:camstead/core/hub/phone_hub.dart';
import 'package:camstead/core/links/links.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:camstead/core/storage/local_prefs.dart';
import 'package:camstead/core/theme/appearance.dart';
import 'package:camstead/core/theme/theme_cubit.dart';
import 'package:camstead/core/updates/app_updates.dart';
import 'package:camstead/core/widgets/hub_status.dart';
import 'package:camstead/features/account/account_routes.dart';
import 'package:camstead/features/account/presentation/cubit/account_cubit.dart';
import 'package:camstead/features/alerts/alerts_paths.dart';
import 'package:camstead/features/automations/automations_routes.dart';
import 'package:camstead/features/cloud_ai/cloud_ai_routes.dart';
import 'package:camstead/features/cloud_ai/domain/ai_offer.dart';
import 'package:camstead/features/cloud_recording/cloud_recording_routes.dart';
import 'package:camstead/features/email/email_paths.dart';
import 'package:camstead/features/hub_setup/hub_setup_paths.dart';
import 'package:camstead/features/local_ai/local_ai_paths.dart';
import 'package:camstead/features/local_ai/presentation/widgets/local_ai_name.dart';
import 'package:camstead/features/lock/lock_routes.dart';
import 'package:camstead/features/onboarding/presentation/cubit/setup_guide_cubit.dart';
import 'package:camstead/features/pairing/presentation/widgets/add_home.dart';
import 'package:camstead/features/plans/presentation/widgets/plan_row.dart';
import 'package:camstead/features/settings/presentation/widgets/needs_hub_sheet.dart';
import 'package:camstead/features/settings/settings_panes.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

/// The Settings tab: Account, Appearance, Hub, Cameras, About. On a wide
/// window a row's page opens beside the list ([CsListDetail], ADR 0108).
class SettingsScreen extends StatelessWidget {
  const SettingsScreen({super.key});

  @override
  Widget build(BuildContext context) => BlocProvider(
    // A wide window opens Appearance beside the list rather than asking to
    // pick a row, as Cameras opens a camera; once closed, the pane asks.
    create: (_) => CsSelection<String>(
      CsListDetail.twoPanes(context) ? SettingsPaths.appearance : null,
    ),
    child: const SettingsPanes(),
  );
}

/// The rows and, on a wide window, the open row's page beside them
/// ([CsListDetail]); the pick is the [CsSelection] above.
class SettingsPanes extends StatelessWidget {
  const SettingsPanes({this.pages, super.key});

  /// The pages beside the list; [settingsPanes] by default (goldens give
  /// seeded ones).
  final Map<String, Widget Function()>? pages;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final pick = context.watch<CsSelection<String>>();
    final path = pick.state;
    final page = (pages ?? settingsPanes)[path];
    return CsListDetail(
      list: const SettingsList(),
      detail: page == null
          ? null
          : KeyedSubtree(key: ValueKey('pane.settings.$path'), child: page()),
      empty: CsEmptyState(
        key: const Key('settings.pickOne'),
        icon: CsIconsFill.gear,
        title: l.panesSettingsTitle,
        helper: l.panesSettingsHelper,
      ),
      onClose: ([_]) => pick.clear(),
    );
  }
}

/// A Settings row's page: beside the list on a wide window when it has one
/// ([settingsPanes]), else pushed as on a phone (and the pick cleared, so a
/// window that widens under the page shows no double).
void openSettingsPage(BuildContext context, String path) {
  final pick = context.read<CsSelection<String>?>();
  final two = CsListDetail.twoPanes(context);
  if (pick != null && two && settingsPanes.containsKey(path)) {
    pick.select(path);
    return;
  }
  if (!two) pick?.clear();
  unawaited(context.push(path));
}

/// The rows ([SettingsScreen]).
class SettingsList extends StatelessWidget {
  const SettingsList({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final themes = context.watch<ThemeCubit>().state;
    final sessions = GetIt.I<HubSessions>();
    // Cloud AI only when the cloud offers it (ADR 0116).
    final aiOffer = GetIt.I.isRegistered<AiOffer>() ? GetIt.I<AiOffer>() : null;
    final phone = GetIt.I<PhoneHub>();
    // This phone is the home's always-on hub (Use as hub).
    final homePhone = isPhoneHub(phone, sessions.activeHub?.id) && phone.home;
    // Phone only: the hub runs inside the app, only while it's open.
    final needsHub = phoneOnly();
    // The page open beside the list (two panes).
    final picked = context.watch<CsSelection<String>?>()?.state;
    final open = CsListDetail.twoPanes(context) ? picked : null;
    final themeName = themes.selectedId == Appearance.auto
        ? l.settingsThemeAuto
        : themes.active.name;
    // A computer's "Update available" (ADR 0109): the site names a newer
    // release for this OS.
    final updates = GetIt.I.isRegistered<AppUpdates>()
        ? GetIt.I<AppUpdates>()
        : null;
    return Scaffold(
      body: SafeArea(
        left: false,
        right: false,
        bottom: false,
        child: ListenableBuilder(
          listenable: Listenable.merge([sessions, updates, ?aiOffer]),
          builder: (context, _) => ListView(
            key: const Key('settings.list'),
            padding: CsLayout.inset(
              context,
              const EdgeInsets.fromLTRB(
                CsSpace.screen,
                CsSpace.s12,
                CsSpace.screen,
                CsSpace.s32,
              ),
            ),
            children: [
              Text(l.settingsTitle, style: t.text.display),
              const SizedBox(height: CsSpace.s16),
              CsEntrance(
                child: CsGroup(
                  children: [
                    if (GetIt.I<Env>().accountsEnabled) ...const [
                      _AccountRow(),
                      PlanRow(rowKey: Key('settings.plus'), settings: true),
                    ],
                    CsRow(
                      key: const Key('settings.appearance'),
                      icon: CsIconsFill.palette,
                      title: l.settingsAppearance,
                      value: themeName,
                      selected: open == SettingsPaths.appearance,
                      onTap: () =>
                          openSettingsPage(context, SettingsPaths.appearance),
                    ),
                    CsRow(
                      key: const Key('settings.appLock'),
                      icon: CsIconsFill.lockKey,
                      title: l.lockTitle,
                      selected: open == LockPaths.settings,
                      onTap: () =>
                          openSettingsPage(context, LockPaths.settings),
                    ),
                  ],
                ),
              ),
              CsSectionHeader(
                title: needsHub && !PlatformCaps.current.desktop
                    ? l.settingsHubSectionPhone
                    : l.settingsHubSection,
              ),
              CsEntrance(
                index: 1,
                child: CsGroup(
                  children: [
                    // How the hub is reached now (ADR 0121): its dot and a
                    // short word, the name under the title.
                    HubStatusBuilder(
                      hub: needsHub || homePhone || sessions.isDemo
                          ? null
                          : sessions.active,
                      builder: (context, status) => SettingsHubRow(
                        status: status,
                        name: sessions.activeHub?.name,
                        demo: sessions.isDemo,
                        needsHub: needsHub,
                        selected: open == SettingsPaths.hub,
                        onTap: () =>
                            openSettingsPage(context, SettingsPaths.hub),
                      ),
                    ),
                    // Any role: what this phone hears about (Away alerts
                    // too, on the hub inside the app).
                    CsRow(
                      key: const Key('settings.alerts'),
                      icon: CsIconsFill.bell,
                      title: l.alertsTitle,
                      selected: open == AlertsPaths.alerts,
                      onTap: () =>
                          openSettingsPage(context, AlertsPaths.alerts),
                    ),
                    // Reopens "Finish setting up" on Cameras home.
                    if (!sessions.isDemo && sessions.activeHub != null)
                      CsRow(
                        key: const Key('settings.setupGuide'),
                        icon: CsIconsFill.listChecks,
                        title: l.onboardingSettingsRow,
                        onTap: () async {
                          final id = sessions.activeHub!.id;
                          await SetupGuideCubit.reopen(
                            GetIt.I<LocalPrefs>(),
                            id,
                          );
                          if (context.mounted) context.go(AppRoutes.cameras);
                        },
                      ),
                    // The hub's own email (features/email), the owner's:
                    // in Phone only, marked like the others below.
                    if (sessions.active?.role == HubRole.owner)
                      CsRow(
                        key: const Key('settings.email'),
                        icon: CsIconsFill.envelopeSimple,
                        title: l.emailHubTitle,
                        subtitle: needsHub
                            ? l.settingsHubOnlyBadge
                            : l.emailHubSettingsHint,
                        selected: open == EmailPaths.hub,
                        onTap: () => needsHub
                            ? unawaited(showNeedsHub(context, HubOnly.email))
                            : openSettingsPage(context, EmailPaths.hub),
                      ),
                    // Home & Away, Clip storage and Cloud recording run on a
                    // hub that stays on at home. In Phone only (the hub
                    // inside the app, only while it's open) they show,
                    // marked, and say why; as the home's hub (Use as hub) the
                    // phone keeps them hidden as before.
                    if ((sessions.active?.role.controls ?? false) && !homePhone)
                      CsRow(
                        key: const Key('settings.homeAway'),
                        icon: CsIconsFill.shieldCheck,
                        title: l.settingsHomeAway,
                        subtitle: needsHub ? l.settingsHubOnlyBadge : null,
                        selected: open == SettingsPaths.homeAway,
                        onTap: () => needsHub
                            ? unawaited(showNeedsHub(context, HubOnly.homeAway))
                            : openSettingsPage(context, SettingsPaths.homeAway),
                      ),
                    // Automations (ADR 0038): owners and admins; in Phone
                    // only they run while the app is open, and say so.
                    if (sessions.active?.role.manages ?? false)
                      CsRow(
                        key: const Key('settings.automations'),
                        icon: CsIconsFill.flowArrow,
                        title: l.automationsTitle,
                        subtitle: needsHub
                            ? l.automationsPhoneNote
                            : l.automationsSettingsHint,
                        selected: open == AutomationsPaths.list,
                        onTap: () =>
                            openSettingsPage(context, AutomationsPaths.list),
                      ),
                    if ((sessions.active?.role.manages ?? false) && !homePhone)
                      CsRow(
                        key: const Key('settings.storage'),
                        icon: CsIconsFill.hardDrives,
                        title: l.settingsClipStorage,
                        subtitle: needsHub
                            ? l.settingsHubOnlyBadge
                            : l.settingsClipStorageHint,
                        selected: open == SettingsPaths.storage,
                        onTap: () => needsHub
                            ? unawaited(
                                showNeedsHub(context, HubOnly.clipStorage),
                              )
                            : openSettingsPage(context, SettingsPaths.storage),
                      ),
                    // The hub's free local AI (ADR 0113): on any hub, the
                    // hub inside the app too (detection on event pictures).
                    if (sessions.active?.role.manages ?? false)
                      CsRow(
                        key: const Key('settings.localAi'),
                        icon: CsIconsFill.sparkle,
                        // One name everywhere (localAiName).
                        title: localAiName(l),
                        subtitle: l.localAiRowHint,
                        selected: open == LocalAiPaths.settings,
                        onTap: () =>
                            openSettingsPage(context, LocalAiPaths.settings),
                      ),
                    // Plans belong to the owner's account (ADR 0016).
                    if (GetIt.I<Env>().accountsEnabled &&
                        sessions.active?.role == HubRole.owner &&
                        !homePhone)
                      CsRow(
                        key: const Key('settings.cloudRecording'),
                        icon: CsIconsFill.cloudArrowUp,
                        title: l.cloudRecordingTitle,
                        // Phone only: the cameras upload themselves (ADR 0034).
                        subtitle: needsHub
                            ? l.cloudRecordingSelfUploading
                            : l.cloudRecordingSettingsHint,
                        selected: open == CloudRecordingPaths.overview,
                        onTap: () => openSettingsPage(
                          context,
                          CloudRecordingPaths.overview,
                        ),
                      ),
                    // Cloud AI (ADR 0116): the account's, switched per home.
                    if (GetIt.I<Env>().accountsEnabled &&
                        (aiOffer?.offered ?? false) &&
                        sessions.active?.role == HubRole.owner)
                      CsRow(
                        key: const Key('settings.cloudAi'),
                        icon: CsIconsFill.sparkle,
                        title: l.cloudAiTitle,
                        subtitle: l.cloudAiSettingsHint,
                        selected: open == CloudAiPaths.settings,
                        onTap: () =>
                            openSettingsPage(context, CloudAiPaths.settings),
                      ),
                    CsRow(
                      key: const Key('settings.cameras'),
                      icon: CsIconsFill.videoCamera,
                      title: l.settingsCameras,
                      selected: open == SettingsPaths.cameras,
                      onTap: () =>
                          openSettingsPage(context, SettingsPaths.cameras),
                    ),
                    CsRow(
                      key: const Key('settings.pair'),
                      // A hub paired: this adds another home. None at home
                      // yet: the guide first (2026-12-05).
                      icon: HubSetupPaths.addsAnother(sessions)
                          ? CsIconsBold.plus
                          : CsIconsBold.qrCode,
                      title: HubSetupPaths.addsAnother(sessions)
                          ? l.pairingAddHome
                          : l.settingsPairHub,
                      onTap: () => unawaited(addHome(context)),
                    ),
                    if (sessions.isDemo)
                      CsRow(
                        key: const Key('settings.leaveDemo'),
                        icon: CsIconsBold.signOut,
                        title: l.settingsLeaveDemo,
                        destructive: true,
                        onTap: () async {
                          await sessions.leaveDemo();
                          if (context.mounted && !sessions.hasHub) {
                            context.go(AppRoutes.welcome);
                          }
                        },
                      ),
                  ],
                ),
              ),
              CsSectionHeader(title: l.settingsAboutSection),
              CsEntrance(
                index: 2,
                child: CsGroup(
                  children: [
                    if (updates?.available case final update?)
                      CsRow(
                        key: const Key('settings.update'),
                        icon: CsIconsFill.arrowCircleUp,
                        title: l.desktopUpdateAvailable,
                        value: update.version,
                        onTap: () =>
                            unawaited(Links.openExternal(SiteLinks.download)),
                      ),
                    CsRow(
                      key: const Key('settings.about'),
                      icon: CsIconsFill.info,
                      title: l.settingsAbout,
                      selected: open == SettingsPaths.about,
                      onTap: () =>
                          openSettingsPage(context, SettingsPaths.about),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Settings → Account, with the signed-in email or "Sign in".
class _AccountRow extends StatelessWidget {
  const _AccountRow();

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocBuilder<AccountCubit, AccountState>(
      bloc: GetIt.I<AccountCubit>(),
      builder: (context, s) => CsRow(
        key: const Key('settings.account'),
        icon: CsIconsFill.userCircle,
        title: l.accountTitle,
        value: s.account == null
            ? l.accountSignIn
            : s.account!.email ?? s.account!.displayName,
        selected:
            CsListDetail.twoPanes(context) &&
            context.watch<CsSelection<String>?>()?.state ==
                AccountPaths.account,
        onTap: () => openSettingsPage(context, AccountPaths.account),
      ),
    );
  }
}

/// Settings → Hub's row in the list: how the hub is reached, as a dot and
/// a short word, the hub's name under the title (ADR 0121). The demo says
/// Demo; Phone only names this phone and says what it is.
class SettingsHubRow extends StatelessWidget {
  const SettingsHubRow({
    required this.status,
    required this.name,
    required this.onTap,
    this.demo = false,
    this.needsHub = false,
    this.selected = false,
    super.key,
  });

  /// Null: the demo, or the hub inside this app.
  final HubStatus? status;
  final String? name;
  final VoidCallback onTap;
  final bool demo;
  final bool needsHub;
  final bool selected;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final s = status;
    return CsRow(
      key: const Key('settings.hub'),
      icon: CsIconsFill.houseLine,
      title: !needsHub
          ? l.settingsHub
          : PlatformCaps.current.desktop
          ? l.desktopHubThisComputer
          : l.commonThisPhone,
      subtitle: needsHub ? l.settingsPhoneOnlyHint : (s == null ? null : name),
      value: demo
          ? l.commonDemo
          : s != null
          ? hubReachShort(l, s.reach)
          : (needsHub ? null : name),
      valueLeading: s == null ? null : HubStatusDot(reach: s.reach),
      selected: selected,
      onTap: onTap,
    );
  }
}
