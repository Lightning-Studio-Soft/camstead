import 'dart:async';

import 'package:camstead/core/api/dto/hub_dto.dart';
import 'package:camstead/core/api/dto/manual_recording_dto.dart';
import 'package:camstead/core/errors/result.dart';
import 'package:camstead/core/gallery/gallery_saver.dart';
import 'package:camstead/core/hub/hub_repository.dart';
import 'package:camstead/core/logging/log.dart';
import 'package:camstead/core/share/sharer.dart';
import 'package:camstead/features/live/domain/live_engine.dart';
import 'package:clock/clock.dart';
import 'package:equatable/equatable.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_bloc/flutter_bloc.dart';

enum LiveEffect {
  snapshotFailed,
  sirenOn,
  sirenOff,
  sirenFailed,
  hdFailed,
  talkFailed,
  recordFailed,
  recordingSaved,
  privacyFailed,
  lightFailed,

  /// The video comes through the relay and 80 % of the free allowance is
  /// used (ADR 0015).
  relayWarning,

  /// HD started over a metered relay: it uses the allowance faster
  /// (ADR 0015).
  relayHd,

  /// Answering a doorbell ring, but this phone can't talk here (a viewer
  /// or guest, or a camera without a speaker): the video only.
  answerNoTalk,

  /// A still is ready: the sheet with Download and Share opens
  /// ([LiveState.snapshot]).
  snapshotReady,

  /// The first time the owner opens a camera whose video comes only
  /// through its maker's cloud (Ring, ADR 0061): ask whether to turn that
  /// on, once.
  askCloudVideo,

  /// Video through the maker's cloud couldn't be switched.
  cloudVideoFailed,
}

/// A picture's bytes in [LiveState]'s equality: the same bytes (the same list),
/// not equal ones. Comparing every byte of a picture on each emit (the
/// recording timer alone emits each second) costs too much, and comparing
/// lengths took a different picture of the same size for the one shown (a new
/// ring's). A picture only ever changes by being replaced with another list.
@immutable
class _SameBytes {
  const _SameBytes(this._bytes);
  final Uint8List _bytes;

  static _SameBytes? of(Uint8List? bytes) =>
      bytes == null ? null : _SameBytes(bytes);

  @override
  bool operator ==(Object other) =>
      other is _SameBytes && identical(_bytes, other._bytes);

  @override
  int get hashCode => identityHashCode(_bytes);
}

class LiveState extends Equatable {
  const LiveState({
    required this.cameraId,
    this.camera,
    this.placeholder,
    this.quality = 'sub',
    this.phase = LivePhase.connecting,
    this.view,
    this.switching = false,
    this.stalled = false,
    this.muted = true,
    this.talking = false,
    this.talkBusy = false,
    this.ringing = false,
    this.recording = const ManualRecording(),
    this.recordBusy = false,
    this.recordElapsed = 0,
    this.recordStopReason,
    this.failure,
    this.snapshot,
    this.ptz,
    this.snapshotBusy = false,
    this.sirenBusy = false,
    this.privacyBusy = false,
    this.codecBusy = false,
    this.light,
    this.lightBusy = false,
    this.events = const [],
    this.eventsLoaded = false,
    this.relayBack = false,
    this.effect,
    this.effectId = 0,
    this.decodes,
    this.cloudBusy = false,
  });

  final String cameraId;
  final Camera? camera;

  /// The last picture, under the video until its first frame.
  final Uint8List? placeholder;

  /// `sub` (default) or `main` (HD).
  final String quality;
  final LivePhase phase;

  /// The connection on screen.
  final LiveConnection? view;

  /// An HD/SD swap is connecting behind the current video.
  final bool switching;

  /// The video froze (no new frame for a while): a fresh session is
  /// connecting behind it.
  final bool stalled;
  final bool muted;
  final bool talking;
  final bool talkBusy;

  /// Opened from a tap on a doorbell ring: the microphone stays off until
  /// Talk (ADR 0023, 2026-12-17).
  final bool ringing;
  final ManualRecording recording;
  final bool recordBusy;
  final int recordElapsed;

  /// Why the hub ended the recording on its own (its limits, a full disk,
  /// privacy mode): said when it's saved.
  final RecordingStopReason? recordStopReason;
  final AppFailure? failure;

  /// The last still taken (the snapshot sheet shows it).
  final Uint8List? snapshot;

  /// Direction the camera is turning (joystick held).
  final PtzDirection? ptz;
  final bool snapshotBusy;
  final bool sirenBusy;
  final bool privacyBusy;

  /// The camera is being switched to H.264 (from the codec error panel).
  final bool codecBusy;

  /// The floodlight, once read (cameras with `capabilities.light`).
  final LightState? light;
  final bool lightBusy;

  /// This camera's latest events.
  final List<HubEvent> events;

  /// [events] came from the hub (an empty list then means none yet).
  final bool eventsLoaded;

  /// Relay was just bought: live video is tried again until the hub hears
  /// it from the cloud (about a minute).
  final bool relayBack;
  final LiveEffect? effect;
  final int effectId;

  /// The video codecs this phone plays live (`h264`, `h265`), once read.
  final Set<String>? decodes;

  /// Video through the maker's cloud is being switched (ADR 0061).
  final bool cloudBusy;

  /// The camera's video comes only through its maker's cloud and the
  /// owner hasn't turned that on (ADR 0061): no video is asked for.
  bool get cloudVideoOff =>
      (camera?.cloudVideoOff ?? false) ||
      failure?.code == LiveCubit.cloudVideoOffCode;

  bool get hd => quality == 'main';

  /// HD is there and this phone can play it (ADR 0049): an H.265 main
  /// stream only where the phone decodes H.265. Unknown decoders or an
  /// unknown codec count as playable, as before.
  bool get hdPlayable {
    final main = camera?.stream('main');
    if (main == null) return false;
    final codecs = decodes;
    return codecs == null ||
        !const {'h264', 'h265'}.contains(main.codec) ||
        codecs.contains(main.codec);
  }

  /// The camera is in privacy mode: no video, the controls rest.
  bool get private => camera?.isPrivate ?? false;

  LiveState copyWith({
    Camera? camera,
    Uint8List? placeholder,
    String? quality,
    LivePhase? phase,
    LiveConnection? view,
    bool clearView = false,
    bool? switching,
    bool? stalled,
    bool? muted,
    bool? talking,
    bool? talkBusy,
    bool? ringing,
    ManualRecording? recording,
    bool? recordBusy,
    int? recordElapsed,
    RecordingStopReason? recordStopReason,
    bool clearStopReason = false,
    AppFailure? failure,
    bool clearFailure = false,
    Uint8List? snapshot,
    PtzDirection? ptz,
    bool clearPtz = false,
    bool? snapshotBusy,
    bool? sirenBusy,
    bool? privacyBusy,
    bool? codecBusy,
    LightState? light,
    bool? lightBusy,
    List<HubEvent>? events,
    bool? eventsLoaded,
    bool? relayBack,
    LiveEffect? effect,
    Set<String>? decodes,
    bool? cloudBusy,
  }) => LiveState(
    cameraId: cameraId,
    camera: camera ?? this.camera,
    placeholder: placeholder ?? this.placeholder,
    quality: quality ?? this.quality,
    phase: phase ?? this.phase,
    view: clearView ? null : (view ?? this.view),
    switching: switching ?? this.switching,
    stalled: stalled ?? this.stalled,
    muted: muted ?? this.muted,
    talking: talking ?? this.talking,
    talkBusy: talkBusy ?? this.talkBusy,
    ringing: ringing ?? this.ringing,
    recording: recording ?? this.recording,
    recordBusy: recordBusy ?? this.recordBusy,
    recordElapsed: recordElapsed ?? this.recordElapsed,
    recordStopReason: clearStopReason
        ? null
        : (recordStopReason ?? this.recordStopReason),
    failure: clearFailure ? null : (failure ?? this.failure),
    snapshot: snapshot ?? this.snapshot,
    ptz: clearPtz ? null : (ptz ?? this.ptz),
    snapshotBusy: snapshotBusy ?? this.snapshotBusy,
    sirenBusy: sirenBusy ?? this.sirenBusy,
    privacyBusy: privacyBusy ?? this.privacyBusy,
    codecBusy: codecBusy ?? this.codecBusy,
    light: light ?? this.light,
    lightBusy: lightBusy ?? this.lightBusy,
    events: events ?? this.events,
    eventsLoaded: eventsLoaded ?? this.eventsLoaded,
    relayBack: relayBack ?? this.relayBack,
    effect: effect,
    effectId: effect == null ? effectId : effectId + 1,
    decodes: decodes ?? this.decodes,
    cloudBusy: cloudBusy ?? this.cloudBusy,
  );

  @override
  List<Object?> get props => [
    decodes,
    cloudBusy,
    cameraId,
    camera,
    _SameBytes.of(placeholder),
    quality,
    phase,
    view,
    switching,
    stalled,
    muted,
    talking,
    talkBusy,
    ringing,
    recording,
    recordBusy,
    recordElapsed,
    recordStopReason,
    failure,
    _SameBytes.of(snapshot),
    ptz,
    snapshotBusy,
    sirenBusy,
    privacyBusy,
    codecBusy,
    light,
    lightBusy,
    events,
    eventsLoaded,
    relayBack,
    effect,
    effectId,
  ];
}

/// The camera view: live video (sub stream first, HD swap without a gap),
/// PTZ while the joystick is held, snapshot sharing, the siren, and the
/// camera's recent events.
class LiveCubit extends Cubit<LiveState> {
  LiveCubit({
    required HubRepository hub,
    required LiveEngine engine,
    required Sharer sharer,
    required Clock clock,
    required String cameraId,
    GallerySaver gallery = const UnavailableGallerySaver(),
    Camera? camera,
    Uint8List? placeholder,
    this.ptzRepeat = const Duration(seconds: 1),
    this.ptzTimeout = const Duration(seconds: 3),
    this.stallCheck = const Duration(seconds: 2),
    this.stallAfter = const Duration(seconds: 4),
    this.relayRetryEvery = const Duration(seconds: 15),
    this.relayRetries = 6,
  }) : _hub = hub,
       _engine = engine,
       _sharer = sharer,
       _gallery = gallery,
       _clock = clock,
       _builtAt = clock.now(),
       super(
         LiveState(
           cameraId: cameraId,
           camera: camera,
           placeholder: placeholder,
         ),
       );

  final HubRepository _hub;

  /// Owners, admins and members: record, talk, PTZ, siren, light, privacy.
  /// Viewers and guests only watch.
  bool get controls => _hub.role.controls;

  /// For the presets strip (2026-10-17).
  HubRepository get hub => _hub;

  /// False on a Linux with no sound server: video only, no Sound or Talk.
  bool get sound => _engine.sound;
  final LiveEngine _engine;
  final Sharer _sharer;
  final GallerySaver _gallery;
  final Clock _clock;

  /// When the page was built, for `[live] alert picture in N ms`.
  final DateTime _builtAt;

  /// When the page started or came back from the background, until its
  /// first frame: the time QA reads from `[live] first frame in N ms`.
  DateTime? _startedAt;

  /// How long the first video waits for the camera's details.
  static const cameraWait = Duration(milliseconds: 150);

  /// The hub stops a move 2 s after the last command; re-send while held.
  final Duration ptzRepeat;

  /// How long one PTZ request may take before the next one goes.
  final Duration ptzTimeout;

  /// How often the playing video's frame count is read, and how long
  /// without a new frame counts as frozen (then a fresh session takes over).
  final Duration stallCheck;
  final Duration stallAfter;

  /// After relay was bought, how often and how many more times live video
  /// is tried while the hub still says `relay_limit`: the hub asks the
  /// cloud again within 60 s, so 6 × 15 s covers it with room to spare.
  final Duration relayRetryEvery;
  final int relayRetries;
  int _relayRetriesLeft = 0;
  Timer? _relayTimer;
  Timer? _stallTimer;
  int? _lastFrames;
  int _stillChecks = 0;
  var _checkingStall = false;

  /// [_pending] replaces a frozen video (not an HD/SD swap).
  var _recovering = false;

  /// Fresh sessions tried for this freeze; [maxRecoveries] fail before it
  /// says why, with Retry.
  int _recoveries = 0;
  static const maxRecoveries = 2;

  LiveConnection? _current;
  LiveConnection? _pending;
  Timer? _ptzTimer;
  StreamSubscription<HubUpdate>? _sub;
  var _paused = false;

  /// When the camera left privacy mode. A waking camera can take longer than
  /// one first-frame timeout (the E1 Pro answers RTSP 404 while its lens
  /// turns back), so the first failure soon after gets one more try.
  DateTime? _wokeAt;
  int _talkGeneration = 0;
  int _recordGeneration = 0;
  Timer? _recordTimer;

  /// The timer counts only while the hub captures, from the first frame it
  /// wrote (`clip.startedAt`), never from the press: the camera's next
  /// keyframe can be a second or two away (contracts → Manual recording).
  void _setRecording(ManualRecording recording) {
    _recordTimer?.cancel();
    if (isClosed) return;
    int elapsed() => _clock
        .now()
        .difference(recording.clip!.startedAt)
        .inSeconds
        .clamp(0, recording.limitSeconds);
    emit(
      state.copyWith(
        recording: recording,
        recordElapsed: recording.capturing ? elapsed() : 0,
      ),
    );
    if (recording.capturing) {
      _recordTimer = Timer.periodic(const Duration(seconds: 1), (_) {
        if (!isClosed) emit(state.copyWith(recordElapsed: elapsed()));
      });
    }
  }

  /// What the hub said about the recording being started while its answer
  /// was on the way (capture can begin before the answer arrives).
  HubClip? _recordingNews;

  Future<void> _loadRecording() async {
    // Recording is for roles that control (the hub answers 403 otherwise).
    if (!controls) return;
    final generation = ++_recordGeneration;
    final result = await _hub.recording(state.cameraId);
    if (isClosed || generation != _recordGeneration || state.recordBusy) return;
    if (result.valueOrNull case final recording?) _setRecording(recording);
  }

  Future<void> toggleRecording() async {
    if (state.recordBusy ||
        (state.recording.active && !state.recording.canStop)) {
      return;
    }
    // Record the stream on screen (`quality`): not while another one is
    // connecting behind it (an HD swap, a frozen video being replaced).
    if (!state.recording.active &&
        (state.phase != LivePhase.playing || _pending != null)) {
      return;
    }
    final generation = ++_recordGeneration;
    final previous = state.recording;
    _recordingNews = null;
    emit(state.copyWith(recordBusy: true, clearStopReason: true));
    final result = previous.active
        ? await _hub.stopRecording(state.cameraId, previous.clip!.id)
        : await _hub.startRecording(state.cameraId, state.quality);
    final actual = result.isOk ? result : await _hub.recording(state.cameraId);
    if (isClosed || generation != _recordGeneration) return;
    if (actual.valueOrNull case final value?) {
      // The hub's updates are never older than its answer.
      final news = _recordingNews;
      _setRecording(
        news != null && news.id == value.clip?.id && value.active
            ? value.withClip(news)
            : value,
      );
    }
    _recordingNews = null;
    // Stopped before the camera's first keyframe: nothing was recorded,
    // and nothing went wrong.
    final cancelled =
        previous.starting && result.failureOrNull?.code == 'no_video';
    emit(
      state.copyWith(
        recordBusy: false,
        failure: cancelled ? null : result.failureOrNull,
        effect: cancelled
            ? null
            : !result.isOk
            ? LiveEffect.recordFailed
            : previous.active && result.valueOrNull?.clip != null
            ? LiveEffect.recordingSaved
            : null,
      ),
    );
  }

  Future<void> start() async {
    _startedAt = _clock.now();
    _sub = _hub.updates.listen(_onUpdate);
    // What this phone decodes: HD follows it (ADR 0049).
    unawaited(
      _engine.decodes().then((codecs) {
        if (!isClosed) emit(state.copyWith(decodes: codecs));
      }),
    );
    final cameraF = _hub.camera(state.cameraId);
    final eventsF = _hub.events(cameraId: state.cameraId, limit: 12);
    Camera? known;
    if (state.camera == null) {
      // What this phone kept comes at once. A hub that must be reached first
      // answers when the link is up: the video's offer is gathered meanwhile
      // (the hub itself refuses a private camera, or one whose cloud video
      // is off).
      known = await cameraF
          .then((r) => r.valueOrNull)
          .timeout(cameraWait, onTimeout: () => null);
      if (isClosed) return;
      if (known != null) {
        emit(state.copyWith(camera: known));
        _answerWhenReady();
      }
    }
    if (known == null) {
      unawaited(
        cameraF.then((r) {
          final c = r.valueOrNull;
          if (!isClosed && c != null) _setCamera(c);
        }),
      );
    }
    if (state.placeholder == null &&
        !state.private &&
        _hub.permissionsOn(state.cameraId).live &&
        (state.camera?.capabilities.snapshot ?? true)) {
      unawaited(
        _hub.snapshot(state.cameraId).then((r) {
          final b = r.valueOrNull;
          if (!isClosed && b != null) emit(state.copyWith(placeholder: b));
        }),
      );
    }
    _open();
    unawaited(_loadRecording());
    unawaited(_loadLight());
    final events = (await eventsF).valueOrNull;
    if (!isClosed && events != null) {
      emit(state.copyWith(events: events.events, eventsLoaded: true));
    }
  }

  void _onUpdate(HubUpdate u) {
    if (isClosed) return;
    if (u case LinkChanged(link: HubLink.online)) unawaited(_hubBack());
    switch (u) {
      case Resynced():
        if (!state.recordBusy) unawaited(_loadRecording());
      // A recording being started: its answer is still on the way.
      case ClipChanged(:final clip)
          when state.recordBusy &&
              !state.recording.active &&
              clip.manual &&
              clip.recording &&
              clip.cameraId == state.cameraId:
        _recordingNews = clip;
      // Capture began, paused or came back, or a fragment was written.
      case ClipChanged(:final clip)
          when clip.id == state.recording.clip?.id && clip.recording:
        final before = state.recording.clip!;
        final recording = state.recording.withClip(clip);
        if (before.capturing != clip.capturing ||
            before.startedAt != clip.startedAt) {
          _setRecording(recording);
        } else {
          emit(state.copyWith(recording: recording));
        }
      // It ended on its own (a limit, a full disk, privacy mode): the toast
      // that says it's saved says why (2026-10-17).
      case RecordingStopped(:final clipId, :final reason)
          when clipId == state.recording.clip?.id:
        emit(state.copyWith(recordStopReason: reason));
      case ClipChanged(:final clip)
          when clip.id == state.recording.clip?.id && !clip.recording:
        _setRecording(state.recording.idle.withClip(clip));
        if (!state.recordBusy) {
          emit(state.copyWith(effect: LiveEffect.recordingSaved));
        }
      case ClipRemoved(:final clipId) when clipId == state.recording.clip?.id:
        _setRecording(state.recording.idle);
        if (!state.recordBusy) {
          emit(
            state.copyWith(
              failure: const AppFailure(
                FailureKind.cameraOffline,
                code: 'no_video',
              ),
              effect: LiveEffect.recordFailed,
            ),
          );
        }
      case AccessChanged() || GroupsChanged():
        unawaited(_checkAccess());
      case CameraUpdated(:final camera) when camera.id == state.cameraId:
        _setCamera(camera);
      case EventArrived(:final event) when event.cameraId == state.cameraId:
        final known = state.events.any((e) => e.id == event.id);
        emit(
          state.copyWith(
            events: known
                ? [
                    for (final e in state.events)
                      if (e.id == event.id) event else e,
                  ]
                : [event, ...state.events],
          ),
        );
      default:
        break;
    }
  }

  /// When video over the relay can start again (the home's allowance
  /// resets), when it's used up.
  DateTime? get relayResetsAt => _hub.relay?.resetsAt;

  /// Hubs already warned at 80 % in this run of the app (once is enough).
  static final _relayWarned = <String>{};

  /// Warns once when the video comes through the relay and 80 % of the
  /// home's free allowance is used.
  Future<void> _checkRelay(LiveConnection conn) async {
    if (_hub.relay?.state != RelayState.warning ||
        _relayWarned.contains(_hub.hubId)) {
      return;
    }
    if (!await conn.relayed() || isClosed) return;
    _relayWarned.add(_hub.hubId);
    emit(state.copyWith(effect: LiveEffect.relayWarning));
  }

  /// Hubs already told in this run that HD uses relay data faster.
  static final _hdNoted = <String>{};

  /// Says once that HD uses the relay allowance faster, when HD starts
  /// over a metered relay (P2P costs nothing, your own TURN has no limit).
  Future<void> _noteRelayHd(LiveConnection conn) async {
    final relay = _hub.relay;
    if (relay == null ||
        relay.limitBytes == null ||
        relay.state.blocksVideo ||
        _hdNoted.contains(_hub.hubId)) {
      return;
    }
    if (!await conn.relayed() || isClosed) return;
    _hdNoted.add(_hub.hubId);
    emit(state.copyWith(effect: LiveEffect.relayHd));
  }

  /// Tests: forget which hubs were warned.
  @visibleForTesting
  static void resetRelayWarnings() {
    _relayWarned.clear();
    _hdNoted.clear();
  }

  /// This phone's access changed (its role, scope or a guest's hours, or the
  /// groups): when the hub no longer shows this camera, the video ends at
  /// once (the hub has closed it already) instead of when the link times out.
  Future<void> _checkAccess() async {
    // Share device v2 (ADR 0042): live view turned off for this phone (on
    // this camera, ADR 0046), or back on.
    if (!_hub.permissionsOn(state.cameraId).live) {
      _liveOff();
      return;
    }
    if (state.failure?.code == liveOffCode) {
      _open();
      return;
    }
    final r = await _hub.camera(state.cameraId);
    if (isClosed) return;
    final failure = r.failureOrNull;
    const lost = {
      FailureKind.notFound,
      FailureKind.forbidden,
      FailureKind.outsideHours,
      FailureKind.unauthorized,
    };
    if (!lost.contains(failure?.kind)) return;
    final conn = _current;
    _current = null;
    _pending = null;
    unawaited(conn?.close());
    emit(
      state.copyWith(
        phase: LivePhase.failed,
        failure: failure,
        clearView: true,
        switching: false,
      ),
    );
  }

  /// A fresher camera. Entering privacy mode ends the video (the hub has
  /// closed it already); leaving it reconnects. The change may come from
  /// this phone, another phone or the camera's own app.
  void _setCamera(Camera camera) {
    final wasPrivate = state.private;
    final before = state.camera?.status;
    final wasCloudOff = state.cloudVideoOff;
    emit(state.copyWith(camera: camera));
    _answerWhenReady();
    // Video through the maker's cloud turned off (here, by another phone or
    // in settings) or on (ADR 0061).
    if (camera.cloudVideoOff) {
      if (!wasCloudOff || state.phase != LivePhase.failed) _cloudOff();
      return;
    }
    if (wasCloudOff) {
      if (!_paused) _open();
      return;
    }
    if (camera.isPrivate && !wasPrivate) {
      unawaited(_sleep());
    } else if (!camera.isPrivate && wasPrivate && !_paused) {
      _wokeAt = _clock.now();
      _open();
    } else if (!_paused && _waitsForCamera) {
      _followCamera(camera.status, before);
    }
  }

  /// Showing "Connecting" while the hub tries the camera again, with no
  /// session open (ADR 0048).
  var _awaitingCamera = false;

  /// The video failed because the camera didn't answer (not live view off
  /// for this phone, not the relay's limit), or it's being tried again:
  /// the view follows the camera's status.
  bool get _waitsForCamera {
    if (_awaitingCamera) return true;
    if (state.phase != LivePhase.failed) return false;
    if (state.failure?.code == cloudVideoOffCode) return false;
    return switch (state.failure?.kind) {
      FailureKind.forbidden ||
      FailureKind.relayLimit ||
      FailureKind.outsideHours ||
      FailureKind.unauthorized => false,
      _ => true,
    };
  }

  /// The phone's network came back (ADR 0048): the hub shows the camera
  /// connecting, then online. The view says "Connecting" meanwhile and
  /// opens the video as soon as the camera answers, without Retry.
  void _followCamera(CameraStatus status, CameraStatus? before) {
    switch (status) {
      case CameraStatus.online when before != CameraStatus.online:
        _awaitingCamera = false;
        unawaited(retry());
      case CameraStatus.connecting when !_awaitingCamera:
        _awaitingCamera = true;
        emit(state.copyWith(phase: LivePhase.connecting, clearFailure: true));
      case CameraStatus.offline when _awaitingCamera:
        _awaitingCamera = false;
        emit(
          state.copyWith(
            phase: LivePhase.failed,
            failure: const AppFailure(FailureKind.cameraOffline),
          ),
        );
      // Still as it was, or a state the hub answers for itself.
      case CameraStatus.online ||
          CameraStatus.connecting ||
          CameraStatus.offline ||
          CameraStatus.authFailed ||
          CameraStatus.privacy:
        break;
    }
  }

  Future<void> _sleep() async {
    _talkGeneration++;
    ptzRelease();
    await _closeAll();
    if (isClosed) return;
    emit(
      state.copyWith(
        phase: LivePhase.closed,
        talking: false,
        talkBusy: false,
        clearView: true,
        clearFailure: true,
      ),
    );
  }

  Future<void> _loadLight() async {
    if (state.camera?.capabilities.light != true || !controls) return;
    final light = (await _hub.light(state.cameraId)).valueOrNull;
    if (!isClosed && light != null && !state.lightBusy) {
      emit(state.copyWith(light: light));
    }
  }

  /// Switches the floodlight. The switch moves at once; a failure says so
  /// and shows what the camera reports instead (a lost answer may still have
  /// switched it, so it is read, never sent again).
  Future<void> setLight({required bool on}) async {
    if (state.lightBusy) return;
    final before = state.light ?? LightState(on: !on);
    emit(
      state.copyWith(
        lightBusy: true,
        light: LightState(on: on, brightness: before.brightness),
      ),
    );
    final r = await _hub.setLight(state.cameraId, LightRequest(on: on));
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(lightBusy: false, light: value));
      case Err(:final failure):
        emit(
          state.copyWith(
            lightBusy: false,
            light: before,
            failure: failure,
            effect: LiveEffect.lightFailed,
          ),
        );
        final actual = (await _hub.light(state.cameraId)).valueOrNull;
        if (!isClosed && actual != null) emit(state.copyWith(light: actual));
    }
  }

  /// Switches privacy mode. On: the camera sleeps, video and alerts pause;
  /// off: the video reconnects as soon as the hub says so.
  Future<void> setPrivacy({required bool on}) async {
    if (state.privacyBusy || state.private == on) return;
    emit(state.copyWith(privacyBusy: true));
    final r = await _hub.setPrivacy(state.cameraId, on: on);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(privacyBusy: false));
        _setCamera(value);
      case Err(:final failure):
        emit(
          state.copyWith(
            privacyBusy: false,
            failure: failure,
            effect: LiveEffect.privacyFailed,
          ),
        );
        // A refused or lost switch may still have happened: ask again.
        final c = (await _hub.camera(state.cameraId)).valueOrNull;
        if (!isClosed && c != null) _setCamera(c);
    }
  }

  /// The hub's code when live view is off for this phone (ADR 0042).
  static const liveOffCode = 'live_off';

  /// The hub's code when this phone can't decode any stream the camera
  /// sends (H.265 only and no H.265 decoder, ADR 0049).
  static const codecUnsupportedCode = 'codec_unsupported';

  /// The hub's code while a camera's video waits for the owner to turn on
  /// video through its maker's cloud (Ring, ADR 0061).
  static const cloudVideoOffCode = 'cloud_video_off';

  /// Owners and admins turn video through the maker's cloud on or off.
  bool get manages => _hub.role.manages;

  /// The first-view question was asked in this view already.
  var _askedCloud = false;

  /// No video: this camera's comes only through its maker's cloud, which
  /// the owner hasn't turned on. Nothing is asked of the hub; the owner is
  /// asked once, the first time ([LiveEffect.askCloudVideo]).
  void _cloudOff() {
    _stallTimer?.cancel();
    final a = _current;
    final b = _pending;
    _current = null;
    _pending = null;
    unawaited(a?.close());
    unawaited(b?.close());
    final ask =
        state.camera?.cloudVideo == CloudVideo.ask && manages && !_askedCloud;
    if (ask) _askedCloud = true;
    emit(
      state.copyWith(
        phase: LivePhase.failed,
        failure: const AppFailure(
          FailureKind.unknown,
          code: cloudVideoOffCode,
          status: 409,
        ),
        clearView: true,
        switching: false,
        stalled: false,
        talking: false,
        talkBusy: false,
      ),
    );
    // The question comes a moment later: opened from the grid (the camera
    // known), this runs while the view is still being built, before it
    // listens for one-shot effects.
    if (ask) {
      scheduleMicrotask(() {
        if (isClosed || !state.cloudVideoOff) return;
        emit(state.copyWith(effect: LiveEffect.askCloudVideo));
      });
    }
  }

  /// The owner's answer: video through the maker's cloud [on] ("Turn on")
  /// or off ("Not now", not asked again). On, the video starts as soon as
  /// the hub answers.
  Future<void> setCloudVideo({required bool on}) async {
    if (state.cloudBusy) return;
    emit(state.copyWith(cloudBusy: true));
    final r = await _hub.setCloudVideo(state.cameraId, on: on);
    if (isClosed) return;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(cloudBusy: false));
        _setCamera(value);
      case Err(:final failure):
        emit(
          state.copyWith(
            cloudBusy: false,
            failure: failure,
            effect: LiveEffect.cloudVideoFailed,
          ),
        );
        // The calm state again (the camera still has it off).
        if (state.camera?.cloudVideoOff ?? false) _cloudOff();
    }
  }

  /// Live view is off for this phone: no video, quietly, and no retry.
  void _liveOff() {
    final conn = _current;
    _current = null;
    _pending = null;
    unawaited(conn?.close());
    emit(
      state.copyWith(
        phase: LivePhase.failed,
        failure: const AppFailure(FailureKind.forbidden, code: liveOffCode),
        clearView: true,
        switching: false,
      ),
    );
  }

  void _open() {
    _awaitingCamera = false;
    final camera = state.camera;
    if (!_hub.permissionsOn(state.cameraId).live) {
      _liveOff();
      return;
    }
    if (state.private) {
      emit(state.copyWith(phase: LivePhase.closed, clearFailure: true));
      return;
    }
    // Ring's video only through Ring's cloud, not turned on (ADR 0061):
    // never asked for.
    if (camera != null && camera.cloudVideoOff) {
      _cloudOff();
      return;
    }
    if (camera != null && camera.status == CameraStatus.offline) {
      emit(
        state.copyWith(
          phase: LivePhase.failed,
          failure: const AppFailure(FailureKind.cameraOffline),
        ),
      );
      return;
    }
    final conn = _engine.open(
      cameraId: state.cameraId,
      stream: state.quality,
      audio: sound,
    );
    _current = conn;
    conn.setMuted(muted: state.muted);
    emit(
      state.copyWith(view: conn, phase: conn.phase.value, clearFailure: true),
    );
    conn.phase.addListener(() => _onPhase(conn));
  }

  void _onPhase(LiveConnection conn) {
    if (isClosed) return;
    final p = conn.phase.value;
    if (identical(conn, _pending)) {
      if (p == LivePhase.playing) {
        // HD/SD swap: the new stream has its first frame; show it, close
        // the old one.
        final old = _current;
        old?.setMuted(muted: true);
        conn.setMuted(muted: state.muted);
        _current = conn;
        _pending = null;
        // A frozen HD video came back in Standard: say so.
        final fellBack = _recovering && state.hd && conn.stream != 'main';
        _recovering = false;
        emit(
          state.copyWith(
            view: conn,
            quality: conn.stream,
            phase: LivePhase.playing,
            switching: false,
            stalled: false,
            effect: fellBack ? LiveEffect.hdFailed : null,
          ),
        );
        unawaited(old?.close());
        _watchStall();
        if (conn.stream == 'main') unawaited(_noteRelayHd(conn));
      } else if (p == LivePhase.failed) {
        _pending = null;
        unawaited(conn.close());
        if (_recovering && _recoveries < maxRecoveries) {
          // A camera hiccup can outlast one first-frame timeout (the E1 Pro
          // stops both streams for up to ~25 s under load): try once more.
          _recovering = false;
          _recoverStall();
          return;
        }
        if (_recovering) {
          // The frozen video couldn't be replaced: say why, with Retry.
          _recovering = false;
          _stallTimer?.cancel();
          final frozen = _current;
          _current = null;
          unawaited(frozen?.close());
          emit(
            state.copyWith(
              phase: LivePhase.failed,
              failure: conn.failure ?? const AppFailure(FailureKind.offline),
              stalled: false,
              clearView: true,
            ),
          );
          return;
        }
        emit(
          state.copyWith(
            switching: false,
            stalled: false,
            effect: LiveEffect.hdFailed,
          ),
        );
      }
      return;
    }
    if (!identical(conn, _current) || p == LivePhase.closed) return;
    if (p == LivePhase.playing) {
      _wokeAt = null;
      if (_startedAt case final t?) {
        // How long the page waited for its video (QA times rings by it).
        _startedAt = null;
        final ms = _clock.now().difference(t).inMilliseconds;
        Log.i(
          'live',
          'first frame in $ms ms${away ? ' through the helper' : ''}',
        );
      }
      _watchStall();
      unawaited(_checkRelay(conn));
      if (conn.stream == 'main') unawaited(_noteRelayHd(conn));
    }
    if (p == LivePhase.failed) _stallTimer?.cancel();
    final wokeAt = _wokeAt;
    if (p == LivePhase.failed &&
        wokeAt != null &&
        _clock.now().difference(wokeAt) < const Duration(seconds: 30)) {
      _wokeAt = null;
      unawaited(retry());
      return;
    }
    final limited =
        p == LivePhase.failed && conn.failure?.kind == FailureKind.relayLimit;
    // Relay was bought: the hub may not have heard yet; try again shortly.
    final again = limited && _relayRetriesLeft > 0;
    if (again) {
      _relayRetriesLeft--;
      _relayTimer?.cancel();
      _relayTimer = Timer(relayRetryEvery, () {
        if (!isClosed && !_paused) unawaited(retry());
      });
    } else if (p == LivePhase.playing || p == LivePhase.failed) {
      _relayRetriesLeft = 0;
    }
    emit(
      state.copyWith(
        phase: p,
        // The stream the hub serves, which can be another than asked
        // (an H.265 main on a phone without H.265, ADR 0049).
        quality: p == LivePhase.playing ? conn.stream : null,
        failure: conn.failure,
        talking: conn.talking,
        relayBack: again || (state.relayBack && p == LivePhase.connecting),
      ),
    );
    if (p == LivePhase.playing) _answerWhenReady();
    // Past the relay allowance: learn the new status, so the screens say so.
    if (limited) unawaited(_hub.refreshRelay());
  }

  /// Relay was just bought ("Get more"): try live video now and again every
  /// [relayRetryEvery] while the hub still refuses it, [relayRetries] times
  /// at most, saying it's on its way meanwhile.
  Future<void> retryAfterPurchase() async {
    _relayRetriesLeft = relayRetries;
    emit(state.copyWith(relayBack: true));
    await retry();
  }

  /// Watch the video on screen for a freeze (from its first frame on).
  void _watchStall() {
    _stallTimer?.cancel();
    _lastFrames = null;
    _stillChecks = 0;
    _recoveries = 0;
    _stallTimer = Timer.periodic(stallCheck, (_) => unawaited(_checkStall()));
  }

  Future<void> _checkStall() async {
    final conn = _current;
    if (conn == null || _checkingStall || _paused || isClosed) return;
    _checkingStall = true;
    final stats = await conn.stats();
    _checkingStall = false;
    if (stats == null || isClosed || !identical(conn, _current)) return;
    final last = _lastFrames;
    if (last == null || stats.framesDecoded > last) {
      _lastFrames = stats.framesDecoded;
      _stillChecks = 0;
      if (state.stalled) _unstall();
      return;
    }
    _stillChecks++;
    if (_recovering || stallCheck * _stillChecks < stallAfter) return;
    // What froze: no packets (the camera or the network), or packets but
    // no decoded frames (the decoder).
    Log.d(
      'live',
      'frozen ${conn.stream}: decoded ${stats.framesDecoded}, received '
          '${stats.framesReceived} frames, ${stats.packetsReceived} packets',
    );
    _recoverStall();
  }

  /// The video froze: connect a fresh session behind it and swap on its
  /// first frame, like an HD swap.
  void _recoverStall() {
    if (_pending != null || state.talking || state.talkBusy) {
      // A swap is already on its way, or a talk session would be cut:
      // the next check tries again.
      if (!state.stalled) emit(state.copyWith(stalled: true));
      return;
    }
    Log.w('live', 'video froze for ${stallAfter.inSeconds} s; reconnecting');
    _recovering = true;
    _recoveries++;
    // A frozen HD video comes back in Standard: it asks far less of the
    // camera and the network (the E1 Pro stops both streams when HD is too
    // much for it, 2026-10-10). Not while HD is recorded: the hub holds
    // main for the recording, and opening sub as well would make a
    // single-stream camera serve both, which freezes it.
    final conn = _engine.open(
      cameraId: state.cameraId,
      stream: state.hd && !state.recording.active ? 'sub' : state.quality,
      audio: sound,
    );
    _pending = conn;
    emit(state.copyWith(stalled: true));
    conn.phase.addListener(() => _onPhase(conn));
  }

  /// The frozen video came back by itself first.
  void _unstall() {
    _recoveries = 0;
    final pending = _pending;
    if (_recovering && pending != null) {
      _pending = null;
      unawaited(pending.close());
    }
    _recovering = false;
    emit(state.copyWith(stalled: false));
  }

  /// SD ↔ HD. The current video keeps playing until the other stream's
  /// first frame. Not while recording: the recording keeps the stream it
  /// started on, and a camera that serves one stream at a time (the E1
  /// family) freezes when it has to serve both.
  void toggleHd() {
    if (state.switching ||
        _pending != null ||
        state.talking ||
        state.talkBusy ||
        state.recordBusy ||
        state.recording.active ||
        state.phase != LivePhase.playing) {
      return;
    }
    final target = state.hd ? 'sub' : 'main';
    // HD only where it plays: an H.265 main on a phone without H.265
    // would be served as Standard anyway (ADR 0049).
    if (target == 'main' && state.camera != null && !state.hdPlayable) return;
    final conn = _engine.open(
      cameraId: state.cameraId,
      stream: target,
      audio: sound,
    );
    _pending = conn;
    emit(state.copyWith(switching: true));
    conn.phase.addListener(() => _onPhase(conn));
  }

  void toggleSound() {
    if (!sound) return;
    final muted = !state.muted;
    _current?.setMuted(muted: muted);
    emit(state.copyWith(muted: muted));
  }

  /// Answering a doorbell ring (ADR 0023): talk starts with the video's
  /// first frame. When this phone can't talk to the camera, it says so
  /// and the video plays; a refused microphone says so too (talkFailed).
  void answer() {
    if (isClosed) return;
    _answering = true;
    if (state.ringing) emit(state.copyWith(ringing: false));
    _answerWhenReady();
  }

  /// Opened from a tap on a ring: the video, the microphone off, Talk and
  /// Dismiss on top until one is chosen (2026-12-17).
  void ring() {
    if (isClosed || state.talking) return;
    emit(state.copyWith(ringing: true));
  }

  /// Dismiss on a ring that has no page to leave: the plain live view.
  void dismissRing() {
    if (isClosed || !state.ringing) return;
    emit(state.copyWith(ringing: false));
  }

  /// Reaching the hub through the helper (away from home), for "Connecting
  /// away from home".
  bool get away => _hub.route == HubRoute.relay;

  /// The ring's own picture (from its alert): shown at once while the
  /// video connects, unless the camera's picture came first. [again]: a
  /// ring tapped with this page open already: the new ring's picture takes
  /// the place of the one shown, until the video plays.
  void ringPicture(Uint8List jpeg, {bool again = false}) {
    if (isClosed) return;
    if (again ? state.phase == LivePhase.playing : state.placeholder != null) {
      return;
    }
    emit(state.copyWith(placeholder: jpeg));
    // Once per page opened: QA times a tapped ring by it.
    if (!again && !_pictureLogged) {
      _pictureLogged = true;
      final ms = _clock.now().difference(_builtAt).inMilliseconds;
      Log.i('live', 'alert picture in $ms ms');
    }
  }

  var _pictureLogged = false;

  var _answering = false;

  void _answerWhenReady() {
    final camera = state.camera;
    if (!_answering || isClosed || camera == null) return;
    if (!controls || !camera.capabilities.talk) {
      _answering = false;
      emit(state.copyWith(effect: LiveEffect.answerNoTalk));
      return;
    }
    if (state.phase != LivePhase.playing) return;
    _answering = false;
    unawaited(startTalk());
  }

  Future<void> startTalk() async {
    final current = _current;
    if (current == null ||
        !sound ||
        state.talkBusy ||
        state.talking ||
        state.phase != LivePhase.playing) {
      return;
    }
    final generation = ++_talkGeneration;
    emit(state.copyWith(talkBusy: true));
    final result = await current.startTalk();
    if (isClosed || generation != _talkGeneration) return;
    emit(
      state.copyWith(
        talkBusy: false,
        talking: current.talking,
        failure: result.failureOrNull,
        effect: result.isOk ? null : LiveEffect.talkFailed,
      ),
    );
  }

  Future<void> stopTalk() async {
    _talkGeneration++;
    if (!isClosed) emit(state.copyWith(talking: false, talkBusy: false));
    await _current?.stopTalk();
  }

  /// The link to the hub is up again after the video failed because the
  /// hub was out of reach: open it again, without Retry. A ring opened
  /// away from home sends the video's request home before the helper's
  /// session is up; it times out, and the link comes back through the
  /// helper a moment later (2026-12-17). Refusals (the relay's limit, live
  /// view off) and a camera that didn't answer wait as before.
  Future<void> _hubBack() async {
    if (_reopening || _paused || state.private) return;
    if (state.phase != LivePhase.failed) return;
    final failure = state.failure;
    if (failure == null ||
        failure.kind != FailureKind.offline ||
        failure.code == 'no_video') {
      return;
    }
    Log.i('live', 'the hub is back: opening the video again');
    _reopening = true;
    try {
      await retry();
    } finally {
      _reopening = false;
    }
  }

  var _reopening = false;

  Future<void> retry() async {
    await _closeAll();
    if (isClosed) return;
    final c = (await _hub.camera(state.cameraId)).valueOrNull;
    if (isClosed) return;
    if (c != null) emit(state.copyWith(camera: c));
    _open();
  }

  /// The owner can switch this camera's H.265 encoders to H.264 (ADR
  /// 0051): the same switch as Camera settings, offered where the video
  /// failed for it.
  bool get canSwitchCodec =>
      _hub.role == HubRole.owner &&
      (state.camera?.capabilities.codecSwitch ?? false);

  /// Switches the camera to H.264, then opens the video again. Never sent
  /// twice at once. A failed switch leaves the panel as it was.
  Future<AppFailure?> switchToH264() async {
    if (state.codecBusy || !canSwitchCodec) return null;
    emit(state.copyWith(codecBusy: true));
    final r = await _hub.setVideoCodec(state.cameraId);
    if (isClosed) return r.failureOrNull;
    emit(state.copyWith(codecBusy: false));
    if (r.isOk) await retry();
    return r.failureOrNull;
  }

  /// The app went to the background: end the session.
  Future<void> pause() async {
    if (_paused) return;
    _paused = true;
    await stopTalk();
    ptzRelease();
    await _closeAll();
  }

  void resume() {
    if (!_paused || isClosed) return;
    _paused = false;
    // A ring tapped while this camera's page waits in the background opens
    // no new page: this one comes back, and times its video too.
    _startedAt = _clock.now();
    Log.d('live', 'back from the background: opening the video again');
    _open();
    unawaited(_loadRecording());
  }

  Future<void> _closeAll() async {
    _stallTimer?.cancel();
    _recovering = false;
    final a = _current;
    final b = _pending;
    _current = null;
    _pending = null;
    if (!isClosed && state.switching) emit(state.copyWith(switching: false));
    await Future.wait([?a?.close(), ?b?.close()]);
  }

  /// Joystick held towards [direction]: move now, and again every
  /// [ptzRepeat] while held.
  void ptzPress(PtzDirection direction) {
    if (state.ptz == direction) return;
    _ptzTimer?.cancel();
    emit(state.copyWith(ptz: direction));
    _ptz(PtzRequest.move(direction, speed: 32));
    _ptzTimer = Timer.periodic(ptzRepeat, (_) {
      final d = state.ptz;
      if (d != null) _ptz(PtzRequest.move(d, speed: 32));
    });
  }

  /// Joystick released: stop.
  void ptzRelease() {
    _ptzTimer?.cancel();
    _ptzTimer = null;
    if (state.ptz == null) return;
    if (!isClosed) emit(state.copyWith(clearPtz: true));
    _ptz(const PtzRequest.stop());
  }

  /// What the camera should do next. [_sendPtz] sends one request at a
  /// time, the newest only: a stop never overtakes the move it ends (they'd
  /// race on separate connections), and a slow hub gets no backlog.
  PtzRequest? _ptzNext;
  var _ptzSending = false;

  void _ptz(PtzRequest req) {
    _ptzNext = req;
    if (!_ptzSending) unawaited(_sendPtz());
  }

  Future<void> _sendPtz() async {
    _ptzSending = true;
    try {
      var stopRetries = 1;
      while (_ptzNext != null) {
        final req = _ptzNext!;
        _ptzNext = null;
        // A request that hangs (a dead connection) mustn't hold up the
        // next one, the stop least of all; the hub stops a move nobody
        // renews anyway.
        final r = await _hub
            .ptz(state.cameraId, req)
            .timeout(
              ptzTimeout,
              onTimeout: () => const Err(AppFailure(FailureKind.offline)),
            );
        if (!r.isOk &&
            req.action == 'stop' &&
            _ptzNext == null &&
            stopRetries-- > 0) {
          // The hub also stops a move nobody renews, 2 s on.
          _ptzNext = req;
        }
      }
    } finally {
      _ptzSending = false;
    }
  }

  Future<void> preset(int n) => _hub.ptz(state.cameraId, PtzRequest.preset(n));

  // Presets and the guard position from the presets strip (2026-10-17):
  // through the same queue as the joystick, so they never race a stop.
  void goToPreset(int id) {
    ptzRelease();
    _ptz(PtzRequest.preset(id));
  }

  void goToGuard() {
    ptzRelease();
    _ptz(const PtzRequest.guard());
  }

  /// An HD still, or null after saying it failed.
  Future<Uint8List?> _still() async {
    if (state.snapshotBusy) return null;
    emit(state.copyWith(snapshotBusy: true));
    final r = await _hub.snapshot(
      state.cameraId,
      stream: state.camera?.hasHd ?? false ? 'main' : 'sub',
    );
    if (isClosed) return null;
    switch (r) {
      case Ok(:final value):
        emit(state.copyWith(snapshotBusy: false));
        return value;
      case Err(:final failure):
        emit(
          state.copyWith(
            snapshotBusy: false,
            failure: failure,
            effect: LiveEffect.snapshotFailed,
          ),
        );
        return null;
    }
  }

  String _snapshotName() {
    final name = (state.camera?.name ?? 'camera').toLowerCase().replaceAll(
      RegExp('[^a-z0-9]+'),
      '-',
    );
    final stamp = _clock
        .now()
        .toUtc()
        .toIso8601String()
        .substring(0, 19)
        .replaceAll(':', '');
    return 'camstead-$name-$stamp.jpg';
  }

  /// Takes an HD still for the snapshot sheet (Download or Share).
  Future<void> takeSnapshot() async {
    final jpeg = await _still();
    if (jpeg == null || isClosed) return;
    emit(state.copyWith(snapshot: jpeg, effect: LiveEffect.snapshotReady));
  }

  /// Shares [jpeg] (the sheet's still), or a fresh HD still, through the
  /// system share sheet.
  Future<void> shareSnapshot([Uint8List? jpeg]) async {
    final still = jpeg ?? await _still();
    if (still == null) return;
    await _sharer.shareImage(still, name: _snapshotName());
  }

  /// Saves [jpeg] to Photos or the gallery (2026-10-17).
  Future<SaveOutcome> saveSnapshot(Uint8List jpeg) =>
      _gallery.saveImage(jpeg, name: _snapshotName());

  /// Sounds the siren for the camera's plays (siren settings; 2 by
  /// default, about 10 s). Only ever called after a hold-to-confirm.
  Future<void> siren() async {
    if (state.sirenBusy) return;
    emit(state.copyWith(sirenBusy: true));
    final r = await _hub.siren(state.cameraId, const SirenRequest.on());
    if (isClosed) return;
    emit(
      r.when(
        ok: (_) => state.copyWith(sirenBusy: false, effect: LiveEffect.sirenOn),
        err: (f) => state.copyWith(
          sirenBusy: false,
          failure: f,
          effect: LiveEffect.sirenFailed,
        ),
      ),
    );
  }

  Future<void> sirenOff() async {
    final r = await _hub.siren(state.cameraId, const SirenRequest.off());
    if (isClosed) return;
    if (r.isOk) emit(state.copyWith(effect: LiveEffect.sirenOff));
  }

  @override
  Future<void> close() async {
    _recordTimer?.cancel();
    _stallTimer?.cancel();
    _relayTimer?.cancel();
    _ptzTimer?.cancel();
    if (state.ptz != null) _ptz(const PtzRequest.stop());
    unawaited(_sub?.cancel());
    unawaited(_closeAll());
    await super.close();
  }
}
