import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/sharing/presentation/cubit/groups_cubit.dart';
import 'package:camstead/features/sharing/sharing_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';
import 'package:go_router/go_router.dart';

class GroupsScreen extends StatelessWidget {
  const GroupsScreen({super.key});

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) => BlocProvider(
      create: (_) {
        final cubit = GetIt.I<GroupsCubit>(param1: hub);
        unawaited(cubit.load());
        return cubit;
      },
      child: const GroupsView(),
    ),
  );
}

/// Settings → Cameras → Groups: named sets of cameras, in the grid's order;
/// drag to reorder (ADR 0009).
class GroupsView extends StatelessWidget {
  const GroupsView({super.key});

  Future<void> _open(BuildContext context, String path) async {
    final cubit = context.read<GroupsCubit>();
    await context.push(path);
    await cubit.load();
  }

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<GroupsCubit>();
    return BlocConsumer<GroupsCubit, GroupsState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        GroupsEffect.failed => showFailure(context, s.failure),
        null => null,
      },
      builder: (context, s) {
        final padding = CsLayout.inset(
          context,
          const EdgeInsets.fromLTRB(
            CsSpace.screen,
            CsSpace.s8,
            CsSpace.screen,
            CsSpace.s40,
          ),
        );
        final newGroup = CsButton.secondary(
          key: const Key('groups.new'),
          label: l.sharingNewGroup,
          icon: CsIconsBold.plus,
          onPressed: () => unawaited(_open(context, SharingPaths.newGroup)),
        );
        return Scaffold(
          appBar: CsAppBar(title: Text(l.sharingGroupsTitle)),
          body: s.loading
              ? ListView(
                  padding: padding.resolve(Directionality.of(context)),
                  children: [CsSkeleton(height: 180, radius: t.radii.cardBr)],
                )
              : s.groups.isEmpty
              ? ListView(
                  padding: padding.resolve(Directionality.of(context)),
                  children: [
                    CsEmptyState.empty(
                      icon: CsIconsFill.folders,
                      title: l.sharingGroupsEmpty,
                      helper: l.sharingGroupsEmptyHelper,
                    ),
                    const SizedBox(height: CsSpace.s16),
                    newGroup,
                  ],
                )
              : ReorderableListView.builder(
                  key: const Key('groups.list'),
                  padding: padding.resolve(Directionality.of(context)),
                  buildDefaultDragHandles: false,
                  itemCount: s.groups.length,
                  onReorderItem: (from, to) => unawaited(cubit.move(from, to)),
                  footer: Padding(
                    padding: const EdgeInsets.only(top: CsSpace.s16),
                    child: newGroup,
                  ),
                  itemBuilder: (context, i) {
                    final g = s.groups[i];
                    return Padding(
                      key: ValueKey(g.id),
                      padding: const EdgeInsets.only(bottom: CsSpace.s8),
                      child: CsGroup(
                        children: [
                          CsRow(
                            key: Key('groups.${g.id}'),
                            icon: CsIconsFill.folders,
                            title: g.name,
                            subtitle: l.sharingScopeCount(g.cameraIds.length),
                            showChevron: false,
                            trailing: ReorderableDragStartListener(
                              index: i,
                              child: Padding(
                                padding: const EdgeInsets.all(CsSpace.s8),
                                child: Icon(
                                  CsIcons.dotsSixVertical,
                                  color: t.colors.inkMuted,
                                ),
                              ),
                            ),
                            onTap: () => unawaited(
                              _open(context, SharingPaths.group(g.id)),
                            ),
                          ),
                        ],
                      ),
                    );
                  },
                ),
        );
      },
    );
  }
}
