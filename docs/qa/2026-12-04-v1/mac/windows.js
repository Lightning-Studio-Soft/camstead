// osascript -l JavaScript windows.js <owner name>: the windows that owner
// has (on screen or not), from CoreGraphics' window list. No Screen
// Recording permission is needed for bounds and layers (titles are).
ObjC.import('CoreGraphics');
ObjC.import('Foundation');
function run(argv) {
  const list = ObjC.deepUnwrap(ObjC.castRefToObject(
    $.CGWindowListCopyWindowInfo($.kCGWindowListOptionAll, $.kCGNullWindowID)));
  return list
    .filter((w) => w.kCGWindowOwnerName === argv[0])
    .map((w) => `window ${w.kCGWindowNumber}: layer ${w.kCGWindowLayer}, ` +
      `${Math.round(w.kCGWindowBounds.Width)}x${Math.round(w.kCGWindowBounds.Height)} ` +
      `at ${Math.round(w.kCGWindowBounds.X)},${Math.round(w.kCGWindowBounds.Y)}, ` +
      `on screen ${w.kCGWindowIsOnscreen ? 'yes' : 'no'}, alpha ${w.kCGWindowAlpha}`)
    .join('\n') || 'no windows';
}
