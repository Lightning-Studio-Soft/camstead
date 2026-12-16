import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/media_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/detection/presentation/widgets/detection_controls.dart';
import 'package:camstead/features/sounds/presentation/cubit/sounds_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

String volumeLabel(AppLocalizations l, String kind) => switch (kind) {
  VolumeKind.speaker => l.soundsVolumeSpeaker,
  VolumeKind.talk => l.soundsVolumeTalk,
  VolumeKind.doorbell => l.soundsVolumeDoorbell,
  VolumeKind.alarm => l.soundsVolumeAlarm,
  VolumeKind.message => l.soundsVolumeMessage,
  _ => l.soundsVolumes,
};

IconData volumeIcon(String kind) => switch (kind) {
  VolumeKind.talk => CsIcons.microphone,
  VolumeKind.doorbell => CsIcons.bell,
  VolumeKind.alarm => CsIcons.siren,
  VolumeKind.message => CsIcons.chatText,
  _ => CsIcons.speakerHigh,
};

/// A tune's name; null: "Off".
String tuneLabel(AppLocalizations l, String? tune) => switch (tune) {
  null => l.soundsTuneOff,
  Tunes.alarm => l.soundsTuneAlarm,
  'citybird' => l.soundsTuneCitybird,
  'originaltune' => l.soundsTuneOriginaltune,
  'pianokey' => l.soundsTunePianokey,
  'loop' => l.soundsTuneLoop,
  'attraction' => l.soundsTuneAttraction,
  'hophop' => l.soundsTuneHophop,
  'goodday' => l.soundsTuneGoodday,
  'operetta' => l.soundsTuneOperetta,
  'moonlight' => l.soundsTuneMoonlight,
  'waybackhome' => l.soundsTuneWaybackhome,
  final other => other,
};

/// What a Home Hub's tune is for: alarms, doorbell presses.
String tuneEventLabel(AppLocalizations l, String event) => switch (event) {
  'alarm' => l.soundsEventAlarm,
  Detection.visitor => l.soundsEventVisitor,
  final other => kindLabel(l, other),
};

/// Picks one of [choices] (null: "Off"); resolves with the pick, or null
/// when dismissed.
Future<(String?,)?> showTuneSheet(
  BuildContext context, {
  required String title,
  required String? current,
  required List<String?> choices,
}) => showCsSheet<(String?,)>(
  context,
  title: title,
  scrollable: true,
  builder: (ctx) => TuneChoices(
    current: current,
    choices: choices,
    onPick: (t) => Navigator.of(ctx).pop((t,)),
  ),
);

class TuneChoices extends StatelessWidget {
  const TuneChoices({
    required this.current,
    required this.choices,
    required this.onPick,
    super.key,
  });

  final String? current;
  final List<String?> choices;
  final ValueChanged<String?> onPick;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return CsGroup(
      children: [
        for (final tune in choices)
          CsRow(
            key: Key('sounds.option.${tune ?? 'off'}'),
            icon: tune == null ? CsIcons.speakerSlash : CsIcons.musicNotes,
            title: tuneLabel(l, tune),
            trailing: tune == current ? const Icon(CsIcons.check) : null,
            showChevron: false,
            onTap: () => onPick(tune),
          ),
      ],
    );
  }
}

/// Camera settings → Sounds: the camera's volumes, a doorbell's button
/// sound, what a Home Hub plays for it, and its chimes. Changing them plays
/// nothing, and there's nothing here to play one.
class SoundsScreen extends StatelessWidget {
  const SoundsScreen({required this.cameraId, super.key});
  final String cameraId;

  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.soundsTitle)),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      return BlocProvider(
        key: ValueKey(cameraId),
        create: (_) {
          final cubit = SoundsCubit(hub, cameraId);
          unawaited(cubit.load());
          return cubit;
        },
        child: const SoundsView(),
      );
    },
  );
}

class SoundsView extends StatelessWidget {
  const SoundsView({super.key});

  @override
  Widget build(BuildContext context) => BlocConsumer<SoundsCubit, SoundsState>(
    listenWhen: (a, b) => a.effectId != b.effectId,
    listener: (context, s) {
      final l = context.l10n;
      switch (s.effect) {
        case SoundsEffect.saved:
          CsToast.show(context, l.soundsSaved, kind: CsToastKind.success);
        case SoundsEffect.changed:
          CsToast.show(context, l.soundsChanged, kind: CsToastKind.warning);
        case SoundsEffect.failed:
          showFailure(context, s.failure);
        case null:
          break;
      }
    },
    builder: (context, s) {
      final l = context.l10n;
      final t = context.cs;
      final cubit = context.read<SoundsCubit>();
      final view = s.view;
      return Scaffold(
        appBar: CsAppBar(
          title: Text(l.soundsTitle),
          actions: [
            IconButton(
              key: const Key('sounds.reload'),
              tooltip: l.commonRetry,
              icon: const Icon(CsIcons.arrowClockwise),
              onPressed: s.saving || s.loading
                  ? null
                  : () => unawaited(cubit.load()),
            ),
          ],
        ),
        body: ListView(
          key: const Key('sounds.list'),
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
            if (view == null && s.loading)
              CsSkeleton(height: 280, radius: t.radii.cardBr)
            else if (s.unsupported || (view?.isEmpty ?? false))
              CsEmptyState(
                key: const Key('sounds.unsupported'),
                icon: CsIcons.speakerSlash,
                title: l.soundsUnsupported,
              )
            else if (view == null)
              CsEmptyState(
                key: const Key('sounds.failed'),
                icon: CsIcons.wifiSlash,
                title: failureText(l, s.failure),
                actionLabel: l.commonRetry,
                onAction: () => unawaited(cubit.load()),
              )
            else
              ..._body(context, view, editable: cubit.canEdit && !s.saving),
          ],
        ),
      );
    },
  );

  List<Widget> _body(
    BuildContext context,
    CameraSounds s, {
    required bool editable,
  }) {
    final l = context.l10n;
    final cubit = context.read<SoundsCubit>();
    final button = s.doorbellButton;
    final parts = <Widget>[
      if (s.volumes.isNotEmpty || button != null)
        CsGroup(
          children: [
            for (final v in s.volumes)
              LevelSlider(
                key: Key('sounds.volume.${v.kind}'),
                icon: volumeIcon(v.kind),
                title: volumeLabel(l, v.kind),
                level: v.level,
                label: (x) => '$x',
                onChanged: editable
                    ? (x) => unawaited(cubit.setVolume(v.kind, x))
                    : null,
              ),
            if (button != null)
              CsSwitchRow(
                key: const Key('sounds.doorbellButton'),
                icon: CsIcons.bellRinging,
                title: l.soundsDoorbellButton,
                subtitle: l.soundsDoorbellButtonHint,
                value: button,
                onChanged: editable
                    ? (on) => unawaited(cubit.setDoorbellButton(on: on))
                    : null,
              ),
          ],
        ),
      if (s.tunes.isNotEmpty) ...[
        CsSectionHeader(title: l.soundsTunes),
        CsGroup(
          children: [
            for (final x in s.tunes)
              CsRow(
                key: Key('sounds.tune.${x.event}'),
                icon: CsIcons.musicNotes,
                title: tuneEventLabel(l, x.event),
                value: tuneLabel(l, x.tune),
                showChevron: editable,
                onTap: editable
                    ? () async {
                        final pick = await showTuneSheet(
                          context,
                          title: tuneEventLabel(l, x.event),
                          current: x.tune,
                          choices: Tunes.forEvents,
                        );
                        if (pick case (final String tune,)) {
                          await cubit.setTune(x.event, tune);
                        }
                      }
                    : null,
              ),
          ],
        ),
      ],
      for (final c in s.chimes) ...[
        CsSectionHeader(title: c.name),
        _ChimeGroup(chime: c, editable: editable && c.online),
      ],
      CsFootnote(l.soundsSilent, key: const Key('sounds.silent')),
    ];
    return [for (final (i, w) in parts.indexed) CsEntrance(index: i, child: w)];
  }
}

/// One chime: offline (shown as it was, not changed), its volume, light,
/// and what it plays for each detection.
class _ChimeGroup extends StatelessWidget {
  const _ChimeGroup({required this.chime, required this.editable});
  final Chime chime;
  final bool editable;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final cubit = context.read<SoundsCubit>();
    final c = chime;
    final volume = c.volume;
    final led = c.led;
    return CsGroup(
      key: Key('sounds.chime.${c.id}'),
      children: [
        if (!c.online)
          CsRow(
            key: Key('sounds.chime.${c.id}.offline'),
            icon: CsIcons.wifiSlash,
            title: l.soundsChimeOffline,
            subtitle: l.soundsChimeOfflineHint,
            showChevron: false,
          ),
        if (volume != null)
          LevelSlider(
            key: Key('sounds.chime.${c.id}.volume'),
            icon: CsIcons.speakerHigh,
            title: l.soundsChimeVolume,
            level: volume,
            label: (x) => '$x',
            onChanged: editable
                ? (x) => unawaited(cubit.setChimeVolume(c.id, x))
                : null,
          ),
        if (led != null)
          CsSwitchRow(
            key: Key('sounds.chime.${c.id}.led'),
            icon: CsIcons.lightbulb,
            title: l.soundsChimeLight,
            value: led,
            onChanged: editable
                ? (on) => unawaited(cubit.setChimeLed(c.id, on: on))
                : null,
          ),
        for (final x in c.tunes)
          CsRow(
            key: Key('sounds.chime.${c.id}.tune.${x.kind}'),
            icon: x.tune == null ? CsIcons.speakerSlash : CsIcons.musicNotes,
            title: kindLabel(l, x.kind),
            value: tuneLabel(l, x.tune),
            showChevron: editable,
            onTap: editable
                ? () async {
                    final pick = await showTuneSheet(
                      context,
                      title: kindLabel(l, x.kind),
                      current: x.tune,
                      choices: const [null, ...Tunes.melodies],
                    );
                    if (pick case (final tune,)) {
                      await cubit.setChimeTune(c.id, x.kind, tune);
                    }
                  }
                : null,
          ),
      ],
    );
  }
}
