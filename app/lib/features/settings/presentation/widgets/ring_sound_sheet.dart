import 'dart:async';

import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/push/ring_sound.dart';
import 'package:camstead/features/settings/presentation/cubit/ring_sound_cubit.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:get_it/get_it.dart';

/// Settings → Alerts, phones with a doorbell: the sound its rings
/// play on this phone (ADR 0119). Opens [RingSoundSheet].
class RingSoundRow extends StatelessWidget {
  const RingSoundRow({super.key});

  /// Only where the phone can make and ring a sound of its own.
  static bool get available => GetIt.I.isRegistered<RingSounds>();

  @override
  Widget build(BuildContext context) => BlocProvider(
    create: (_) {
      final cubit = GetIt.I<RingSoundCubit>();
      unawaited(cubit.load());
      return cubit;
    },
    child: const RingSoundRowView(),
  );
}

class RingSoundRowView extends StatelessWidget {
  const RingSoundRowView({super.key});

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return BlocBuilder<RingSoundCubit, RingSoundState>(
      builder: (context, s) => CsRow(
        key: const Key('ringSound.row'),
        icon: CsIconsFill.musicNotes,
        title: l.settingsRingSound,
        value: s.loading ? null : (s.sound?.name ?? l.settingsRingSoundDefault),
        onTap: () => unawaited(showRingSoundSheet(context)),
      ),
    );
  }
}

/// The sheet over [context]'s [RingSoundCubit]; the preview stops when it
/// closes.
Future<void> showRingSoundSheet(BuildContext context) async {
  final cubit = context.read<RingSoundCubit>();
  await showCsSheet<void>(
    context,
    title: context.l10n.settingsRingSound,
    scrollable: true,
    builder: (_) =>
        BlocProvider.value(value: cubit, child: const RingSoundSheet()),
  );
  if (!cubit.isClosed) await cubit.preview(RingPreview.none);
}

/// Default or the picked file, each with a play button; "Choose file".
class RingSoundSheet extends StatelessWidget {
  const RingSoundSheet({super.key});

  @override
  Widget build(BuildContext context) {
    final t = context.cs;
    final l = context.l10n;
    final cubit = context.read<RingSoundCubit>();
    return BlocConsumer<RingSoundCubit, RingSoundState>(
      listenWhen: (a, b) => a.effectId != b.effectId,
      listener: (context, s) => switch (s.effect) {
        RingSoundEffect.trimmed => CsToast.show(
          context,
          l.settingsRingSoundTrimmed(RingSound.maxSeconds),
        ),
        RingSoundEffect.unsupported => CsToast.show(
          context,
          l.settingsRingSoundUnsupported,
          kind: CsToastKind.error,
        ),
        RingSoundEffect.failed => CsToast.show(
          context,
          l.settingsRingSoundFailed,
          kind: CsToastKind.error,
        ),
        null => null,
      },
      builder: (context, s) {
        final sound = s.sound;
        Widget play(RingPreview which, String key) => CsCircleButton(
          key: Key('ringSound.play.$key'),
          icon: s.playing == which ? CsIconsFill.stop : CsIconsFill.play,
          semanticsLabel: s.playing == which
              ? l.settingsRingSoundStop
              : l.settingsRingSoundPlay,
          selected: s.playing == which,
          size: 40,
          onPressed: () => unawaited(cubit.preview(which)),
        );
        return Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(l.settingsRingSoundHelper, style: t.text.caption),
            const SizedBox(height: CsSpace.s16),
            CsGroup(
              children: [
                CsRow(
                  key: const Key('ringSound.default'),
                  icon: CsIconsFill.bellRinging,
                  title: l.settingsRingSoundDefault,
                  selected: sound == null,
                  showChevron: false,
                  trailing: play(RingPreview.standard, 'default'),
                  onTap: s.busy ? null : () => unawaited(cubit.useDefault()),
                ),
                if (sound != null)
                  CsRow(
                    key: const Key('ringSound.custom'),
                    icon: CsIconsFill.musicNotes,
                    title: sound.name,
                    selected: true,
                    showChevron: false,
                    trailing: play(RingPreview.custom, 'custom'),
                  ),
              ],
            ),
            const SizedBox(height: CsSpace.s16),
            CsButton.secondary(
              key: const Key('ringSound.choose'),
              label: l.settingsRingSoundChoose,
              icon: CsIconsFill.fileAudio,
              loading: s.busy,
              onPressed: s.busy ? null : () => unawaited(cubit.choose()),
            ),
          ],
        );
      },
    );
  }
}
