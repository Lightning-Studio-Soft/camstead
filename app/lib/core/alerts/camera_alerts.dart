import 'dart:math' as math;

import 'package:camstead/core/api/dto/hub_dto.dart';

/// Which kinds alert this device, per camera and mode, whatever the hub's
/// age: a hub with `cameras` says it in full; an older one has only lists,
/// read and written here as the same thing (contracts/hub-api.md).
abstract final class AlertKinds {
  /// Rings first, then the most specific; motion last.
  static const order = <String>[
    Detection.visitor,
    Detection.person,
    Detection.vehicle,
    Detection.pet,
    Detection.cry,
    Detection.sound,
    Detection.motion,
  ];

  static List<String> sorted(Iterable<String> kinds) {
    final seen = kinds.toSet();
    return [
      for (final k in order)
        if (seen.contains(k)) k,
      for (final k in seen)
        if (!order.contains(k)) k,
    ];
  }

  /// The hub's defaults, for the demo: rings (and people at a doorbell) and
  /// crying at Home; in Away everything but motion where the camera tells
  /// what moved, and a doorbell's cars.
  static CameraAlerts defaults(Iterable<String> detections) {
    final kinds = detections.toSet();
    final doorbell = kinds.contains(Detection.visitor);
    final specific = kinds.any(
      const {Detection.person, Detection.vehicle, Detection.pet}.contains,
    );
    return CameraAlerts(
      home: {
        for (final k in kinds)
          k:
              k == Detection.visitor ||
              k == Detection.cry ||
              (doorbell && k == Detection.person),
      },
      away: {
        for (final k in kinds)
          k:
              !(k == Detection.motion && specific) &&
              !(k == Detection.vehicle && doorbell),
      },
    );
  }
}

/// [from] with or without [id], sorted as the hub answers.
List<String> _listed(List<String> from, String id, {required bool has}) => [
  for (final other in {...from})
    if (other != id) other,
  if (has) id,
]..sort();

/// The kinds an older hub alerts about at Home whatever the camera's choice.
const Set<String> _always = {Detection.visitor, Detection.cry};

extension AlertsByCamera on NotificationSettings {
  /// The hub takes each kind in each mode, and snoozes. An older one's Home
  /// is all that alerts in Away, or rings and crying only.
  bool get perMode => cameras != null;

  /// What [camera] alerts this device about.
  CameraAlerts alertsFor(Camera camera) {
    final all = cameras;
    if (all != null) return all[camera.id] ?? const CameraAlerts();
    final off = mutedCameras.contains(camera.id);
    final own = cameraMutedKinds[camera.id] ?? const <String>[];
    final home = homeCameras.contains(camera.id);
    final away = {
      for (final k in camera.capabilities.detections)
        k: !off && !mutedKinds.contains(k) && !own.contains(k),
    };
    return CameraAlerts(
      away: away,
      home: {
        for (final e in away.entries)
          e.key: e.value && (home || _always.contains(e.key)),
      },
    );
  }

  /// [camera]'s [kind] on or off in [mode]. On an older hub Home follows
  /// Away: turning a kind on at Home brings all of Away's, and off leaves
  /// rings and crying (which go with their Away switch).
  NotificationSettings withKind(
    Camera camera,
    String kind,
    HubMode mode, {
    required bool on,
    required List<Camera> all,
  }) {
    final now = alertsFor(camera);
    if (perMode) {
      return copyWith(
        cameras: {
          ...cameras!,
          camera.id: now.withKind(kind, mode, on: on),
        },
      );
    }
    final mirrors = _atHome(camera);
    if (mode == HubMode.away || _always.contains(kind)) {
      return _unfolded(all)
          ._write(camera, {...now.away, kind: on}, home: mirrors);
    }
    return _unfolded(all)
        ._write(camera, on ? {...now.away, kind: true} : now.away, home: on);
  }

  /// Whether one tap can switch [camera] off, or on to just what it alerted
  /// before. An older hub's lists say "off" beside the picks, so it can,
  /// unless those picks are themselves all off: then only the camera's page
  /// says what to turn on.
  bool canSwitch(Camera camera) =>
      perMode ||
      alertsFor(camera).anyOn ||
      _muted(camera, off: false).alertsFor(camera).anyOn;

  /// [camera] on or off for this device in one go. Off turns every kind off in
  /// both modes; on brings back the person's own picks ([kept], taken when
  /// they were switched off) for the kinds that still exist, and the hub's
  /// defaults ([AlertKinds.defaults]) when nothing was kept, none of its kinds
  /// exist any more or it would leave everything off. A snooze stays as it is.
  ///
  /// On an older hub only `mutedCameras` changes: the lists keep the picks
  /// under it, so off and on gives exactly what was there. Where that can't
  /// work ([canSwitch]) nothing changes.
  NotificationSettings withCamera(
    Camera camera, {
    required bool on,
    CameraAlerts? kept,
  }) {
    if (!perMode) return canSwitch(camera) ? _muted(camera, off: !on) : this;
    final now = alertsFor(camera);
    final target = on
        ? _restored(now.kinds, kept)
        : CameraAlerts(
            home: {for (final k in now.kinds) k: false},
            away: {for (final k in now.kinds) k: false},
          );
    return copyWith(
      cameras: {...cameras!, camera.id: target.withSnooze(now.snoozedUntil)},
    );
  }

  /// [from]'s choices on every other camera of [all], for the kinds both
  /// have. Snoozes stay where they are.
  NotificationSettings withCopies(Camera from, List<Camera> all) {
    final source = alertsFor(from);
    if (perMode) {
      Map<String, bool> merged(Map<String, bool> own, Map<String, bool> of) => {
        for (final e in own.entries) e.key: of[e.key] ?? e.value,
      };
      return copyWith(
        cameras: {
          ...cameras!,
          for (final c in all)
            if (c.id != from.id)
              if (cameras![c.id] case final own?)
                c.id: CameraAlerts(
                  home: merged(own.home, source.home),
                  away: merged(own.away, source.away),
                  snoozedUntil: own.snoozedUntil,
                ),
        },
      );
    }
    final home = _atHome(from);
    var next = _unfolded(all);
    for (final c in all) {
      if (c.id == from.id) continue;
      final own = alertsFor(c).away;
      next = next._write(c, {
        for (final e in own.entries) e.key: source.away[e.key] ?? e.value,
      }, home: home);
    }
    return next;
  }

  /// An older hub's kinds muted everywhere, as each camera's own.
  NotificationSettings _unfolded(List<Camera> all) {
    if (mutedKinds.isEmpty) return this;
    final own = {...cameraMutedKinds};
    for (final c in all) {
      final muted = {
        ...?own[c.id],
        ...c.capabilities.detections.where(mutedKinds.contains),
      };
      if (muted.isNotEmpty) own[c.id] = muted.toList()..sort();
    }
    return copyWith(mutedKinds: const [], cameraMutedKinds: own);
  }

  /// An older hub: [camera] alerts at Home what it does in Away. A muted
  /// camera's list is only what comes back with it.
  bool _atHome(Camera camera) =>
      homeCameras.contains(camera.id) && !mutedCameras.contains(camera.id);

  /// An older hub: [camera] off whatever its other lists say, or not.
  NotificationSettings _muted(Camera camera, {required bool off}) =>
      copyWith(mutedCameras: _listed(mutedCameras, camera.id, has: off));

  /// An older hub's lists for [camera]. With every kind off the camera is
  /// muted and its picks stay under that, for when it's switched on again.
  NotificationSettings _write(
    Camera camera,
    Map<String, bool> away, {
    required bool home,
  }) {
    final id = camera.id;
    final muted = [
      for (final e in away.entries)
        if (!e.value) e.key,
    ]..sort();
    if (muted.length == away.length) return _muted(camera, off: true);
    return _muted(camera, off: false).copyWith(
      homeCameras: _listed(homeCameras, id, has: home),
      cameraMutedKinds: {
        for (final e in cameraMutedKinds.entries)
          if (e.key != id) e.key: e.value,
        if (muted.isNotEmpty) id: muted,
      },
    );
  }
}

extension CameraAlertsNow on CameraAlerts {
  /// Any kind alerts, in either mode (the camera's switch).
  bool get anyOn => kinds.any((k) => home[k] == true || away[k] == true);

  /// Every kind with a switch, in the pages' order.
  List<String> get kinds => AlertKinds.sorted([...away.keys, ...home.keys]);

  /// The kinds that alert in [mode], in the pages' order.
  List<String> on(HubMode mode) => [
    for (final k in kinds)
      if (alerts(k, mode)) k,
  ];

  /// Whether anything would alert at [now] in [mode]: while snoozed, only
  /// rings.
  bool ready(HubMode mode, DateTime now) =>
      snoozedAt(now) ? alerts(Detection.visitor, mode) : on(mode).isNotEmpty;
}

extension QuietNow on GuestHours {
  /// When these hours end, if [local] (the device's wall clock, its zone
  /// theirs) is inside them. A night belongs to the day it starts, as on
  /// the hub.
  DateTime? quietUntil(DateTime local) {
    final (from, to) = (_minutes(start), _minutes(end));
    final now = local.hour * 60 + local.minute;
    bool on(DateTime d) => days.contains(Weekday.values[d.weekday - 1]);
    DateTime at(DateTime d, int m) =>
        DateTime(d.year, d.month, d.day, m ~/ 60, m % 60);
    if (from < to) {
      return now >= from && now < to && on(local) ? at(local, to) : null;
    }
    if (now >= from && on(local)) {
      return at(DateTime(local.year, local.month, local.day + 1), to);
    }
    final before = DateTime(local.year, local.month, local.day - 1);
    return now < to && on(before) ? at(local, to) : null;
  }

  static int _minutes(String hm) {
    final p = hm.split(':');
    return int.parse(p[0]) * 60 + int.parse(p[1]);
  }
}

/// How long a snooze lasts.
enum SnoozeFor {
  halfHour,
  hour,
  fourHours,
  morning;

  /// In minutes from [local], at least one. Morning is the next 8:00 that
  /// is more than an hour away.
  int minutes(DateTime local) {
    switch (this) {
      case SnoozeFor.halfHour:
        return 30;
      case SnoozeFor.hour:
        return 60;
      case SnoozeFor.fourHours:
        return 240;
      case SnoozeFor.morning:
        var at = DateTime(local.year, local.month, local.day, 8);
        if (at.difference(local) <= const Duration(hours: 1)) {
          at = DateTime(local.year, local.month, local.day + 1, 8);
        }
        final left = at.difference(local);
        return math.max(1, (left.inSeconds / 60).ceil());
    }
  }
}

/// What switching a camera on gives back: [kept]'s picks for the [kinds] the
/// camera has now (a kind it never had a pick for gets the default), or the
/// defaults when nothing was kept, none of its kinds are left or it would
/// still alert nothing.
CameraAlerts _restored(List<String> kinds, CameraAlerts? kept) {
  final defaults = AlertKinds.defaults(kinds);
  if (kept == null || !kinds.any(kept.kinds.contains)) return defaults;
  Map<String, bool> pick(Map<String, bool> mine, Map<String, bool> theirs) => {
    for (final e in theirs.entries) e.key: mine[e.key] ?? e.value,
  };
  final picks = CameraAlerts(
    home: pick(kept.home, defaults.home),
    away: pick(kept.away, defaults.away),
  );
  return picks.anyOn ? picks : defaults;
}
