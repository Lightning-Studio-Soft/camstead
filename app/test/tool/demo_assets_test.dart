@Tags(['demo-assets'])
// Drawing code reads better as one canvas call per shape.
// ignore_for_file: cascade_invocations
library;

import 'dart:io';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';

/// Renders the demo hub's camera pictures into `assets/demo/` (`make
/// demo-assets`). Flat illustrations painted in code, so they are ours to
/// ship and identical on every run. Not part of `make test`.
const _w = 896.0;
const _h = 504.0;

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  final scenes = <String, void Function(Canvas)>{
    'living': _living,
    'living_person': (c) => _living(c, subject: _Subject.person),
    'living_pet': (c) => _living(c, subject: _Subject.pet),
    'door': _door,
    'door_person': (c) => _door(c, person: true),
    'yard': _yard,
    'yard_person': (c) => _yard(c, subject: _Subject.person),
    'yard_pet': (c) => _yard(c, subject: _Subject.pet),
    'yard_vehicle': (c) => _yard(c, subject: _Subject.vehicle),
    'garage': _garage,
  };

  for (final MapEntry(key: name, value: paint) in scenes.entries) {
    test('render $name', () async {
      final recorder = ui.PictureRecorder();
      final canvas = Canvas(recorder, const Rect.fromLTWH(0, 0, _w, _h));
      paint(canvas);
      _vignette(canvas);
      final image = await recorder.endRecording().toImage(
        _w.toInt(),
        _h.toInt(),
      );
      final png = await image.toByteData(format: ui.ImageByteFormat.png);
      final file = File('assets/demo/$name.png')..createSync(recursive: true);
      file.writeAsBytesSync(png!.buffer.asUint8List());
      expect(file.lengthSync(), greaterThan(1000));
    });
  }
}

enum _Subject { person, pet, vehicle }

Paint _fill(Color c) => Paint()..color = c;

Paint _vgrad(Rect r, List<Color> colors, [List<double>? stops]) =>
    Paint()
      ..shader = LinearGradient(
        begin: Alignment.topCenter,
        end: Alignment.bottomCenter,
        colors: colors,
        stops: stops,
      ).createShader(r);

void _rrect(Canvas c, Rect r, double radius, Color color) => c.drawRRect(
  RRect.fromRectAndRadius(r, Radius.circular(radius)),
  _fill(color),
);

/// Camera lenses darken towards the corners.
void _vignette(Canvas c) {
  const r = Rect.fromLTWH(0, 0, _w, _h);
  c.drawRect(
    r,
    Paint()
      ..shader = const RadialGradient(
        radius: 0.9,
        colors: [Color(0x00000000), Color(0x00000000), Color(0x55000000)],
        stops: [0, 0.6, 1],
      ).createShader(r),
  );
}

void _person(
  Canvas c,
  Offset feet,
  double height,
  Color color, {
  bool box = false,
}) {
  final head = height * 0.13;
  final top = feet.dy - height;
  final body = Rect.fromCenter(
    center: Offset(feet.dx, top + height * 0.45),
    width: height * 0.3,
    height: height * 0.42,
  );
  c
    ..drawCircle(Offset(feet.dx, top + head), head, _fill(color))
    ..drawRRect(
      RRect.fromRectAndRadius(body, Radius.circular(height * 0.1)),
      _fill(color),
    );
  for (final dx in [-0.07, 0.07]) {
    _rrect(
      c,
      Rect.fromLTWH(
        feet.dx + height * dx - height * 0.055,
        body.bottom - height * 0.04,
        height * 0.11,
        feet.dy - body.bottom + height * 0.04,
      ),
      height * 0.05,
      color,
    );
  }
  if (box) {
    _rrect(
      c,
      Rect.fromCenter(
        center: Offset(feet.dx, top + height * 0.5),
        width: height * 0.34,
        height: height * 0.22,
      ),
      4,
      const Color(0xFFB98B55),
    );
    c.drawLine(
      Offset(feet.dx - height * 0.17, top + height * 0.5),
      Offset(feet.dx + height * 0.17, top + height * 0.5),
      Paint()
        ..color = const Color(0xFF8E6A3E)
        ..strokeWidth = 3,
    );
  }
}

void _cat(Canvas c, Offset base, double size, Color color) {
  c
    ..drawOval(
      Rect.fromCenter(
        center: base.translate(0, -size * 0.35),
        width: size * 0.7,
        height: size * 0.75,
      ),
      _fill(color),
    )
    ..drawCircle(
      base.translate(size * 0.05, -size * 0.85),
      size * 0.24,
      _fill(color),
    );
  for (final dx in [-0.14, 0.2]) {
    final ear = Path()
      ..moveTo(base.dx + size * dx - size * 0.08, base.dy - size * 0.98)
      ..lineTo(base.dx + size * dx, base.dy - size * 1.18)
      ..lineTo(base.dx + size * dx + size * 0.08, base.dy - size * 0.98)
      ..close();
    c.drawPath(ear, _fill(color));
  }
  final tail = Path()
    ..moveTo(base.dx - size * 0.3, base.dy - size * 0.1)
    ..quadraticBezierTo(
      base.dx - size * 0.75,
      base.dy - size * 0.15,
      base.dx - size * 0.6,
      base.dy - size * 0.6,
    );
  c.drawPath(
    tail,
    Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = size * 0.1
      ..strokeCap = StrokeCap.round,
  );
}

void _dog(Canvas c, Offset base, double size, Color color) {
  final body = Rect.fromCenter(
    center: base.translate(0, -size * 0.45),
    width: size * 1.1,
    height: size * 0.45,
  );
  _rrect(c, body, size * 0.2, color);
  c.drawCircle(
    body.centerRight.translate(size * 0.05, -size * 0.25),
    size * 0.22,
    _fill(color),
  );
  _rrect(
    c,
    Rect.fromLTWH(
      body.right - size * 0.02,
      body.top - size * 0.18,
      size * 0.28,
      size * 0.14,
    ),
    size * 0.07,
    color,
  );
  for (final x in [0.1, 0.3, 0.7, 0.88]) {
    _rrect(
      c,
      Rect.fromLTWH(
        body.left + body.width * x - size * 0.05,
        body.center.dy,
        size * 0.1,
        size * 0.45,
      ),
      size * 0.05,
      color,
    );
  }
}

void _living(Canvas c, {_Subject? subject}) {
  const wall = Rect.fromLTWH(0, 0, _w, _h * 0.68);
  c.drawRect(wall, _vgrad(wall, const [Color(0xFFDCCDB9), Color(0xFFC8B7A0)]));
  const floor = Rect.fromLTWH(0, _h * 0.68, _w, _h * 0.32);
  c.drawRect(
    floor,
    _vgrad(floor, const [Color(0xFF8D6B4F), Color(0xFF6E5139)]),
  );
  final plank = Paint()
    ..color = const Color(0x22000000)
    ..strokeWidth = 2;
  for (var i = 1; i < 5; i++) {
    final y = _h * 0.68 + i * _h * 0.065;
    c.drawLine(Offset(0, y), Offset(_w, y), plank);
  }
  // Window with the night outside.
  const win = Rect.fromLTWH(70, 60, 230, 210);
  _rrect(c, win.inflate(10), 6, const Color(0xFFF1E9DC));
  c.drawRect(win, _vgrad(win, const [Color(0xFF17213A), Color(0xFF3A4A6E)]));
  c.drawCircle(const Offset(250, 105), 18, _fill(const Color(0xFFF4EBC8)));
  final rng = math.Random(3);
  for (var i = 0; i < 14; i++) {
    c.drawCircle(
      Offset(80 + rng.nextDouble() * 200, 70 + rng.nextDouble() * 120),
      1.4,
      _fill(const Color(0xCCFFFFFF)),
    );
  }
  c
    ..drawLine(
      Offset(win.center.dx, win.top),
      Offset(win.center.dx, win.bottom),
      Paint()
        ..color = const Color(0xFFF1E9DC)
        ..strokeWidth = 6,
    )
    ..drawLine(
      Offset(win.left, win.center.dy),
      Offset(win.right, win.center.dy),
      Paint()
        ..color = const Color(0xFFF1E9DC)
        ..strokeWidth = 6,
    );
  // Curtains.
  for (final x in [win.left - 34.0, win.right - 4]) {
    _rrect(c, Rect.fromLTWH(x, 40, 38, 260), 10, const Color(0xFF9C5B45));
  }
  // Picture frame.
  _rrect(c, const Rect.fromLTWH(470, 70, 190, 120), 4, const Color(0xFF5B4636));
  const art = Rect.fromLTWH(482, 82, 166, 96);
  c.drawRect(art, _vgrad(art, const [Color(0xFF8FC1C0), Color(0xFFE2B57F)]));
  // Rug, coffee table.
  c.drawOval(
    const Rect.fromLTWH(300, 380, 420, 90),
    _fill(const Color(0xFFB4664C)),
  );
  _rrect(c, const Rect.fromLTWH(395, 360, 230, 22), 6, const Color(0xFF5E4130));
  for (final x in [410.0, 600.0]) {
    _rrect(c, Rect.fromLTWH(x, 378, 12, 40), 3, const Color(0xFF4E3526));
  }
  // Sofa.
  _rrect(
    c,
    const Rect.fromLTWH(400, 220, 380, 110),
    24,
    const Color(0xFF4E6C79),
  );
  _rrect(
    c,
    const Rect.fromLTWH(380, 280, 420, 90),
    22,
    const Color(0xFF5A7B89),
  );
  for (final x in [380.0, 760.0]) {
    _rrect(c, Rect.fromLTWH(x, 250, 46, 120), 20, const Color(0xFF4A6673));
  }
  for (final x in [430.0, 560.0, 690.0]) {
    _rrect(c, Rect.fromLTWH(x, 238, 92, 70), 18, const Color(0xFF6A8D9B));
  }
  _rrect(c, const Rect.fromLTWH(440, 250, 54, 46), 14, const Color(0xFFE3A857));
  _rrect(c, const Rect.fromLTWH(700, 252, 52, 44), 14, const Color(0xFFD9805C));
  // Lamp with warm light.
  c
    ..drawCircle(
      const Offset(835, 150),
      150,
      Paint()
        ..shader =
            const RadialGradient(colors: [Color(0x55FFE1A8), Color(0x00FFE1A8)])
                .createShader(
                  Rect.fromCircle(center: const Offset(835, 150), radius: 150),
                ),
    )
    ..drawRect(
      const Rect.fromLTWH(831, 150, 7, 250),
      _fill(const Color(0xFF3D3B38)),
    );
  final shade = Path()
    ..moveTo(800, 160)
    ..lineTo(870, 160)
    ..lineTo(855, 110)
    ..lineTo(815, 110)
    ..close();
  c
    ..drawPath(shade, _fill(const Color(0xFFF2DDB0)))
    ..drawOval(
      const Rect.fromLTWH(805, 392, 60, 14),
      _fill(const Color(0xFF3D3B38)),
    );
  // Plant.
  _rrect(c, const Rect.fromLTWH(20, 380, 60, 70), 10, const Color(0xFFD0D3CF));
  for (var i = 0; i < 7; i++) {
    c
      ..save()
      ..translate(50, 385)
      ..rotate(-1.2 + i * 0.4);
    c
      ..drawOval(
        const Rect.fromLTWH(-12, -110, 24, 100),
        _fill(i.isEven ? const Color(0xFF4F8A5B) : const Color(0xFF3F7550)),
      )
      ..restore();
  }
  switch (subject) {
    case _Subject.person:
      _person(c, const Offset(250, 450), 300, const Color(0xFF2C3036));
    case _Subject.pet:
      _cat(c, const Offset(330, 440), 90, const Color(0xFFC87D3E));
    case _Subject.vehicle || null:
      break;
  }
}

void _door(Canvas c, {bool person = false}) {
  const sky = Rect.fromLTWH(0, 0, _w, 120);
  c.drawRect(sky, _vgrad(sky, const [Color(0xFFAFCFE6), Color(0xFFD8E8F2)]));
  const wall = Rect.fromLTWH(0, 60, _w, 330);
  c.drawRect(wall, _fill(const Color(0xFFE9E3D7)));
  final siding = Paint()
    ..color = const Color(0x18000000)
    ..strokeWidth = 2;
  for (var y = 80.0; y < 390; y += 22) {
    c.drawLine(Offset(0, y), Offset(_w, y), siding);
  }
  // Roof edge.
  c.drawRect(
    const Rect.fromLTWH(0, 50, _w, 22),
    _fill(const Color(0xFF5A5149)),
  );
  // Door.
  _rrect(
    c,
    const Rect.fromLTWH(368, 150, 170, 250),
    6,
    const Color(0xFFF4F1EA),
  );
  _rrect(
    c,
    const Rect.fromLTWH(380, 162, 146, 238),
    4,
    const Color(0xFF2F5046),
  );
  for (final y in [180.0, 270.0]) {
    _rrect(c, Rect.fromLTWH(398, y, 110, 70), 4, const Color(0xFF3B6155));
  }
  c.drawCircle(const Offset(505, 290), 7, _fill(const Color(0xFFD9B45B)));
  // Lamp.
  _rrect(c, const Rect.fromLTWH(580, 190, 26, 44), 6, const Color(0xFF2E2C2A));
  c.drawCircle(const Offset(593, 214), 9, _fill(const Color(0xFFFFE6A6)));
  // Steps and path.
  _rrect(c, const Rect.fromLTWH(330, 396, 246, 20), 3, const Color(0xFFB9B2A7));
  _rrect(c, const Rect.fromLTWH(310, 414, 286, 22), 3, const Color(0xFFA9A297));
  const lawn = Rect.fromLTWH(0, 436, _w, 68);
  c.drawRect(lawn, _vgrad(lawn, const [Color(0xFF7DA05E), Color(0xFF5F8546)]));
  final path = Path()
    ..moveTo(330, 436)
    ..lineTo(576, 436)
    ..lineTo(700, _h)
    ..lineTo(210, _h)
    ..close();
  c
    ..drawPath(path, _fill(const Color(0xFFC6BCAD)))
    ..drawOval(
      const Rect.fromLTWH(395, 420, 116, 14),
      _fill(const Color(0xFF8C6E4F)),
    );
  // Plants by the door.
  for (final x in [260.0, 600.0]) {
    _rrect(c, Rect.fromLTWH(x, 360, 50, 60), 8, const Color(0xFFB4683F));
    c.drawCircle(Offset(x + 25, 340), 38, _fill(const Color(0xFF4D7E47)));
    c.drawCircle(Offset(x + 10, 325), 24, _fill(const Color(0xFF5F9356)));
  }
  if (person) {
    _person(c, const Offset(452, 500), 330, const Color(0xFF263039), box: true);
  }
}

void _yard(Canvas c, {_Subject? subject}) {
  // Night vision: greys only, lit from the camera.
  const sky = Rect.fromLTWH(0, 0, _w, 200);
  c.drawRect(sky, _vgrad(sky, const [Color(0xFF1C1C1C), Color(0xFF353535)]));
  // Fence.
  c.drawRect(
    const Rect.fromLTWH(0, 150, _w, 130),
    _fill(const Color(0xFF5B5B5B)),
  );
  final plank = Paint()
    ..color = const Color(0xFF4A4A4A)
    ..strokeWidth = 3;
  for (var x = 0.0; x < _w; x += 34) {
    c.drawLine(Offset(x, 150), Offset(x, 280), plank);
  }
  // Tree.
  c.drawRect(
    const Rect.fromLTWH(115, 120, 24, 170),
    _fill(const Color(0xFF3A3A3A)),
  );
  for (final (dx, dy, r) in [
    (127.0, 100.0, 70.0),
    (90.0, 130.0, 50.0),
    (170.0, 125.0, 55.0),
  ]) {
    c.drawCircle(Offset(dx, dy), r, _fill(const Color(0xFF474747)));
  }
  // Shed.
  _rrect(
    c,
    const Rect.fromLTWH(650, 150, 190, 140),
    4,
    const Color(0xFF6A6A6A),
  );
  final roof = Path()
    ..moveTo(635, 155)
    ..lineTo(745, 100)
    ..lineTo(855, 155)
    ..close();
  c.drawPath(roof, _fill(const Color(0xFF4F4F4F)));
  _rrect(c, const Rect.fromLTWH(715, 200, 60, 90), 3, const Color(0xFF555555));
  // Lawn, lit in the middle by the IR light.
  const lawn = Rect.fromLTWH(0, 280, _w, 224);
  c
    ..drawRect(lawn, _vgrad(lawn, const [Color(0xFF6E6E6E), Color(0xFF8C8C8C)]))
    ..drawOval(
      const Rect.fromLTWH(150, 330, 600, 200),
      Paint()
        ..shader = const RadialGradient(
          colors: [Color(0x40FFFFFF), Color(0x00FFFFFF)],
        ).createShader(const Rect.fromLTWH(150, 330, 600, 200)),
    );
  // Patio chairs.
  for (final x in [470.0, 560.0]) {
    _rrect(c, Rect.fromLTWH(x, 300, 60, 50), 8, const Color(0xFF9A9A9A));
    _rrect(c, Rect.fromLTWH(x - 4, 340, 68, 18), 6, const Color(0xFFA8A8A8));
  }
  switch (subject) {
    case _Subject.person:
      _person(c, const Offset(330, 470), 250, const Color(0xFFC9C9C9));
    case _Subject.pet:
      _dog(c, const Offset(360, 450), 110, const Color(0xFFC2C2C2));
    case _Subject.vehicle:
      _rrect(
        c,
        const Rect.fromLTWH(30, 330, 280, 90),
        30,
        const Color(0xFFB8B8B8),
      );
      _rrect(
        c,
        const Rect.fromLTWH(80, 290, 170, 60),
        24,
        const Color(0xFFA6A6A6),
      );
      for (final x in [80.0, 250.0]) {
        c.drawCircle(Offset(x, 420), 26, _fill(const Color(0xFF2E2E2E)));
      }
      c.drawCircle(
        const Offset(300, 370),
        34,
        Paint()
          ..shader =
              const RadialGradient(
                colors: [Color(0xEEFFFFFF), Color(0x00FFFFFF)],
              ).createShader(
                Rect.fromCircle(center: const Offset(300, 370), radius: 34),
              ),
      );
    case null:
      break;
  }
  // The camera's IR LEDs make the frame brighter in the middle.
  const r = Rect.fromLTWH(0, 0, _w, _h);
  c.drawRect(
    r,
    Paint()
      ..shader = const RadialGradient(
        radius: 0.8,
        colors: [Color(0x18FFFFFF), Color(0x00FFFFFF)],
      ).createShader(r),
  );
}

void _garage(Canvas c) {
  const sky = Rect.fromLTWH(0, 0, _w, 160);
  c
    ..drawRect(sky, _vgrad(sky, const [Color(0xFFCFDDE6), Color(0xFFE8EEF1)]))
    ..drawRect(
      const Rect.fromLTWH(0, 90, _w, 260),
      _fill(const Color(0xFFD6CFC4)),
    );
  _rrect(
    c,
    const Rect.fromLTWH(200, 140, 500, 220),
    6,
    const Color(0xFFEDEDED),
  );
  final line = Paint()
    ..color = const Color(0x22000000)
    ..strokeWidth = 3;
  for (var y = 180.0; y < 360; y += 36) {
    c.drawLine(Offset(200, y), Offset(700, y), line);
  }
  const drive = Rect.fromLTWH(0, 350, _w, 154);
  c.drawRect(
    drive,
    _vgrad(drive, const [Color(0xFF9A968F), Color(0xFF7D7A74)]),
  );
}
