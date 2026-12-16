import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/local_ai_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/local_ai/presentation/cubit/local_ai_cubit.dart';
import 'package:camstead/features/local_ai/presentation/widgets/local_ai_name.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// Settings → AI on this hub (ADR 0113): free detection, smart search and
/// captions, run by the hub; each task on by the owner, its model
/// downloaded once.
class LocalAiScreen extends StatelessWidget {
  const LocalAiScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      if (!hub.role.manages) {
        final l = context.l10n;
        return Scaffold(
          appBar: CsAppBar(title: Text(localAiName(l))),
          body: CsEmptyState(icon: CsIcons.lock, title: l.localAiOwnerOnly),
        );
      }
      return BlocProvider(
        create: (_) {
          final cubit = LocalAiCubit(hub);
          unawaited(cubit.load());
          return cubit;
        },
        child: LocalAiView(hub: hub),
      );
    },
  );
}

class LocalAiView extends StatelessWidget {
  const LocalAiView({required this.hub, super.key});
  final HubRepository hub;

  static const List<(String, IconData)> _tasks = [
    (AiTaskName.detection, CsIconsFill.boundingBox),
    (AiTaskName.search, CsIconsFill.magnifyingGlass),
    (AiTaskName.captions, CsIconsFill.subtitles),
  ];

  String _title(AppLocalizations l, String task) => switch (task) {
    AiTaskName.detection => l.localAiDetection,
    AiTaskName.search => l.localAiSearch,
    _ => l.localAiCaptions,
  };

  String _hint(AppLocalizations l, String task) => switch (task) {
    AiTaskName.detection => l.localAiDetectionHint,
    AiTaskName.search => l.localAiSearchHint,
    _ => l.localAiCaptionsHint,
  };

  /// One line under a task's switch: its size before it's on, then how its
  /// model is doing, then what it does.
  String _subtitle(AppLocalizations l, AiTaskStatus t) {
    if (!t.allowed) return l.localAiNeedsBiggerHub;
    if (!t.on) {
      final size = t.model?.size;
      return size == null ? _hint(l, t.task) : l.localAiSize(formatBytes(size));
    }
    return switch (t.state) {
      AiModelState.downloading => l.localAiDownloading(
        (t.progress * 100).floor(),
      ),
      AiModelState.failed => l.localAiFailed,
      _ => _hint(l, t.task),
    };
  }

  String _tier(AppLocalizations l, String tier) => switch (tier) {
    AiTier.desktop => l.localAiTierDesktop,
    AiTier.small => l.localAiTierSmall,
    AiTier.phone => l.localAiTierPhone,
    _ => l.localAiTierOff,
  };

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    return BlocConsumer<LocalAiCubit, LocalAiState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => showFailure(context, s.failure),
      builder: (context, s) {
        final cubit = context.read<LocalAiCubit>();
        final status = s.status;
        final phone = status?.tier == AiTier.phone;
        final owner = hub.role == HubRole.owner;
        return Scaffold(
          appBar: CsAppBar(title: Text(localAiName(l))),
          body: ListView(
            key: const Key('localAi.list'),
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
              if (status == null && s.load == LocalAiLoad.loading)
                CsSkeleton(height: 320, radius: t.radii.cardBr)
              else if (status == null)
                CsEmptyState(
                  key: const Key('localAi.failed'),
                  icon: CsIcons.wifiSlash,
                  title: failureText(l, s.failure),
                  actionLabel: l.commonRetry,
                  onAction: () => unawaited(cubit.load()),
                )
              else if (status.tier == AiTier.off)
                CsEmptyState(
                  key: const Key('localAi.off'),
                  icon: CsIconsFill.cpu,
                  title: l.localAiOff(localAiName(l)),
                  helper: l.localAiOffHint,
                )
              else ...[
                CsEntrance(
                  child: CsNotice(localAiNotice(l), icon: CsIconsFill.lockKey),
                ),
                const SizedBox(height: CsSpace.s16),
                CsEntrance(
                  index: 1,
                  child: CsGroup(
                    children: [
                      for (final (name, icon) in _tasks)
                        if (status.task(name) case final task?)
                          CsSwitchRow(
                            key: Key('localAi.$name'),
                            icon: icon,
                            title: _title(l, name),
                            subtitle: _subtitle(l, task),
                            value: task.on,
                            onChanged:
                                owner &&
                                    task.allowed &&
                                    !s.saving.contains(name)
                                ? (on) => unawaited(cubit.setTask(name, on: on))
                                : null,
                          ),
                    ],
                  ),
                ),
                if (!owner)
                  CsFootnote(
                    l.localAiOwnerOnly,
                    key: const Key('localAi.ownerOnly'),
                  ),
                CsSectionHeader(
                  title: phone ? l.commonThisPhone : l.localAiThisHub,
                ),
                CsEntrance(
                  index: 2,
                  child: CsGroup(
                    children: [
                      CsRow(
                        key: const Key('localAi.machine'),
                        icon: CsIconsFill.cpu,
                        title: _tier(l, status.tier),
                        value: l.localAiMachine(
                          status.machine.cores,
                          formatBytes(status.machine.memoryMib * 1024 * 1024),
                        ),
                      ),
                      if (status.queue.analysed > 0)
                        CsRow(
                          key: const Key('localAi.looked'),
                          icon: CsIconsFill.sparkle,
                          title: l.localAiLooked(status.queue.analysed),
                        ),
                    ],
                  ),
                ),
              ],
            ],
          ),
        );
      },
    );
  }
}
