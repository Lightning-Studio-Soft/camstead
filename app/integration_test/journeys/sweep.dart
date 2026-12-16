import 'dart:typed_data';

import 'package:camstead/core/design/cs_empty_state.dart';
import 'package:camstead/core/design/cs_pressable.dart';
import 'package:camstead/core/router/routes.dart';
import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';

import 'journey.dart';
import 'setup.dart';
import 'walk.dart';

/// Dead ends, looked for on every page the router has: nobody keeps a list,
/// a new route is swept the day it's added.
final List<Journey> sweepJourneys = [
  const Journey('sweep-routes', _routes, area: 'Sweeps', minutes: 10),
  const Journey('sweep-routes-demo', _routesDemo, area: 'Sweeps', minutes: 8),
  for (var i = 0; i < _shards; i++)
    Journey(
      'sweep-taps-${i + 1}',
      (w) => _taps(w, i),
      area: 'Sweeps',
      minutes: 15,
    ),
];

const _shards = 8;

// ---- what the sweeps leave out, and why --------------------------------

/// Pages not swept, and why.
const _skipRoutes = {
  '/dev': "the developers' own menu, not in store builds",
  '/dev/gallery': 'as above',
  '/dev/themes': 'as above',
  '/keyring': 'only while a computer has no keyring (desktop_hub_test)',
};

/// Taps not tried, and why. Matched against the control's key.
const _skipTaps = {
  'account.signOut': 'ends the session (account-sign-in-out)',
  'settings.leaveDemo': 'leaves the demo (demo-in-out)',
};

/// Found by the first full run (2026-12-14) and not looked into yet:
/// `<page template>  <control>`. Each needs a look: a bug to fix, or a
/// reason to move it to [_skipTaps]. A line that stops showing up fails
/// nothing; a new dead end not listed here fails the run.
const _toTriage = {
  '/settings/cameras/:id/controls/:section  InkWell#1',
  '/settings/cloud-recording/camera/:id  cloudRecording.stream.sub.on',
  '/camera/:id/*  InkWell#1',
  '/settings  "Settings"',
  '/cameras  "Cameras"',
  // Pages that animate by themselves, so a pixel change proves nothing.
  '/settings/appearance  *',
  '/settings/email  hubEmail.interval.*',
  '/camera/:id/camera-rules  "Retry"',
  '/history  "History"',
  '/settings/appearance  corners.sharp',
  '/settings/appearance  "Reduced"',
  '/settings/away  away.off',
  '/setup/away  away.off',
  '/camera/:id/ptz  ptz.guard.go',
  '/camera/:id/ptz  InkWell#1',
  '/camera/:id/wifi  InkWell#1',
  '/settings/account/requests  "Retry"',
  '/camera/:id/siren  InkWell#1',
  '/camera/:id/card  InkWell#1',
  '/ask  CsPressable',
  '/camera/:id/ftp  InkWell#1',
  '/camera/:id/sounds  InkWell#1',
  '/settings/hub/pair-phone  pairPhone.new',
  '/settings/about  "Version *',
  '/settings/lock/verify  lock.key.*',
  '/camera/:id/detection  InkWell#1',
  '/camera/:id/ftp/week/:trigger  InkWell#1',
  '/hub-setup  hubSetup.computer',
  '/camera/:id/detection/zone/:kind  InkWell#1',
  '/settings/hub/time  InkWell#1',
  '/camera/:id/sd-schedule  InkWell#1',
  '/camera/:id/sd-schedule/week/:trigger  InkWell#1',
  // Cameras (and /welcome*, which lead there with a hub): a spinner that
  // never ends on the camera's tile.
  '/cameras  page',
  '/welcome  page',
  '/welcome/restore  page',
  '/welcome/restore/email  page',
};

bool _listed(String line) => _toTriage.any(
  (t) => RegExp('^${RegExp.escape(t).replaceAll(r'\*', '.*')}').hasMatch(line),
);

// ---- every page --------------------------------------------------------

/// Every path in the router, parents joined, parameters as they're written.
List<String> _paths(List<RouteBase> routes, [String parent = '']) => [
  for (final r in routes)
    if (r is GoRoute) ...[
      _join(parent, r.path),
      ..._paths(r.routes, _join(parent, r.path)),
    ] else
      ..._paths(r.routes, parent),
];

String _join(String parent, String path) =>
    path.startsWith('/') ? path : '$parent/$path';

/// Values for a path's parameters, from what the home really has.
class _Things {
  _Things({required this.camera, this.event, this.clip, this.person});
  final String camera;
  final String? event;
  final String? clip;
  final String? person;

  static Future<_Things> of(Walk w) async {
    final hub = w.sessions.active!;
    final events = (await hub.events()).valueOrNull?.events ?? const [];
    final devices = (await hub.devices()).valueOrNull ?? const [];
    return _Things(
      camera: (await hub.cameras()).valueOrNull!.first.id,
      event: events.firstOrNull?.id,
      clip: events.map((e) => e.clipId).nonNulls.firstOrNull,
      person: devices.firstOrNull?.id,
    );
  }

  /// [path] filled in; null when this home has nothing to open it with.
  String? fill(String path) {
    if (!path.contains(':')) return path;
    final id = switch (path) {
      _ when path.startsWith('/event/') => event,
      _ when path.startsWith('/clip/') => clip,
      _ when path.contains('/people/') => person,
      _ when path.contains('/groups/') => null,
      _ => camera,
    };
    if (id == null) return null;
    return path
        .replaceFirst(':id', Uri.encodeComponent(id))
        .replaceFirst(':trigger', 'motion')
        .replaceFirst(':kind', 'motion')
        .replaceFirst(':section', 'picture');
  }
}

Future<void> _routes(Walk w) async {
  await ownerHome(w);
  await _openAll(w);
}

Future<void> _routesDemo(Walk w) async {
  await w.launch();
  await w.tap('welcome.demo');
  await w.see('cameras.list');
  await _openAll(w);
}

Future<void> _openAll(Walk w) async {
  // An event and its clip first, so their pages open too.
  await w.until('an event', () async {
    final e = (await w.sessions.active!.events()).valueOrNull?.events;
    return e?.any((e) => e.clipId != null) ?? false;
  }, seconds: 60);
  final things = await _Things.of(w);
  final wrong = <String>[];
  var opened = 0;
  for (final path in _paths(w.router.configuration.routes)) {
    if (_skipRoutes.containsKey(path)) continue;
    final at = things.fill(path);
    if (at == null) {
      debugPrint('  not opened: $path (nothing here to open it with)');
      continue;
    }
    w.step('open $path');
    final before = w.thrown.length;
    await _visit(w, at);
    await w.wait(const Duration(seconds: 1));
    // A skeleton or a spinner must end: 15 s, then it's "never ends".
    var waited = 0;
    while (_loading() && waited++ < 30) {
      await w.wait(const Duration(milliseconds: 500));
    }
    opened++;
    final problem = w.thrown.length > before
        ? 'threw ${w.thrown[before].split('\n').first}'
        : _loading()
        ? 'still loading after 15 s'
        : w.words.isEmpty
        ? 'an empty page'
        : find.textContaining('Page Not Found').evaluate().isNotEmpty
        ? 'no such page'
        : _askingEmpty();
    if (problem != null && _listed('$path  page')) {
      // Listed for triage: reported, not failed.
      debugPrint('  to triage: $path: $problem');
    } else if (problem != null) {
      wrong.add('$path: $problem');
      debugPrint('  WRONG $path: $problem');
      await w.shot(path.replaceAll(RegExp('[/:]+'), '_'));
    }
    w.thrown.removeRange(before, w.thrown.length);
  }
  debugPrint('  $opened pages opened, ${wrong.length} wrong');
  w.expectThat(
    '${wrong.length} of $opened pages wrong:\n  ${wrong.join('\n  ')}',
    holds: wrong.isEmpty,
  );
}

/// An empty state that asks for something with no button to do it.
String? _askingEmpty() {
  for (final e in find.byType(CsEmptyState).evaluate()) {
    final x = e.widget as CsEmptyState;
    final words = [x.title, ?x.helper];
    if (x.onAction == null &&
        words.any(asks) &&
        !words.any((w) => askAllowed.any(w.startsWith))) {
      return 'an empty state asks with no button: ${words.join(' / ')}';
    }
  }
  return null;
}

bool _loading() => find.byType(CircularProgressIndicator).evaluate().isNotEmpty;

/// Opens [at] over Cameras, as tapping through to it would leave it.
Future<void> _visit(Walk w, String at) async {
  w.tester
      .state<NavigatorState>(find.byType(Navigator).first)
      .popUntil((r) => r.isFirst || r is! PopupRoute);
  const tabs = {AppRoutes.cameras, AppRoutes.history, AppRoutes.settings};
  if (tabs.contains(at)) return await w.go(at);
  await w.go(AppRoutes.cameras);
  await w.open(at);
}

// ---- every tap ---------------------------------------------------------

/// Something a finger can tap, found again by what it is.
class _Control {
  _Control(this.element, this.id);
  final Element element;
  final String id;
}

bool _tappable(Widget x) =>
    (x is CsPressable && x.onTap != null && x.enabled) ||
    (x is InkWell && x.onTap != null) ||
    (x is GestureDetector && x.onTap != null) ||
    (x is Switch && x.onChanged != null);

/// What can be tapped on the page now: the outermost of nested ones, named
/// by key, else by its words.
List<_Control> _controls(Walk w) {
  final page = w.tester.view.physicalSize;
  final found = <_Control>[];
  final seen = <String, int>{};
  for (final e in find.byWidgetPredicate(_tappable).hitTestable().evaluate()) {
    final box = e.renderObject! as RenderBox;
    if (box.size.width * box.size.height > page.width * page.height * .6) {
      continue; // "Tap anywhere": the keyboard's, a video's.
    }
    var inner = false;
    var name = _keyOf(e.widget);
    var up = 0;
    e.visitAncestorElements((a) {
      if (a.widget is EditableText || a.widget is TextField) inner = true;
      if (_tappable(a.widget)) {
        final b = a.renderObject;
        if (b is RenderBox &&
            b.size.width * b.size.height <= page.width * page.height * .6) {
          inner = true;
        }
      }
      if (up++ < 5) name ??= _keyOf(a.widget);
      return !inner;
    });
    if (inner) continue;
    final words = _textIn(e);
    final id = name ?? (words.isEmpty ? '${e.widget.runtimeType}' : '"$words"');
    final n = seen.update(id, (v) => v + 1, ifAbsent: () => 0);
    found.add(_Control(e, n == 0 ? id : '$id#$n'));
  }
  return found;
}

String? _keyOf(Widget x) => switch (x.key) {
  ValueKey<String>(:final value) => value,
  _ => null,
};

String _textIn(Element e) {
  final out = <String>[];
  void visit(Element c) {
    if (c.widget case final RichText r) {
      final t = r.text.toPlainText();
      if (t.runes.any((r) => r < 0xE000)) out.add(t);
    }
    c.visitChildren(visit);
  }

  visit(e);
  return out.join(' ');
}

/// Already chosen (a tab, a radio): tapping it again changes nothing.
bool _chosen(Element e) {
  var chosen = false;
  void look(Element c) {
    final x = c.widget;
    if (x is Semantics) {
      final p = x.properties;
      if (p.selected == true ||
          (p.checked == true && p.inMutuallyExclusiveGroup == true)) {
        chosen = true;
      }
    }
  }

  look(e);
  var up = 0;
  e.visitAncestorElements((a) {
    look(a);
    return ++up < 8 && !chosen;
  });
  void down(Element c) {
    look(c);
    if (!chosen) c.visitChildren(down);
  }

  down(e);
  return chosen;
}

/// All a person could notice, apart from the pixels.
class _Look {
  _Look(Walk w)
    : text = [
        w.location,
        for (final e in find.byType(RichText).evaluate())
          (e.widget as RichText).text.toPlainText(),
        for (final e in find.byType(Switch).evaluate())
          '${(e.widget as Switch).value}',
      ].join('\n'),
      outside =
          w.pages.length +
          w.sharer.shared.length +
          w.toasts.length +
          w.store.asked.length +
          w.permission.asked;
  final String text;

  /// Web pages, share sheets, toasts, the store's and iOS's own sheets.
  final int outside;

  bool same(_Look o) => text == o.text && outside == o.outside;
}

Future<Uint8List> _pixels(Walk w) async {
  final view = w.tester.binding.renderViews.first;
  // The frame just drawn, as support.dart's saveFrame reads it.
  // ignore: invalid_use_of_protected_member
  final layer = view.layer! as OffsetLayer;
  final image = await layer.toImage(Offset.zero & w.tester.view.physicalSize);
  final data = await image.toByteData();
  image.dispose();
  return data!.buffer.asUint8List();
}

/// More than a few pixels apart (0.05 % of them).
bool _differs(Uint8List a, Uint8List b) {
  if (a.length != b.length) return true;
  var n = 0;
  for (var i = 0; i < a.length; i += 4) {
    if ((a[i] - b[i]).abs() > 8 ||
        (a[i + 1] - b[i + 1]).abs() > 8 ||
        (a[i + 2] - b[i + 2]).abs() > 8) {
      n++;
    }
  }
  return n > a.length / 4 * .0005;
}

ScrollPosition? _list() {
  for (final e in find.byType(Scrollable).hitTestable().evaluate()) {
    final p = ((e as StatefulElement).state as ScrollableState).position;
    if (p.axis == Axis.vertical &&
        p.hasContentDimensions &&
        p.maxScrollExtent > 0) {
      return p;
    }
  }
  return null;
}

/// Every control of every page, tapped once; each must change something.
Future<void> _taps(Walk w, int shard) async {
  await ownerHome(w);
  await w.until('an event', () async {
    final e = (await w.sessions.active!.events()).valueOrNull?.events;
    return e?.any((e) => e.clipId != null) ?? false;
  }, seconds: 60);
  final things = await _Things.of(w);
  final pages = [
    for (final p in _paths(w.router.configuration.routes))
      if (!_skipRoutes.containsKey(p) && things.fill(p) != null)
        (p, things.fill(p)!),
  ];
  final dead = <String>[];
  var tapped = 0;
  for (var i = shard; i < pages.length; i += _shards) {
    final (template, page) = pages[i];
    w.step('tap through $page');
    final found = <String>[];
    tapped += await _tapPage(w, page, found);
    for (final f in found) {
      final line = '$template  $f';
      if (_listed(line)) {
        debugPrint('  to triage: $line');
      } else {
        dead.add(line);
      }
    }
  }
  debugPrint('  $tapped taps, ${dead.length} dead');
  w.expectThat(
    '${dead.length} of $tapped taps did nothing:\n  ${dead.join('\n  ')}',
    holds: dead.isEmpty,
  );
}

/// How many were tapped on [page].
Future<int> _tapPage(Walk w, String page, List<String> dead) async {
  final done = <String>{};
  var taps = 0;
  var offset = 0.0;
  Future<void> fresh() async {
    await _visit(w, page);
    await w.wait(const Duration(milliseconds: 800));
    final p = _list();
    if (p != null && offset > 0) {
      p.jumpTo(offset.clamp(0, p.maxScrollExtent));
      await w.wait(const Duration(milliseconds: 300));
    }
  }

  await fresh();
  final home = w.location;
  while (true) {
    final next = _controls(w).where((c) => done.add(c.id)).toList();
    for (final c in next) {
      if (_skipTaps.containsKey(c.id.split('#').first)) continue;
      // The page was rebuilt since: the same control again.
      final now = _controls(w).where((x) => x.id == c.id).firstOrNull;
      if (now == null || _chosen(now.element)) continue;
      final at = w.tester.getCenter(
        find.byElementPredicate((e) => e == now.element),
      );
      final before = _Look(w);
      final a = await _pixels(w);
      await w.wait(const Duration(milliseconds: 300));
      final b = await _pixels(w);
      final moving = _differs(a, b);
      final errors = w.thrown.length;
      await w.tester.tapAt(at);
      // An early look too: a Retry that fails again says so for a moment.
      // Words only, or the press animation itself would count.
      await w.wait(const Duration(milliseconds: 200));
      final answered = !before.same(_Look(w));
      await w.wait(const Duration(milliseconds: 700));
      taps++;
      var changed =
          answered ||
          !before.same(_Look(w)) ||
          (!moving && _differs(b, await _pixels(w)));
      // Slow answers: two seconds more before it's called dead.
      for (var i = 0; i < 4 && !changed; i++) {
        await w.wait(const Duration(milliseconds: 500));
        changed = !before.same(_Look(w));
      }
      if (w.thrown.length > errors) {
        dead.add('${c.id}: threw ${w.thrown[errors].split('\n').first}');
        w.thrown.removeRange(errors, w.thrown.length);
      } else if (!changed) {
        dead.add('${c.id}${moving ? ' (the page moves by itself)' : ''}');
        debugPrint('  DEAD ${dead.last}');
      }
      if (!w.sessions.hasHub) {
        dead.add('${c.id}: one tap, no question asked, and the hub is gone');
        return taps;
      }
      if (changed || w.location != home) await fresh();
    }
    final p = _list();
    if (p == null || p.pixels >= p.maxScrollExtent - 1) return taps;
    offset = p.pixels + 500;
    p.jumpTo(offset.clamp(0, p.maxScrollExtent));
    await w.wait(const Duration(milliseconds: 300));
  }
}
