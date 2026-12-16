import 'dart:async';

import 'package:camstead/core/api/dto/detection_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/detection/data/tune_log.dart';
import 'package:camstead/features/detection/presentation/cubit/tune_cubit.dart';
import 'package:camstead/features/detection/presentation/screens/detection_screen.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_controls.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_picture.dart';
import 'package:camstead/features/detection/presentation/widgets/zone_canvas.dart';
import 'package:camstead/features/detection/presentation/widgets/zone_tools.dart';
import 'package:camstead/features/local_ai/presentation/widgets/describe_choice.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:collection/collection.dart';
import 'package:flutter/cupertino.dart' show kMinInteractiveDimensionCupertino;
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// "Tune this camera" (ADR 0123 §6): a few short steps, each one skippable,
/// over the settings the Detection page has.
class TuneScreen extends StatelessWidget {
  const TuneScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (hub.role != HubRole.owner) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.detectionTuneTitle)),
          body: CsEmptyState(icon: CsIcons.lock, title: l.detectionOwnerOnly),
        );
      }
      return BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = TuneCubit(hub, cameraId, log: TuneLog.of(hub));
          unawaited(cubit.load());
          return cubit;
        },
        child: const TuneView(),
      );
    },
  );
}

class TuneView extends StatelessWidget {
  const TuneView({super.key});

  Future<void> _leave(BuildContext context) async {
    final l = context.l10n;
    final discard = await showCsConfirm(
      context,
      title: l.detectionDiscardTitle,
      confirmLabel: l.detectionDiscard,
      cancelLabel: l.detectionKeepEditing,
      confirmKey: const Key('tune.discard'),
    );
    if (discard && context.mounted) Navigator.of(context).pop();
  }

  /// Which kinds have no new area and why; only why where there's one zone.
  static void _showFailed(BuildContext context, TuneState s) {
    if (s.unsaved.isEmpty || s.withZone.length < 2) {
      showFailure(context, s.effectFailure);
      return;
    }
    final l = context.l10n;
    final kinds = [for (final kind in s.unsaved) _kindsLabel(l, kind)];
    CsToast.show(
      context,
      l.detectionTuneAreaFailed(
        [
          kinds.first,
          for (final k in kinds.skip(1)) k.toLowerCase(),
        ].join(', '),
        failureText(l, s.effectFailure),
      ),
      kind: CsToastKind.error,
    );
  }

  @override
  Widget build(BuildContext context) => BlocConsumer<TuneCubit, TuneState>(
    listenWhen: (a, b) => a.effectId != b.effectId,
    listener: (context, s) => switch (s.effect) {
      TuneEffect.changed => CsToast.show(
        context,
        context.l10n.detectionChanged,
        kind: CsToastKind.warning,
      ),
      TuneEffect.failed => _showFailed(context, s),
      null => null,
    },
    builder: (context, s) {
      final l = context.l10n;
      return PopScope(
        canPop: s.saving || (s.first && !s.dirty),
        onPopInvokedWithResult: (didPop, _) {
          if (didPop || context.read<TuneCubit>().back()) return;
          unawaited(_leave(context));
        },
        child: Scaffold(
          appBar: CsAppBar(title: Text(l.detectionTuneTitle)),
          body: SafeArea(
            left: false,
            right: false,
            child: AnimatedSwitcher(
              duration: CsMotion.of(context, CsMotion.slow),
              switchInCurve: CsMotion.slowCurve,
              child: KeyedSubtree(
                key: ValueKey((s.loading, s.step)),
                child: _body(context, s),
              ),
            ),
          ),
        ),
      );
    },
  );

  Widget _body(BuildContext context, TuneState s) {
    final l = context.l10n;
    if (s.loading) {
      return ListView(
        padding: _pad(context),
        children: [CsSkeleton(height: 320, radius: context.cs.radii.cardBr)],
      );
    }
    return switch (s.step) {
      TuneStep.kinds => _Kinds(state: s),
      TuneStep.area => _Area(state: s),
      TuneStep.sensitivity => _Sensitivity(state: s),
      TuneStep.done => _Done(state: s),
      null => Center(
        child: switch (s.failure?.kind) {
          // Nothing this camera or its hub can change.
          null || FailureKind.unsupported => CsEmptyState(
            key: const Key('tune.unsupported'),
            icon: CsIcons.scan,
            title:
                switch (s.hubStatus) {
                  final status? => hubStatusText(l, status),
                  null => null,
                } ??
                l.detectionUnsupported,
          ),
          // A hub from before motion zones (ADR 0112): the camera is there.
          FailureKind.notFound when s.camera != null => CsEmptyState(
            key: const Key('tune.hubUpdate'),
            icon: CsIcons.scan,
            title: l.detectionHubUpdate,
          ),
          _ => CsEmptyState(
            key: const Key('tune.failed'),
            icon: CsIcons.wifiSlash,
            title: failureText(l, s.failure),
            actionLabel: l.commonRetry,
            onAction: () => unawaited(context.read<TuneCubit>().load()),
          ),
        },
      ),
    };
  }
}

EdgeInsetsGeometry _pad(
  BuildContext context, {
  double max = CsLayout.maxFocused,
}) => CsLayout.inset(
  context,
  const EdgeInsets.fromLTRB(
    CsSpace.screen,
    CsSpace.s8,
    CsSpace.screen,
    CsSpace.s32,
  ),
  max: max,
);

/// Where the guide is: a bar a step, filled up to this one. "Done" isn't a
/// step of its own here.
class _Progress extends StatelessWidget {
  const _Progress({required this.state});
  final TuneState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final steps = state.steps.length - 1;
    final at = state.steps.indexOf(state.step!) + 1;
    if (steps < 2) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.only(bottom: CsSpace.s16),
      child: Semantics(
        key: const Key('tune.progress'),
        label: context.l10n.detectionTuneStep(at, steps),
        child: Row(
          children: [
            for (var i = 1; i <= steps; i++) ...[
              if (i > 1) const SizedBox(width: CsSpace.s6),
              Expanded(
                child: Container(
                  height: CsSpace.s4,
                  decoration: BoxDecoration(
                    color: i <= at ? t.colors.primary : t.colors.line,
                    borderRadius: t.radii.pillBr,
                  ),
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }
}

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
        Semantics(header: true, child: Text(title, style: t.text.title)),
        const SizedBox(height: CsSpace.s4),
        Text(helper, style: t.text.body.copyWith(color: t.colors.inkMuted)),
        const SizedBox(height: CsSpace.s20),
      ],
    );
  }
}

/// Save, or Next while the step is as it was, and Skip.
class _Actions extends StatelessWidget {
  const _Actions({required this.state});
  final TuneState state;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<TuneCubit>();
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        const SizedBox(height: CsSpace.s24),
        CsButton(
          key: const Key('tune.confirm'),
          label: state.dirty ? l.commonSave : l.detectionTuneNext,
          loading: state.saving,
          onPressed: state.canConfirm ? () => unawaited(cubit.confirm()) : null,
        ),
        const SizedBox(height: CsSpace.s4),
        CsButton.ghost(
          key: const Key('tune.skip'),
          label: l.detectionTuneSkip,
          expand: true,
          onPressed: state.saving ? null : cubit.skip,
        ),
      ],
    );
  }
}

class _Kinds extends StatelessWidget {
  const _Kinds({required this.state});
  final TuneState state;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<TuneCubit>();
    return ListView(
      key: const Key('tune.kinds'),
      padding: _pad(context),
      children: [
        _Progress(state: state),
        _Heading(
          title: l.detectionTuneKindsTitle,
          helper: state.switchable.isEmpty
              ? l.detectionTuneKindsAiHelper
              : l.detectionTuneKindsHelper,
        ),
        // The hub's motion zone has no kinds to switch.
        if (state.switchable.isNotEmpty)
          CsGroup(
            children: [
              for (final type in state.settings!.types)
                if (type.enabled == null)
                  CsRow(
                    key: Key('tune.${type.kind}.always'),
                    icon: detectionIcon(type.kind),
                    title: kindLabel(l, type.kind),
                    value: l.detectionAlwaysOn,
                  )
                else
                  CsSwitchRow(
                    key: Key('tune.${type.kind}.on'),
                    icon: detectionIcon(type.kind),
                    title: kindLabel(l, type.kind),
                    value: state.kindOn(type),
                    onChanged: state.saving
                        ? null
                        : (on) => cubit.setKind(type.kind, on: on),
                  ),
            ],
          ),
        if (state.shownDescribe case final describe?)
          DescribeChoice(
            selected: describe,
            onChanged: state.saving ? null : cubit.setDescribe,
          ),
        _Actions(state: state),
      ],
    );
  }
}

/// A kind as the area step names it: who or what the area is for.
String _kindsLabel(AppLocalizations l, String kind) => switch (kind) {
  Detection.person => l.kindPeople,
  Detection.pet => l.kindPets,
  Detection.vehicle => l.kindVehicles,
  _ => kindLabel(l, kind),
};

/// The kinds the area is for, each with a zone of its own on this camera: one
/// row, which scrolls when it's too wide. Large text takes more rows instead,
/// so no kind hides.
class _AreaKinds extends StatelessWidget {
  const _AreaKinds({required this.state, this.bleed = false});
  final TuneState state;

  /// A chip cut off runs to the page's edge: nothing is beside the row.
  final bool bleed;

  /// People first; motion, which is everything, after the rest.
  static const List<String> _order = [
    Detection.person,
    Detection.pet,
    Detection.vehicle,
  ];

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<TuneCubit>();
    int rank(DetectionType t) {
      final i = _order.indexOf(t.kind);
      return i < 0 ? _order.length : i;
    }

    final chips = [
      for (final t in state.withZone.sortedBy<num>(rank))
        ConstrainedBox(
          constraints: const BoxConstraints(
            minHeight: kMinInteractiveDimensionCupertino,
          ),
          child: CsChip(
            key: Key('tune.area.${t.kind}'),
            label: _kindsLabel(l, t.kind),
            icon: detectionIcon(t.kind, fill: state.isPicked(t)),
            selected: state.isPicked(t),
            onTap: state.saving
                ? null
                : () => cubit.pick(t.kind, on: !state.isPicked(t)),
          ),
        ),
    ];
    final large = MediaQuery.textScalerOf(context).scale(16) / 16 > 1.4;
    return Padding(
      key: const Key('tune.area.kinds'),
      padding: const EdgeInsets.only(bottom: CsSpace.s12),
      child: large
          ? Wrap(spacing: CsSpace.s8, runSpacing: CsSpace.s8, children: chips)
          : Align(
              alignment: AlignmentDirectional.centerStart,
              child: SingleChildScrollView(
                scrollDirection: Axis.horizontal,
                clipBehavior: bleed ? Clip.none : Clip.hardEdge,
                child: Row(spacing: CsSpace.s8, children: chips),
              ),
            ),
    );
  }
}

/// Where the picked kinds look, painted on a fresh picture. Beside its tools
/// where there's room, or where both don't fit one over the other.
class _Area extends StatefulWidget {
  const _Area({required this.state});
  final TuneState state;

  @override
  State<_Area> createState() => _AreaState();
}

class _AreaState extends State<_Area> {
  var _erase = false;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final t = context.cs;
    final state = widget.state;
    final cubit = context.read<TuneCubit>();
    final size = MediaQuery.sizeOf(context);
    final beside =
        size.width >= CsLayout.expanded ||
        (size.height < CsLayout.compactHeight && size.width > size.height);
    final zone = state.shownArea!;
    final picked = state.picked;
    final emptied = state.emptied;
    final choice = state.withZone.length > 1;
    final picture = DetectionPicture(
      key: const Key('tune.picture'),
      picture: state.picture,
      aspect: state.aspect,
      overlay: ZoneCanvas(
        key: const Key('zone.canvas'),
        zone: zone,
        tint: picked.length == 1
            ? t.badgeColor(picked.single.kind)
            : t.colors.primary,
        onStroke: state.saving
            ? null
            : (fromCol, fromRow, toCol, toRow, radiusCols, radiusRows) =>
                  cubit.stroke(
                    fromCol,
                    fromRow,
                    toCol,
                    toRow,
                    radiusCols,
                    radiusRows,
                    erase: _erase,
                  ),
      ),
    );
    final heading = _Heading(
      title: l.detectionTuneAreaTitle,
      helper: emptied.isNotEmpty
          ? zone.count == 0
                ? l.detectionTuneAreaEmpty
                // One that isn't showing, or shows under another's area.
                : l.detectionTuneAreaNone(_kindsLabel(l, emptied.first.kind))
          : choice
          ? l.detectionTuneAreaHelper
          : l.detectionZoneHelper,
    );
    final tools = ZoneTools(
      erase: _erase,
      onErase: (erase) => setState(() => _erase = erase),
      onAll: state.saving || picked.every((t) => state.areaOf(t).whole)
          ? null
          : () => cubit.fill(on: true),
      onClear: state.saving || zone.count == 0
          ? null
          : () => cubit.fill(on: false),
    );
    return ListView(
      key: const Key('tune.area'),
      padding: _pad(
        context,
        max: beside ? CsLayout.maxWide : CsLayout.maxContent,
      ),
      children: beside
          ? [
              _Progress(state: state),
              Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  // A phone on its side: the tools need half.
                  Expanded(
                    flex: size.width >= CsLayout.expanded ? 3 : 2,
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        if (choice) _AreaKinds(state: state),
                        picture,
                      ],
                    ),
                  ),
                  SizedBox(
                    width: size.width >= CsLayout.expanded
                        ? CsSpace.s24
                        : CsSpace.s16,
                  ),
                  Expanded(
                    flex: 2,
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        heading,
                        tools,
                        _Actions(state: state),
                      ],
                    ),
                  ),
                ],
              ),
            ]
          : [
              _Progress(state: state),
              heading,
              if (choice) _AreaKinds(state: state, bleed: true),
              picture,
              const SizedBox(height: CsSpace.s16),
              tools,
              _Actions(state: state),
            ],
    );
  }
}

class _Sensitivity extends StatelessWidget {
  const _Sensitivity({required this.state});
  final TuneState state;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<TuneCubit>();
    return ListView(
      key: const Key('tune.sensitivity'),
      padding: _pad(context),
      children: [
        _Progress(state: state),
        _Heading(
          title: l.detectionTuneSensitivityTitle,
          helper: l.detectionTuneSensitivityHelper,
        ),
        CsGroup(
          children: [
            for (final type in state.withSensitivity)
              LevelSlider(
                key: Key('tune.${type.kind}.sensitivity'),
                icon: detectionIcon(type.kind),
                title: kindLabel(l, type.kind),
                level: state.levelOf(type),
                label: (v) => '$v',
                onChanged: state.saving
                    ? null
                    : (v) => cubit.setSensitivity(type.kind, v),
              ),
          ],
        ),
        _Actions(state: state),
      ],
    );
  }
}

class _Done extends StatelessWidget {
  const _Done({required this.state});
  final TuneState state;

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final status = switch (state.hubStatus) {
      final s? => hubStatusText(l, s),
      null => null,
    };
    return Center(
      child: SingleChildScrollView(
        key: const Key('tune.done'),
        padding: _pad(context),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            CsPop(
              child: Container(
                width: 96,
                height: 96,
                decoration: BoxDecoration(
                  color: state.saved
                      ? t.colors.success
                      : t.colors.primaryContainer,
                  shape: BoxShape.circle,
                ),
                child: Icon(
                  CsIconsBold.check,
                  size: 48,
                  color: state.saved
                      ? t.colors.surfaceRaised
                      : t.colors.onPrimaryContainer,
                ),
              ),
            ),
            const SizedBox(height: CsSpace.s24),
            Text(
              state.saved ? l.detectionTuneDone : l.detectionTuneUnchanged,
              style: t.text.title,
              textAlign: TextAlign.center,
            ),
            if (status != null) ...[
              const SizedBox(height: CsSpace.s4),
              Text(
                status,
                key: const Key('tune.hubStatus'),
                style: t.text.body.copyWith(color: t.colors.inkMuted),
                textAlign: TextAlign.center,
              ),
            ],
            const SizedBox(height: CsSpace.s24),
            CsButton(
              key: const Key('tune.finish'),
              label: l.commonDone,
              expand: false,
              onPressed: () => Navigator.of(context).pop(),
            ),
          ],
        ),
      ),
    );
  }
}
