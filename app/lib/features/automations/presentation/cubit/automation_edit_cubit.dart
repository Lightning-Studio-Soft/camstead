import 'package:camstead/core/api/dto/automation_dto.dart';
import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/ptz_settings_dto.dart';
import 'package:camstead/core/clock/local_time_zone.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/automations/domain/automation_templates.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// What the builder opens with: a rule to change, or a new one's draft,
/// and what the hub can do (from the list).
class AutomationEditArgs extends Equatable {
  const AutomationEditArgs({
    required this.draft,
    this.automation,
    this.mqtt = false,
    this.email = false,
  });

  /// A saved rule ([draft] is its request).
  factory AutomationEditArgs.edit(
    Automation a, {
    bool mqtt = false,
    bool email = false,
  }) => AutomationEditArgs(
    draft: a.toRequest(),
    automation: a,
    mqtt: mqtt,
    email: email,
  );

  final AutomationRequest draft;
  final Automation? automation;
  final bool mqtt;
  final bool email;

  @override
  List<Object?> get props => [draft, automation, mqtt, email];
}

enum AutomationEditEffect { saved, deleted, tested, failed, invalid }

class AutomationEditState extends Equatable {
  const AutomationEditState({
    required this.draft,
    this.id,
    this.saved,
    this.cameras = const [],
    this.presets = const {},
    this.mqtt = false,
    this.email = false,
    this.timeZone = 'UTC',
    this.saving = false,
    this.testing = false,
    this.deleting = false,
    this.lastRun,
    this.problem,
    this.failure,
    this.effect,
    this.effectId = 0,
  });

  /// The rule as it's being edited.
  final AutomationRequest draft;

  /// Its id once saved.
  final String? id;

  /// What the hub has (for "changed").
  final AutomationRequest? saved;
  final List<Camera> cameras;

  /// Each PTZ camera's presets, once read.
  final Map<String, List<PtzPreset>> presets;
  final bool mqtt;
  final bool email;

  /// This phone's zone, for new hours.
  final String timeZone;
  final bool saving;
  final bool testing;
  final bool deleting;

  /// The last run, a test included.
  final AutomationRun? lastRun;
  final DraftProblem? problem;
  final AppFailure? failure;
  final AutomationEditEffect? effect;
  final int effectId;

  bool get isNew => id == null;
  bool get dirty => saved != draft;
  bool get busy => saving || testing || deleting;

  /// A detection sets it off (one of a combined trigger's counts): steps
  /// may act on "the camera that saw it".
  bool get detection => draft.trigger.hasDetection;

  /// Several triggers (ADR 0042).
  CombinedTrigger? get combined => switch (draft.trigger) {
    final CombinedTrigger c => c,
    _ => null,
  };

  Camera? camera(String id) => cameras.where((c) => c.id == id).firstOrNull;

  AutomationEditState copyWith({
    AutomationRequest? draft,
    String? id,
    AutomationRequest? saved,
    List<Camera>? cameras,
    Map<String, List<PtzPreset>>? presets,
    String? timeZone,
    bool? saving,
    bool? testing,
    bool? deleting,
    AutomationRun? lastRun,
    DraftProblem? problem,
    bool clearProblem = false,
    AppFailure? failure,
    AutomationEditEffect? effect,
  }) => AutomationEditState(
    draft: draft ?? this.draft,
    id: id ?? this.id,
    saved: saved ?? this.saved,
    cameras: cameras ?? this.cameras,
    presets: presets ?? this.presets,
    mqtt: mqtt,
    email: email,
    timeZone: timeZone ?? this.timeZone,
    saving: saving ?? this.saving,
    testing: testing ?? this.testing,
    deleting: deleting ?? this.deleting,
    lastRun: lastRun ?? this.lastRun,
    problem: clearProblem ? null : (problem ?? this.problem),
    failure: failure ?? this.failure,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
  );

  @override
  List<Object?> get props => [
    draft,
    id,
    saved,
    cameras,
    presets,
    mqtt,
    email,
    timeZone,
    saving,
    testing,
    deleting,
    lastRun,
    problem,
    failure,
    effect,
    effectId,
  ];
}

/// The "When / If / Then" builder (ADR 0038). Changes wait for Save; a
/// failed save keeps the edits. Test saves first when there's something new,
/// then runs the saved rule on the hub (never the siren).
class AutomationEditCubit extends Cubit<AutomationEditState> {
  AutomationEditCubit(
    HubRepository hub, {
    required AutomationEditArgs args,
    required LocalTimeZone timeZone,
  }) : _hub = hub,
       _timeZone = timeZone,
       super(
         AutomationEditState(
           draft: args.draft,
           id: args.automation?.id,
           saved: args.automation?.toRequest(),
           mqtt: args.mqtt,
           email: args.email,
           lastRun: args.automation?.lastRun,
         ),
       );

  final HubRepository _hub;
  final LocalTimeZone _timeZone;

  Future<void> load() async {
    final (cameras, zone) = (await _hub.cameras(), await _timeZone.name());
    if (isClosed) return;
    emit(state.copyWith(cameras: cameras.valueOrNull, timeZone: zone));
    for (final s in state.draft.actions) {
      if (s.action case PresetAction(:final camera)) {
        await presetsFor(camera);
      }
    }
  }

  void _edit(AutomationRequest draft) =>
      emit(state.copyWith(draft: draft, clearProblem: true));

  void setName(String name) => _edit(state.draft.copyWith(name: name));

  /// Detections or Home/Away (one trigger). Steps on the camera that saw it
  /// go to every camera when there's none (a mode rule).
  void setTriggerKind({required bool detection}) {
    if (state.combined != null || detection == state.detection) return;
    final d = state.draft;
    final trigger = detection
        ? const DetectionTrigger(detections: [Detection.person])
        : const ModeTrigger(HubMode.away);
    _edit(
      d.copyWith(
        trigger: trigger,
        // A mode rule has no mode condition, and no camera that saw it.
        conditions: detection
            ? d.conditions
            : d.conditions.copyWith(clearMode: true),
        actions: detection
            ? d.actions
            : [for (final s in d.actions) _withoutTrigger(s)],
      ),
    );
  }

  AutomationStep _withoutTrigger(AutomationStep s) {
    final a = s.action;
    if (a.camera != triggerCamera) return s;
    final first = state.cameras.firstOrNull?.id ?? allCameras;
    return s.copyWith(
      action: switch (a) {
        RecordAction(:final seconds) => RecordAction(
          camera: first,
          seconds: seconds,
        ),
        LightAction(:final seconds, :final brightness) => LightAction(
          camera: allCameras,
          seconds: seconds,
          brightness: brightness,
        ),
        PresetAction(:final preset) => PresetAction(
          camera: first,
          preset: preset,
        ),
        PrivacyAction(:final on) => PrivacyAction(camera: allCameras, on: on),
        SirenAction(:final seconds) => SirenAction(
          camera: allCameras,
          seconds: seconds,
        ),
        _ => a,
      },
    );
  }

  void toggleDetection(String kind) {
    final t = state.draft.trigger;
    if (t is! DetectionTrigger) return;
    final kinds = [...t.detections];
    kinds.contains(kind) ? kinds.remove(kind) : kinds.add(kind);
    _edit(state.draft.copyWith(trigger: t.copyWith(detections: kinds)));
  }

  /// [id] null: any camera.
  void toggleCamera(String? id) {
    final t = state.draft.trigger;
    if (t is! DetectionTrigger) return;
    if (id == null) {
      _edit(state.draft.copyWith(trigger: t.copyWith(cameras: const [])));
      return;
    }
    final cameras = [...t.cameras];
    cameras.contains(id) ? cameras.remove(id) : cameras.add(id);
    _edit(state.draft.copyWith(trigger: t.copyWith(cameras: cameras)));
  }

  void setTriggerMode(HubMode mode) {
    if (state.detection) return;
    final d = state.draft;
    _edit(
      d.copyWith(
        trigger: ModeTrigger(mode),
        // A switch to the mode that set it off does nothing.
        actions: [
          for (final s in d.actions)
            if (s.action case ModeAction(mode: final m) when m == mode)
              s.copyWith(action: ModeAction(_other(mode)))
            else
              s,
        ],
      ),
    );
  }

  static HubMode _other(HubMode m) =>
      m == HubMode.away ? HubMode.home : HubMode.away;

  // ---- several triggers, conditions on cameras (2026-10-17, ADR 0042)

  /// [trigger] with what it implies for the rest: no mode condition with a
  /// mode trigger, no "camera that saw it" without a detection, no switch
  /// to a mode that sets it off.
  void _setTrigger(AutomationTrigger trigger) {
    final d = state.draft;
    final modes = trigger.modes.toSet();
    final detection = trigger.hasDetection;
    _edit(
      d.copyWith(
        trigger: trigger,
        conditions: modes.isEmpty
            ? d.conditions
            : d.conditions.copyWith(clearMode: true),
        actions: [
          for (final s in d.actions)
            switch (s.action) {
              ModeAction(:final mode) when modes.contains(mode) => s.copyWith(
                action: ModeAction(_other(mode)),
              ),
              _ when !detection => _withoutTrigger(s),
              _ => s,
            },
        ],
      ),
    );
  }

  /// Another trigger: one becomes "all of" two, within 30 s, in order (a
  /// person on the porch, then on the driveway).
  void addTrigger() {
    const next = DetectionTrigger(detections: [Detection.person]);
    final t = state.draft.trigger;
    switch (t) {
      case CombinedTrigger(:final triggers)
          when triggers.length < AutomationLimits.maxTriggers:
        _setTrigger(t.copyWith(triggers: [...triggers, next]));
      case DetectionTrigger() || ModeTrigger():
        _setTrigger(
          CombinedTrigger(
            triggers: [t, next],
            withinSeconds: 30,
            inOrder: true,
          ),
        );
      default:
        break;
    }
  }

  /// One of a combined trigger's triggers changed (never another combined).
  void updateTrigger(int index, AutomationTrigger next) {
    final c = state.combined;
    if (c == null || next is CombinedTrigger) return;
    if (index < 0 || index >= c.triggers.length) return;
    final triggers = [...c.triggers]..[index] = next;
    _setTrigger(c.copyWith(triggers: triggers));
  }

  /// One gone; the last one left is a trigger of its own again.
  void removeTrigger(int index) {
    final c = state.combined;
    if (c == null || index < 0 || index >= c.triggers.length) return;
    final triggers = [...c.triggers]..removeAt(index);
    _setTrigger(
      triggers.length == 1 ? triggers.single : c.copyWith(triggers: triggers),
    );
  }

  /// Any of them, or all of them within a window (30 s unless set).
  void setMatch(TriggerMatch match) {
    final c = state.combined;
    if (c == null || c.match == match) return;
    _setTrigger(
      match == TriggerMatch.any
          ? c.copyWith(match: match, clearWithin: true, inOrder: false)
          : c.copyWith(match: match, withinSeconds: c.withinSeconds ?? 30),
    );
  }

  void setWithin(int seconds) {
    final c = state.combined;
    if (c == null || c.match != TriggerMatch.all) return;
    _setTrigger(c.copyWith(withinSeconds: seconds));
  }

  void setInOrder({required bool inOrder}) {
    final c = state.combined;
    if (c == null || c.match != TriggerMatch.all) return;
    _setTrigger(c.copyWith(inOrder: inOrder));
  }

  /// A condition on another camera (at most 5).
  void addCameraCondition(CameraCondition condition) {
    final list = state.draft.conditions.cameras;
    if (list.length >= AutomationLimits.maxCameraConditions) return;
    _setCameraConditions([...list, condition]);
  }

  void updateCameraCondition(int index, CameraCondition condition) {
    final list = [...state.draft.conditions.cameras];
    if (index < 0 || index >= list.length) return;
    list[index] = condition;
    _setCameraConditions(list);
  }

  void removeCameraCondition(int index) {
    final list = [...state.draft.conditions.cameras];
    if (index < 0 || index >= list.length) return;
    list.removeAt(index);
    _setCameraConditions(list);
  }

  void _setCameraConditions(List<CameraCondition> list) => _edit(
    state.draft.copyWith(
      conditions: state.draft.conditions.copyWith(cameras: list),
    ),
  );

  /// Only in [mode] (null: any).
  void setConditionMode(HubMode? mode) => _edit(
    state.draft.copyWith(
      conditions: state.draft.conditions.copyWith(
        mode: mode,
        clearMode: mode == null,
      ),
    ),
  );

  void setHours({required bool on}) {
    final c = state.draft.conditions;
    if ((c.hours != null) == on) return;
    _edit(
      state.draft.copyWith(
        conditions: on
            ? c.copyWith(hours: nightHours(state.timeZone))
            : c.copyWith(clearHours: true),
      ),
    );
  }

  void toggleDay(Weekday day) {
    final h = state.draft.conditions.hours;
    if (h == null) return;
    final days = {...h.days};
    if (days.contains(day)) {
      // At least one day.
      if (days.length == 1) return;
      days.remove(day);
    } else {
      days.add(day);
    }
    _setHours(h.copyWith(days: Weekday.values.where(days.contains).toList()));
  }

  void setTimes({String? start, String? end}) {
    final h = state.draft.conditions.hours;
    if (h == null) return;
    final next = h.copyWith(start: start, end: end);
    // The hub refuses a start equal to the end.
    if (next.start == next.end) return;
    _setHours(next);
  }

  void _setHours(GuestHours h) => _edit(
    state.draft.copyWith(conditions: state.draft.conditions.copyWith(hours: h)),
  );

  void setCooldown(int seconds) =>
      _edit(state.draft.copyWith(cooldownSeconds: seconds));

  /// A new step of [kind] (see `stepKinds`), last.
  void addStep(String kind) {
    if (state.draft.actions.length >= AutomationLimits.maxSteps) return;
    final action = newAction(
      kind,
      detection: state.detection,
      cameras: state.cameras,
    );
    // A mode rule switches to the other mode.
    final modes = state.draft.trigger.modes;
    final fixed = switch (action) {
      ModeAction() when modes.isNotEmpty => ModeAction(_other(modes.first)),
      _ => action,
    };
    _edit(
      state.draft.copyWith(
        actions: [...state.draft.actions, AutomationStep(fixed)],
      ),
    );
    if (fixed case PresetAction(:final camera)) {
      _loadPresets(camera);
    }
  }

  void updateStep(int index, AutomationStep step) {
    final steps = [...state.draft.actions];
    if (index < 0 || index >= steps.length) return;
    steps[index] = step;
    _edit(state.draft.copyWith(actions: steps));
    if (step.action case PresetAction(:final camera)) {
      _loadPresets(camera);
    }
  }

  void removeStep(int index) {
    final steps = [...state.draft.actions];
    if (index < 0 || index >= steps.length) return;
    steps.removeAt(index);
    _edit(state.draft.copyWith(actions: steps));
  }

  void setDelay(int index, int seconds) {
    final steps = state.draft.actions;
    if (index < 0 || index >= steps.length) return;
    updateStep(index, steps[index].copyWith(delaySeconds: seconds));
  }

  void _loadPresets(String camera) {
    // Read in the background; the sheet shows numbers until then.
    presetsFor(camera).ignore();
  }

  /// The presets of [cameraId] (a real camera with PTZ presets), read once.
  Future<void> presetsFor(String cameraId) async {
    if (state.presets.containsKey(cameraId)) return;
    final camera = state.camera(cameraId);
    if (camera == null || !(camera.capabilities.ptz?.presets ?? false)) return;
    final r = await _hub.ptzPresets(cameraId);
    if (isClosed) return;
    if (r.valueOrNull case final p?) {
      emit(state.copyWith(presets: {...state.presets, cameraId: p.presets}));
    }
  }

  /// Saves; true when the hub took it.
  Future<bool> save() async {
    if (state.busy) return false;
    final problem = draftProblem(state.draft);
    if (problem != null) {
      emit(
        state.copyWith(problem: problem, effect: AutomationEditEffect.invalid),
      );
      return false;
    }
    final draft = state.draft.copyWith(name: state.draft.name.trim());
    emit(state.copyWith(saving: true));
    final id = state.id;
    final r = id == null
        ? await _hub.createAutomation(draft)
        : await _hub.updateAutomation(id, draft);
    if (isClosed) return false;
    switch (r) {
      case Ok(:final value):
        final req = value.toRequest();
        emit(
          state.copyWith(
            saving: false,
            id: value.id,
            saved: req,
            draft: req,
            effect: AutomationEditEffect.saved,
          ),
        );
        return true;
      case Err(:final failure):
        emit(
          state.copyWith(
            saving: false,
            failure: failure,
            effect: AutomationEditEffect.failed,
          ),
        );
        return false;
    }
  }

  /// Runs the rule now (saved first when it changed).
  Future<void> test() async {
    if (state.busy) return;
    if (state.isNew || state.dirty) {
      if (!await save()) return;
    }
    final id = state.id;
    if (id == null || isClosed) return;
    emit(state.copyWith(testing: true));
    final r = await _hub.testAutomation(id);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(
          state.copyWith(
            testing: false,
            lastRun: value,
            effect: AutomationEditEffect.tested,
          ),
        );
      case Err(:final failure):
        emit(
          state.copyWith(
            testing: false,
            failure: failure,
            effect: AutomationEditEffect.failed,
          ),
        );
    }
  }

  Future<void> delete() async {
    final id = state.id;
    if (id == null || state.busy) return;
    emit(state.copyWith(deleting: true));
    final r = await _hub.deleteAutomation(id);
    if (isClosed) return;
    emit(
      r.when(
        ok: (_) => state.copyWith(
          deleting: false,
          effect: AutomationEditEffect.deleted,
        ),
        err: (f) => state.copyWith(
          deleting: false,
          failure: f,
          effect: AutomationEditEffect.failed,
        ),
      ),
    );
  }
}
