import 'dart:async';

import 'package:camstead/core/api/dto/camera_settings_dto.dart';
import 'package:camstead/core/design/design.dart';
import 'package:camstead/core/hub/active_hub.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/i18n/labels.dart';
import 'package:camstead/features/settings/presentation/cubit/camera_controls_cubit.dart';
import 'package:camstead/features/settings/presentation/widgets/camera_control_labels.dart';
import 'package:camstead/features/settings/presentation/widgets/display_groups.dart';
import 'package:camstead/features/settings/settings_paths.dart';
import 'package:camstead/l10n/l10n.dart';
import 'package:flutter/material.dart';
import 'package:flutter_bloc/flutter_bloc.dart';
import 'package:go_router/go_router.dart';

const cameraSettingsSections = [
  'sounds',
  'display',
  'lights',
  'recording',
  'tracking',
  'storage',
  'device',
  'network',
  'time',
  'maintenance',
];

class CameraControlsScreen extends StatelessWidget {
  const CameraControlsScreen({required this.cameraId, this.section, super.key});
  final String cameraId;
  final String? section;
  @override
  Widget build(BuildContext context) => ActiveHubBuilder(
    builder: (context, hub) {
      final l = context.l10n;
      if (!hub.role.manages) {
        return Scaffold(
          appBar: CsAppBar(title: Text(l.settingsCameraControls)),
          body: CsEmptyState(
            icon: CsIcons.lock,
            title: l.settingsControlsOwner,
          ),
        );
      }
      final selected = section;
      if (selected == null) {
        return _NamedIndex(hub: hub, cameraId: cameraId);
      }
      return BlocProvider(
        key: ValueKey('$cameraId/$selected'),
        create: (_) {
          final cubit = CameraControlsCubit(hub, cameraId, selected);
          unawaited(cubit.load());
          return cubit;
        },
        child: CameraControlsView(section: selected),
      );
    },
  );
}

/// What the index shows: every section but Sounds and Picture and video,
/// which each have their own row on the camera's page.
final List<String> cameraControlsIndexSections = [
  for (final s in cameraSettingsSections)
    if (s != 'display' && s != 'sounds') s,
];

IconData _sectionIcon(String section) => switch (section) {
  'sounds' => CsIcons.speakerHigh,
  'display' => CsIcons.monitor,
  'lights' => CsIcons.lightbulb,
  'recording' => CsIcons.record,
  'tracking' => CsIcons.target,
  'storage' => CsIcons.hardDrives,
  'device' => CsIcons.videoCamera,
  'network' => CsIcons.network,
  'time' => CsIcons.clock,
  'maintenance' => CsIcons.wrench,
  _ => CsIcons.slidersHorizontal,
};

/// The camera's own settings, by section. Titled with the camera's name
/// once it's known.
class CameraControlsIndex extends StatelessWidget {
  const CameraControlsIndex({
    required this.cameraId,
    this.cameraName,
    super.key,
  });
  final String cameraId;
  final String? cameraName;
  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: CsAppBar(
      title: Text(
        cameraName == null
            ? context.l10n.settingsCameraControls
            : context.l10n.settingsCameraAdvancedTitle(cameraName!),
      ),
    ),
    body: ListView(
      padding: CsLayout.inset(context, const EdgeInsets.all(CsSpace.screen)),
      children: [
        CsGroup(
          children: [
            for (final section in cameraControlsIndexSections)
              CsRow(
                key: Key('controls.section.$section'),
                icon: _sectionIcon(section),
                title: cameraControlLabel(context.l10n, section),
                onTap: () => unawaited(
                  context.push(SettingsPaths.cameraSection(cameraId, section)),
                ),
              ),
          ],
        ),
      ],
    ),
  );
}

/// [CameraControlsIndex] titled with the name the hub has for the camera.
class _NamedIndex extends StatefulWidget {
  const _NamedIndex({required this.hub, required this.cameraId});
  final HubRepository hub;
  final String cameraId;

  @override
  State<_NamedIndex> createState() => _NamedIndexState();
}

class _NamedIndexState extends State<_NamedIndex> {
  String? _name;

  @override
  void initState() {
    super.initState();
    unawaited(() async {
      final r = await widget.hub.camera(widget.cameraId);
      if (mounted) setState(() => _name = r.valueOrNull?.name);
    }());
  }

  @override
  Widget build(BuildContext context) =>
      CameraControlsIndex(cameraId: widget.cameraId, cameraName: _name);
}

/// What a write ended with, as a toast: saved, changed meanwhile, or why
/// it failed. For a [CameraControlsCubit]'s `effectId` changes.
void showCameraControlsFeedback(BuildContext context, CameraControlsState s) {
  if (s.failure != null) {
    if (s.failure!.code == 'setting_changed') {
      CsToast.show(
        context,
        context.l10n.settingsControlsChanged,
        kind: CsToastKind.warning,
      );
    } else {
      showFailure(context, s.failure);
    }
  } else {
    CsToast.show(
      context,
      context.l10n.settingsControlsSaved,
      kind: CsToastKind.success,
    );
  }
}

/// One field of a camera's settings section: a switch, or its value and
/// an editor (a sheet of choices, or a text sheet), saved through the
/// [CameraControlsCubit] above it. Also on the SD card page.
class CameraSettingTile extends StatelessWidget {
  const CameraSettingTile({
    required this.field,
    required this.saving,
    this.icon,
    super.key,
  });

  final CameraSetting field;

  /// A write is out: nothing else changes meanwhile.
  final bool saving;

  /// Beside the title, where the rows around it have one.
  final IconData? icon;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    if (field.kind == CameraSettingKind.toggle) {
      return CsSwitchRow(
        key: Key('controls.${field.id}'),
        icon: icon,
        title: cameraControlLabel(l, field.id),
        value: field.value == true,
        onChanged: saving || !field.writable
            ? null
            : (next) => unawaited(
                context.read<CameraControlsCubit>().save(field, next),
              ),
      );
    }
    return CsRow(
      key: Key('controls.${field.id}'),
      icon: icon,
      title: cameraControlLabel(l, field.id),
      value: cameraSettingValue(l, field),
      onTap: saving || !field.writable
          ? null
          : () => unawaited(_edit(context, field)),
      showChevron: field.writable,
    );
  }

  Future<void> _edit(BuildContext context, CameraSetting field) async {
    final cubit = context.read<CameraControlsCubit>();
    final l = context.l10n;
    final title = cameraControlLabel(l, field.id);
    Object? next;
    if (field.kind == CameraSettingKind.choice) {
      next = await showCsSheet<Object>(
        context,
        title: title,
        builder: (ctx) => CsGroup(
          children: [
            for (final option in field.options)
              CsRow(
                key: Key('controls.option.$option'),
                title: cameraSettingValue(l, field.withValue(option)),
                trailing: option == field.value
                    ? const Icon(CsIcons.check)
                    : null,
                onTap: () => Navigator.of(ctx).pop(option),
              ),
          ],
        ),
      );
    } else {
      final entered = await showCsTextSheet(
        context,
        title: title,
        label: field.kind == CameraSettingKind.number
            ? l.settingsControlsRange(field.min!, field.max!)
            : title,
        actionLabel: l.commonSave,
        initial: '${field.value}',
        maxLength: field.maxLength,
        capitalization: TextCapitalization.none,
        keyboardType: field.kind == CameraSettingKind.number
            ? TextInputType.number
            : TextInputType.text,
        fieldKey: Key('controls.edit.${field.id}'),
        actionKey: const Key('controls.save'),
      );
      if (entered == null) return;
      next = field.kind == CameraSettingKind.number
          ? int.tryParse(entered.trim())
          : entered;
      // Invalid numeric input reaches the cubit for a visible error.
      await cubit.save(field, next);
      return;
    }
    if (next == null) return;
    // ---- display (2026-10-17): a new resolution restarts the streams.
    if (!context.mounted || !await confirmDisplayChange(context, field, next)) {
      return;
    }
    await cubit.save(field, next);
  }
}

/// A field's value as its row shows it: units, choices in words.
String cameraSettingValue(AppLocalizations l, CameraSetting field) {
  // ---- display (2026-10-17): "2880 × 1616", keyframes in seconds.
  if (displayValue(l, field) case final shown?) return shown;
  final value = field.value;
  if (value is num) {
    if (field.id == 'trackingStop' || field.id == 'trackingLost') {
      return l.settingsValueSeconds(value.toString());
    }
    if (field.id == 'ntpInterval') {
      return l.settingsValueMinutes(value.toString());
    }
    if (field.id.endsWith('Fps')) return l.settingsValueFps(value.toString());
    if (field.id.endsWith('Bitrate')) {
      return l.settingsValueKbps(value.toString());
    }
    if (field.id == 'speakerVolume') {
      return l.settingsValuePercent(value.toString());
    }
  }
  if (field.id == 'cardCapacity' || field.id == 'cardFree') {
    return l.settingsControlsGiB(
      ((field.value! as num) / 1024).toStringAsFixed(1),
    );
  }
  if (field.id == 'cardMounted' || field.id == 'cardFormatted') {
    return field.value == 1 ? l.settingsControlsYes : l.settingsControlsNo;
  }
  // Nothing from the camera (an empty name, a "-"): said in words.
  if (field.value is String? && isBlankValue(field.value as String?)) {
    return l.commonNotSet;
  }
  return cameraChoiceLabel(l, field.value);
}

class CameraControlsView extends StatelessWidget {
  const CameraControlsView({required this.section, super.key});
  final String section;

  @override
  Widget build(
    BuildContext context,
  ) => BlocConsumer<CameraControlsCubit, CameraControlsState>(
    listenWhen: (a, b) => a.effectId != b.effectId,
    listener: showCameraControlsFeedback,
    builder: (context, s) {
      final l = context.l10n;
      Widget tile(CameraSetting field) =>
          CameraSettingTile(field: field, saving: s.saving);
      return Scaffold(
        appBar: CsAppBar(
          title: Text(cameraControlLabel(l, section)),
          actions: [
            IconButton(
              key: const Key('controls.reload'),
              tooltip: l.commonRetry,
              icon: const Icon(CsIcons.arrowClockwise),
              onPressed: s.saving || s.loading
                  ? null
                  : () => unawaited(context.read<CameraControlsCubit>().load()),
            ),
          ],
        ),
        body: ListView(
          padding: CsLayout.inset(
            context,
            const EdgeInsets.all(CsSpace.screen),
          ),
          children: [
            if (s.loading)
              CsSkeleton(
                height: CsSpace.s40 * 3,
                radius: context.cs.radii.cardBr,
              )
            else if (s.settings == null)
              CsEmptyState(
                icon: CsIcons.wifiSlash,
                title: failureText(l, s.failure),
              )
            else if (s.settings!.fields.isEmpty)
              CsEmptyState(
                icon: CsIcons.gear,
                title: l.settingsControlsUnsupported,
              )
            // ---- display (2026-10-17): under a header each.
            else if (section == 'display')
              for (final (i, (group, fields)) in displayGroups(
                s.settings!.fields,
              ).indexed) ...[
                CsSectionHeader(
                  key: Key('display.group.${group.name}'),
                  title: displayGroupLabel(l, group),
                  padding: EdgeInsets.only(
                    top: i == 0 ? 0 : CsSpace.s16,
                    bottom: CsSpace.s8,
                  ),
                ),
                CsGroup(children: [for (final field in fields) tile(field)]),
              ]
            else
              CsGroup(
                children: [for (final field in s.settings!.fields) tile(field)],
              ),
          ],
        ),
      );
    },
  );
}
