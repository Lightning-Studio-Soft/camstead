import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/clock/app_clock.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/core/platform/platform_caps.dart';
import 'package:camstead/core/platform/system_settings.dart';
import 'package:camstead/features/settings/presentation/cubit/home_away_cubit.dart';
import 'package:camstead/features/settings/presentation/widgets/location_disclosure_sheet.dart';
import 'package:camstead/features/settings/presentation/widgets/rule_sheet.dart';
import 'package:camstead/features/settings/presentation/widgets/schedule_labels.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

class HomeAwayScreen extends StatelessWidget {
  const HomeAwayScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<HomeAwayCubit>(param1: hub);
        unawaited(cubit.load());
        return cubit;
      },
      child: const HomeAwayView(),
    ),
  );
}

/// Settings → Home & Away: what the mode is now, presence and the schedule.
class HomeAwayView extends StatelessWidget {
  const HomeAwayView({super.key});

  Future<void> _editRule(BuildContext context, {int? index}) async {
    final l = context.l10n;
    final cubit = context.read<HomeAwayCubit>();
    final rules = cubit.state.automation?.schedule ?? const [];
    final result = await showCsSheet<RuleSheetResult>(
      context,
      title: index == null
          ? l.settingsHomeAwayNewRule
          : l.settingsHomeAwayEditRule,
      scrollable: true,
      builder: (_) => RuleSheet(
        initial: index == null ? null : rules[index],
        canDelete: index != null,
      ),
    );
    switch (result) {
      case RuleSaved(:final rule):
        await cubit.saveRule(rule, index: index);
      case RuleDeleted() when index != null:
        await cubit.deleteRule(index);
      case _:
        break;
    }
  }

  Future<void> _useZone(BuildContext context, String zone) async {
    final l = context.l10n;
    final cubit = context.read<HomeAwayCubit>();
    final ok = await showCsConfirm(
      context,
      title: l.settingsHomeAwayUseZoneTitle,
      helper: zone,
      confirmLabel: l.settingsHomeAwayUseZone,
      cancelLabel: l.commonCancel,
      destructive: false,
      confirmKey: const Key('homeAway.confirmZone'),
    );
    if (ok) await cubit.usePhoneTimeZone();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<HomeAwayCubit>();
    final owner = cubit.role.manages;
    final locale = Localizations.localeOf(context).toString();
    final now = GetIt.I<AppClock>().now();
    return BlocConsumer<HomeAwayCubit, HomeAwayState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        HomeAwayEffect.saved => CsToast.show(
          context,
          l.settingsHomeAwaySaved,
          kind: CsToastKind.success,
        ),
        HomeAwayEffect.notHome => CsToast.show(
          context,
          l.settingsHomeAwayNotHome,
          kind: CsToastKind.warning,
        ),
        HomeAwayEffect.locationDenied => CsToast.show(
          context,
          l.settingsHomeAwayLocationDenied,
          kind: CsToastKind.warning,
          actionLabel: l.settingsHomeAwayOpenSettings,
          actionKey: const Key('homeAway.openSettings'),
          onAction: () => unawaited(openSystemSettings(SettingsPage.app)),
        ),
        HomeAwayEffect.locationOff => CsToast.show(
          context,
          l.settingsHomeAwayLocationOff,
          kind: CsToastKind.warning,
        ),
        HomeAwayEffect.failed => showFailure(context, s.failure),
        null => null,
      },
      builder: (context, s) {
        final automation = s.automation;
        final mode = s.mode;
        final zone = s.phoneTimeZone;
        final canEdit = owner && automation != null && !s.busy;
        return Scaffold(
          appBar: CsAppBar(title: Text(l.settingsHomeAway)),
          body: ListView(
            key: const Key('homeAway.list'),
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
              if (s.loading && automation == null)
                CsSkeleton(height: 360, radius: t.radii.cardBr)
              else ...[
                CsEntrance(
                  child: CsGroup(
                    children: [
                      CsRow(
                        key: const Key('homeAway.now'),
                        icon: mode?.mode == HubMode.away
                            ? CsIconsFill.shieldCheck
                            : CsIconsFill.house,
                        title: l.settingsHomeAwayNow,
                        value: switch (mode?.mode) {
                          HubMode.away => l.modeAway,
                          HubMode.home => l.modeHome,
                          null => null,
                        },
                        subtitle: mode == null
                            ? null
                            : joinDot([
                                mode.changedBy ?? '',
                                timeAgo(l, mode.since, now, locale),
                              ]),
                        showChevron: false,
                      ),
                    ],
                  ),
                ),
                CsSectionHeader(title: l.settingsHomeAwayPresence),
                CsEntrance(
                  index: 1,
                  child: CsGroup(
                    children: [
                      // A computer stays home (ADR 0109): no presence or
                      // location of its own, the household's rules only.
                      if (PlatformCaps.current.homeAway) ...[
                        CsSwitchRow(
                          key: const Key('homeAway.share'),
                          icon: CsIconsFill.wifiHigh,
                          title: l.settingsHomeAwayShare,
                          subtitle: l.settingsHomeAwayShareHelper,
                          value: s.sharing,
                          onChanged: s.busy
                              ? null
                              : (v) => unawaited(cubit.setSharing(value: v)),
                        ),
                        CsSwitchRow(
                          key: const Key('homeAway.location'),
                          icon: CsIconsFill.mapPin,
                          title: l.settingsHomeAwayLocation,
                          subtitle: l.settingsHomeAwayLocationHelper,
                          value: s.location,
                          onChanged: s.sharing && !s.busy
                              ? (v) => unawaited(() async {
                                  // Turning it on: Play's disclosure first,
                                  // then Android's prompts.
                                  if (v &&
                                      !await showLocationDisclosure(context)) {
                                    return;
                                  }
                                  await cubit.setLocation(value: v);
                                }())
                              : null,
                        ),
                      ],
                      CsSwitchRow(
                        key: const Key('homeAway.household'),
                        icon: CsIconsFill.users,
                        title: l.settingsHomeAwayHousehold,
                        subtitle: l.settingsHomeAwayHouseholdHelper,
                        value: automation?.presence ?? false,
                        onChanged: canEdit
                            ? (v) => unawaited(cubit.setHousehold(value: v))
                            : null,
                      ),
                      for (final d in s.sharers)
                        CsRow(
                          key: Key('homeAway.device.${d.id}'),
                          icon: d.presence!.home
                              ? CsIconsFill.house
                              : CsIconsFill.doorOpen,
                          title: d.current
                              ? l.settingsDeviceCurrent(d.name)
                              : d.name,
                          value: d.presence!.home ? l.modeHome : l.modeAway,
                          subtitle: timeAgo(l, d.presence!.at, now, locale),
                          showChevron: false,
                        ),
                    ],
                  ),
                ),
                CsSectionHeader(
                  title: l.settingsHomeAwaySchedule,
                  actionLabel: owner ? l.settingsHomeAwayAddRule : null,
                  actionKey: const Key('homeAway.addRule'),
                  onAction: owner && automation != null
                      ? () => unawaited(_editRule(context))
                      : null,
                ),
                CsEntrance(
                  index: 2,
                  child: CsGroup(
                    children: [
                      if (automation == null || automation.schedule.isEmpty)
                        CsRow(
                          key: const Key('homeAway.noRules'),
                          icon: CsIconsFill.calendarBlank,
                          title: l.settingsHomeAwayNoRules,
                          showChevron: false,
                        )
                      else
                        for (final (i, rule) in automation.schedule.indexed)
                          CsRow(
                            key: Key('homeAway.rule.$i'),
                            icon: rule.mode == HubMode.away
                                ? CsIconsFill.shieldCheck
                                : CsIconsFill.house,
                            title: rule.mode == HubMode.away
                                ? l.modeAway
                                : l.modeHome,
                            subtitle: joinDot([
                              daysLabel(l, rule.days, locale),
                              timeRangeLabel(l, rule, locale),
                            ]),
                            showChevron: canEdit,
                            onTap: canEdit
                                ? () => unawaited(_editRule(context, index: i))
                                : null,
                          ),
                      if (automation != null)
                        CsRow(
                          key: const Key('homeAway.timeZone'),
                          icon: CsIconsFill.globe,
                          title: l.settingsHomeAwayTimeZone,
                          value: automation.timeZone,
                          showChevron:
                              canEdit &&
                              zone != null &&
                              zone != automation.timeZone,
                          onTap:
                              canEdit &&
                                  zone != null &&
                                  zone != automation.timeZone
                              ? () => unawaited(_useZone(context, zone))
                              : null,
                        ),
                    ],
                  ),
                ),
                if (!owner) CsFootnote(l.settingsHomeAwayOwnerOnly),
              ],
            ],
          ),
        );
      },
    );
  }
}
