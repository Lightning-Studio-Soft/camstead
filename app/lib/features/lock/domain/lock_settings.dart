import 'package:equatable/equatable.dart';

/// How the app is unlocked. Pattern is Android only.
enum LockMethod { pin, pattern }

/// How long the app may stay in the background before it locks again.
enum LockAfter {
  immediately(Duration.zero),
  oneMinute(Duration(minutes: 1)),
  fiveMinutes(Duration(minutes: 5)),
  fifteenMinutes(Duration(minutes: 15)),
  oneHour(Duration(hours: 1));

  LockAfter(this.duration);
  final Duration duration;

  static LockAfter byName(Object? name) => LockAfter.values.firstWhere(
    (a) => a.name == name,
    orElse: () => LockAfter.oneMinute,
  );
}

/// App lock settings (ADR 0009 decision 4). Phone only: the hub never sees
/// them. The PIN or pattern itself is a `LockCredential` in secure storage.
class LockSettings extends Equatable {
  const LockSettings({
    this.enabled = false,
    this.biometrics = false,
    this.lockAfter = LockAfter.oneMinute,
    this.hideInSwitcher = false,
    this.hidePictures = true,
  });

  factory LockSettings.fromJson(Map<String, dynamic> j) => LockSettings(
    enabled: j['enabled'] == true,
    biometrics: j['biometrics'] == true,
    lockAfter: LockAfter.byName(j['lockAfter']),
    hideInSwitcher: j['hideInSwitcher'] == true,
  );

  final bool enabled;

  /// Face ID / Touch ID / fingerprint first, the PIN or pattern as fallback.
  final bool biometrics;
  final LockAfter lockAfter;

  /// Android: FLAG_SECURE (blank recents preview, no screenshots). iOS: a
  /// blur over the app while it isn't active.
  final bool hideInSwitcher;

  /// Event notifications stay private on the lock screen, without a
  /// picture. Kept apart (see `hideLockScreenPicturesKey`) so background
  /// deliveries can read it.
  final bool hidePictures;

  LockSettings copyWith({
    bool? enabled,
    bool? biometrics,
    LockAfter? lockAfter,
    bool? hideInSwitcher,
    bool? hidePictures,
  }) => LockSettings(
    enabled: enabled ?? this.enabled,
    biometrics: biometrics ?? this.biometrics,
    lockAfter: lockAfter ?? this.lockAfter,
    hideInSwitcher: hideInSwitcher ?? this.hideInSwitcher,
    hidePictures: hidePictures ?? this.hidePictures,
  );

  /// Everything but [hidePictures].
  Map<String, dynamic> toJson() => {
    'enabled': enabled,
    'biometrics': biometrics,
    'lockAfter': lockAfter.name,
    'hideInSwitcher': hideInSwitcher,
  };

  @override
  List<Object?> get props => [
    enabled,
    biometrics,
    lockAfter,
    hideInSwitcher,
    hidePictures,
  ];
}
