import XCTest

/// One timed ring on the iOS Simulator (README.md, "Rerun (iOS)"): ring the
/// fake doorbell, wait for the alert, tap the alert itself (not Answer).
/// The host passes settings as `TEST_RUNNER_<NAME>=…` on xcodebuild and reads
/// the markers: RING_EPOCH, ALERT_EPOCH, TAP_EPOCH (seconds, the Mac's clock,
/// which the Simulator shares), ALERT_LABEL, APP_STATE_BEFORE.
///  - RING_URL: the fake doorbell's event endpoint (default
///    http://127.0.0.1:18790/_fake/event, rig.sh's port forwarded to the Mac).
///  - ALERT: text in the alert's label (default "Front Door").
///  - WAIT: seconds to wait for the alert (default 60); FRAME_WAIT for the
///    video after the tap (default 60).
/// It never presses Answer or Talk and never sounds anything.
final class DoorbellUI: XCTestCase {
  let springboard = XCUIApplication(bundleIdentifier: "com.apple.springboard")
  let camstead = XCUIApplication(bundleIdentifier: "com.mycamstead.app")
  let env = ProcessInfo.processInfo.environment

  func now() -> String { String(format: "%.3f", Date().timeIntervalSince1970) }

  func state() -> String {
    switch camstead.state {
    case .runningForeground: return "foreground"
    case .runningBackground, .runningBackgroundSuspended: return "background"
    case .notRunning: return "not running"
    default: return "unknown"
    }
  }

  /// The home screen, so the app is behind (warm) or stays closed (cold).
  func testHome() {
    XCUIDevice.shared.press(.home)
    print("HOME \(now())")
  }

  func testRing() {
    let text = env["ALERT"] ?? "Front Door"
    let url = URL(string: env["RING_URL"] ?? "http://127.0.0.1:18790/_fake/event")!
    let limit = Double(env["WAIT"] ?? "60") ?? 60
    // A banner or a fresh entry; older rings in Notification Center say "ago".
    let alert = springboard.descendants(matching: .any)
      .matching(NSPredicate(format: "label CONTAINS %@ AND NOT (label CONTAINS ' ago')", text)).firstMatch
    _ = springboard.exists
    print("APP_STATE_BEFORE \(state())")
    var req = URLRequest(url: url)
    req.httpMethod = "POST"
    req.httpBody = "Code=CallNoAnswered;action=Pulse;index=0".data(using: .utf8)
    let done = expectation(description: "ring sent")
    print("RING_EPOCH \(now())")
    URLSession.shared.dataTask(with: req) { _, resp, err in
      print("RING_SENT \((resp as? HTTPURLResponse)?.statusCode ?? -1) \(err.map { "\($0)" } ?? "")")
      done.fulfill()
    }.resume()
    wait(for: [done], timeout: 10)
    let start = Date()
    while !alert.exists {
      if Date().timeIntervalSince(start) > limit { XCTFail("no alert with \(text) in \(Int(limit)) s"); return }
      usleep(50_000)
    }
    print("ALERT_EPOCH \(now())")
    print("ALERT_LABEL \(alert.label)")
    print("TAP_EPOCH \(now())")
    alert.tap()
    print("TAPPED \(now())")
    // The live page's subtitle says "Live · Standard" (or HD) once the video's
    // first frame is drawn (LivePhase.playing); polled through accessibility,
    // so each look costs a few hundred ms.
    let live = camstead.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'Live · '")).firstMatch
    let away = camstead.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'away from home'")).firstMatch
    let frameLimit = Double(env["FRAME_WAIT"] ?? "60") ?? 60
    var sawAway = false
    while Date().timeIntervalSince(start) < limit + frameLimit {
      if live.exists { print("FRAME_EPOCH \(now())"); break }
      if !sawAway && away.exists { sawAway = true; print("CONNECTING_AWAY \(now())") }
    }
    print("APP_STATE_AFTER \(state())")
  }
}
