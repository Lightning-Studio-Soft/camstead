import 'package:camstead/core/api/dto/local_ai_dto.dart' show CloudAiSwitch;
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/features/account/presentation/cubit/terms_cubit.dart';
import 'package:camstead/features/cloud_ai/domain/ai_cloud.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

/// One-shot UI effects of [CloudAiCubit]. `askConsent`: show the consent
/// sheet that names Anthropic before anything is turned on.
enum CloudAiEffect { failed, planRequired, askConsent, notLinked }

/// The owner's yes to Cloud AI on the hub itself (`/v1/ai/cloud`,
/// 2026-12-10): the hub sends no picture without it.
enum HubAiSwitch {
  /// Not read (not asked, or the hub didn't answer).
  unknown,

  /// A hub from before the switch: it follows the cloud alone.
  older,
  off,
  on,
}

class CloudAiState extends Equatable {
  const CloudAiState({
    required this.hubId,
    this.loading = true,
    this.status,
    this.summary,
    this.captions = const {},
    this.failure,
    this.busy = false,
    this.owner = false,
    this.hubSwitch = HubAiSwitch.unknown,
    this.effect,
    this.effectFailure,
    this.effectId = 0,
  });

  final String hubId;
  final bool loading;
  final AiStatus? status;
  final AiSummary? summary;

  /// Event id → Cloud AI's caption (the last 7 days).
  final Map<String, EventCaption> captions;

  /// Why [status] couldn't be read.
  final AppFailure? failure;

  /// The switch is being changed.
  final bool busy;

  /// Only the hub's owner switches AI for the home.
  final bool owner;

  /// The hub's own switch; pictures go only while it is on.
  final HubAiSwitch hubSwitch;
  final CloudAiEffect? effect;
  final AppFailure? effectFailure;
  final int effectId;

  bool get signedOut => failure?.code == AiErrors.signedOut;

  /// The cloud answered and doesn't offer Cloud AI (no key, or the owner's
  /// `ai/enabled` off): a calm "Not available", not an outage.
  bool get notOffered => failure == null && status?.available == false;

  /// The API down, or nothing answered: a short offline line (AGENTS.md
  /// rule 1).
  bool get unavailable => failure != null && !signedOut;
  bool get entitled => status?.entitled ?? false;

  /// On in the cloud for this home.
  bool get cloudEnabled => status?.enabledFor(hubId) ?? false;

  /// The switch: on in the cloud and not off on the hub (an older hub, or
  /// one that didn't answer, follows the cloud).
  bool get enabled => cloudEnabled && hubSwitch != HubAiSwitch.off;

  /// On in the cloud but off on the hub (a hub updated to the switch, or
  /// turned off there): nothing is described until the owner turns it on
  /// again.
  bool get pausedOnHub => cloudEnabled && hubSwitch == HubAiSwitch.off;

  /// The Today card and Ask: on for this home, and the cloud can answer.
  /// What was described before stays readable while the hub pauses it.
  bool get active => entitled && cloudEnabled && !unavailable && !notOffered;

  CloudAiState copyWith({
    bool? loading,
    AiStatus? status,
    AiSummary? summary,
    Map<String, EventCaption>? captions,
    AppFailure? failure,
    bool clearFailure = false,
    bool? busy,
    HubAiSwitch? hubSwitch,
    CloudAiEffect? effect,
    AppFailure? effectFailure,
    bool keepEffect = false,
  }) => CloudAiState(
    hubId: hubId,
    loading: loading ?? this.loading,
    status: status ?? this.status,
    summary: summary ?? this.summary,
    captions: captions ?? this.captions,
    failure: clearFailure ? null : (failure ?? this.failure),
    busy: busy ?? this.busy,
    owner: owner,
    hubSwitch: hubSwitch ?? this.hubSwitch,
    effect: effect ?? (keepEffect ? this.effect : null),
    effectFailure: effectFailure ?? (keepEffect ? this.effectFailure : null),
    effectId: effect != null ? effectId + 1 : effectId,
  );

  @override
  List<Object?> get props => [
    hubId,
    loading,
    status,
    summary,
    captions,
    failure,
    busy,
    owner,
    hubSwitch,
    effect,
    effectFailure,
    effectId,
  ];
}

/// Cloud AI for one home (ADR 0116): the plan, the owner's switch, today's
/// summary and the cloud's captions for History.
class CloudAiCubit extends Cubit<CloudAiState> {
  CloudAiCubit({
    required String hubId,
    required AiCloud cloud,
    required Clock clock,
    bool owner = false,
    HubRepository? hub,
    this.agreeFirst = agreeToTermsFirst,
  }) : _cloud = cloud,
       _clock = clock,
       _hub = hub,
       super(CloudAiState(hubId: hubId, owner: owner));

  final AiCloud _cloud;
  final Clock _clock;

  /// The hub, for its own switch (Settings → Cloud AI); none elsewhere.
  final HubRepository? _hub;

  /// Cloud AI settings wait for the terms when they changed.
  final Future<bool> Function() agreeFirst;

  /// How far back History asks for captions (the contract's most).
  static const captionDays = 7;

  Future<void> load() async {
    final hubRead = _readHub();
    final r = await _cloud.status();
    await hubRead;
    if (isClosed) return;
    switch (r) {
      case Err(:final failure):
        emit(state.copyWith(loading: false, failure: failure));
        return;
      case Ok(:final value):
        emit(state.copyWith(loading: false, status: value, clearFailure: true));
    }
    if (state.active) await _loadHome();
  }

  Future<void> refresh() => load();

  Future<void> _readHub() async {
    final hub = _hub;
    if (hub == null) return;
    final r = await hub.cloudAi();
    if (isClosed) return;
    emit(state.copyWith(hubSwitch: _switchOf(r), keepEffect: true));
  }

  static HubAiSwitch _switchOf(Result<CloudAiSwitch> r) => switch (r) {
    Ok(:final value) => value.on ? HubAiSwitch.on : HubAiSwitch.off,
    Err(:final failure) when failure.kind == FailureKind.notFound =>
      HubAiSwitch.older,
    Err() => HubAiSwitch.unknown,
  };

  /// The owner's switch on the hub; an older hub has none. Answers the
  /// failure, if any.
  Future<AppFailure?> _switchHub({required bool on}) async {
    final hub = _hub;
    if (hub == null || state.hubSwitch == HubAiSwitch.older) return null;
    final r = await hub.setCloudAi(on: on);
    if (isClosed) return null;
    final now = _switchOf(r);
    // A hub that didn't answer keeps what was known.
    if (now != HubAiSwitch.unknown) {
      emit(state.copyWith(hubSwitch: now, keepEffect: true));
    }
    return now == HubAiSwitch.unknown ? r.failureOrNull : null;
  }

  Future<void> _loadHome() async {
    final since = _clock.now().toUtc().subtract(
      const Duration(days: captionDays),
    );
    final results = await Future.wait([
      _cloud.summary(state.hubId),
      _cloud.captions(state.hubId, since: since),
    ]);
    if (isClosed) return;
    final summary = results[0].valueOrNull as AiSummary?;
    final captions = results[1].valueOrNull as Map<String, EventCaption>?;
    emit(state.copyWith(summary: summary, captions: captions));
  }

  /// The owner turns AI on or off for this home. Off goes to the cloud at
  /// once; on only asks for consent (`CloudAiEffect.askConsent`): the sheet
  /// names Anthropic, and nothing is sent until [confirmEnable] (App Store
  /// guideline 5.1.2(i): permission before data goes to a third-party AI).
  Future<void> setEnabled({required bool on}) async {
    if (!state.owner || state.busy) return;
    if (on) {
      if (!await agreeFirst() || isClosed) return;
      emit(state.copyWith(effect: CloudAiEffect.askConsent));
      return;
    }
    await _send(on: false);
  }

  /// The owner chose Turn on in the consent sheet: only now is AI turned on.
  Future<void> confirmEnable() async {
    if (!state.owner || state.busy) return;
    await _send(on: true);
  }

  /// On: the cloud first (it may want the plan), then the hub. Off: the
  /// hub first (it stops the pictures), then the cloud.
  Future<void> _send({required bool on}) async {
    emit(state.copyWith(busy: true));
    AppFailure? hubFailure;
    if (!on) hubFailure = await _switchHub(on: false);
    if (isClosed) return;
    final r = await _cloud.setHome(
      state.hubId,
      enabled: on,
      utcOffsetMinutes: _clock.now().timeZoneOffset.inMinutes,
    );
    if (isClosed) return;
    switch (r) {
      case Err(:final failure):
        emit(
          state.copyWith(
            busy: false,
            effect: switch (failure.code) {
              AiErrors.planRequired => CloudAiEffect.planRequired,
              // The hub isn't the account's: the screen offers the link.
              AiErrors.notHubOwner => CloudAiEffect.notLinked,
              _ => CloudAiEffect.failed,
            },
            effectFailure: failure,
          ),
        );
      case Ok(:final value):
        if (on) hubFailure = await _switchHub(on: true);
        if (isClosed) return;
        final status = state.status;
        final homes = [
          for (final h in status?.homes ?? const <AiHome>[])
            if (h.hubId != value.hubId) h,
          value,
        ];
        emit(
          state.copyWith(
            busy: false,
            status: AiStatus(
              entitled: status?.entitled ?? true,
              available: status?.available ?? true,
              homes: homes,
              usage: status?.usage,
            ),
            effect: hubFailure != null ? CloudAiEffect.failed : null,
            effectFailure: hubFailure,
          ),
        );
        if (state.active) await _loadHome();
    }
  }
}
