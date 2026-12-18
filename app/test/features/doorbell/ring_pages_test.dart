import 'package:camstead/features/doorbell/data/ring_pages.dart';
import 'package:flutter_test/flutter_test.dart';

/// A ring tapped for a camera whose page is open reaches that page
/// (2026-12-17).
void main() {
  test("a ring tap goes to the camera's open page, Answer or not", () {
    final seen = <String>[];
    final pages = RingPages()
      ..add('door', ({required talk}) => seen.add('door $talk'))
      ..add('yard', ({required talk}) => seen.add('yard $talk'));
    expect(pages.tap('door', talk: false), isTrue);
    expect(pages.tap('door', talk: true), isTrue);
    expect(seen, ['door false', 'door true']);
  });

  test('no open page for that camera: nothing taken', () {
    final pages = RingPages();
    expect(pages.tap('door', talk: false), isFalse);
  });

  test('two pages of one camera: the newest one takes it, then the older', () {
    final pages = RingPages();
    final seen = <String>[];
    pages.add('door', ({required talk}) => seen.add('old'));
    final close = pages.add('door', ({required talk}) => seen.add('new'));
    pages.tap('door', talk: false);
    close();
    pages.tap('door', talk: false);
    expect(seen, ['new', 'old']);
  });

  test('a closed page takes nothing, and closing twice is harmless', () {
    final pages = RingPages();
    final close = pages.add('door', ({required talk}) => fail('closed'));
    close();
    close();
    expect(pages.tap('door', talk: true), isFalse);
  });
}
